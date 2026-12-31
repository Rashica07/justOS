//! Point, the browser of justOS: tabs, the bar with the address, and the
//! menus around the pages, which `justpage` lays out and `justjs` runs.

#![no_std]
#![no_main]

extern crate alloc;

mod ask;
mod crypt;
mod film;
mod frame;
mod line;
mod net;
mod pages;
mod store;
mod tab;
mod wire;

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use justgfx::{Canvas, Font, Rect};
use justkit::color::{accent, dim, faint, fg, light_chosen, muted, text};
use justkit::kit::{Field, FieldKind, Kit};
use justkit::symbols::{Symbols, icon};
use justlang::tr;
use justpage::{Page, text::Own};
use justrt::console::{Key, KeyEvent};
use justui::{Event, Window, now_ms};
use line::{Did, Line};
use net::{Ask, Net, Want};
use store::{Place, Store};
use tab::{Act, How, Tab};

justrt::main!(main);

const SEARCH: &str = "https://html.duckduckgo.com/html/?q=";
const MAX_TABS: usize = 8;
const BAR: i32 = 48;
const STRIP: i32 = 36;
/// How wide the bar at the side is, and its rows are tall.
const SIDE: i32 = 224;
const LINE: i32 = 34;
const ZOOMS: [i32; 11] = [50, 67, 80, 90, 100, 110, 125, 150, 175, 200, 250];
const MENUS: &str = "# File\nNuova scheda\tCtrl+T\tplus\nChiudi la scheda\tCtrl+W\tx\nRiapri la scheda chiusa\tCtrl+Shift+T\trotate-ccw\n-\nSalva la pagina\tCtrl+S\tdownload\n# Modifica\nTaglia\tCtrl+X\tscissors\nCopia\tCtrl+C\tcopy\nIncolla\tCtrl+V\tclipboard-paste\n-\nTrova nella pagina\tCtrl+F\tsearch\n# Vista\nRicarica\tCtrl+R\trotate-cw\nBarra laterale\t\tpanel-left\nVista lettura\tCtrl+Shift+R\tbook-open\n-\nIngrandisci\tCtrl++\tzoom-in\nRimpicciolisci\tCtrl+-\tzoom-out\nDimensione normale\tCtrl+0\tscan\n# Vai\nIndietro\tAlt+Left\tarrow-left\nVai avanti\tAlt+Right\tarrow-right\nPagina iniziale\tAlt+Home\thouse\n-\nSegnalibri\tCtrl+B\tbookmark\nCronologia\tCtrl+H\thistory\nImpostazioni di Point\tCtrl+,\tsettings\n";

static mut VIEW: (i32, i32) = (1000, 600);

/// How large the place for the pages is.
pub fn view() -> (i32, i32) {
    // SAFETY: programs have a single thread.
    unsafe { VIEW }
}

/// An empty page, with the system's typefaces.
pub fn blank_page() -> Page {
    static mut OWN: Option<Rc<Own>> = None;
    let read = |name: &str| justrt::fs::read(&format!("sys:/system/gui/page/{name}.woff2")).ok();
    // SAFETY: programs have a single thread.
    let own = unsafe { (*core::ptr::addr_of_mut!(OWN)).get_or_insert_with(|| Rc::new(Own::new(read))).clone() };
    // The atlas has the emoji and the letters of far languages.
    let mut page = Page::new(justui::fonts().ok());
    page.own_fonts(Some(own));
    page
}

/// What was typed, as an address: a search when it is not one.
fn address(typed: &str) -> String {
    let t = typed.trim();
    let low = t.to_ascii_lowercase();
    if ["http://", "https://", "about:", "magnet:", "data:"].iter().any(|s| low.starts_with(s)) {
        return t.replace(' ', "%20");
    }
    let host = low.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.split(':').next().unwrap_or("");
    if !t.contains(' ') && (name == "localhost" || name.contains('.') && !name.starts_with('.') && !name.ends_with('.')) {
        // A device of the house rarely has a certificate.
        let plain = name == "localhost" || name.chars().all(|c| c.is_ascii_digit() || c == '.');
        return format!("{}://{t}", if plain { "http" } else { "https" });
    }
    let mut out = String::from(SEARCH);
    for b in t.bytes() {
        match b {
            b' ' => out.push('+'),
            b if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) => out.push(b as char),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// An address as it is read: without what is the same for all.
fn short(url: &str) -> String {
    if url == "about:start" {
        return String::new();
    }
    let s = url.strip_prefix("https://").unwrap_or(url);
    let s = s.strip_suffix('/').filter(|r| !r.contains('/')).unwrap_or(s);
    s.strip_prefix("www.").unwrap_or(s).to_string()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Do {
    Back,
    Forward,
    Reload,
    Reader,
    Star,
    New,
    Menu,
    Home,
    Tab(usize),
    Close(usize),
    Address,
    FindBack,
    FindOn,
    FindEnd,
    Toast,
    Side,
    /// One of the places in the bar at the side.
    Place(usize),
}

/// Something chosen in a menu over the page.
#[derive(Clone)]
enum Pick {
    /// The value of a `select`.
    Value(u32, String),
    Go(String),
    Open(String),
    Copy(String),
    Save(String),
    Command(&'static str),
}

struct Item {
    text: String,
    icon: Option<char>,
    pick: Pick,
}

struct Popup {
    at: Rect,
    items: Vec<Item>,
    chosen: Option<usize>,
    first: usize,
    /// Under the address, while it is typed.
    suggestions: bool,
}

const ROW: i32 = 32;

impl Popup {
    fn rows(&self) -> usize {
        ((self.at.h - 12) / ROW).max(1) as usize
    }

    fn at(&self, x: i32, y: i32) -> Option<usize> {
        if !self.at.contains(x, y) || y < self.at.y + 6 {
            return None;
        }
        let i = self.first + ((y - self.at.y - 6) / ROW) as usize;
        (i < self.items.len()).then_some(i)
    }

    fn show(&mut self) {
        if let Some(c) = self.chosen {
            self.first = self.first.min(c).max((c + 1).saturating_sub(self.rows()));
        }
    }
}

struct Toast {
    text: String,
    until: u64,
    /// The file it is about, to be opened.
    file: Option<String>,
}

/// What the pointer holds.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Nothing,
    /// Pressed on the page there; a click unless it moves.
    Page(i32, i32),
    /// Choosing text, from that point of the page.
    Text(f32, f32),
    Field,
    Bar(i32),
    Address,
}

struct App {
    win: Window,
    /// The page has the whole window: no bars.
    full: bool,
    symbols: Option<&'static Symbols>,
    net: Net,
    store: Store,
    tabs: Vec<Tab>,
    at: usize,
    ids: u32,
    closed: Vec<Place>,
    typing: Option<Line>,
    find: Option<(Line, (usize, usize))>,
    popup: Option<Popup>,
    toast: Option<Toast>,
    /// What can be pressed around the page.
    spots: Vec<(Rect, Do)>,
    pointer: (i32, i32),
    /// Where the places of the side bar lead, and how far it scrolled.
    places: Vec<String>,
    down: i32,
    held: Held,
    /// The bar is to be drawn again; what lies over the page is.
    bar: bool,
    over: bool,
    blink: u64,
    title: String,
    /// What the bar last showed of the page.
    seen: (String, String, bool, u32),
}

fn symbols() -> Option<&'static Symbols> {
    justrt::fs::read("sys:/system/gui/symbols.bin").ok().and_then(|d| Symbols::parse(&d)).map(|s| &*Box::leak(Box::new(s)))
}

fn main(args: &str) -> i32 {
    justjs::set_host(ask::host);
    let env = |n: &str| justrt::process::env(n).filter(|v| !v.is_empty());
    let language = env("JUST_LANG").unwrap_or_else(|| String::from("it"));
    justlang::set(justlang::Lang::from_code(&language).unwrap_or(justlang::Lang::It));
    let win = match Window::with_flags("Point", 1080, 700, justui::RESIZABLE) {
        Ok(w) => w,
        Err(e) => {
            justrt::eprintln!("point: {}", e.as_str());
            return 1;
        }
    };
    win.set_menus(MENUS);
    let store = Store::open();
    let mut net = Net::new(&store.home);
    if let Some(a) = env("WEB_AGENT") {
        net.agent = a;
    }
    net.languages = if language == "en" { String::from("en") } else { format!("{language},en;q=0.8") };
    let (w, h) = (win.width(), win.height());
    let mut app = App {
        win,
        full: false,
        symbols: symbols(),
        net,
        store,
        tabs: Vec::new(),
        at: 0,
        ids: 0,
        closed: Vec::new(),
        typing: None,
        find: None,
        popup: None,
        toast: None,
        spots: Vec::new(),
        pointer: (-1, -1),
        places: Vec::new(),
        down: 0,
        held: Held::Nothing,
        bar: true,
        over: true,
        blink: now_ms(),
        title: String::new(),
        seen: (String::new(), String::new(), false, 0),
    };
    app.sized(w, h);
    let first = justrt::split_args(args).into_iter().next().map_or_else(|| String::from("about:start"), |a| address(&a));
    app.open(&first, true);
    // The tabs of before are only offered once: these take their place.
    app.run();
    let places: Vec<Place> = app.tabs.iter().filter(|t| !t.url.starts_with("about:")).map(|t| Place { url: t.url.clone(), title: t.title.clone() }).collect();
    if !places.is_empty() {
        app.store.save_tabs(&places);
    }
    for t in &mut app.tabs {
        t.save_site(&app.store);
    }
    app.store.save();
    app.net.save(&app.store.home);
    0
}

impl App {
    fn kit(&self) -> Kit<'static> {
        Kit::new(self.win.fonts, self.symbols)
    }

    fn top(&self) -> i32 {
        if self.full {
            return 0;
        }
        BAR + if self.tabs.len() > 1 && self.left() == 0 { STRIP } else { 0 } + if self.find.is_some() { 44 } else { 0 }
    }

    /// How much of the window the bar at the side takes.
    fn left(&self) -> i32 {
        if self.full || !self.store.side || self.win.width() < 760 { 0 } else { SIDE }
    }

    fn sized(&mut self, w: i32, h: i32) {
        // SAFETY: programs have a single thread.
        unsafe { VIEW = ((w - self.left()).max(1), (h - self.top()).max(1)) };
        self.bar = true;
        self.over = true;
        self.popup = None;
    }

    /// The bars around the page changed: so did its size.
    fn arrange(&mut self) {
        let (w, h) = (self.win.width(), self.win.height());
        self.sized(w, h);
    }

    // ---------------------------------------------------------------- tabs

    fn open(&mut self, url: &str, front: bool) {
        if self.tabs.len() >= MAX_TABS {
            return self.say("Ci sono già 8 schede: chiudine una.");
        }
        self.ids += 1;
        let mut t = Tab::new(self.ids);
        // Its own address, until the page has one.
        t.url = String::from(if front { url } else { "about:start" });
        t.go(url, How::Visit, &mut self.net, &self.store);
        let i = if self.tabs.is_empty() { 0 } else { self.at + 1 };
        self.tabs.insert(i, t);
        if front {
            self.choose(i);
            if url == "about:start" {
                self.type_address();
            }
        }
        self.arrange();
    }

    fn choose(&mut self, i: usize) {
        if i != self.at {
            if let Some(t) = self.tabs.get_mut(self.at) {
                t.rest_back();
            }
        }
        self.at = i.min(self.tabs.len().saturating_sub(1));
        self.typing = None;
        self.popup = None;
        self.held = Held::Nothing;
        if self.find.take().is_some() {
            self.arrange();
        }
        self.tabs[self.at].repaint();
        self.bar = true;
        self.over = true;
    }

    fn close(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let mut t = self.tabs.remove(i);
        t.save_site(&self.store);
        t.drop_frames(&mut self.net);
        self.net.drop_tab(t.id);
        if !t.url.starts_with("about:") {
            self.closed.push(Place { url: t.url.clone(), title: t.title.clone() });
        }
        drop(t);
        if self.tabs.is_empty() {
            self.at = 0;
            return self.open("about:start", true);
        }
        let to = if i < self.at { self.at - 1 } else { self.at };
        self.at = usize::MAX;
        self.choose(to);
        self.arrange();
    }

    fn go(&mut self, url: &str) {
        self.typing = None;
        self.popup = None;
        self.bar = true;
        self.tabs[self.at].go(url, How::Visit, &mut self.net, &self.store);
    }

    fn say(&mut self, s: &str) {
        self.toast = Some(Toast { text: tr(s).to_string(), until: now_ms() + 4000, file: None });
        self.over = true;
    }

    // ------------------------------------------------------------- commands

    fn act(&mut self, d: Do) {
        let i = self.at;
        match d {
            Do::Back => self.tabs[i].travel(-1, &mut self.net, &self.store),
            Do::Forward => self.tabs[i].travel(1, &mut self.net, &self.store),
            Do::Reload if self.tabs[i].loading() => self.tabs[i].stop(&mut self.net),
            Do::Reload => self.tabs[i].reload(&mut self.net, &self.store),
            Do::Reader => self.tabs[i].toggle_reader(),
            Do::Star => {
                let t = &self.tabs[i];
                if t.own {
                    return;
                }
                self.store.toggle_bookmark(&t.url, &t.title);
                let on = self.store.marked(&self.tabs[i].url);
                self.say(if on { "Aggiunta ai segnalibri" } else { "Tolta dai segnalibri" });
            }
            Do::New => self.open("about:start", true),
            Do::Home => self.go("about:start"),
            Do::Menu => self.main_menu(),
            Do::Tab(n) => self.choose(n),
            Do::Close(n) => self.close(n),
            Do::Address => {}
            Do::Side => {
                self.store.side = !self.store.side;
                self.store.save_settings();
                self.arrange();
                self.tabs[i].repaint();
            }
            Do::Place(n) => {
                if let Some(u) = self.places.get(n).cloned() {
                    self.go(&u);
                }
            }
            Do::FindOn => self.look_for(1),
            Do::FindBack => self.look_for(-1),
            Do::FindEnd => self.end_find(),
            Do::Toast => {
                if let Some(f) = self.toast.take().and_then(|t| t.file) {
                    self.desktop(&f);
                }
            }
        }
        self.bar = true;
        self.over = true;
    }

    fn command(&mut self, name: &str) {
        match name {
            "Nuova scheda" => self.act(Do::New),
            "Chiudi la scheda" => self.close(self.at),
            "Riapri la scheda chiusa" => {
                if let Some(p) = self.closed.pop() {
                    self.open(&p.url, true);
                }
            }
            "Salva la pagina" => {
                let url = self.tabs[self.at].url.clone();
                if !url.starts_with("about:") {
                    self.save(&url);
                }
            }
            "Copia" => self.copy(),
            "Taglia" => self.key(KeyEvent { key: Key::Char('x'), ctrl: true, alt: false, shift: false }),
            "Incolla" => self.key(KeyEvent { key: Key::Char('v'), ctrl: true, alt: false, shift: false }),
            "Trova nella pagina" => {
                self.typing = None;
                self.tabs[self.at].blur();
                if self.find.is_none() {
                    self.find = Some((Line::new(""), (0, 0)));
                    self.arrange();
                }
            }
            "Ricarica" => self.act(Do::Reload),
            "Barra laterale" => self.act(Do::Side),
            "Vista lettura" => self.act(Do::Reader),
            "Ingrandisci" => self.zoom(1),
            "Rimpicciolisci" => self.zoom(-1),
            "Dimensione normale" => self.zoom(0),
            "Indietro" => self.act(Do::Back),
            "Vai avanti" => self.act(Do::Forward),
            "Pagina iniziale" => self.act(Do::Home),
            "Segnalibri" => self.go("about:bookmarks"),
            "Cronologia" => self.go("about:history"),
            "Impostazioni di Point" => self.go("about:settings"),
            _ => {}
        }
    }

    fn zoom(&mut self, by: isize) {
        let i = ZOOMS.iter().position(|z| *z >= self.store.zoom).unwrap_or(4);
        self.store.zoom = if by == 0 { 100 } else { ZOOMS[i.saturating_add_signed(by).min(ZOOMS.len() - 1)] };
        self.store.save_settings();
        self.tabs[self.at].repaint();
        self.toast = Some(Toast { text: format!("{}%", self.store.zoom), until: now_ms() + 1200, file: None });
        self.over = true;
    }

    fn copy(&mut self) {
        if let Some(t) = self.tabs[self.at].copied() {
            let _ = justrt::process::copy(&t);
        } else {
            self.tabs[self.at].key(&KeyEvent { key: Key::Char('c'), ctrl: true, alt: false, shift: false }, &mut self.net, &self.store);
        }
    }

    fn desktop(&mut self, what: &str) {
        let ok = justrt::ipc::Port::lookup("just.open").and_then(|p| p.call(what.as_bytes())).is_ok_and(|a| a.starts_with(b"{\"ok\":true"));
        if !ok {
            self.say("Niente apre questo collegamento.");
        }
    }

    fn save(&mut self, url: &str) {
        self.net.ask(Ask { tab: 0, want: Want::Save, method: String::from("GET"), url: String::from(url), headers: Vec::new(), body: Vec::new(), origin: String::new(), page: self.tabs[self.at].url.clone(), credentials: false, fresh: false });
        self.say("Sto scaricando…");
    }

    fn saved(&mut self, d: net::Done) {
        let got = match d.got {
            Ok(g) if g.status < 400 => g,
            Ok(g) => return self.say(&format!("Non scaricato: errore {}", g.status)),
            Err(why) => return self.say(&format!("Non scaricato: {why}")),
        };
        let name = got.header("content-disposition").split("filename=").nth(1).map(|n| n.split(';').next().unwrap_or("").trim_matches(['"', ' ']).replace(['/', '\\'], "_")).filter(|n| !n.is_empty() && !n.starts_with('.'));
        let name = name.unwrap_or_else(|| tab::file_name(&got.url));
        let folder = self.store.downloads.clone();
        let _ = justrt::fs::make_dir(&folder);
        // Never over a file that is there.
        let there: Vec<String> = justrt::fs::list_dir(&folder).unwrap_or_default().into_iter().map(|e| e.name).collect();
        let (stem, end) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(a, b)| (a, format!(".{b}")));
        let mut file = name.clone();
        let mut n = 2;
        while there.contains(&file) {
            file = format!("{stem} ({n}){end}");
            n += 1;
        }
        match justrt::fs::write(&format!("{folder}/{file}"), &got.body) {
            Ok(()) => self.toast = Some(Toast { text: format!("{} {file}", tr("In Scaricati:")), until: now_ms() + 6000, file: None }),
            Err(e) => self.say(&format!("Non scaricato: {}", e.as_str())),
        }
        self.over = true;
    }

    /// A link of Point's own pages.
    fn own(&mut self, what: &str) {
        let (name, n) = what.split_once('/').map_or((what, 0), |(a, b)| (a, b.parse::<usize>().unwrap_or(0)));
        match name {
            "reopen" => {
                for (i, p) in self.store.tabs().into_iter().enumerate() {
                    if i == 0 { self.go(&p.url) } else { self.open(&p.url, false) }
                }
                return;
            }
            "clear" => self.store.clear_history(),
            "unmark" => {
                if n < self.store.bookmarks.len() {
                    let p = self.store.bookmarks[n].clone();
                    self.store.toggle_bookmark(&p.url, &p.title);
                }
            }
            "javascript" => self.store.javascript = !self.store.javascript,
            "extension" => {
                if let Some(e) = self.store.extensions.get_mut(n) {
                    e.on = !e.on;
                }
            }
            "forget" => {
                self.net.forget(&self.store.home);
                self.store.forget_sites();
                self.say("Dati dei siti cancellati");
            }
            "save" => {
                if let Some((url, _)) = self.tabs[self.at].offer.clone() {
                    self.save(&url);
                }
                return;
            }
            _ => return,
        }
        self.store.save_settings();
        self.act(Do::Reload);
    }

    // --------------------------------------------------------------- menus

    fn menu(&mut self, x: i32, y: i32, items: Vec<Item>, chosen: Option<usize>, least: i32) {
        let kit = self.kit();
        let wide = items.iter().map(|i| kit.width(Font::Body, &i.text) + if i.icon.is_some() { 30 } else { 0 }).max().unwrap_or(0) + 36;
        let (ww, wh) = (self.win.width(), self.win.height());
        let w = wide.clamp(least.max(120), 420.max(least));
        let h = (items.len() as i32 * ROW + 12).min(wh - 16).min(12 * ROW + 12);
        let y = if y + h > wh - 8 { (wh - 8 - h).max(8) } else { y };
        let mut p = Popup { at: Rect::new(x.min(ww - w - 8).max(8), y, w, h), items, chosen, first: 0, suggestions: false };
        p.show();
        self.popup = Some(p);
        self.over = true;
    }

    fn main_menu(&mut self) {
        let one = |name: &'static str, ic: &str| Item { text: tr(name).to_string(), icon: icon(ic), pick: Pick::Command(name) };
        let items = vec![one("Nuova scheda", "plus"), one("Riapri la scheda chiusa", "rotate-ccw"), one("Trova nella pagina", "search"), one("Vista lettura", "book-open"), one("Salva la pagina", "download"), one("Segnalibri", "bookmark"), one("Cronologia", "history"), one("Impostazioni di Point", "settings")];
        let w = self.win.width();
        self.menu(w - 260, self.top() - 4, items, None, 240);
    }

    /// The right button.
    fn context(&mut self, x: i32, y: i32) {
        let (left, top) = (self.left(), self.top());
        if y < top || x < left {
            return;
        }
        let x = x - left;
        let (vw, vh) = view();
        let t = &mut self.tabs[self.at];
        t.fresh_hits(vw, vh);
        let one = |name: &str, ic: &str, pick: Pick| Item { text: tr(name).to_string(), icon: icon(ic), pick };
        let mut items = Vec::new();
        if let Some(l) = t.link_at(x, y - top) {
            items.push(one("Apri in una nuova scheda", "plus", Pick::Open(l.clone())));
            items.push(one("Copia l'indirizzo del collegamento", "link", Pick::Copy(l.clone())));
            items.push(one("Scarica il collegamento", "download", Pick::Save(l)));
        }
        if let Some(p) = t.picture_at(x, y - top).filter(|p| p.starts_with("http")) {
            items.push(one("Apri l'immagine", "image", Pick::Open(p.clone())));
            items.push(one("Salva l'immagine", "download", Pick::Save(p)));
        }
        if let Some(s) = t.copied() {
            let few: String = s.trim().chars().take(80).collect();
            items.push(one("Copia", "copy", Pick::Copy(s)));
            items.push(one("Cerca il testo sul web", "search", Pick::Open(address(&format!(" {few} ")))));
        } else if t.has_marked() {
            items.push(one("Copia", "copy", Pick::Command("Copia")));
        }
        if t.editing() {
            if t.has_marked() {
                items.push(one("Taglia", "scissors", Pick::Command("Taglia")));
            }
            items.push(one("Incolla", "clipboard-paste", Pick::Command("Incolla")));
        }
        if items.is_empty() {
            for (n, i) in [("Indietro", "arrow-left"), ("Vai avanti", "arrow-right"), ("Ricarica", "rotate-cw"), ("Trova nella pagina", "search"), ("Vista lettura", "book-open"), ("Salva la pagina", "download")] {
                items.push(one(n, i, Pick::Command(n)));
            }
        }
        self.menu(x + left, y, items, None, 0);
    }

    fn picked(&mut self, p: Pick) {
        self.popup = None;
        self.over = true;
        match p {
            Pick::Value(key, v) => self.tabs[self.at].choose(key, &v, &mut self.net, &self.store),
            Pick::Go(u) => self.go(&u),
            Pick::Open(u) => self.open(&u, false),
            Pick::Copy(s) => {
                let _ = justrt::process::copy(&s);
            }
            Pick::Save(u) => self.save(&u),
            Pick::Command(c) => self.command(c),
        }
    }

    // ------------------------------------------------------------ the bar

    fn type_address(&mut self) {
        let url = &self.tabs[self.at].url;
        self.typing = Some(Line::new(if url == "about:start" { "" } else { url }));
        self.tabs[self.at].blur();
        self.bar = true;
        self.blink = now_ms();
    }

    fn suggest(&mut self) {
        let Some(l) = &self.typing else { return };
        let typed = l.string().trim().to_lowercase();
        self.over = true;
        if typed.is_empty() {
            self.popup = None;
            return;
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut items = vec![Item { text: l.string(), icon: icon(if address(&typed).starts_with(SEARCH) { "search" } else { "globe" }), pick: Pick::Go(address(&l.string())) }];
        // Those whose address begins so, before those that hold it.
        for begins in [true, false] {
            for (marked, p) in self.store.bookmarks.iter().map(|p| (true, p)).chain(self.store.history.iter().map(|p| (false, p))) {
                let s = short(&p.url).to_lowercase();
                let fits = if begins { s.starts_with(&typed) } else { s.contains(&typed) || p.title.to_lowercase().contains(&typed) };
                if fits && items.len() < 8 && !seen.contains(&p.url.as_str()) {
                    seen.push(&p.url);
                    let text = if p.title.is_empty() { short(&p.url) } else { format!("{} — {}", p.title, short(&p.url)) };
                    items.push(Item { text, icon: icon(if marked { "star" } else { "history" }), pick: Pick::Go(p.url.clone()) });
                }
            }
        }
        let r = self.spots.iter().find(|s| s.1 == Do::Address).map_or(Rect::new(100, 8, 400, 32), |s| s.0);
        let h = items.len() as i32 * ROW + 12;
        self.popup = Some(Popup { at: Rect::new(r.x, r.bottom() + 6, r.w, h), items, chosen: Some(0), first: 0, suggestions: true });
    }

    fn look_for(&mut self, on: isize) {
        let Some((l, n)) = &mut self.find else { return };
        *n = self.tabs[self.at].find(&l.string(), view().1, on);
        self.bar = true;
    }

    fn end_find(&mut self) {
        if self.find.take().is_some() {
            self.tabs[self.at].find("", 1, 0);
            self.arrange();
        }
    }

    // --------------------------------------------------------------- input

    fn event(&mut self, e: Event) -> bool {
        match e {
            Event::Close => return false,
            Event::Resize { w, h } => self.sized(w, h),
            Event::Press { x, y, double } => self.press(x, y, double),
            Event::Release => self.release(),
            Event::Menu { x, y } => {
                self.popup = None;
                self.over = true;
                self.context(x, y);
            }
            Event::Move { x, y, held } => self.moved(x, y, held),
            Event::Leave => {
                self.pointer = (-1, -1);
                self.bar = true;
                self.over = true;
                self.tabs[self.at].over(None);
            }
            Event::Scroll(n) => self.wheel(0, n),
            Event::HScroll(n) => self.wheel(n, 0),
            Event::Key(k) => self.key(k),
            Event::Command { menu, item } => {
                let mut m = MENUS.split("# ").skip(1 + menu as usize).next().unwrap_or("").lines().skip(1).filter(|l| *l != "-");
                if let Some(l) = m.nth(item as usize) {
                    let name = l.split('\t').next().unwrap_or("").to_string();
                    self.command(&name);
                }
            }
            _ => {}
        }
        true
    }

    fn wheel(&mut self, dx: i32, dy: i32) {
        let (x, y) = self.pointer;
        if let Some(p) = &mut self.popup {
            let last = p.items.len().saturating_sub(p.rows());
            p.first = p.first.saturating_add_signed(dy as isize).min(last);
            self.over = true;
            return;
        }
        let (vw, vh) = view();
        let (left, top) = (self.left(), self.top());
        if x < left {
            self.down += dy * 48;
            self.bar = true;
            return;
        }
        let t = &mut self.tabs[self.at];
        t.fresh_hits(vw, vh);
        t.wheel(x - left, y - top, dx as f32 * 48.0, dy as f32 * 48.0, vh);
    }

    fn spot(&self, x: i32, y: i32) -> Option<Do> {
        self.spots.iter().rev().find(|s| s.0.contains(x, y)).map(|s| s.1)
    }

    /// The letter of the address, or of what is looked for, at `x`.
    fn letter(&self, l: &Line, r: Rect, x: i32) -> usize {
        let s = l.string();
        let x = x - r.x;
        let mut best = (i32::MAX, 0);
        for (n, i) in s.char_indices().map(|(i, _)| i).chain([s.len()]).enumerate() {
            let d = (self.win.fonts.caret(Font::Body, &s, i) - x).abs();
            if d < best.0 {
                best = (d, n);
            }
        }
        best.1
    }

    /// Where the text of the address begins, for what fits.
    fn address_text(&self) -> Rect {
        let r = self.spots.iter().find(|s| s.1 == Do::Address).map_or(Rect::new(0, 0, 0, 0), |s| s.0);
        let mut t = Rect::new(r.x + 34, r.y, r.w - 46, r.h);
        if let Some(l) = &self.typing {
            t.x -= self.shift(l, t.w);
        }
        t
    }

    fn shift(&self, l: &Line, w: i32) -> i32 {
        let s = l.string();
        let at = s.char_indices().nth(l.at).map_or(s.len(), |c| c.0);
        (self.win.fonts.caret(Font::Body, &s, at) - w + 4).max(0)
    }

    fn press(&mut self, x: i32, y: i32, double: bool) {
        self.pointer = (x, y);
        self.blink = now_ms();
        if let Some(p) = &self.popup {
            if let Some(i) = p.at(x, y) {
                let pick = p.items[i].pick.clone();
                return self.picked(pick);
            }
            self.popup = None;
            self.over = true;
            if y >= self.top() && x >= self.left() {
                self.typing = None;
                self.bar = true;
                return;
            }
        }
        match self.spot(x, y) {
            Some(Do::Address) => {
                if self.typing.is_none() {
                    self.type_address();
                } else {
                    let r = self.address_text();
                    if let Some(mut l) = self.typing.take() {
                        let i = self.letter(&l, r, x);
                        if double {
                            l.word_at(i);
                        } else {
                            l.at = i;
                            l.from = i;
                        }
                        self.typing = Some(l);
                    }
                    self.held = Held::Address;
                }
                self.bar = true;
                return;
            }
            Some(d) => return self.act(d),
            None => {}
        }
        if self.typing.take().is_some() {
            self.bar = true;
        }
        let (left, top) = (self.left(), self.top());
        if y < top || x < left {
            return;
        }
        let (x, y) = (x - left, y - top);
        let (vw, vh) = view();
        let t = &mut self.tabs[self.at];
        if x >= vw - 14 && t.height() > vh as f32 {
            let (a, len) = thumb(t.height(), t.scroll.1, vh);
            self.held = Held::Bar(if y >= a && y < a + len { y - a } else { len / 2 });
            self.moved(x + left, y + top, true);
            return;
        }
        t.fresh_hits(vw, vh);
        if t.chosen.take().is_some() {
            t.repaint();
        }
        self.held = Held::Page(x, y);
        if let Some((key, all, now, r)) = t.choices_at(x, y) {
            self.held = Held::Nothing;
            let items = all.into_iter().map(|(v, text)| Item { text, icon: None, pick: Pick::Value(key, v) }).collect();
            return self.menu(r.x + left, r.bottom() + top + 2, items, Some(now), r.w);
        }
        if t.take_field(x, y) {
            if double {
                t.pick_word();
            }
            t.press(x, y, false, &mut self.net, &self.store);
            self.held = Held::Field;
        } else if double {
            // The word there: what is copied of a thin slice is a line.
            let (px, py) = (x as f32 + t.scroll.0, y as f32 + t.scroll.1);
            self.held = Held::Text(px, py);
        }
    }

    fn release(&mut self) {
        let held = core::mem::replace(&mut self.held, Held::Nothing);
        if let Held::Text(..) = held {
            self.tabs[self.at].tell_chosen();
        }
        if let Held::Page(x, y) = held {
            let t = &mut self.tabs[self.at];
            t.press(x, y, false, &mut self.net, &self.store);
            self.bar = true;
        }
    }

    fn moved(&mut self, x: i32, y: i32, held: bool) {
        let before = self.pointer;
        self.pointer = (x, y);
        let (left, top) = (self.left(), self.top());
        let (vw, vh) = view();
        if !held {
            self.held = Held::Nothing;
        }
        if let Some(p) = &mut self.popup {
            if let Some(i) = p.at(x, y) {
                if p.chosen != Some(i) {
                    p.chosen = Some(i);
                    self.over = true;
                }
                return;
            }
        }
        match self.held {
            Held::Bar(from) => {
                let t = &mut self.tabs[self.at];
                let (_, len) = thumb(t.height(), 0.0, vh);
                let most = (t.height() - vh as f32).max(0.0);
                let to = (y - top - from) as f32 / (vh - len).max(1) as f32 * most;
                t.scroll_by(0.0, to - t.aim, vh, false);
                return;
            }
            Held::Field => return self.tabs[self.at].drag_field(x - left, y - top),
            Held::Address => {
                let r = self.address_text();
                if let Some(mut l) = self.typing.take() {
                    l.at = self.letter(&l, r, x);
                    self.typing = Some(l);
                    self.bar = true;
                }
                return;
            }
            Held::Page(px, py) if (x - left - px).abs() + (y - top - py).abs() > 4 => {
                let t = &self.tabs[self.at];
                self.held = Held::Text(px as f32 + t.scroll.0, py as f32 + t.scroll.1);
            }
            Held::Page(..) => return,
            _ => {}
        }
        let t = &mut self.tabs[self.at];
        if let Held::Text(ax, ay) = self.held {
            // At the edges the page moves along.
            let by = if y < top + 8 { -24.0 } else if y > top + vh - 8 { 24.0 } else { 0.0 };
            t.scroll_by(0.0, by, vh, false);
            t.chosen = Some([ax, ay, (x - left) as f32 + t.scroll.0, (y - top) as f32 + t.scroll.1]);
            t.repaint();
            return;
        }
        if y >= top && y < top + vh && x >= left && x < left + vw {
            t.fresh_hits(vw, vh);
            let link = t.link_at(before.0 - left, before.1 - top);
            t.over(Some((x - left, y - top)));
            if link != t.link_at(x - left, y - top) {
                self.over = true;
            }
        } else {
            t.over(None);
        }
        let old = self.spot(before.0, before.1);
        if old != self.spot(x, y) {
            self.bar = true;
            self.over |= old == Some(Do::Toast) || self.spot(x, y) == Some(Do::Toast);
        }
    }

    fn key(&mut self, k: KeyEvent) {
        self.blink = now_ms();
        self.tabs[self.at].caret = true;
        self.over = true;
        if let Some(p) = &mut self.popup {
            let last = p.items.len().saturating_sub(1);
            match k.key {
                Key::Up | Key::Down => {
                    let now = p.chosen;
                    p.chosen = Some(if k.key == Key::Down { now.map_or(0, |i| if i >= last { 0 } else { i + 1 }) } else { now.map_or(last, |i| if i == 0 { last } else { i - 1 }) });
                    p.show();
                    return;
                }
                Key::Enter => {
                    if let Some(i) = p.chosen {
                        let pick = p.items[i].pick.clone();
                        return self.picked(pick);
                    }
                }
                Key::Escape => {
                    self.popup = None;
                    return;
                }
                _ if !p.suggestions => {
                    self.popup = None;
                    return;
                }
                _ => {}
            }
        }
        if let Key::Char(c) = k.key {
            if k.ctrl && !k.alt {
                let name = match (c.to_ascii_lowercase(), k.shift) {
                    ('t', false) => "Nuova scheda",
                    ('t', true) => "Riapri la scheda chiusa",
                    ('w', _) => "Chiudi la scheda",
                    ('s', _) => "Salva la pagina",
                    ('f', _) => "Trova nella pagina",
                    ('r', false) => "Ricarica",
                    ('r', true) => "Vista lettura",
                    ('+' | '=', _) => "Ingrandisci",
                    ('-', _) => "Rimpicciolisci",
                    ('0', _) => "Dimensione normale",
                    ('b', _) if self.typing.is_none() && self.find.is_none() && self.tabs[self.at].writing() => "",
                    ('b', _) => "Segnalibri",
                    ('h', _) => "Cronologia",
                    (',', _) => "Impostazioni di Point",
                    ('d', _) => return self.act(Do::Star),
                    ('l', _) => return self.type_address(),
                    (n @ '1'..='9', _) => {
                        let i = n as usize - '1' as usize;
                        return if i < self.tabs.len() { self.choose(i) };
                    }
                    _ => "",
                };
                if !name.is_empty() {
                    return self.command(name);
                }
            }
        }
        match k.key {
            Key::Left if k.alt => return self.act(Do::Back),
            Key::Right if k.alt => return self.act(Do::Forward),
            Key::Home if k.alt => return self.act(Do::Home),
            Key::F(5) => return self.act(Do::Reload),
            Key::Tab if k.ctrl => {
                let n = self.tabs.len();
                return self.choose((self.at + if k.shift { n - 1 } else { 1 }) % n);
            }
            _ => {}
        }
        if let Some(l) = &mut self.typing {
            self.bar = true;
            match k.key {
                Key::Escape => self.typing = None,
                Key::Enter => {
                    let to = address(&l.string());
                    if !l.string().trim().is_empty() {
                        self.go(&to);
                    }
                }
                _ => {
                    if l.key(&k, false) == Did::Typed {
                        self.suggest();
                    }
                }
            }
            return;
        }
        if let Some((l, _)) = &mut self.find {
            self.bar = true;
            match k.key {
                Key::Escape => self.end_find(),
                Key::Enter => self.look_for(if k.shift { -1 } else { 1 }),
                _ => {
                    if l.key(&k, false) == Did::Typed {
                        self.look_for(0);
                    }
                }
            }
            return;
        }
        if k.ctrl && matches!(k.key, Key::Char('c' | 'C')) && !self.tabs[self.at].editing() && self.tabs[self.at].copied().is_some() {
            return self.copy();
        }
        let vh = view().1;
        let t = &mut self.tabs[self.at];
        if t.key(&k, &mut self.net, &self.store) {
            return;
        }
        let page = vh as f32 * 0.88;
        let all = t.height();
        let (dx, dy) = match k.key {
            Key::Up => (0.0, -48.0),
            Key::Down => (0.0, 48.0),
            Key::Left => (-48.0, 0.0),
            Key::Right => (48.0, 0.0),
            Key::PageUp => (0.0, -page),
            Key::PageDown => (0.0, page),
            Key::Char(' ') => (0.0, if k.shift { -page } else { page }),
            Key::Home => (0.0, -all),
            Key::End => (0.0, all),
            Key::Escape => {
                if t.full {
                    t.call("__page.leaveFull()");
                    t.hurry();
                } else if t.loading() {
                    t.stop(&mut self.net);
                }
                (0.0, 0.0)
            }
            _ => return,
        };
        t.scroll_by(dx, dy, vh, true);
    }

    // ------------------------------------------------------------- drawing

    fn draw_bar(&mut self) {
        let kit = self.kit();
        let w = self.win.width();
        let (left, top) = (self.left(), self.top());
        let (px, py) = self.pointer;
        self.spots.clear();
        if self.full {
            return;
        }
        // The glass of the window shows under the bar.
        let old = self.win.canvas.clip();
        self.win.canvas.set_clip(Rect::new(0, 0, w, top));
        let c = &mut self.win.canvas;
        let rows = (top * c.scale() * c.w * c.scale()) as usize;
        let rows = rows.min(c.px.len());
        c.px[..rows].fill(0);
        let mut spots: Vec<(Rect, Do)> = Vec::new();
        let mut y = 0;
        if self.tabs.len() > 1 && left == 0 {
            let n = self.tabs.len() as i32;
            let each = ((w - 12) / n).min(220);
            for (i, t) in self.tabs.iter().enumerate() {
                let r = Rect::new(6 + i as i32 * each, 5, each - 4, STRIP - 6);
                let hover = r.contains(px, py);
                if i == self.at {
                    c.fill_round(r, 9, fg(14));
                } else if hover {
                    c.fill_round(r, 9, fg(6));
                }
                let mid = r.y + r.h / 2;
                match t.icon(16) {
                    Some(p) => c.draw_image(&p, r.x + 9, mid - 8, 256),
                    None => kit.icon_mid(c, "globe", 14, r.x + 17, mid, dim()),
                }
                let name = if t.title.is_empty() { short(&t.url) } else { t.title.clone() };
                let name = if name.is_empty() { tr("Nuova scheda").to_string() } else { name };
                let show = hover || i == self.at;
                justlang::raw(|| kit.text_fit(c, Font::Small, r.x + 31, mid, r.w - 36 - if show { 22 } else { 0 }, &name, if i == self.at { text() } else { muted() }));
                spots.push((r, Do::Tab(i)));
                if show {
                    let x = Rect::new(r.right() - 25, mid - 10, 20, 20);
                    if x.contains(px, py) {
                        c.fill_round(x, 10, fg(14));
                    }
                    kit.icon_mid(c, "x", 12, x.x + 10, x.y + 10, muted());
                    spots.push((x, Do::Close(i)));
                }
            }
            y = STRIP;
        }
        let t = &self.tabs[self.at];
        let button = |c: &mut Canvas, x: i32, name: &str, d: Do, on: bool, spots: &mut Vec<(Rect, Do)>| {
            let r = Rect::new(x, y + 8, 32, 32);
            if on && r.contains(px, py) {
                c.fill_round(r, 10, fg(9));
            }
            kit.icon_mid(c, name, 18, r.x + 16, r.y + 16, if on { muted() } else { fg(18) });
            if on {
                spots.push((r, d));
            }
        };
        button(c, left + 8, "panel-left", Do::Side, true, &mut spots);
        button(c, left + 42, "arrow-left", Do::Back, t.can_go(-1), &mut spots);
        button(c, left + 76, "arrow-right", Do::Forward, t.can_go(1), &mut spots);
        button(c, left + 110, if t.loading() { "x" } else { "rotate-cw" }, Do::Reload, true, &mut spots);
        button(c, w - 40, "ellipsis-vertical", Do::Menu, true, &mut spots);
        button(c, w - 74, "plus", Do::New, true, &mut spots);
        let r = Rect::new(left + 150, y + 7, (w - left - 150 - 82).max(60), 34);
        let mid = r.y + r.h / 2;
        spots.push((r, Do::Address));
        let sure = t.url.starts_with("https://");
        let mark = if self.typing.is_some() || t.own { "search" } else if sure { "lock" } else { "globe" };
        kit.field(c, r, &Field { kind: FieldKind::Search, focused: self.typing.is_some(), hover: r.contains(px, py), icon: icon(mark), ..Field::default() });
        let mut right = r.right() - 8;
        if self.typing.is_none() && !t.own {
            let on = self.store.marked(&t.url);
            for (name, d, on) in [("star", Do::Star, on), ("book-open", Do::Reader, t.reader.is_some())] {
                let b = Rect::new(right - 28, mid - 14, 28, 28);
                if b.contains(px, py) {
                    c.fill_round(b, 9, fg(9));
                }
                kit.icon_mid(c, name, 16, b.x + 14, mid, if on { accent() } else { dim() });
                spots.push((b, d));
                right -= 30;
            }
        }
        let inner = Rect::new(r.x + 34, r.y, right - r.x - 40, r.h);
        let clip = c.clip();
        c.set_clip(inner.intersect(&clip));
        match &self.typing {
            Some(l) => {
                let s = l.string();
                if s.is_empty() {
                    kit.text_mid(c, Font::Body, inner.x, mid, "Cerca o scrivi un indirizzo", faint());
                }
                let place = |i: usize| self.win.fonts.caret(Font::Body, &s, s.char_indices().nth(i).map_or(s.len(), |c| c.0));
                let x = inner.x - (place(l.at) - (r.w - 46) + 4).max(0);
                draw_line(c, &kit, x, mid, l, &s, &place, (now_ms() - self.blink) % 1000 < 500);
            }
            None => {
                let s = short(&t.url);
                if t.own && s.is_empty() {
                    kit.text_mid(c, Font::Body, inner.x, mid, "Cerca o scrivi un indirizzo", faint());
                } else {
                    // The site stands out from the rest.
                    let from = s.find("://").map_or(0, |i| i + 3);
                    let host = &s[..from + s[from..].find('/').unwrap_or(s.len() - from)];
                    justlang::raw(|| kit.text_mid(c, Font::Body, inner.x, mid, host, text()));
                    let hw = justlang::raw(|| kit.width(Font::Body, host));
                    justlang::raw(|| kit.text_fit(c, Font::Body, inner.x + hw, mid, inner.w - hw, &s[host.len()..], dim()));
                }
            }
        }
        c.set_clip(clip);
        if t.loading() {
            let r = Rect::new(left, y + BAR - 2, w - left, 2);
            kit.bar(c, r, t.progress(&self.net), fg(6), accent());
        }
        y += BAR;
        if let Some((l, (n, all))) = &self.find {
            let r = Rect::new(left + 8, y + 4, (w - left - 160).clamp(80, 420), 32);
            kit.field(c, r, &Field { kind: FieldKind::Search, focused: self.typing.is_none(), icon: icon("search"), ..Field::default() });
            let mid = r.y + 16;
            let s = l.string();
            let clip = c.clip();
            c.set_clip(Rect::new(r.x + 34, r.y, r.w - 100, r.h).intersect(&clip));
            if s.is_empty() {
                kit.text_mid(c, Font::Body, r.x + 34, mid, "Trova nella pagina", faint());
            }
            let place = |i: usize| self.win.fonts.caret(Font::Body, &s, s.char_indices().nth(i).map_or(s.len(), |c| c.0));
            draw_line(c, &kit, r.x + 34, mid, l, &s, &place, (now_ms() - self.blink) % 1000 < 500);
            c.set_clip(clip);
            if !s.is_empty() {
                let t = format!("{n}/{all}");
                kit.text_mid(c, Font::Small, r.right() - 12 - kit.width(Font::Small, &t), mid, &t, muted());
            }
            for (i, (name, d)) in [("chevron-up", Do::FindBack), ("chevron-down", Do::FindOn), ("x", Do::FindEnd)].into_iter().enumerate() {
                let b = Rect::new(r.right() + 8 + i as i32 * 34, r.y, 32, 32);
                if b.contains(px, py) {
                    c.fill_round(b, 10, fg(9));
                }
                kit.icon_mid(c, name, 16, b.x + 16, mid, muted());
                spots.push((b, d));
            }
        }
        self.win.canvas.set_clip(old);
        self.spots = spots;
        self.draw_side(left);
    }

    /// The bar at the side: places, tabs, bookmarks, and where one was.
    fn draw_side(&mut self, w: i32) {
        if w == 0 {
            return;
        }
        let kit = self.kit();
        let h = self.win.height();
        let (px, py) = self.pointer;
        let url = self.tabs[self.at].url.clone();
        // What there is: a title, a place, or a tab.
        enum Row {
            Title(&'static str),
            Place(&'static str, String, String),
            Tab(usize),
        }
        let mut rows = Vec::new();
        for (ic, name, to) in [("house", "Inizio", "about:start"), ("star", "Segnalibri", "about:bookmarks"), ("history", "Cronologia", "about:history"), ("settings", "Impostazioni", "about:settings")] {
            rows.push(Row::Place(ic, tr(name).to_string(), String::from(to)));
        }
        rows.push(Row::Title("Schede"));
        rows.extend((0..self.tabs.len()).map(Row::Tab));
        let name = |p: &Place| if p.title.is_empty() { short(&p.url) } else { p.title.clone() };
        if !self.store.bookmarks.is_empty() {
            rows.push(Row::Title("Segnalibri"));
            rows.extend(self.store.bookmarks.iter().take(8).map(|p| Row::Place("star", name(p), p.url.clone())));
        }
        let mut seen: Vec<&str> = Vec::new();
        let recent: Vec<Row> = self
            .store
            .history
            .iter()
            .filter(|p| p.url != url && !self.store.marked(&p.url) && !seen.contains(&p.url.as_str()) && {
                seen.push(&p.url);
                true
            })
            .take(12)
            .map(|p| Row::Place("history", name(p), p.url.clone()))
            .collect();
        if !recent.is_empty() {
            rows.push(Row::Title("Recenti"));
            rows.extend(recent);
        }
        let tall = |r: &Row| if matches!(r, Row::Title(_)) { 32 } else { LINE };
        let all: i32 = rows.iter().map(tall).sum::<i32>() + 16;
        self.down = self.down.clamp(0, (all - h).max(0));
        self.places.clear();
        let c = &mut self.win.canvas;
        // The glass of the window shows under it.
        let (s, pw) = (c.scale(), (c.w * c.scale()) as usize);
        for y in 0..(h * s) as usize {
            let at = y * pw;
            c.px[at..at + (w * s) as usize].fill(0);
        }
        let old = c.clip();
        c.set_clip(Rect::new(0, 0, w, h).intersect(&old));
        let mut y = 8 - self.down;
        for row in rows {
            let r = Rect::new(8, y, w - 14, LINE - 2);
            let mid = r.y + r.h / 2;
            y += tall(&row);
            let hover = r.contains(px, py);
            let mut back = |on: bool| {
                if on || hover {
                    c.fill_round(r, 10, fg(if on { 14 } else { 6 }));
                }
            };
            match row {
                Row::Title(t) => {
                    kit.text_mid(c, Font::Small, r.x + 8, y - 13, t, dim());
                }
                Row::Place(ic, name, to) => {
                    // A tab says it already, when the page is not Point's.
                    let on = to == url && to.starts_with("about:");
                    back(on);
                    kit.icon_mid(c, ic, 15, r.x + 17, mid, if on { accent() } else { dim() });
                    justlang::raw(|| kit.text_fit(c, Font::Small, r.x + 34, mid, r.w - 42, &name, if on { text() } else { muted() }));
                    self.spots.push((r, Do::Place(self.places.len())));
                    self.places.push(to);
                }
                Row::Tab(i) => {
                    let t = &self.tabs[i];
                    let on = i == self.at;
                    back(on);
                    match t.icon(16) {
                        Some(p) => c.draw_image(&p, r.x + 9, mid - 8, 256),
                        None => kit.icon_mid(c, "globe", 15, r.x + 17, mid, dim()),
                    }
                    let name = if t.title.is_empty() { short(&t.url) } else { t.title.clone() };
                    let name = if name.is_empty() { tr("Nuova scheda").to_string() } else { name };
                    justlang::raw(|| kit.text_fit(c, Font::Small, r.x + 34, mid, r.w - 42 - if hover || on { 22 } else { 0 }, &name, if on { text() } else { muted() }));
                    self.spots.push((r, Do::Tab(i)));
                    if hover || on {
                        let x = Rect::new(r.right() - 26, mid - 10, 20, 20);
                        if x.contains(px, py) {
                            c.fill_round(x, 10, fg(14));
                        }
                        kit.icon_mid(c, "x", 12, x.x + 10, x.y + 10, muted());
                        self.spots.push((x, Do::Close(i)));
                    }
                }
            }
        }
        c.set_clip(old);
    }

    fn draw(&mut self) {
        let t = &self.tabs[self.at];
        let now = (t.title.clone(), t.url.clone(), t.loading(), if t.loading() { t.progress(&self.net) } else { 0 });
        if now != self.seen {
            self.bar = true;
            self.seen = now;
        }
        let name = if t.title.is_empty() { short(&t.url) } else { t.title.clone() };
        let name = if name.is_empty() { String::from("Point") } else { format!("{name} — Point") };
        if name != self.title {
            self.win.set_title(&name);
            self.title = name;
        }
        let (vw, vh) = view();
        let (left, top) = (self.left(), self.top());
        let caret = self.typing.is_none() && self.find.is_none() && (now_ms() - self.blink) % 1000 < 500;
        let paint = self.tabs[self.at].dirty() || self.over;
        let scale = self.win.scale();
        if self.bar {
            self.draw_bar();
        }
        if paint {
            let area = Rect::new(left, top, vw, vh);
            // The start of a page may take a while: the bar goes first.
            match self.tabs[self.at].draw(vw, vh, scale, caret, &mut self.net, &self.store) {
                Some(p) => self.win.canvas.blit_opaque(&p, 0, 0, area),
                None => self.win.canvas.fill(area, if light_chosen() { 0xFFFF_FFFF } else { 0xFF1C_1C1E }),
            }
            self.draw_over(area);
        }
        let mut films = false;
        if !paint && self.tabs[self.at].films_dirty() {
            let area = Rect::new(left, top, vw, vh);
            let lone = self.popup.is_none() && self.toast.is_none();
            if let Some((at, p)) = self.tabs[self.at].draw_films() {
                films = !at.is_empty();
                for r in at.iter().filter(|_| lone) {
                    let to = r.offset(left, top).intersect(&area);
                    self.win.canvas.blit_opaque(&p, to.x - left, to.y - top, to);
                }
                if films && !lone {
                    self.win.canvas.blit_opaque(&p, 0, 0, area);
                    self.draw_over(area);
                }
            }
        }
        if paint || self.bar || films {
            self.win.present();
        }
        self.bar = false;
        self.over = false;
    }

    /// What lies over the page.
    fn draw_over(&mut self, area: Rect) {
        let kit = self.kit();
        let (px, py) = self.pointer;
        self.spots.retain(|s| s.1 != Do::Toast);
        let t = &self.tabs[self.at];
        let c = &mut self.win.canvas;
        if t.height() > area.h as f32 + 1.0 {
            let (a, len) = thumb(t.height(), t.scroll.1, area.h);
            let wide = matches!(self.held, Held::Bar(_)) || px >= area.right() - 14 && py >= area.y;
            let w = if wide { 9 } else { 6 };
            let r = Rect::new(area.right() - w - 3, area.y + a + 2, w, len - 4);
            c.fill_round(r, w / 2, 0x8080_8080);
        }
        if self.popup.is_none() && py >= area.y && px >= area.x && self.held == Held::Nothing {
            if let Some(l) = t.link_at(px - area.x, py - area.y).filter(|l| !l.starts_with(pages::OWN) && !l.starts_with("javascript:")) {
                let l: String = l.chars().take(200).collect();
                let w = (kit.width(Font::Small, &l) + 20).min(area.w * 2 / 3);
                let r = Rect::new(area.x + 6, area.bottom() - 30, w, 24);
                c.fill_round(r, 8, if light_chosen() { 0xF2FF_FFFF } else { 0xF22A_2A30 });
                c.stroke_round(r, 8, 1, fg(12));
                justlang::raw(|| kit.text_fit(c, Font::Small, r.x + 10, r.y + 12, w - 20, &l, muted()));
            }
        }
        if let Some(t) = &self.toast {
            let w = (kit.width(Font::Title15, &t.text) + 80).min(area.w - 24);
            let r = Rect::new(area.x + (area.w - w) / 2, area.bottom() - 76, w, 60);
            justlang::raw(|| kit.toast(c, r, icon("info"), &t.text, None, None, false));
            self.spots.push((r, Do::Toast));
        }
        if let Some(p) = &self.popup {
            let r = p.at;
            c.shadow(r, 14, 24, 110);
            c.fill_round(r, 14, if light_chosen() { 0xFFF8_F8FA } else { 0xFF24_2429 });
            c.stroke_round(r, 14, 1, fg(12));
            for (i, it) in p.items.iter().enumerate().skip(p.first).take(p.rows()) {
                let b = Rect::new(r.x + 6, r.y + 6 + (i - p.first) as i32 * ROW, r.w - 12, ROW);
                if p.chosen == Some(i) {
                    c.fill_round(b, 9, fg(10));
                }
                let mut x = b.x + 10;
                if let Some(ch) = it.icon {
                    kit.glyph_mid(c, ch, 16, x + 8, b.y + ROW / 2, muted());
                    x += 28;
                }
                justlang::raw(|| kit.text_fit(c, Font::Body, x, b.y + ROW / 2, b.right() - 8 - x, &it.text, text()));
            }
        }
    }

    // ------------------------------------------------------------ the loop

    fn run(&mut self) {
        let mut idle_since = now_ms();
        loop {
            let now = now_ms();
            // How long there is nothing to do.
            let i = self.at;
            let mut wait = 60_000;
            if self.net.busy() {
                wait = 12;
            }
            for (n, t) in self.tabs.iter().enumerate() {
                let at = t.sleeps().saturating_add(if n == i { 0 } else { 1000 });
                wait = wait.min(at.saturating_sub(now));
            }
            let t = &self.tabs[i];
            if t.aim != t.scroll.1 {
                wait = wait.min(10);
            }
            if t.editing() || self.typing.is_some() || self.find.is_some() {
                wait = wait.min(500 - (now - self.blink) % 500);
            }
            if let Some(t) = &self.toast {
                wait = wait.min(t.until.saturating_sub(now));
            }
            if self.bar || self.over || t.dirty() || t.films_dirty() {
                wait = 1;
            }
            let phase = |now: u64, b: u64| (now - b) / 500 % 2;
            let before = phase(now, self.blink);
            let mut moved: Option<Event> = None;
            let mut next = self.win.event(wait.max(1));
            let any = next.is_some();
            while let Some(e) = next {
                match e {
                    // Only where it ends up counts.
                    Event::Move { .. } => moved = Some(e),
                    e => {
                        if let Some(m) = moved.take() {
                            self.event(m);
                        }
                        if !self.event(e) {
                            return;
                        }
                    }
                }
                next = self.win.event(0);
            }
            if let Some(m) = moved {
                self.event(m);
            }
            let now = now_ms();
            if phase(now, self.blink) != before {
                if self.typing.is_some() || self.find.is_some() {
                    self.bar = true;
                } else {
                    self.tabs[self.at].blink((now - self.blink) % 1000 < 500);
                }
            }
            if self.toast.as_ref().is_some_and(|t| now >= t.until) {
                self.toast = None;
                self.over = true;
            }
            for d in self.net.poll() {
                if d.want == Want::Save {
                    self.saved(d);
                } else {
                    let mut left = Some(d);
                    for t in &mut self.tabs {
                        let Some(d) = left else { break };
                        left = t.deliver(d, &mut self.net, &self.store);
                    }
                }
            }
            let mut more = false;
            for n in 0..self.tabs.len() {
                let front = n == self.at;
                more |= self.tabs[n].step(front, &mut self.net, &self.store);
            }
            self.acts();
            if self.full != self.tabs[self.at].full {
                self.full = !self.full;
                self.win.set_full(self.full);
                self.arrange();
            }
            let t = &mut self.tabs[self.at];
            let gliding = t.glide();
            if !gliding {
                t.rest();
            }
            self.draw();
            if any || more || self.net.busy() || gliding {
                idle_since = now;
            } else if now > idle_since + 700 {
                // Nothing going on: the next page's scripts are made ready,
                // and what changed is written.
                idle_since = u64::MAX / 2;
                tab::prepare(&self.net.agent);
                self.store.save();
                self.net.save(&self.store.home);
            }
        }
    }

    /// What the pages asked for.
    fn acts(&mut self) {
        for n in 0..self.tabs.len() {
            let Some(t) = self.tabs.get_mut(n) else { return };
            for a in core::mem::take(&mut t.acts) {
                match a {
                    Act::Open(u) => self.open(&u, true),
                    Act::Say(s) => self.say(&s),
                    Act::Own(w) if n == self.at => self.own(&w),
                    Act::Own(_) => {}
                    Act::Magnet(u) => self.desktop(&u),
                    Act::Download(u) => self.save(&u),
                    Act::Top(u) => self.tabs[n].go(&u, How::Visit, &mut self.net, &self.store),
                    Act::Choose => {
                        let file = justrt::app::pick_open();
                        let paths: Vec<String> = file.into_iter().collect();
                        self.tabs[n].chosen(&paths, &mut self.net, &self.store);
                    }
                }
            }
        }
        for t in &mut self.tabs {
            if t.remember() {
                self.store.visited(&t.url, &t.title);
            }
        }
    }
}

/// Where the thumb of the bar of a page `all` high is, and its height.
fn thumb(all: f32, at: f32, h: i32) -> (i32, i32) {
    let len = ((h as f32 * h as f32 / all.max(1.0)) as i32).clamp(32.min(h), h);
    let most = (all - h as f32).max(1.0);
    (((h - len) as f32 * (at / most).clamp(0.0, 1.0)) as i32, len)
}

/// A line that is being typed, with what is chosen in it and the caret.
#[allow(clippy::too_many_arguments)]
fn draw_line(c: &mut Canvas, kit: &Kit<'_>, x: i32, mid: i32, l: &Line, s: &str, place: &dyn Fn(usize) -> i32, caret: bool) {
    let (a, b) = l.chosen();
    if a != b {
        c.fill_round(Rect::new(x + place(a), mid - 11, place(b) - place(a), 22), 4, accent() & 0x00FF_FFFF | 0x5000_0000);
    }
    justlang::raw(|| kit.text_mid(c, Font::Body, x, mid, s, text()));
    if caret {
        c.fill(Rect::new(x + place(l.at), mid - 9, 1, 18), text());
    }
}
