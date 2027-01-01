//! System updates: what is new, and getting it.
//!
//! The signed index of [`crate::appupdate`] may offer a newer justOS as a
//! system image: it downloads (checked against the index), goes into the
//! slot that is not running ([`crate::sysupdate`]) and starts at the next
//! restart. With automatic updates that happens by itself, else Info
//! sistema offers it. A newer release on GitHub that the index does not
//! offer is announced, and installs only when the owner asks for it: what
//! vouches for it is the HTTPS connection to the project's releases and
//! the SHA-256 sums published there, not the index's signature.
//!
//! A release has two files for this: the system slot, and the files of the
//! System volume that go with it (apps, icons, fonts), put aside in
//! [`ASIDE`] and moved into place by [`settle`] when that version starts.
//!
//! Checked once the network is up, with the daily check of the index, and
//! on request from Info sistema.

use crate::appupdate::SystemOffer;
use crate::fs::{self, Path};
use crate::net::http;
use crate::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Where justOS is released.
pub const REPO: &str = "justapps-it/justOS";

/// The list of a release's files for updating: "<sha256> <bytes> <name>".
const LIST: &str = "justos-update.txt";
/// Where the files of a version to come wait, in a folder with its name.
const ASIDE: &str = "sys:/system/update";
/// The most a file of an update may take.
const MOST: u64 = 512 << 20;

#[derive(Clone, PartialEq, Eq)]
pub enum State {
    NotChecked,
    Checking,
    UpToDate,
    /// A newer version that installs from here, as "0.7.0".
    Available(String),
    /// A newer release on GitHub, which the index does not offer.
    Released(String),
    Downloading { version: String, done: u64, total: u64 },
    Installing { version: String, done: u64, total: u64 },
    /// In the other slot: starts at the next restart.
    Staged(String),
    Failed(String),
}

impl State {
    fn busy(&self) -> bool {
        matches!(self, State::Checking | State::Downloading { .. } | State::Installing { .. })
    }
}

static STATE: IrqLock<State> = IrqLock::new(State::NotChecked);
static OFFER: IrqLock<Option<SystemOffer>> = IrqLock::new(None);
/// The slot image of a newer version found on a stick: its file and its
/// version. It installs only when the user asks.
static STICK: IrqLock<Option<(Path, String)>> = IrqLock::new(None);

pub fn state() -> State {
    let s = STATE.lock().clone();
    match s {
        // A change of slot asked for elsewhere (the shell, a rollback).
        State::NotChecked | State::UpToDate | State::Available(_) | State::Released(_) | State::Failed(_) => match crate::sysupdate::slots().next {
            Some(v) => State::Staged(v),
            None => s,
        },
        State::Staged(_) if crate::sysupdate::slots().next.is_none() => State::NotChecked,
        s => s,
    }
}

fn set(s: State) {
    *STATE.lock() = s;
}

/// "v0.7.0" or "0.7" as numbers, for comparing. The last one puts a beta
/// before its final version: 1.0.0-beta, 1.0.0-beta.2, 1.0.0.
fn parse(v: &str) -> [u32; 4] {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let (v, pre) = v.split_once('-').map_or((v, None), |(v, p)| (v, Some(p)));
    let mut out = [0; 4];
    for (i, part) in v.split('.').take(3).enumerate() {
        out[i] = part.parse().unwrap_or(0);
    }
    out[3] = pre.map_or(u32::MAX, |p| p.rsplit('.').next().and_then(|n| n.parse().ok()).unwrap_or(0));
    out
}

const _: () = assert!(crate::VERSION.len() <= 31, "a slot's header has 31 bytes for the version");

/// Whether `tag` is a newer version than `current`.
pub fn newer(tag: &str, current: &str) -> bool {
    parse(tag) > parse(current)
}

fn notify(title: &str, text: &str) {
    crate::gui::notify(title, text, "update");
}

/// A newer justOS at the top of volume `name`: a `.slot` file, by whatever
/// name.
fn on_volume(name: &str) -> Option<(Path, String)> {
    let root = Path::root(name);
    let mut best: Option<(Path, String)> = None;
    for (e, _) in fs::list_dir(&root).ok()? {
        if !e.name.to_ascii_lowercase().ends_with(".slot") {
            continue;
        }
        let file = root.join(&e.name);
        let mut head = [0u8; 512];
        if fs::read_at(&file, 0, &mut head) != Ok(head.len()) {
            continue;
        }
        let Some(v) = crate::sysupdate::slot_version(&head) else { continue };
        if newer(&v, best.as_ref().map_or(crate::VERSION, |b| b.1.as_str())) {
            best = Some((file, v));
        }
    }
    best
}

/// The newest justOS on the sticks that are in.
fn on_sticks() -> Option<(Path, String)> {
    let mut best: Option<(Path, String)> = None;
    for v in fs::volumes().iter().filter(|v| v.disk().is_some() && v.name != "sys") {
        if let Some(f) = on_volume(&v.name) {
            if best.as_ref().is_none_or(|b| newer(&f.1, &b.1)) {
                best = Some(f);
            }
        }
    }
    best
}

/// Whether volume `name` is a stick with a newer justOS that waits for the
/// user to install it.
pub fn on_stick(name: &str) -> bool {
    STICK.lock().as_ref().is_some_and(|(file, _)| file.volume == name) && matches!(state(), State::Available(_))
}

/// A stick or a disk came: if it brings a newer justOS, says so.
pub fn plugged(volume: &str) {
    let volume = String::from(volume);
    crate::task::spawn("update-stick", move || {
        let Some((file, v)) = on_volume(&volume) else { return };
        crate::info!("update", "justOS {v} on {file}");
        let known = match state() {
            State::Staged(x) | State::Available(x) | State::Released(x) => !newer(&v, &x),
            s => s.busy(),
        };
        if known {
            return;
        }
        *STICK.lock() = Some((file, v.clone()));
        set(State::Available(v.clone()));
        notify("Aggiornamento sulla chiavetta", &format!("justOS {v} è pronto da installare: trovalo in Info sistema."));
    });
}

/// Asks the index (and GitHub) in this thread; `announce` shows a
/// notification for what is new. A stick with a version as new as theirs
/// comes first: nothing to download.
pub fn check_now(announce: bool) -> State {
    {
        let mut s = STATE.lock();
        if s.busy() {
            return s.clone();
        }
        *s = State::Checking;
    }
    let stick = on_sticks();
    *STICK.lock() = stick.clone();
    let indexed = crate::appupdate::system_offer();
    if let Ok(Some(o)) = indexed {
        // A stick at least as new comes first.
        if let Some((_, v)) = stick.filter(|(_, v)| !newer(&o.version, v)) {
            set(State::Available(v));
            return state();
        }
        *STICK.lock() = None;
        set(State::NotChecked);
        offered(o, announce);
        return state();
    }
    let result = match crate::store::github_release(REPO) {
        Ok((tag, _)) if newer(&tag, crate::VERSION) => State::Released(String::from(tag.trim_start_matches(['v', 'V']))),
        Ok(_) => State::UpToDate,
        // The signed index answered and offers nothing newer: GitHub only
        // adds releases published without it, and a repo with none answers 404.
        Err(_) if indexed.is_ok() => State::UpToDate,
        Err(e) => State::Failed(indexed.err().unwrap_or(e)),
    };
    if let Some((_, v)) = stick {
        if !matches!(&result, State::Released(r) if newer(r, &v)) {
            set(State::Available(v));
            return state();
        }
        *STICK.lock() = None;
    }
    if let (true, State::Released(v)) = (announce, &result) {
        notify("Aggiornamento disponibile", &format!("È uscito justOS {v}: si installa da Info sistema."));
    }
    set(result);
    state()
}

/// [`check_now`] in a thread of its own.
pub fn check(announce: bool) {
    if state().busy() {
        return;
    }
    if crate::task::spawn("update", move || {
        check_now(announce);
    })
    .is_none()
    {
        set(State::Failed(String::from("no thread")));
    }
}

/// The index offers a newer justOS: with automatic updates it installs, else
/// it waits for the user (announced if `announce`).
pub fn offered(o: SystemOffer, announce: bool) {
    let v = o.version.clone();
    match state() {
        State::Staged(x) | State::Downloading { version: x, .. } | State::Installing { version: x, .. } if x == v => return,
        s if s.busy() && s != State::Checking => return,
        _ => {}
    }
    *STICK.lock() = None;
    *OFFER.lock() = Some(o);
    set(State::Available(v.clone()));
    if !crate::sysupdate::supported() {
        if announce {
            notify("Aggiornamento disponibile", &format!("È uscito justOS {v}: questo computer non è partito da un disco con gli slot, va installato a mano."));
        }
        return;
    }
    // On trial, this system may still go back: the daily check installs it.
    if crate::appupdate::auto() && !crate::sysupdate::on_trial() {
        let _ = install();
    } else if announce {
        notify("Aggiornamento disponibile", &format!("justOS {v} è pronto da installare: trovalo in Info sistema."));
    }
}

/// Downloads the new justOS, the index's or else GitHub's, and writes it
/// into the other slot (in this thread). Returns its version.
pub fn install() -> Result<String, String> {
    if let State::Released(v) = state() {
        return install_release(&v);
    }
    let stick = STICK.lock().clone();
    if let Some((file, v)) = stick {
        return install_stick(&file, &v);
    }
    let o = OFFER.lock().clone().ok_or_else(|| String::from("nessun aggiornamento di sistema"))?;
    let v = o.version.clone();
    {
        let mut s = STATE.lock();
        if matches!(*s, State::Downloading { .. } | State::Installing { .. }) {
            return Err(String::from("sto già aggiornando"));
        }
        *s = State::Downloading { version: v.clone(), done: 0, total: o.size() };
    }
    let result = crate::appupdate::fetch_system(&o, &mut |done, total| {
        set(State::Downloading { version: v.clone(), done, total: total.unwrap_or(o.size()) });
        true
    })
    .and_then(|image| {
        set(State::Installing { version: v.clone(), done: 0, total: 1 });
        crate::sysupdate::install(&image, &mut |done, total| set(State::Installing { version: v.clone(), done, total }))
    });
    ended(&v, result)
}

/// Says how installing `v` went.
fn ended(v: &str, result: Result<String, String>) -> Result<String, String> {
    match result {
        Ok(version) => {
            set(State::Staged(version.clone()));
            notify(&format!("justOS {version} è pronto"), "Parte al prossimo riavvio: riavvia quando vuoi.");
            Ok(version)
        }
        Err(e) => {
            crate::warn!("update", "justOS {v}: {e}");
            set(State::Failed(e.clone()));
            notify("Aggiornamento di sistema non riuscito", &e);
            Err(e)
        }
    }
}

/// [`install`] from a file on a stick. The files that go with the version
/// (`justos-<v>-files.tar.gz`) come from beside it, or else from GitHub; if
/// neither has them the system installs all the same.
fn install_stick(file: &Path, v: &str) -> Result<String, String> {
    {
        let mut s = STATE.lock();
        if s.busy() {
            return Err(String::from("sto già aggiornando"));
        }
        *s = State::Installing { version: v.into(), done: 0, total: 1 };
    }
    let result = (|| {
        can_install()?;
        let image = fs::read_file(file).map_err(|e| format!("{file}: {e}"))?;
        if crate::sysupdate::slot_version(&image).as_deref() != Some(v) {
            return Err(format!("{file} è cambiato"));
        }
        let name = format!("justos-{v}-files.tar.gz");
        let packed = match fs::read_file(&file.parent().join(&name)) {
            Ok(p) => Ok(p),
            Err(_) => listed(v, core::slice::from_ref(&name)).and_then(|f| get(v, &name, &f[0], 0, f[0].1)),
        };
        if let Err(e) = packed.and_then(|p| put_aside(v, &p)) {
            crate::warn!("update", "justOS {v} without its files: {e}");
        }
        crate::sysupdate::install(&image, &mut |done, total| set(State::Installing { version: v.into(), done, total }))
    })();
    *STICK.lock() = None;
    ended(v, result)
}

/// [`install`] for a release of GitHub's.
fn install_release(v: &str) -> Result<String, String> {
    {
        let mut s = STATE.lock();
        if s.busy() {
            return Err(String::from("sto già aggiornando"));
        }
        *s = State::Downloading { version: v.into(), done: 0, total: 0 };
    }
    let result = get_release(v);
    if result.is_err() {
        if let Ok(p) = fs::abs(&format!("{ASIDE}/{v}")) {
            let _ = fs::remove_all(&p);
        }
    }
    ended(v, result)
}

/// Whether an image without the index's signature may go into a slot here.
fn can_install() -> Result<(), String> {
    if !crate::sysupdate::supported() {
        return Err(String::from("questo computer non è partito da un disco con le due copie del sistema"));
    }
    // The boot loader would refuse it: a release's slot is signed with
    // another key than the one this computer knows.
    if crate::efi::secure_boot() == Some(true) {
        return Err(String::from("con l'avvio sicuro attivo questa versione si installa da una chiavetta"));
    }
    Ok(())
}

fn get_release(v: &str) -> Result<String, String> {
    can_install()?;
    let names = [format!("justos-{v}.slot"), format!("justos-{v}-files.tar.gz")];
    let found = listed(v, &names)?;
    let total = found.iter().map(|f| f.1).sum();
    let image = get(v, &names[0], &found[0], 0, total)?;
    put_aside(v, &get(v, &names[1], &found[1], found[0].1, total)?)?;
    set(State::Installing { version: v.into(), done: 0, total: 1 });
    crate::sysupdate::install(&image, &mut |done, total| set(State::Installing { version: v.into(), done, total }))
}

/// Downloads this version's own files (apps, pictures, the store's list)
/// and leaves them ready for the next start: for a system whose slot was
/// installed by itself.
pub fn get_files() -> Result<(), String> {
    let v = crate::VERSION;
    let before = {
        let mut s = STATE.lock();
        if s.busy() {
            return Err(String::from("sto già aggiornando"));
        }
        core::mem::replace(&mut *s, State::Downloading { version: v.into(), done: 0, total: 0 })
    };
    let names = [format!("justos-{v}-files.tar.gz")];
    let result = listed(v, &names).and_then(|f| get(v, &names[0], &f[0], 0, f[0].1)).and_then(|packed| put_aside(v, &packed));
    set(before);
    result
}

/// The SHA-256 and the size of each of `names`, in release `v`'s list.
fn listed(v: &str, names: &[String]) -> Result<Vec<(String, u64)>, String> {
    let at = format!("https://github.com/{REPO}/releases/download/v{v}");
    let r = http::get(&format!("{at}/{LIST}"))?;
    if !r.ok() {
        return Err(format!("la release {v} non ha i file per aggiornare da qui"));
    }
    let list = String::from_utf8_lossy(&r.body).into_owned();
    let find = |name: &str| {
        let line = list.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).find(|l| l.len() == 3 && l[2] == name)?;
        let size = line[1].parse::<u64>().ok().filter(|s| *s <= MOST)?;
        Some((String::from(line[0]), size))
    };
    names.iter().map(|n| find(n)).collect::<Option<Vec<_>>>().ok_or_else(|| format!("la release {v} non ha i file per aggiornare da qui"))
}

/// Downloads `name` of release `v` and checks it; `before` of `total` bytes
/// are here already.
fn get(v: &str, name: &str, (sum, size): &(String, u64), before: u64, total: u64) -> Result<Vec<u8>, String> {
    let url = format!("https://github.com/{REPO}/releases/download/v{v}/{name}");
    let r = http::fetch(&http::Request::get(&url), &mut |done, _| {
        set(State::Downloading { version: v.into(), done: before + done, total });
        done <= *size
    })?;
    if !r.ok() {
        return Err(format!("{name}: il download non è riuscito ({})", r.status));
    }
    if r.body.len() as u64 != *size || justdeb::hex(&justtls::sha2::Sha256::digest(&r.body)) != *sum {
        return Err(format!("{name} non corrisponde alla somma della release"));
    }
    Ok(r.body)
}

/// Whether an update may write `name`: justOS's own files, not what the
/// owner keeps there.
fn ours(name: &str) -> bool {
    ["apps/", "store/", "system/"].iter().any(|d| name.starts_with(d)) && !name.split('/').any(|p| p.is_empty() || p == "." || p == "..")
}

/// Unpacks the files of version `v` into its folder of [`ASIDE`]; "ready"
/// comes last.
fn put_aside(v: &str, packed: &[u8]) -> Result<(), String> {
    let broken = || String::from("l'archivio dei file è danneggiato");
    let files = justzip::untar(&justzip::gunzip(packed).ok_or_else(broken)?).ok_or_else(broken)?;
    let dir = format!("{ASIDE}/{v}");
    let write = |name: &str, data: &[u8]| {
        fs::abs(&format!("{dir}/{name}")).and_then(|p| fs::write_file(&p, data)).map_err(|e| format!("non riesco a salvare {name}: {e}"))
    };
    if let Ok(p) = fs::abs(ASIDE) {
        let _ = fs::remove_all(&p);
    }
    crate::store::make_dirs(&dir);
    for f in &files {
        let name = f.name.trim_start_matches("./");
        if f.dir || f.link.is_some() || !ours(name) {
            continue;
        }
        if let Some((folder, _)) = name.rsplit_once('/') {
            crate::store::make_dirs(&format!("{dir}/files/{folder}"));
        }
        write(&format!("files/{name}"), &f.data)?;
    }
    write("ready", b"")
}

/// At start, before anything reads them: the files put aside for this
/// version go into place.
pub fn settle() {
    let Ok(all) = fs::abs(ASIDE) else { return };
    let dir = all.join(crate::VERSION);
    if !fs::exists(&dir.join("ready")) {
        return;
    }
    let mut moved = 0u32;
    let mut todo = alloc::vec![String::new()];
    while let Some(at) = todo.pop() {
        let Ok(from) = fs::abs(&format!("{ASIDE}/{}/files{at}", crate::VERSION)) else { continue };
        for (e, _) in fs::list_dir(&from).unwrap_or_default() {
            let name = format!("{at}/{}", e.name);
            if e.kind == justfs::Kind::Dir {
                todo.push(name);
                continue;
            }
            let Ok(to) = fs::abs(&format!("sys:{name}")) else { continue };
            if let Some((folder, _)) = name.rsplit_once('/') {
                crate::store::make_dirs(&format!("sys:{folder}"));
            }
            let _ = fs::remove(&to);
            match fs::rename(&from.join(&e.name), &to) {
                Ok(()) => moved += 1,
                Err(e) => crate::warn!("update", "{name}: {e}"),
            }
        }
    }
    let _ = fs::remove_all(&all);
    crate::info!("update", "{moved} files of justOS {} put in place", crate::VERSION);
}

/// [`install`] in a thread of its own (for Info sistema).
pub fn install_in_background() {
    crate::task::spawn("update-install", || {
        let _ = install();
    });
}

/// Waits (up to a minute) for the network, then checks once.
pub fn check_when_online() {
    crate::task::spawn("update-wait", || {
        for _ in 0..60 {
            if crate::net::online() {
                check(true);
                return;
            }
            crate::task::sleep_ms(1000);
        }
    });
}
