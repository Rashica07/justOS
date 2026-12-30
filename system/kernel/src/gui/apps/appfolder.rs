//! The folder Applicazioni: every app as a file, as on a Mac. A double click
//! opens the app; moving its file to the bin (after a question: also its own
//! data?) takes it out of the launcher, and emptying the bin uninstalls it.
//! Putting the file back undoes it. The apps of justOS itself are there too,
//! but stay.
//!
//! The files are links ([`justshell::appfiles`]) this module writes: [`sync`]
//! makes the folder follow the apps installed. What moves or deletes files
//! ([`crate::gui::dnd`]) comes here first for those in the folder and in the
//! bin.

use super::{debinst, winapps, Entry, Launch};
use crate::dev::input::{Key, KeyEvent};
use crate::fs;
use crate::gui::dnd;
use crate::gui::gfx::{Canvas, Rect};
use crate::gui::res;
use crate::gui::text::{self, Font};
use crate::gui::ui;
use crate::gui::wm::{Action, App};
use crate::store::{self, PackageInfo, Platform};
use crate::sync::IrqLock;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use justshell::appfiles::{self, Link};

pub const DIR: &str = "sys:/home/Applicazioni";

/// The questions for the desktop to open.
static ASK: IrqLock<Vec<Box<Ask>>> = IrqLock::new(Vec::new());
/// Programs to start for the desktop (a Windows program's uninstaller).
static START: IrqLock<Vec<super::Start>> = IrqLock::new(Vec::new());
/// The apps being uninstalled: neither in the folder nor in the launcher.
static LEAVING: IrqLock<Vec<String>> = IrqLock::new(Vec::new());
/// One [`sync`] at a time.
static SYNC: crate::sync::Mutex<()> = crate::sync::Mutex::new(());
/// The folder changed: the windows look again.
static CHANGED: AtomicBool = AtomicBool::new(false);

pub fn take_changed() -> bool {
    CHANGED.load(Ordering::Relaxed) && CHANGED.swap(false, Ordering::AcqRel)
}

pub fn take_new() -> Vec<Box<dyn App>> {
    core::mem::take(&mut *ASK.lock()).into_iter().map(|a| a as Box<dyn App>).collect()
}

pub fn take_starts() -> Vec<super::Start> {
    core::mem::take(&mut *START.lock())
}

// ----------------------------------------------------------------------------
// The links

/// What names an app in its link.
fn key_of(launch: &Launch) -> Option<String> {
    Some(match launch {
        Launch::App(id) => format!("app:{id}"),
        Launch::Spawn(p) => format!("spawn:{p}"),
        Launch::Run(c) => format!("run:{c}"),
        _ => return None,
    })
}

fn system(e: &Entry) -> bool {
    match &e.launch {
        Launch::App(id) => store::part(id).is_none(),
        Launch::Spawn(p) => p.starts_with(super::JUST_DIR),
        _ => false,
    }
}

/// The link a file holds, when it is one.
pub fn link(path: &str) -> Option<Link> {
    appfiles::shown(path)?;
    let data = fs::abs(path).ok().and_then(|p| fs::read_file(&p).ok())?;
    Link::parse(core::str::from_utf8(&data).ok()?)
}

fn write(path: &str, l: &Link) {
    if let Err(e) = fs::abs(path).and_then(|p| fs::write_file(&p, l.text().as_bytes())) {
        crate::warn!("apps", "{path}: {e}");
    }
}

/// Is the file `path` in the folder `dir`?
pub fn inside(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir).is_some_and(|r| r.starts_with('/'))
}

/// The links in a folder: their paths and what they say.
fn links(dir: &str) -> Vec<(String, Link)> {
    let list = fs::abs(dir).and_then(|p| fs::list_dir(&p)).unwrap_or_default();
    list.into_iter().map(|(e, _)| format!("{dir}/{}", e.name)).filter_map(|p| link(&p).map(|l| (p, l))).collect()
}

fn delete(path: &str) {
    let _ = fs::abs(path).and_then(|p| fs::remove(&p));
}

/// The apps in the bin or on their way out, by key.
fn hidden() -> Vec<String> {
    let mut v: Vec<String> = links(dnd::BIN).into_iter().filter(|(_, l)| l.remove).map(|(_, l)| l.key).collect();
    v.extend(LEAVING.lock().iter().cloned());
    v
}

/// Leaves out of the launcher's list the apps in the bin.
pub fn without_hidden(mut v: Vec<Entry>) -> Vec<Entry> {
    let gone = hidden();
    if !gone.is_empty() {
        v.retain(|e| key_of(&e.launch).is_none_or(|k| !gone.contains(&k)));
    }
    v
}

/// The app a link opens, as the launcher has it.
pub fn entry(l: &Link) -> Option<Entry> {
    super::all_apps().into_iter().find(|e| key_of(&e.launch).as_ref() == Some(&l.key))
}

/// Makes the folder follow the apps there are. Only what differs is
/// written.
pub fn sync() {
    let _one = SYNC.lock();
    let Ok(dir) = fs::abs(DIR) else { return };
    if !fs::exists(&dir) && fs::make_dir(&dir).is_err() {
        return;
    }
    let all: Vec<Link> = super::all_apps()
        .into_iter()
        .filter(|e| !matches!(e.launch, Launch::App("trash")))
        .filter_map(|e| {
            // Ours are called as in the launcher, in the user's language.
            let system = system(&e);
            let name = if system { justlang::tr(&e.name).into_owned() } else { e.name };
            Some(Link { key: key_of(&e.launch)?, system, name, icon: e.icon, ..Default::default() })
        })
        .collect();
    // An app uninstalled some other way takes its file in the bin with it
    // (or installed again it would come back hidden).
    for (path, l) in links(dnd::BIN) {
        if l.remove && !all.iter().any(|a| a.key == l.key) {
            delete(&path);
        }
    }
    let gone = hidden();
    let mut there: Vec<String> = Vec::new();
    for (path, l) in links(DIR) {
        match all.iter().find(|a| a.key == l.key) {
            Some(a) if !gone.contains(&l.key) && !there.contains(&l.key) && a.name == l.name => {
                if *a != l {
                    write(&path, a);
                }
                there.push(l.key);
            }
            // Gone, twice, or called something else now (another language).
            _ => delete(&path),
        }
    }
    for a in all {
        if !there.contains(&a.key) && !gone.contains(&a.key) {
            write(&format!("{DIR}/{}", dnd::free_name(&dir, &a.file())), &a);
            there.push(a.key);
        }
    }
}

/// The apps installed changed: the folder follows, and the windows show it.
pub fn changed() {
    sync();
    CHANGED.store(true, Ordering::Release);
    crate::dev::input::wake_gui_soon();
}

// ----------------------------------------------------------------------------
// Moving and deleting the files

/// Files going from the folder Applicazioni to the bin: the apps among them
/// are asked about in a window of their own (true: taken care of).
pub fn ask_to_remove(paths: &[String]) -> bool {
    let mut apps: Vec<(String, Link)> = Vec::new();
    for p in paths.iter().filter(|p| inside(p, DIR)) {
        let Some(l) = link(p) else { continue };
        if l.system {
            crate::gui::notify(&l.name, "Fa parte di justOS: non si può eliminare.", "trash");
        } else {
            apps.push((p.clone(), l));
        }
    }
    if apps.is_empty() {
        return false;
    }
    let keys: Vec<Link> = apps.iter().map(|(_, l)| l.clone()).collect();
    let found = Arc::new(IrqLock::new(None));
    let out = found.clone();
    crate::task::spawn("app-data", move || {
        let size: u64 = keys.iter().flat_map(|l| Target::of(l).data()).map(|p| size_of(&p, 0)).sum();
        *out.lock() = Some(size);
        crate::dev::input::wake_gui_soon();
    });
    ASK.lock().push(Box::new(Ask { apps, data: true, size: None, found, hot: None, done: false }));
    crate::dev::input::wake_gui_soon();
    true
}

/// A link that left the bin is an ordinary one again, and its app is back.
pub fn restored(path: &str) {
    if let Some(l) = link(path).filter(|l| l.remove) {
        write(path, &Link { remove: false, data: false, ..l });
        changed();
    }
}

/// A file of the bin is to be deleted for good: an app's is, here, and the
/// app is uninstalled in the background (true). An error keeps it.
pub fn discard(path: &str) -> Result<bool, String> {
    if !inside(path, dnd::BIN) {
        return Ok(false);
    }
    let Some(l) = link(path).filter(|l| l.remove) else { return Ok(false) };
    let open = l.icon != "window" && crate::gui::wm::open_windows().iter().any(|w| w.icon == l.icon);
    if open {
        return Err(format!("«{}» è aperta: chiudila e riprova.", l.name));
    }
    LEAVING.lock().push(l.key.clone());
    delete(path);
    let key = l.key.clone();
    let started = crate::task::spawn("uninstall", move || {
        let r = uninstall(&l);
        LEAVING.lock().retain(|k| *k != l.key);
        match r {
            Ok(done) => crate::gui::notify(&l.name, &done, "trash"),
            Err(e) => {
                crate::warn!("apps", "{}: {e}", l.name);
                crate::gui::notify(&l.name, &format!("Non disinstallata: {e}"), "trash");
            }
        }
        changed();
    });
    if started.is_none() {
        LEAVING.lock().retain(|k| *k != key);
        return Err(String::from("Memoria insufficiente."));
    }
    Ok(true)
}

// ----------------------------------------------------------------------------
// Uninstalling

/// What an app is, for who takes it away.
enum Target {
    /// One of the Negozio's, or installed from a file.
    Package(Box<PackageInfo>),
    /// A Debian package installed by hand: its name and its program.
    Debian(String, String),
    /// A Windows program, by its shortcut in Wine.
    Windows(String),
    None,
}

impl Target {
    fn of(l: &Link) -> Target {
        if let Some(p) = l.key.strip_prefix("app:").and_then(store::part).and_then(store::installed) {
            return Target::Package(Box::new(p));
        }
        let (path, command) = (l.key.strip_prefix("spawn:"), l.key.strip_prefix("run:"));
        let package = store::installed_all().into_iter().find(|p| match (path, command) {
            (Some(path), _) => p.gui && store::program_path(p) == path,
            (_, Some(c)) => !p.gui && p.open == c,
            _ => false,
        });
        if let Some(p) = package {
            return Target::Package(Box::new(p));
        }
        let Some(path) = path else { return Target::None };
        if winapps::is_link(path) {
            return Target::Windows(String::from(path));
        }
        let owner = debinst::user_packages().into_iter().find(|(n, _, _)| debinst::package_program(n).is_some_and(|(p, _)| p == path));
        owner.map_or(Target::None, |(n, _, _)| Target::Debian(n, String::from(path)))
    }

    /// The files and folders of the home that are the app's own.
    fn data(&self) -> Vec<String> {
        let base = |p: &str| String::from(p.rsplit('/').next().unwrap_or(p));
        let home = format!("sys:{}", winapps::home());
        let names = match self {
            Target::Package(p) if p.id == "torrents" => return there(alloc::vec![String::from("sys:/home/.torrent")]),
            Target::Package(p) => match p.platform {
                Platform::Justos | Platform::Script => return there(alloc::vec![format!("sys:/home/.apps/{}", p.app_id)]),
                // Where the Android Translation Layer keeps an app's data.
                Platform::Android => {
                    return there(alloc::vec![format!("{home}/.local/share/android_translation_layer/{}_", base(&store::program_path(p)))]);
                }
                // Its data is somewhere in Wine's C:, under a name of its own.
                Platform::Windows => return Vec::new(),
                Platform::Linux => {
                    let deb = p.deb.split_whitespace().next().unwrap_or("");
                    appfiles::names(&[&p.id, &p.command, &base(&store::program_path(p)), deb, &p.desktop])
                }
            },
            Target::Debian(name, path) => appfiles::names(&[name, &base(path)]),
            Target::Windows(_) | Target::None => return Vec::new(),
        };
        let mut v = Vec::new();
        for place in appfiles::PLACES {
            let dir = if place.is_empty() { home.clone() } else { format!("{home}/{place}") };
            for (e, _) in fs::abs(&dir).and_then(|p| fs::list_dir(&p)).unwrap_or_default() {
                if appfiles::own(&names, place, &e.name) {
                    v.push(format!("{dir}/{}", e.name));
                }
            }
        }
        v
    }
}

fn there(v: Vec<String>) -> Vec<String> {
    v.into_iter().filter(|p| fs::abs(p).is_ok_and(|p| fs::exists(&p))).collect()
}

/// How much a file or folder holds (links are not followed).
fn size_of(path: &str, depth: u32) -> u64 {
    let Ok(p) = fs::abs(path) else { return 0 };
    match fs::lstat(&p) {
        Ok(s) if s.kind == justfs::Kind::File => s.size,
        Ok(s) if s.kind == justfs::Kind::Dir && depth < 24 => {
            fs::list_dir(&p).unwrap_or_default().iter().map(|(e, _)| size_of(&format!("{path}/{}", e.name), depth + 1)).sum()
        }
        _ => 0,
    }
}

/// Takes the app away, and its data if the link says so; what to tell.
fn uninstall(l: &Link) -> Result<String, String> {
    let target = Target::of(l);
    // Looked for before: afterwards nothing says the app's names any more.
    let data = if l.data { target.data() } else { Vec::new() };
    match &target {
        Target::Package(p) => {
            store::remove_now(&p.id)?;
            if l.data {
                crate::sandbox::forget(&p.app_id);
            }
        }
        Target::Debian(name, _) => {
            debinst::remove(name)?;
        }
        Target::Windows(lnk) => return uninstall_windows(l, lnk),
        // Already gone.
        Target::None => {}
    }
    let mut freed = 0;
    for d in &data {
        let size = size_of(d, 0);
        match fs::abs(d).and_then(|p| fs::remove_all(&p)) {
            Ok(()) => freed += size,
            Err(e) => crate::warn!("apps", "{d}: {e}"),
        }
    }
    Ok(if freed > 0 { format!("Disinstallata, con {} di dati.", crate::util::Size(freed)) } else { String::from("Disinstallata.") })
}

/// A Windows program goes with its own uninstaller, when it has one; else
/// its folder and its shortcut are deleted.
fn uninstall_windows(l: &Link, lnk: &str) -> Result<String, String> {
    let prefix = winapps::prefix();
    let read = |f: &str| fs::abs(&format!("{prefix}/{f}")).and_then(|p| fs::read_file(&p)).ok();
    let command = ["system.reg", "user.reg"].iter().find_map(|f| appfiles::windows_uninstaller(&String::from_utf8_lossy(&read(f)?), &l.name));
    if let Some(command) = command {
        START.lock().push(super::wine_command(&l.name, command));
        crate::dev::input::wake_gui_soon();
        return Ok(String::from("Si apre il suo programma di disinstallazione."));
    }
    let folder = fs::abs(lnk).and_then(|p| fs::read_file(&p)).ok().and_then(|d| appfiles::shortcut_target(&d)).and_then(|t| appfiles::windows_folder(&t));
    if let Some(f) = &folder {
        let dir = format!("{prefix}/drive_c/{}", f[2..].trim_start_matches('\\').replace('\\', "/"));
        fs::abs(&dir).and_then(|p| if fs::exists(&p) { fs::remove_all(&p) } else { Ok(()) }).map_err(|e| e.to_string())?;
    }
    fs::abs(lnk).and_then(|p| fs::remove(&p)).map_err(|e| e.to_string())?;
    Ok(String::from(if folder.is_some() { "Disinstallata." } else { "Tolto il collegamento: i suoi file sono ancora nel disco C: di Wine." }))
}

// ----------------------------------------------------------------------------
// The question

/// "Spostare GIMP nel Cestino?", with a switch for the app's data.
struct Ask {
    apps: Vec<(String, Link)>,
    data: bool,
    /// How much the data is, once counted.
    size: Option<u64>,
    found: Arc<IrqLock<Option<u64>>>,
    hot: Option<Btn>,
    done: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Btn {
    Data,
    No,
    Yes,
}

impl Ask {
    fn rects(area: Rect) -> [(Btn, Rect); 3] {
        let yes = Rect::new(area.right() - 20 - 180, area.bottom() - 20 - 36, 180, 36);
        let no = Rect::new(yes.x - 10 - 110, yes.y, 110, 36);
        [(Btn::Data, Rect::new(area.x + 20, area.y + 108, area.w - 40, 52)), (Btn::No, no), (Btn::Yes, yes)]
    }

    fn answer(&mut self, b: Btn) -> Action {
        match b {
            Btn::Data => {
                self.data = !self.data;
                return Action::Redraw;
            }
            Btn::No => {}
            Btn::Yes => {
                for (path, l) in &self.apps {
                    // In the bin first: at no moment is the app in neither.
                    let Ok(bin) = fs::abs(dnd::BIN) else { continue };
                    if !fs::exists(&bin) {
                        let _ = fs::make_dir(&bin);
                    }
                    let to = format!("{}/{}", dnd::BIN, dnd::free_name(&bin, &l.file()));
                    write(&to, &Link { remove: true, data: self.data, ..l.clone() });
                    if link(&to).is_some() {
                        delete(path);
                    }
                }
                changed();
            }
        }
        self.done = true;
        Action::Redraw
    }

    fn at(x: i32, y: i32, area: Rect) -> Option<Btn> {
        Self::rects(area).into_iter().find(|(_, r)| r.contains(area.x + x, area.y + y)).map(|(b, _)| b)
    }
}

impl App for Ask {
    fn title(&self) -> String {
        String::from("Elimina app")
    }

    fn icon(&self) -> &str {
        "trash"
    }

    fn kind(&self) -> &'static str {
        "prompt"
    }

    fn size(&self) -> (i32, i32) {
        (460, 236)
    }

    fn draw(&mut self, c: &mut Canvas, area: Rect, _blur: &Canvas, _focused: bool) {
        let k = ui::kit();
        let icon = if let [(_, l)] = &self.apps[..] { l.icon.as_str() } else { "launcher" };
        res::draw_icon(c, icon, 64, area.x + 20, area.y + 20);
        let (x, w) = (area.x + 100, area.w - 120);
        let title = match &self.apps[..] {
            [(_, l)] => format!("Spostare «{}» nel Cestino?", l.name),
            v => format!("Spostare {} app nel Cestino?", v.len()),
        };
        k.text_fit(c, Font::Strong18, x, area.y + 34, w, &title, ui::text());
        let body = "Si disinstalla quando svuoti il Cestino. Fino ad allora puoi ripristinarla.";
        for (i, l) in text::wrap(Font::Small, body, w).iter().enumerate().take(2) {
            k.text_mid(c, Font::Small, x, area.y + 60 + i as i32 * 18, l, ui::text_dim());
        }
        let [(_, data), (_, no), (_, yes)] = Self::rects(area);
        ui::well_pane(c, data, 16);
        k.text_fit(c, Font::Body, data.x + 16, data.y + 18, data.w - 90, "Elimina anche i suoi dati", ui::text());
        let note = match self.size {
            None => String::from("Impostazioni, salvataggi e cache"),
            Some(0) => String::from("Nessun dato trovato"),
            Some(n) => format!("Impostazioni, salvataggi e cache: {}", crate::util::Size(n)),
        };
        k.text_fit(c, Font::Small, data.x + 16, data.y + 36, data.w - 90, &note, ui::text_dim());
        ui::toggle(c, Rect::new(data.right() - 62, data.y + 11, 48, 30), self.data);
        ui::button(c, no, "Annulla", false, self.hot == Some(Btn::No));
        ui::button_danger(c, yes, "Sposta nel Cestino", self.hot == Some(Btn::Yes));
    }

    fn hover(&mut self, at: Option<(i32, i32)>, area: Rect) -> bool {
        let hot = at.and_then(|(x, y)| Self::at(x, y, area));
        core::mem::replace(&mut self.hot, hot) != hot
    }

    fn press(&mut self, x: i32, y: i32, _double: bool, area: Rect) -> Action {
        match Self::at(x, y, area) {
            Some(b) => self.answer(b),
            None => Action::None,
        }
    }

    fn key(&mut self, ev: KeyEvent) -> Action {
        match ev.key {
            Key::Enter => self.answer(Btn::Yes),
            Key::Escape => self.answer(Btn::No),
            Key::Char(' ') => self.answer(Btn::Data),
            _ => Action::None,
        }
    }

    fn tick(&mut self) -> bool {
        if self.size.is_none() {
            self.size = *self.found.lock();
            return self.size.is_some();
        }
        false
    }

    fn alive(&self) -> bool {
        !self.done
    }
}
