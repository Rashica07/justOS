//! A tab: the page in it, its scripts, and what both are waiting for.

use crate::film::Films;
use crate::line::{Did, Line};
use crate::net::{self, is_text, Ask, Done, Got, Net, Want};
use crate::pages::{self, OWN};
use crate::frame::{Above, Frame};
use crate::wire::Wires;
use crate::store::{Place, Store};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use justgfx::{Canvas, Rect};
use justjs::Sandbox;
use justjson::Value;
use justpage::board::Boards;
use justpage::caret::Spot;
use justpage::shelf::Shelf;
use justpage::{Hit, Look, NodeId, Page, Pictures, absolute, field_text};
use justrt::console::{Key, KeyEvent};
use justui::now_ms;

/// The page side of the scripts: the document, and what a page finds in a
/// browser.
const PAGE_JS: &str = include_str!("page.js");
/// How long a page waits for its styles before it is shown without.
const STYLES_MS: u64 = 4000;
/// Pages that move by themselves (`go` before anything was clicked).
const JUMPS: u8 = 8;
/// The largest file sent to a site.
const FILE_MAX: usize = 40 << 20;

/// `s` as JavaScript takes it.
pub fn quote(s: &str) -> String {
    Value::string(s).to_string()
}

/// How a page is reached.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum How {
    Visit,
    /// In the place of the one that is shown.
    Instead,
    /// To this place of the tab's history.
    Again(usize),
    Reload,
}

struct Going {
    url: String,
    how: How,
}

struct Visit {
    place: Place,
    scroll: (f32, f32),
    /// Which document it is of: a page may have several addresses.
    doc: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Nothing to run any more: no scripts, or they gave up.
    Still,
    /// Waiting for the stylesheets.
    Styles,
    Scripts,
    Live,
}

/// The field that is being typed in.
pub struct Edit {
    pub key: u32,
    pub line: Line,
    pub area: bool,
}

/// What a tab wants of the window around it.
pub enum Act {
    /// The page wants a file of the user's.
    Choose,
    Open(String),
    Say(String),
    /// For the window above the frame that says it.
    Top(String),
    Download(String),
    /// A link of Point's own pages.
    Own(String),
    Magnet(String),
}

enum Source {
    Coming,
    Here(Rc<Vec<u8>>, String),
    Missing,
}

pub struct Tab {
    pub id: u32,
    pub title: String,
    /// The address shown for it.
    pub url: String,
    /// One of Point's own pages.
    pub own: bool,
    pub icon: String,
    pub page: Page,
    pub shelf: Shelf,
    pub scroll: (f32, f32),
    /// Where the wheel is taking it.
    pub aim: f32,
    pub edit: Option<Edit>,
    /// The text chosen with the pointer, in the page.
    pub chosen: Option<[f32; 4]>,
    /// The reader view, over the page.
    pub reader: Option<Page>,
    pub offer: Option<(String, String)>,
    pub acts: Vec<Act>,
    pub hits: Vec<Hit>,
    hits_old: bool,
    pub films: Films,
    pub wires: Wires,
    /// The pages inside it, by the number of their element.
    pub frames: BTreeMap<u32, Rc<Frame>>,
    pub frames_dirty: BTreeSet<u32>,
    /// What the page draws itself, on `canvas` and out of sight.
    boards: Boards,
    /// The pictures its scripts wait for.
    awaited: BTreeSet<String>,
    /// Whether another site lets the pixels of its picture be read.
    open: BTreeSet<String>,
    /// The one with the keyboard, the one under the pointer, and the one
    /// that asked for a choice.
    pub active: Option<u32>,
    pub under: Option<u32>,
    pub asks_in: Option<u32>,
    /// The page around it, when it is in one, and how large it is there.
    pub above: Option<Above>,
    pub size: Option<(i32, i32)>,
    pub caret: bool,
    /// What its scripts say to other pages, and what is for the one above.
    pub letters: Vec<Value>,
    pub sent: Vec<Value>,
    /// An element of the page takes the whole window.
    pub full: bool,
    pub js: Option<Sandbox>,
    phase: Phase,
    since: u64,
    next: u64,
    going: Option<Going>,
    visits: Vec<Visit>,
    at: usize,
    doc: u32,
    pub origin: String,
    sources: BTreeMap<String, Source>,
    /// Requests of the scripts for a file that is coming already.
    waiting: Vec<(i64, String)>,
    asked: BTreeSet<String>,
    asked_count: usize,
    sessions: BTreeMap<String, String>,
    local: Option<String>,
    local_saved: u64,
    canvas: Option<Rc<Canvas>>,
    /// What the canvas shows is right, for this scroll.
    painted: Option<(f32, f32)>,
    paint_ms: u64,
    places: bool,
    woken: bool,
    /// The size of the window, and whether it is dark, as the page knows it.
    told: (i32, i32, bool),
    jumps: u8,
    /// Where to scroll once the page is tall enough.
    restore: Option<(f32, f32)>,
    fresh: bool,
    scrolled: bool,
    /// It is in the history.
    seen: bool,
    /// What is chosen in the page, from and to, and whether it is written in.
    mark: Option<(Spot, Spot, bool)>,
    /// The caret is to be brought in sight.
    show_mark: bool,
    /// Where the caret was painted, and whether it is to be again.
    pub mark_at: Option<Rect>,
    pub mark_dirty: bool,
    /// What the animations of the page changed on it, when they moved and
    /// when they do again.
    stirred: Vec<Rect>,
    stirred_at: u64,
    pub stirs: u64,
    /// A script had the page changed and measured in the middle of its work.
    turned: bool,
    /// How long painting them took.
    stir_ms: u64,
    /// Where going up and down began, across.
    column: Option<i32>,
}

/// One made ahead, while there was nothing else to do.
static mut SPARE: Option<Sandbox> = None;

fn sandbox(agent: &str) -> Option<Sandbox> {
    let mut js = Sandbox::new().ok()?;
    if let Err(e) = js.eval(&PAGE_JS.replace("'AGENT'", &quote(agent))) {
        justrt::println!("point: {e}");
        return None;
    }
    Some(js)
}

/// Makes the scripts' side of the next page ready.
pub fn prepare(agent: &str) {
    // SAFETY: programs have a single thread.
    let spare = unsafe { &mut *core::ptr::addr_of_mut!(SPARE) };
    if spare.is_none() {
        *spare = sandbox(agent);
    }
}

pub fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let after = path.find("://").map_or(path, |i| &path[i + 3..]);
    let name = after.split_once('/').and_then(|(_, p)| p.rsplit('/').next()).filter(|n| !n.is_empty()).unwrap_or("pagina");
    String::from_utf8_lossy(&net::unescape(name)).chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '"' | '*' | '?' | '<' | '>' | '|')).take(120).collect()
}

/// Whether what is written in it is text.
fn is_text_field(d: &justpage::Dom, n: NodeId) -> bool {
    match d.tag(n) {
        "textarea" => true,
        "input" => !matches!(d.get(n, "type").unwrap_or("text").to_ascii_lowercase().as_str(), "button" | "submit" | "reset" | "checkbox" | "radio" | "range" | "file" | "image" | "hidden" | "color"),
        _ => false,
    }
}

impl Tab {
    pub fn new(id: u32) -> Tab {
        Tab {
            id,
            title: String::new(),
            url: String::new(),
            own: true,
            icon: String::new(),
            page: crate::blank_page(),
            shelf: Shelf::default(),
            scroll: (0.0, 0.0),
            aim: 0.0,
            edit: None,
            chosen: None,
            reader: None,
            offer: None,
            acts: Vec::new(),
            hits: Vec::new(),
            hits_old: true,
            films: Films::default(),
            wires: Wires::default(),
            frames: BTreeMap::new(),
            frames_dirty: BTreeSet::new(),
            boards: Boards::default(),
            awaited: BTreeSet::new(),
            open: BTreeSet::new(),
            active: None,
            under: None,
            asks_in: None,
            above: None,
            size: None,
            caret: true,
            letters: Vec::new(),
            sent: Vec::new(),
            full: false,
            js: None,
            phase: Phase::Still,
            since: 0,
            next: u64::MAX,
            going: None,
            visits: Vec::new(),
            at: 0,
            doc: 0,
            origin: String::new(),
            sources: BTreeMap::new(),
            waiting: Vec::new(),
            asked: BTreeSet::new(),
            asked_count: 0,
            sessions: BTreeMap::new(),
            local: None,
            local_saved: 0,
            canvas: None,
            painted: None,
            paint_ms: 0,
            places: false,
            woken: false,
            told: (0, 0, false),
            jumps: 0,
            restore: None,
            fresh: false,
            scrolled: false,
            seen: true,
            mark: None,
            show_mark: false,
            mark_at: None,
            mark_dirty: false,
            stirred: Vec::new(),
            stirred_at: 0,
            stirs: u64::MAX,
            turned: false,
            stir_ms: 0,
            column: None,
        }
    }

    /// How large the page is on the screen.
    fn view(&self) -> (i32, i32) {
        self.size.unwrap_or_else(crate::view)
    }

    /// Its scripts have started.
    pub fn live(&self) -> bool {
        self.going.is_none() && matches!(self.phase, Phase::Live | Phase::Still)
    }

    pub fn shown_canvas(&self) -> Option<Rc<Canvas>> {
        self.canvas.clone()
    }

    /// Puts a document written by the page around it.
    pub fn put(&mut self, html: &str, url: &str, net: &mut Net, store: &Store) {
        net.drop_tab(self.id);
        self.going = Some(Going { url: String::from(url), how: How::Instead });
        self.show(html, url, false, net, store);
    }

    // --------------------------------------------------------------- going

    pub fn loading(&self) -> bool {
        self.going.is_some() || matches!(self.phase, Phase::Styles | Phase::Scripts)
    }

    /// How much of what it asked for is here, of a thousand.
    pub fn progress(&self, net: &Net) -> u32 {
        if self.going.is_some() {
            return 100;
        }
        let all = self.asked_count.max(1);
        150 + (850 * (all - net.count(self.id).min(all)) / all) as u32
    }

    pub fn can_go(&self, by: isize) -> bool {
        self.at.checked_add_signed(by).is_some_and(|i| i < self.visits.len())
    }

    pub fn travel(&mut self, by: isize, net: &mut Net, store: &Store) {
        let Some(to) = self.at.checked_add_signed(by).filter(|i| *i < self.visits.len()) else { return };
        self.leave();
        if self.visits[to].doc == self.doc && self.js.is_some() && self.going.is_none() {
            self.call(&format!("__page.travel({by})"));
            self.next = 0;
            return;
        }
        let url = self.visits[to].place.url.clone();
        self.go(&url, How::Again(to), net, store);
    }

    pub fn reload(&mut self, net: &mut Net, store: &Store) {
        self.leave();
        let url = self.url.clone();
        self.go(&url, How::Reload, net, store);
    }

    /// What is to be found again when coming back.
    fn leave(&mut self) {
        if let Some(v) = self.visits.get_mut(self.at) {
            v.scroll = self.scroll;
            v.place.title = self.title.clone();
        }
    }

    pub fn go(&mut self, url: &str, how: How, net: &mut Net, store: &Store) {
        self.send(url, None, how, net, store);
    }

    /// Goes to an address, with the data of a form if there is some.
    pub fn send(&mut self, url: &str, data: Option<(Vec<u8>, String)>, how: How, net: &mut Net, store: &Store) {
        let url = store.redirected(url);
        if url.starts_with("magnet:") || url.split(['?', '#']).next().is_some_and(|u| u.ends_with(".torrent")) {
            self.acts.push(Act::Magnet(url));
            return;
        }
        if let Some(rest) = url.strip_prefix(OWN) {
            if self.own {
                self.acts.push(Act::Own(rest.to_string()));
            }
            return;
        }
        self.leave();
        net.drop_tab(self.id);
        self.going = Some(Going { url: url.clone(), how });
        self.fresh = how == How::Reload;
        self.since = now_ms();
        if url.starts_with("about:") {
            let html = match url.as_str() {
                "about:history" => pages::history(store),
                "about:bookmarks" => pages::bookmarks(store),
                "about:settings" => pages::settings(store),
                _ => pages::start(store, &store.tabs()),
            };
            return self.show(&html, &url, true, net, store);
        }
        if !url.starts_with("http://") && !url.starts_with("https://") && !url.starts_with("data:") {
            return self.show(&pages::error(&url, "Point non apre questo tipo di indirizzo."), &url, true, net, store);
        }
        let mut headers = Vec::new();
        let post = data.is_some();
        let (body, kind) = data.unwrap_or_default();
        if post {
            headers.push((String::from("Content-Type"), kind));
        }
        let page = if self.own || how != How::Visit { String::new() } else { self.url.clone() };
        net.ask(Ask {
            tab: self.id,
            want: Want::Doc,
            method: String::from(if post { "POST" } else { "GET" }),
            url,
            headers,
            body,
            origin: String::new(),
            page,
            credentials: false,
            fresh: self.fresh,
        });
    }

    pub fn stop(&mut self, net: &mut Net) {
        net.drop_tab(self.id);
        self.going = None;
        if self.phase != Phase::Live {
            self.phase = Phase::Still;
        }
        for s in self.sources.values_mut().filter(|s| matches!(s, Source::Coming)) {
            *s = Source::Missing;
        }
    }

    fn arrived(&mut self, got: Result<Got, String>, net: &mut Net, store: &Store) {
        let Some(url) = self.going.as_ref().map(|g| g.url.clone()) else { return };
        let got = match got {
            Ok(g) => g,
            Err(why) => return self.show(&pages::error(&url, &why), &url, true, net, store),
        };
        if !self.may_show(&got) {
            return self.show(&pages::error(&url, "Questo sito non si lascia mostrare dentro un altro."), &url, true, net, store);
        }
        let kind = got.header("content-type").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let place = got.header("content-disposition");
        let named = place.split(';').filter_map(|p| p.trim().strip_prefix("filename=")).map(|n| n.trim_matches('"').to_string()).next();
        let name = named.unwrap_or_else(|| file_name(&got.url));
        let text = kind.starts_with("text/") || kind.is_empty() || ["json", "xml", "javascript"].iter().any(|k| kind.contains(k));
        let from = if url.contains('#') && !got.url.contains('#') { format!("{}#{}", got.url, url.split_once('#').map_or("", |p| p.1)) } else { got.url.clone() };
        if place.trim_start().to_ascii_lowercase().starts_with("attachment") || !(text || kind.starts_with("image/")) {
            if self.above.is_some() {
                self.going = None;
                self.acts.push(Act::Download(got.url.clone()));
                return;
            }
            self.offer = Some((got.url.clone(), name.clone()));
            return self.show(&pages::offer(&got.url, &name), &from, true, net, store);
        }
        if kind.contains("html") || kind.is_empty() {
            let body = got.text();
            if got.status >= 400 && body.trim().len() < 20 {
                return self.show(&pages::error(&url, &format!("{} {}.", justlang::tr("Il server ha risposto con l'errore"), got.status)), &url, true, net, store);
            }
            return self.show(&body, &from, false, net, store);
        }
        let body = if kind.starts_with("image/") { String::new() } else { got.text() };
        self.show(&pages::bare(&name, &kind, &got.url, &body), &from, false, net, store);
    }

    /// Puts a document in the tab.
    fn show(&mut self, html: &str, url: &str, own: bool, net: &mut Net, store: &Store) {
        let how = self.going.take().map_or(How::Visit, |g| g.how);
        self.save_site(store);
        self.doc += 1;
        let place = Place { url: String::from(url), title: String::new() };
        self.restore = None;
        match how {
            How::Again(i) if i < self.visits.len() => {
                self.at = i;
                self.restore = Some(self.visits[i].scroll);
            }
            How::Reload if !self.visits.is_empty() => self.restore = Some(self.scroll),
            How::Instead if !self.visits.is_empty() => {}
            _ => {
                self.visits.truncate(self.at + 1);
                // The start page is not worth going back to.
                if self.visits.last().is_some_and(|v| v.place.url == "about:start") && url != "about:start" && self.visits.len() == 1 {
                    self.visits.clear();
                }
                self.visits.push(Visit { place: place.clone(), scroll: (0.0, 0.0), doc: self.doc });
                self.at = self.visits.len() - 1;
            }
        }
        let doc = self.doc;
        let v = &mut self.visits[self.at];
        v.doc = doc;
        v.place = place;
        self.url = String::from(url);
        self.own = own;
        self.seen = own;
        self.origin = match &self.above {
            Some(a) if a.shared => a.origin.clone(),
            _ => String::from(net::origin(url)),
        };
        self.title = String::new();
        self.icon = String::new();
        self.scroll = (0.0, 0.0);
        self.aim = 0.0;
        self.edit = None;
        self.chosen = None;
        self.reader = None;
        self.sources.clear();
        self.waiting.clear();
        self.asked.clear();
        self.asked_count = 0;
        self.local = None;
        self.places = false;
        self.painted = None;
        self.shelf.clear();
        self.boards.clear();
        self.awaited.clear();
        self.open.clear();
        self.films.clear();
        self.wires.clear();
        self.drop_frames(net);
        self.letters.clear();
        self.full = false;
        // The old one first: two would take twice the memory.
        self.js = None;
        self.page = crate::blank_page();
        if !own {
            self.page.extra = store.css();
        }
        self.phase = Phase::Still;
        self.next = u64::MAX;
        // SAFETY: programs have a single thread.
        self.js = unsafe { (*core::ptr::addr_of_mut!(SPARE)).take() }.or_else(|| sandbox(&net.agent));
        if self.js.is_none() {
            self.acts.push(Act::Say(String::from("Non c'è abbastanza memoria per questa pagina.")));
            return;
        }
        let quiet = own || !store.javascript || self.above.as_ref().is_some_and(|a| a.quiet);
        let cookies = Value::Obj(net.jar.seen(url, net::now()).into_iter().map(|(k, v)| (String::from(k), Value::string(v))).collect());
        let session = self.sessions.get(&self.origin).map_or("{}", String::as_str);
        let local = if quiet { String::from("{}") } else { store.site(&self.origin) };
        let (w, h) = self.view();
        let frame = self.above.as_ref().map_or(String::from("null"), |a| format!("{{origin:{},url:{},name:{},deep:{},own:{}}}", quote(&a.origin), quote(&a.url), quote(&a.name), a.deep > 1, if a.shared { quote(&a.origin) } else { String::from("null") }));
        let language = net.languages.split(',').next().unwrap_or("it");
        let code = format!(
            "__page.load({},{},{{view:{{width:{w},height:{h},dark:{}}},language:{},local:{local},session:{session},cookies:{cookies},quiet:{quiet},frame:{frame}}})",
            quote(html),
            quote(if own { OWN } else { url }),
            justkit::color::light().then_some("false").unwrap_or("true"),
            quote(language)
        );
        let list = self.call(&code).and_then(|l| justjson::parse(&l)).unwrap_or(Value::Null);
        self.settle(net, store);
        self.phase = Phase::Styles;
        self.since = now_ms();
        self.styles(net, store);
        if !quiet {
            for s in list.as_array() {
                self.source(s.str(), net, store);
            }
        }
    }

    // ---------------------------------------------------------------- files

    fn ask(&mut self, want: Want, url: &str, net: &mut Net) {
        self.ask_with(want, url, Vec::new(), net);
    }

    pub fn ask_with(&mut self, want: Want, url: &str, headers: Vec<(String, String)>, net: &mut Net) {
        self.asked_count += 1;
        net.ask(Ask {
            tab: self.id,
            want,
            method: String::from("GET"),
            url: String::from(url),
            headers,
            body: Vec::new(),
            origin: String::new(),
            page: if self.own { String::new() } else { self.url.clone() },
            credentials: false,
            fresh: self.fresh,
        });
    }

    fn styles(&mut self, net: &mut Net, store: &Store) {
        for url in self.page.wanted() {
            if self.asked.insert(url.clone()) {
                if store.blocked(&url, &self.url) { self.page.bring(&url, "") } else { self.ask(Want::Css, &url, net) }
            }
        }
    }

    fn pictures(&mut self, net: &mut Net, store: &Store) {
        for url in self.shelf.wanted() {
            if url.starts_with("blob:") {
                if self.asked.insert(url.clone()) {
                    self.call(&format!("__page.blobPicture({})", quote(&url)));
                    self.page.stale();
                    self.painted = None;
                }
            } else if self.asked.insert(url.clone()) {
                if store.blocked(&url, &self.url) {
                    self.shelf.put(&url, &[]);
                } else {
                    self.ask(Want::Picture, &url, net);
                }
            }
        }
    }

    fn typefaces(&mut self, net: &mut Net, store: &Store) {
        for url in self.page.wanted_fonts() {
            if !self.asked.insert(url.clone()) {
                continue;
            }
            if store.blocked(&url, &self.url) {
                self.page.bring_font(&url, &[]);
            } else {
                self.ask(Want::Font, &url, net);
            }
        }
    }

    /// Fetches a script, unless it is here or on its way.
    fn source(&mut self, url: &str, net: &mut Net, store: &Store) {
        if url.is_empty() || self.sources.contains_key(url) {
            return;
        }
        if store.blocked(url, &self.url) {
            self.sources.insert(String::from(url), Source::Missing);
            return;
        }
        self.sources.insert(String::from(url), Source::Coming);
        self.ask(Want::Script, url, net);
    }

    pub fn got(&mut self, d: Done, net: &mut Net, store: &Store) {
        match d.want {
            Want::Doc => self.arrived(d.got, net, store),
            Want::Css => {
                let css = d.got.ok().filter(|g| g.status < 400).map_or(String::new(), |g| g.text());
                self.page.bring(&d.url, &css);
                self.styles(net, store);
                self.painted = None;
            }
            Want::Script => {
                let s = match d.got {
                    Ok(g) if g.status < 400 => Source::Here(g.body.clone(), String::from(g.header("content-type"))),
                    _ => Source::Missing,
                };
                self.sources.insert(d.url.clone(), s);
                let (now, later) = core::mem::take(&mut self.waiting).into_iter().partition(|(_, u)| *u == d.url);
                self.waiting = later;
                for (id, url) in now {
                    self.answer_source(id, &url);
                }
            }
            Want::Added(id) => {
                let code = d.got.ok().filter(|g| g.status < 400).map_or_else(|| String::from("null"), |g| quote(&g.text()));
                self.call(&format!("__page.scriptDone({id},{code})"));
                self.next = 0;
            }
            Want::Fetch(id) => {
                let code = match d.got {
                    Ok(g) => {
                        let headers = Value::Obj(g.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("set-cookie")).map(|(k, v)| (k.to_ascii_lowercase(), Value::string(v))).collect());
                        // What is not text goes as it is.
                        let text = is_text(g.header("content-type")) || (g.header("content-type").is_empty() && core::str::from_utf8(&g.body).is_ok());
                        let body = if text || !self.js.as_mut().is_some_and(|js| js.put(&g.body)) { quote(&g.text()) } else { String::from("null") };
                        format!("__page.answer({id},{},{body},{headers},{})", g.status, quote(&g.url))
                    }
                    Err(why) => format!("__page.answer({id},0,{},{{}},\"\")", quote(&why)),
                };
                self.call(&code);
                self.next = 0;
            }
            Want::Picture => {
                let data = d.got.ok().filter(|g| g.status < 400).map_or_else(
                    || Rc::new(Vec::new()),
                    |g| {
                        let allowed = g.header("access-control-allow-origin").trim();
                        if net::origin(&g.url) == self.origin || allowed == "*" || allowed == self.origin {
                            self.open.insert(d.url.clone());
                        }
                        g.body
                    },
                );
                let shown = self.shelf.put(&d.url, &data);
                self.pictured(&d.url);
                if shown {
                    self.page.stale();
                    if let Some(r) = &mut self.reader {
                        r.stale();
                    }
                    self.painted = None;
                }
            }
            Want::Font => {
                let data = d.got.ok().filter(|g| g.status < 400).map_or_else(|| Rc::new(Vec::new()), |g| g.body);
                self.page.bring_font(&d.url, &data);
                self.painted = None;
            }
            Want::Icon => {
                if let Ok(g) = d.got {
                    if g.status < 400 && self.shelf.put(&d.url, &g.body) {
                        self.icon = d.url;
                    }
                }
            }
            Want::Film(id, piece) => self.film_came(id, piece, d),
            Want::Save => {}
        }
    }

    /// Answers a request of the scripts with a file fetched ahead.
    fn answer_source(&mut self, id: i64, url: &str) {
        let code = match self.sources.get(url) {
            Some(Source::Here(body, kind)) => format!("__page.answer({id},200,{},{{\"content-type\":{}}},{})", quote(&justhttp::charset::decode(body, kind)), quote(kind), quote(url)),
            _ => format!("__page.answer({id},404,\"\",{{}},{})", quote(url)),
        };
        self.call(&code);
        self.next = 0;
    }

    // -------------------------------------------------------------- scripts

    /// The scripts have something to do now.
    pub fn hurry(&mut self) {
        self.next = 0;
    }

    /// What was drawn on is shown again, and only that.
    fn boards_shown(&mut self) {
        for id in core::mem::take(&mut self.boards.gone) {
            self.shelf.films.remove(&id);
        }
        for id in self.boards.take_dirty() {
            if let Some(b) = self.boards.all.get(&id) {
                self.shelf.films.insert(id, b.clone());
                self.frames_dirty.insert(id);
            }
        }
    }

    /// Tells the scripts that wait for a picture how large it is; 0 when
    /// there is none.
    fn pictured(&mut self, url: &str) {
        if self.shelf.has(url) && self.awaited.remove(url) {
            let (w, h) = self.shelf.size(url).unwrap_or((0.0, 0.0));
            let open = self.open.contains(url);
            self.call(&format!("__page.pictured({},{w},{h},{open})", quote(url)));
            self.next = 0;
        }
    }

    pub fn call(&mut self, code: &str) -> Option<String> {
        let (w, h) = self.view();
        let look = Look { area: Rect::new(0, 0, w, h), scroll: self.scroll, caret: None, chosen: None };
        let url = if self.own { OWN } else { self.url.as_str() };
        let mut near = Near { page: &mut self.page, shelf: &mut self.shelf, boards: &mut self.boards, url, origin: &self.origin, look, changed: false, woken: false, places: None, hits: None };
        near.page.clock(now_ms() as f64);
        let got = self.js.as_mut()?.eval_with(code, &mut |what, said, data| near.asked(what, said, data));
        self.turned |= near.changed;
        if near.woken {
            self.woken = true;
            self.next = 0;
        }
        self.boards_shown();
        match got {
            Ok(s) => Some(s),
            Err(e) => {
                justrt::println!("point: {}: {e}", self.url);
                None
            }
        }
    }

    /// Goes on with the page for a little while. True when there is more to
    /// do right away.
    pub fn work(&mut self, front: bool, net: &mut Net, store: &Store) -> bool {
        let start = now_ms();
        loop {
            match self.phase {
                Phase::Still => return false,
                Phase::Styles => {
                    let coming = self.asked.iter().any(|u| !self.page.has_file(u));
                    if coming && start < self.since + STYLES_MS {
                        return false;
                    }
                    self.phase = Phase::Scripts;
                    // It is shown before the scripts keep the computer busy.
                    return true;
                }
                Phase::Scripts => match self.call("__page.step()").as_deref() {
                    Some("true") => {}
                    Some("\"\"") | None => {
                        self.call("__page.ready()");
                        self.phase = Phase::Live;
                        self.next = 0;
                        self.find_icon(net, store);
                    }
                    Some(s) => {
                        let url = justjson::parse(s).map(|v| String::from(v.str())).unwrap_or_default();
                        self.source(&url, net, store);
                        let code = match self.sources.get(&url) {
                            Some(Source::Coming) => {
                                // What the scripts before it did can be seen.
                                if start >= self.next || self.next == u64::MAX {
                                    self.next = start + 400;
                                    self.settle(net, store);
                                }
                                return false;
                            }
                            Some(Source::Here(body, kind)) => quote(&justhttp::charset::decode(body, kind)),
                            _ => String::from("null"),
                        };
                        self.call(&format!("__page.source({code})"));
                    }
                },
                Phase::Live => {
                    // One in the back is not in a hurry.
                    if start < self.next.saturating_add(if front { 0 } else { 1000 }) {
                        return false;
                    }
                    self.turn("tick", net, store);
                    if self.next <= now_ms() {
                        self.next = now_ms() + 1;
                    }
                    return false;
                }
            }
            if now_ms() > start + 12 {
                return true;
            }
        }
    }

    /// When the page has something to do by itself.
    pub fn wakes(&self) -> u64 {
        match self.phase {
            Phase::Live => self.next,
            Phase::Styles => self.since + STYLES_MS,
            Phase::Scripts => 0,
            Phase::Still => u64::MAX,
        }
    }

    fn find_icon(&mut self, net: &mut Net, store: &Store) {
        if self.own || self.above.is_some() || !self.icon.is_empty() {
            return;
        }
        let Some(root) = self.page.root() else { return };
        let mut best: Option<(i32, String)> = None;
        self.page.dom.gather(root, &mut |d, n| {
            if d.tag(n) == "link" && d.get(n, "rel").is_some_and(|r| r.split(' ').any(|p| p.eq_ignore_ascii_case("icon"))) {
                if let Some(h) = d.get(n, "href") {
                    let size: i32 = d.get(n, "sizes").and_then(|s| s.split('x').next()?.parse().ok()).unwrap_or(16);
                    // The nearest above what is shown, 32 on a fine screen.
                    let score = if size >= 32 { 1000 - size } else { size };
                    if best.as_ref().is_none_or(|b| score > b.0) {
                        best = Some((score, String::from(h)));
                    }
                }
            }
        });
        let url = best.map_or_else(|| format!("{}/favicon.ico", self.origin), |(_, h)| absolute(&self.page.base, &h));
        if !store.blocked(&url, &self.url) {
            self.ask(Want::Icon, &url, net);
        }
    }

    pub fn settle(&mut self, net: &mut Net, store: &Store) {
        self.turn("state", net, store);
    }

    /// Takes what the page's scripts did.
    fn turn(&mut self, what: &str, net: &mut Net, store: &Store) {
        let start = now_ms();
        if what == "tick" {
            self.call("__page.run()");
        }
        self.woken = false;
        let Some(v) = self.call("__page.state()").and_then(|t| justjson::parse(&t)) else {
            self.next = u64::MAX;
            return;
        };
        for e in v.get("errors").as_array() {
            justrt::println!("point: {}: {}", self.url, e.str());
        }
        let title = v.get("title").str().trim();
        if title != self.title {
            self.title = String::from(title);
            if let Some(p) = self.visits.get_mut(self.at) {
                p.place.title = self.title.clone();
            }
        }
        for c in v.get("cookies").as_array() {
            net.set_cookie(&self.url, c.str());
        }
        if !v.get("local").is_null() {
            self.local = Some(v.get("local").to_string());
        }
        if !v.get("session").is_null() {
            self.sessions.insert(self.origin.clone(), v.get("session").to_string());
        }
        for f in v.get("fetch").as_array() {
            self.fetch(f, net, store);
        }
        for s in v.get("scripts").as_array() {
            let (id, src) = (s.get("id").as_i64().unwrap_or(0), s.get("src").str());
            if store.blocked(src, &self.url) {
                self.call(&format!("__page.scriptDone({id},null)"));
            } else {
                self.ask(Want::Added(id), src, net);
            }
        }
        for t in v.get("say").as_array() {
            self.acts.push(Act::Say(String::from(t.str())));
        }
        for u in v.get("open").as_array() {
            self.acts.push(Act::Open(String::from(u.str())));
        }
        if !v.get("choose").is_null() {
            self.acts.push(Act::Choose);
        }
        if let Some(s) = v.get("copy").as_str() {
            let _ = justrt::process::copy(s);
        }
        let m = v.get("caret");
        if !m.is_null() {
            let spot = |v: &Value| Spot { parent: v.at(0).as_i64().unwrap_or(0) as u32, ix: v.at(1).as_i64().unwrap_or(-1) as i32, at: v.at(2).as_i64().unwrap_or(0) as u32 };
            self.mark = m.at(0).at(0).as_i64().map(|_| (spot(m.at(0)), spot(m.at(1)), m.at(2).as_bool() == Some(true)));
            self.show_mark = self.writing_here();
            self.painted = None;
        }
        if let Some(u) = v.get("url").as_str() {
            self.moved(u, v.get("at").as_i64().unwrap_or(0) as usize);
        }
        let mut changed = core::mem::take(&mut self.turned);
        if !v.get("dom").is_null() {
            self.page.load(v.get("dom"), if self.own { OWN } else { &self.url });
            changed = true;
        }
        if !v.get("patch").is_null() {
            self.page.patch(v.get("patch"));
            changed = true;
        }
        if changed {
            self.painted = None;
            self.styles(net, store);
            self.sync();
        }
        for c in v.get("errands").as_array() {
            if let Some(id) = c.get("sum").as_i64() {
                let data = c.get("raw").as_i64().map(|n| self.body(n)).unwrap_or_default();
                let got = crate::crypt::sum(c, &data);
                let good = got.is_some_and(|g| self.js.as_mut().is_some_and(|js| js.put(&g)));
                self.call(&format!("__page.sum({id},{good})"));
                self.next = 0;
            } else if let Some(url) = c.get("img").as_str() {
                self.awaited.insert(String::from(url));
                if self.shelf.has(url) {
                    self.pictured(url);
                } else if c.get("lazy").as_bool() != Some(true) {
                    self.shelf.want(url);
                }
            } else {
                self.wire(c, net);
            }
        }
        for c in v.get("play").as_array() {
            let all = self.page.animate(c);
            self.stirred_by(all);
        }
        for c in v.get("films").as_array() {
            self.film(c);
        }
        for c in v.get("frames").as_array() {
            self.frame(c, net, store);
        }
        self.letters.extend(v.get("mail").as_array().iter().cloned());
        if let Some(u) = v.get("up").as_str() {
            self.acts.push(Act::Top(String::from(u)));
        }
        if let Some(on) = v.get("full").as_bool() {
            self.full = on;
            self.painted = None;
        }
        if v.get("places").as_bool() == Some(true) {
            self.places = true;
        }
        for s in v.get("scroll").as_array() {
            self.scroll_to(s);
        }
        let wait = v.get("next").as_f64().unwrap_or(0.0);
        // A page whose turns are slow gets fewer: the computer stays free.
        let took = now_ms() - start;
        self.next = if wait > 0.0 { now_ms() + (wait as u64).max(took * 2) } else { u64::MAX };
        if core::mem::take(&mut self.woken) {
            self.next = now_ms() + took * 2;
        }
        let post = v.get("post");
        if !post.is_null() {
            let url = String::from(post.at(0).str());
            let data = match post.at(2).as_str() {
                Some(kind) => (self.body(0), String::from(kind)),
                None => (post.at(1).str().as_bytes().to_vec(), String::from("application/x-www-form-urlencoded")),
            };
            self.send(&url, Some(data), How::Visit, net, store);
        } else if let Some(go) = v.get("go").as_str() {
            let go = String::from(go);
            // A page that sends to another by itself, again and again.
            self.jumps += 1;
            if self.jumps > JUMPS {
                self.acts.push(Act::Say(String::from("La pagina continua a mandare altrove: fermata.")));
            } else {
                let how = if self.phase == Phase::Live { How::Visit } else { How::Instead };
                self.go(&go, how, net, store);
            }
        }
    }

    /// The bytes that request `id` of the scripts sends (0: a form).
    pub fn body(&mut self, id: i64) -> Vec<u8> {
        self.call(&format!("__page.body({id})"));
        self.js.as_mut().map_or_else(Vec::new, |js| js.take().to_vec())
    }

    /// The files chosen for the field that wanted them.
    pub fn chosen(&mut self, paths: &[String], net: &mut Net, store: &Store) {
        if let Some(f) = self.asks_in.take().and_then(|id| self.frames.get(&id)).cloned() {
            return f.tab.borrow_mut().chosen(paths, net, store);
        }
        for p in paths {
            let name = p.rsplit('/').next().unwrap_or(p);
            let Ok(data) = justrt::fs::read(p) else {
                self.acts.push(Act::Say(String::from("Il file non si legge.")));
                continue;
            };
            if data.len() > FILE_MAX || !self.js.as_mut().is_some_and(|js| js.put(&data)) {
                self.acts.push(Act::Say(String::from("Il file è troppo grande per questa pagina.")));
                continue;
            }
            self.call(&format!("__page.file({},{},{})", quote(name), quote(crate::net::kind_of(name)), crate::net::now() * 1000));
        }
        self.call("__page.chosen()");
        self.settle(net, store);
    }

    fn fetch(&mut self, f: &Value, net: &mut Net, store: &Store) {
        let id = f.get("id").as_i64().unwrap_or(0);
        let url = f.get("url").str();
        let method = f.get("method").str();
        if store.blocked(url, &self.url) {
            self.call(&format!("__page.answer({id},0,\"blocked\",{{}},\"\")"));
            self.next = 0;
            return;
        }
        if method == "GET" {
            match self.sources.get(url) {
                Some(Source::Coming) => {
                    self.waiting.push((id, String::from(url)));
                    return;
                }
                Some(Source::Here(..)) => return self.answer_source(id, url),
                _ => {}
            }
        }
        let headers = match f.get("headers") {
            Value::Obj(all) => all.iter().map(|(k, v)| (k.clone(), String::from(v.str()))).collect(),
            Value::Arr(all) => all.iter().map(|p| (String::from(p.at(0).str()), String::from(p.at(1).str()))).collect(),
            _ => Vec::new(),
        };
        let body = if f.get("raw").as_bool() == Some(true) { self.body(id) } else { f.get("body").str().as_bytes().to_vec() };
        self.asked_count += 1;
        net.ask(Ask {
            tab: self.id,
            want: Want::Fetch(id),
            method: String::from(method),
            url: String::from(url),
            headers,
            body,
            origin: self.origin.clone(),
            page: self.url.clone(),
            credentials: f.get("all").as_bool() == Some(true),
            fresh: self.fresh,
        });
    }

    /// The page's scripts changed its address (`history.pushState`).
    fn moved(&mut self, url: &str, at: usize) {
        let first = self.visits.iter().position(|v| v.doc == self.doc).unwrap_or(self.at);
        let count = self.visits[first..].iter().take_while(|v| v.doc == self.doc).count();
        if at >= count || first + at > self.at {
            let scroll = self.scroll;
            if let Some(v) = self.visits.get_mut(self.at) {
                v.scroll = scroll;
            }
        }
        if at >= count {
            self.visits.truncate(first + count);
            self.visits.push(Visit { place: Place { url: String::from(url), title: self.title.clone() }, scroll: (0.0, 0.0), doc: self.doc });
            self.at = self.visits.len() - 1;
            self.seen = false;
        } else {
            self.at = first + at;
            self.visits[self.at].place.url = String::from(url);
        }
        self.url = String::from(url);
    }

    pub fn save_site(&mut self, store: &Store) {
        if let Some(l) = self.local.take() {
            store.save_site(&self.origin, &l);
            self.local_saved = now_ms();
        }
    }

    /// Writes what the site kept, now and then.
    pub fn save_now_and_then(&mut self, store: &Store) {
        if self.local.is_some() && now_ms() > self.local_saved + 5000 {
            self.save_site(store);
        }
    }

    // --------------------------------------------------------------- showing

    fn shown(&mut self) -> &mut Page {
        self.reader.as_mut().unwrap_or(&mut self.page)
    }

    pub fn dirty(&self) -> bool {
        self.painted != Some(self.scroll)
    }

    pub fn repaint(&mut self) {
        self.painted = None;
    }

    /// The page as large as `area`, up to date, on its canvas.
    pub fn draw(&mut self, w: i32, h: i32, scale: i32, caret: bool, net: &mut Net, store: &Store) -> Option<Rc<Canvas>> {
        let dark = !justkit::color::light();
        if self.phase == Phase::Styles && self.asked_count > 0 && self.canvas.is_some() && now_ms() < self.since + STYLES_MS {
            // The page before it stays, rather than one without its looks.
            return self.canvas.clone();
        }
        let start = now_ms();
        let page = match &mut self.reader {
            Some(r) => r,
            None => &mut self.page,
        };
        page.env.zoom = store.zoom as f32 / 100.0;
        let laid = page.refresh(w as f32, h as f32, dark, &self.shelf);
        let most = ((page.width - w as f32).max(0.0), (page.height - h as f32).max(0.0));
        if let Some(r) = self.restore {
            self.scroll = r;
            self.aim = r.1;
            if most.1 >= r.1 || self.phase == Phase::Still {
                self.restore = None;
            }
        }
        self.scroll = (self.scroll.0.clamp(0.0, most.0), self.scroll.1.clamp(0.0, most.1));
        self.aim = self.aim.clamp(0.0, most.1);
        let told = (w, h, dark);
        let other = self.phase == Phase::Live && core::mem::replace(&mut self.told, told) != told;
        if (laid && self.places || other) && self.reader.is_none() {
            self.measure(w, h, dark);
        }
        if core::mem::take(&mut self.show_mark) {
            self.show_caret(w, h, most.1);
        }
        let page = self.reader.as_ref().unwrap_or(&self.page);
        let old = self.canvas.take().filter(|c| c.w == w && c.h == h && c.scale() == scale);
        let marked = self.reader.is_none() && self.chosen.is_none() && self.mark.is_some_and(|m| m.2 || m.0 != m.1);
        let whole = old.is_none() || laid || self.painted.is_none() || marked;
        let whole = whole || old.as_ref().is_some_and(|c| Rc::strong_count(c) > 1);
        let mut c = old.and_then(|c| Rc::try_unwrap(c).ok()).unwrap_or_else(|| Canvas::new_at(w, h, 0xFFFF_FFFF, scale));
        self.caret = caret;
        let caret = self.edit.as_ref().filter(|_| caret).map(|e| (e.line.at, e.line.from));
        let look = Look { area: Rect::new(0, 0, w, h), scroll: self.scroll, caret, chosen: self.chosen };
        if !whole && self.painted.is_some_and(|from| page.paint_scrolled(&mut c, &self.shelf, look, from)) {
            self.hits_old = true;
        } else {
            self.hits = page.paint(&mut c, &self.shelf, look);
            self.hits_old = false;
            self.paint_ms = now_ms() - start;
            self.stir_ms = self.paint_ms;
        }
        self.painted = Some(self.scroll);
        self.page.seen();
        self.stirred.clear();
        self.frames_dirty.clear();
        self.mark_at = None;
        self.mark_dirty = false;
        if marked {
            self.fresh_hits(w, h);
            self.paint_mark(&mut c);
        }
        self.canvas = Some(Rc::new(c));
        self.typefaces(net, store);
        self.pictures(net, store);
        self.canvas.clone()
    }

    /// Paints the films again and nothing else: where they are, and the
    /// canvas of the page.
    pub fn draw_films(&mut self) -> Option<(Vec<Rect>, Rc<Canvas>)> {
        let start = now_ms();
        if self.reader.is_some() {
            return None;
        }
        let mut c = Rc::try_unwrap(self.canvas.take()?).ok()?;
        self.fresh_hits(c.w, c.h);
        let mut at = self.films.take_dirty(&self.page, &self.hits);
        at.extend(core::mem::take(&mut self.frames_dirty).into_iter().filter_map(|id| self.page.film_rect(&self.hits, id)));
        let caret = self.edit.as_ref().filter(|_| self.caret).map(|e| (e.line.at, e.line.from));
        let look = Look { area: Rect::new(0, 0, c.w, c.h), scroll: self.scroll, caret, chosen: self.chosen };
        at.append(&mut self.stirred);
        let old = c.clip();
        if core::mem::take(&mut self.mark_dirty) {
            at.extend(self.mark_at);
        }
        for r in &at {
            c.set_clip(*r);
            self.page.paint(&mut c, &self.shelf, look);
            self.paint_mark(&mut c);
        }
        c.set_clip(old);
        self.stir_ms = now_ms() - start;
        let c = Rc::new(c);
        self.canvas = Some(c.clone());
        Some((at, c))
    }

    /// Moves the animations of the page on.
    pub fn stir(&mut self, front: bool) {
        let now = now_ms();
        self.page.clock(now as f64);
        self.stirs = u64::MAX;
        let from = self.page.moves();
        if !front || self.reader.is_some() || from == f64::INFINITY {
            return;
        }
        if from > now as f64 {
            self.stirs = from as u64 + 1;
            return;
        }
        // As often as this computer can paint them.
        let pace = (self.stir_ms * 2).clamp(16, 120);
        if now < self.stirred_at + pace {
            self.stirs = self.stirred_at + pace;
            return;
        }
        (self.stirred_at, self.stirs) = (now, now + pace);
        let (w, h) = self.view();
        self.fresh_hits(w, h);
        let all = self.page.advance();
        self.stirred_by(all);
        let told = self.page.told();
        if !told.is_empty() {
            let all: Vec<String> = told.iter().map(|t| format!("[{},'{}',{},{},{}]", t.key, t.what, quote(&t.name), t.after, t.part)).collect();
            self.call(&format!("__page.stirred([{}])", all.join(",")));
            self.hurry();
        }
    }

    fn stirred_by(&mut self, all: Option<Vec<Rect>>) {
        let (w, h) = self.view();
        let area = Rect::new(0, 0, w, h);
        let Some(all) = all else { return self.repaint() };
        for r in all.iter().map(|r| r.intersect(&area)).filter(|r| !r.is_empty()) {
            match self.stirred.iter_mut().find(|a| a.overlaps(&r)) {
                Some(a) => *a = a.union(&r),
                None => self.stirred.push(r),
            }
        }
        if self.stirred.iter().map(|r| i64::from(r.w) * i64::from(r.h)).sum::<i64>() > i64::from(w) * i64::from(h) {
            self.stirred = Vec::from([area]);
        }
    }

    pub fn has_stirred(&self) -> bool {
        !self.stirred.is_empty()
    }

    /// How the page is looked at now.
    fn look(&self, w: i32, h: i32) -> Look {
        Look { area: Rect::new(0, 0, w, h), scroll: self.scroll, caret: None, chosen: None }
    }

    /// What is written in the page itself, not in a field, is changing.
    pub fn writing_here(&self) -> bool {
        self.edit.is_none() && self.reader.is_none() && self.mark.is_some_and(|m| m.2)
    }

    /// The same, here or in a frame.
    pub fn writing(&self) -> bool {
        self.writing_here() || self.active_frame().is_some_and(|f| f.tab.borrow().writing())
    }

    /// Whether the scripts, or the keys, have chosen some text.
    pub fn has_marked(&self) -> bool {
        self.mark.is_some_and(|m| m.0 != m.1) || self.active_frame().is_some_and(|f| f.tab.borrow().has_marked())
    }

    /// The caret of what is written in the page, or what is chosen there,
    /// over the page just painted.
    fn paint_mark(&mut self, c: &mut Canvas) {
        let Some((a, b, w)) = self.mark.filter(|m| self.chosen.is_none() && (m.2 || m.0 != m.1)) else { return };
        let area = Rect::new(0, 0, c.w, c.h);
        let look = self.look(c.w, c.h);
        let seen = self.page.seen_through(&self.hits, area, b);
        let old = c.clip();
        c.set_clip(old.intersect(&seen));
        if a != b {
            for r in self.page.marked(&self.shelf, look, a, b) {
                c.fill(r, 0x5A33_90FF);
            }
        } else if w && self.edit.is_none() {
            self.mark_at = self.page.marked(&self.shelf, look, b, b).first().copied();
            if let Some(r) = self.mark_at.filter(|_| self.caret) {
                let ink = self.page.ink_of(b.parent);
                c.fill(r, ink);
            }
        }
        c.set_clip(old);
    }

    /// Scrolls so that the caret of the page can be seen.
    fn show_caret(&mut self, w: i32, h: i32, most: f32) {
        let Some((_, b, _)) = self.mark else { return };
        self.hits_old = true;
        self.fresh_hits(w, h);
        let mut at = self.page.marked(&self.shelf, self.look(w, h), b, b).first().copied();
        if at.is_none() {
            // A screen above, or below.
            let mut look = self.look(w, h * 3);
            look.scroll.1 -= h as f32;
            at = self.page.marked(&self.shelf, look, b, b).first().map(|r| r.offset(0, -h));
        }
        let Some(r) = at else { return };
        let up = self.page.reveal(&self.hits, b, r);
        self.hits_old = true;
        let r = r.offset(0, -up);
        let by = (r.bottom() + 8 - h).max(0) - (8 - r.y).max(0);
        if by != 0 {
            self.scroll.1 = (self.scroll.1 + by as f32).clamp(0.0, most);
            self.aim = self.scroll.1;
            self.scrolled = true;
        }
    }

    /// The caret goes to a place, or what is chosen reaches there.
    fn put_caret(&mut self, s: Spot, more: bool) {
        self.call(&format!("__page.put({},{},{},{more})", s.parent, s.ix, s.at));
        self.next = 0;
    }

    /// Up, down, and to the ends of a line, which only the painted page knows.
    fn move_caret(&mut self, k: &KeyEvent) -> bool {
        let Some((_, b, _)) = self.mark else { return false };
        let (w, h) = self.view();
        // As it would be seen in a view three times as tall.
        let mut look = self.look(w, h);
        let mut at = self.page.marked(&self.shelf, look, b, b).first().copied();
        if at.is_none_or(|r| r.y < 60 || r.bottom() > h - 60) {
            look = self.look(w, h * 3);
            look.scroll.1 -= h as f32;
            at = self.page.marked(&self.shelf, look, b, b).first().copied().or(at);
        }
        let Some(r) = at else { return false };
        let host = self.page.dom.by_key(b.parent).and_then(|n| self.page.writable(n));
        let mid = (r.y + r.h / 2) as f32;
        let to = match k.key {
            Key::Home => self.page.spot(&self.shelf, look, host, -1.0e5, mid),
            Key::End => self.page.spot(&self.shelf, look, host, 1.0e5, mid),
            _ => {
                let x = *self.column.get_or_insert(r.x) as f32;
                let sign = if k.key == Key::Up { -1.0 } else { 1.0 };
                let mut far = r.h as f32 * 0.75;
                let mut found = None;
                while found.is_none() && far < 400.0 {
                    found = self.page.spot(&self.shelf, look, host, x, mid + sign * far).filter(|s| {
                        self.page.marked(&self.shelf, look, *s, *s).first().is_some_and(|q| (q.y + q.h / 2 - r.y - r.h / 2) as f32 * sign > r.h.min(q.h) as f32 / 3.0)
                    });
                    far += 10.0;
                }
                found
            }
        };
        if let Some(s) = to {
            self.put_caret(s, k.shift);
        }
        true
    }

    /// What was chosen with the pointer is told to the page's scripts.
    pub fn tell_chosen(&mut self) {
        let Some([ax, ay, bx, by]) = self.chosen.filter(|_| self.reader.is_none()) else { return };
        let (w, h) = self.view();
        let (sx, sy) = self.scroll;
        let spot = |t: &Tab, x: f32, y: f32| t.page.spot(&t.shelf, t.look(w, h), None, x - sx, y - sy);
        if let (Some(a), Some(b)) = (spot(self, ax, ay), spot(self, bx, by)) {
            self.put_caret(a, false);
            self.put_caret(b, true);
        }
    }

    /// How long the page takes to paint: a slow one does not glide.
    pub fn slow(&self) -> bool {
        self.paint_ms > 45
    }

    /// Tells the scripts where everything is.
    fn measure(&mut self, w: i32, h: i32, dark: bool) {
        let mut code = String::from("__page.boxes({");
        code.push_str(&format!("width:{w},height:{h},scroll:{},dark:{dark}}})", self.scroll.1));
        self.call(&code);
        self.next = self.next.min(now_ms() + 20);
    }

    pub fn height(&self) -> f32 {
        self.reader.as_ref().unwrap_or(&self.page).height
    }

    fn scroll_to(&mut self, s: &Value) {
        let (id, x, y) = (s.at(0).as_i64().unwrap_or(0) as u32, s.at(1).as_f64().unwrap_or(0.0) as f32, s.at(2).as_f64().unwrap_or(0.0) as f32);
        if id == 0 {
            self.scroll = (x, y);
            self.aim = y;
            self.restore = Some((x, y));
        } else if !s.at(3).is_null() {
            self.page.scrolls.insert(id, (x, y));
        } else {
            let (w, h) = self.view();
            let dark = !justkit::color::light();
            self.page.refresh(w as f32, h as f32, dark, &self.shelf);
            if let Some(p) = self.page.dom.by_key(id).and_then(|n| self.page.place_of(n)) {
                // Not under a bar that stays at the top.
                let up = if self.page.has_bar() { 72.0 } else { 8.0 };
                self.scroll.1 = (p.1 - up).max(0.0);
                self.aim = self.scroll.1;
                self.restore = None;
            }
        }
        self.painted = None;
    }

    /// Moves the page; true when it moved.
    pub fn scroll_by(&mut self, dx: f32, dy: f32, h: i32, glide: bool) -> bool {
        let most = (self.height() - h as f32).max(0.0);
        self.restore = None;
        let was = (self.scroll, self.aim);
        self.aim = (self.aim + dy).clamp(0.0, most);
        if !glide || self.slow() {
            self.scroll.1 = self.aim;
        }
        self.scroll.0 = (self.scroll.0 + dx).max(0.0);
        self.scrolled |= was != (self.scroll, self.aim);
        was != (self.scroll, self.aim)
    }

    /// One step of the way to where the wheel takes the page.
    pub fn glide(&mut self) -> bool {
        let left = self.aim - self.scroll.1;
        if left == 0.0 {
            return false;
        }
        self.scroll.1 = if left.abs() < 2.0 { self.aim } else { justpage::value::floor(self.scroll.1 + left * 0.38 + if left > 0.0 { 1.0 } else { 0.0 }) };
        true
    }

    /// Once the page is where it was to go: its scripts learn it, and what
    /// can be pointed at is found again.
    pub fn rest(&mut self) {
        if core::mem::take(&mut self.scrolled) && self.phase == Phase::Live && self.reader.is_none() {
            self.call(&format!("__page.scrolled(0,{},{})", self.scroll.0, self.scroll.1));
            self.next = 0;
        }
    }

    pub fn fresh_hits(&mut self, w: i32, h: i32) {
        if core::mem::take(&mut self.hits_old) {
            let look = Look { area: Rect::new(0, 0, w, h), scroll: self.scroll, caret: None, chosen: None };
            self.hits = self.reader.as_ref().unwrap_or(&self.page).hits(&self.shelf, look);
        }
    }

    pub fn wheel(&mut self, x: i32, y: i32, dx: f32, dy: f32, h: i32) -> bool {
        if let Some((_, f, ix, iy)) = self.frame_at(x, y) {
            let mut t = f.tab.borrow_mut();
            let h = t.view().1;
            if t.wheel(ix, iy, dx, dy, h) {
                return true;
            }
        }
        let hits = core::mem::take(&mut self.hits);
        let inside = self.shown().scroll_at(&hits, x, y, dx, dy);
        let key = if inside { Page::hit(&hits, x, y).map(|t| t.node) } else { None };
        self.hits = hits;
        if inside {
            self.painted = None;
            // The element that scrolled tells its scripts.
            let mut at = key;
            while let Some(n) = at {
                let k = self.shown().dom.node(n).key;
                if let Some(s) = self.shown().scrolls.get(&k).copied() {
                    if self.reader.is_none() {
                        self.call(&format!("__page.scrolled({k},{},{})", s.0, s.1));
                        self.next = 0;
                    }
                    break;
                }
                at = self.shown().dom.parent(n);
            }
            return true;
        }
        self.scroll_by(dx, dy, h, true)
    }

    // ------------------------------------------------------------- pointing

    pub fn node_at(&self, x: i32, y: i32) -> Option<(NodeId, bool)> {
        Page::hit(&self.hits, x, y).map(|h| (h.node, h.hand))
    }

    /// The element of the page's own around a node: what CSS made has none.
    fn key_of(&self, n: NodeId) -> u32 {
        let d = &self.page.dom;
        let mut at = Some(n);
        while let Some(x) = at {
            if d.node(x).key != 0 {
                return d.node(x).key;
            }
            at = d.parent(x);
        }
        0
    }

    fn up(&self, n: NodeId, f: impl Fn(&justpage::Dom, NodeId) -> bool) -> Option<NodeId> {
        let d = &self.reader.as_ref().unwrap_or(&self.page).dom;
        let mut at = Some(n);
        while let Some(x) = at {
            if f(d, x) {
                return Some(x);
            }
            at = d.parent(x);
        }
        None
    }

    /// Where the link around a node leads.
    pub fn link(&self, n: NodeId) -> Option<String> {
        let p = self.reader.as_ref().unwrap_or(&self.page);
        let a = self.up(n, |d, x| matches!(d.tag(x), "a" | "area") && d.has(x, "href"))?;
        p.dom.get(a, "href").map(|h| absolute(&p.base, h.trim()))
    }

    pub fn picture(&self, n: NodeId) -> Option<String> {
        let p = self.reader.as_ref().unwrap_or(&self.page);
        (p.dom.tag(n) == "img").then(|| p.dom.get(n, "src").map(|h| absolute(&p.base, h))).flatten()
    }

    /// The pointer is somewhere else. True when the page looks different.
    pub fn over(&mut self, at: Option<(i32, i32)>) -> bool {
        let inner = at.and_then(|(x, y)| self.frame_at(x, y));
        if let Some(f) = self.under.filter(|u| inner.as_ref().is_none_or(|i| i.0 != *u)).and_then(|u| self.frames.get(&u)) {
            f.tab.borrow_mut().over(None);
        }
        self.under = inner.as_ref().map(|i| i.0);
        if let Some((_, f, x, y)) = inner {
            f.tab.borrow_mut().over(Some((x, y)));
        }
        let n = at.and_then(|(x, y)| self.node_at(x, y)).map(|h| h.0);
        if let Some(n) = n.filter(|_| self.reader.is_none()) {
            self.film_pointed(n);
        }
        let changed = n != self.page.dom.hover.first().copied();
        if self.reader.is_some() || !changed {
            return false;
        }
        if self.phase == Phase::Live {
            let key = n.map_or(0, |n| self.key_of(n));
            let (x, y) = at.unwrap_or((0, 0));
            self.call(&format!("__page.over({key},{x},{y})"));
            self.next = self.next.min(now_ms());
        }
        let new = self.page.point(n);
        if new {
            self.painted = None;
        }
        new
    }

    /// The text field at a point takes what is typed.
    pub fn take_field(&mut self, x: i32, y: i32) -> bool {
        let inner = self.frame_at(x, y);
        if self.active != inner.as_ref().map(|i| i.0) {
            if let Some(f) = self.active_frame() {
                f.tab.borrow_mut().blur();
            }
        }
        self.active = inner.as_ref().map(|i| i.0);
        if let Some((_, f, x, y)) = inner {
            self.blur();
            return f.tab.borrow_mut().take_field(x, y);
        }
        let Some((n, _)) = self.node_at(x, y).filter(|_| self.reader.is_none()) else { return false };
        if !is_text_field(&self.page.dom, n) || self.page.dom.has(n, "disabled") {
            let Some(host) = self.page.writable(n).filter(|_| self.js.is_some()) else { return false };
            if matches!(self.page.dom.tag(n), "button" | "select" | "input") {
                return false;
            }
            if self.edit.is_some() {
                self.blur();
            }
            let (w, h) = self.view();
            let Some(s) = self.page.spot(&self.shelf, self.look(w, h), Some(host), x as f32, y as f32) else { return false };
            self.column = None;
            self.put_caret(s, false);
            return true;
        }
        let at = self.page.letter_at(&self.hits, n, x, y);
        self.focus(n);
        if let Some(e) = &mut self.edit {
            e.line.at = at;
            e.line.from = at;
        }
        true
    }

    /// The caret goes to the letter at a point, choosing what is between.
    pub fn drag_field(&mut self, x: i32, y: i32) {
        if let Some(f) = self.active_frame() {
            if let Some(r) = self.active.and_then(|id| self.page.film_rect(&self.hits, id)) {
                f.tab.borrow_mut().drag_field(x - r.x, y - r.y);
            }
            return;
        }
        if self.writing_here() {
            let (w, h) = self.view();
            let host = self.mark.and_then(|m| self.page.dom.by_key(m.0.parent)).and_then(|n| self.page.writable(n));
            if let Some(s) = self.page.spot(&self.shelf, self.look(w, h), host, x as f32, y as f32).filter(|s| self.mark.is_none_or(|m| m.1 != *s)) {
                self.put_caret(s, true);
            }
            return;
        }
        let Some(n) = self.page.dom.focus else { return };
        let at = self.page.letter_at(&self.hits, n, x, y);
        if let Some(e) = &mut self.edit {
            if e.line.at != at {
                e.line.at = at;
                self.painted = None;
            }
        }
    }

    /// The word at the caret is chosen.
    pub fn pick_word(&mut self) {
        if let Some(f) = self.active_frame() {
            return f.tab.borrow_mut().pick_word();
        }
        if let Some(e) = &mut self.edit {
            let i = e.line.at;
            e.line.word_at(i);
        } else if self.mark.is_some() {
            self.call("__page.word()");
            self.next = 0;
        }
    }

    fn focus(&mut self, n: NodeId) {
        let d = &self.page.dom;
        self.edit = Some(Edit { key: d.node(n).key, line: Line::new(&field_text(d, n)), area: d.tag(n) == "textarea" });
        let old = self.page.dom.focus.replace(n);
        old.into_iter().chain([n]).for_each(|n| self.page.touch(n));
        self.painted = None;
    }

    pub fn blur(&mut self) {
        if self.edit.take().is_some() {
            self.call("__page.blur()");
            self.next = 0;
        }
        if let Some(n) = self.page.dom.focus.take() {
            self.page.touch(n);
            self.painted = None;
        }
    }

    /// The field typed in is still there, with what the page made of it.
    fn sync(&mut self) {
        let Some(e) = &mut self.edit else { return };
        match self.page.dom.by_key(e.key) {
            Some(n) => {
                self.page.dom.focus = Some(n);
                e.line.sync(&field_text(&self.page.dom, n));
            }
            None => {
                self.edit = None;
                self.page.dom.focus = None;
            }
        }
    }

    /// The scripts may have given the keyboard to another field.
    fn follow_focus(&mut self) {
        let key: u32 = self.call("__page.focused()").and_then(|k| k.parse().ok()).unwrap_or(0);
        if self.edit.as_ref().map_or(0, |e| e.key) == key {
            return;
        }
        match self.page.dom.by_key(key).filter(|n| is_text_field(&self.page.dom, *n)) {
            Some(n) => self.focus(n),
            None => {
                self.edit = None;
                if let Some(n) = self.page.dom.focus.take() {
                    self.page.touch(n);
                    self.painted = None;
                }
            }
        }
    }

    /// The choices of the `select` at a point: `(its number, choices, the
    /// chosen one)`.
    pub fn choices(&self, n: NodeId) -> Option<(u32, Vec<(String, String)>, usize)> {
        let d = &self.page.dom;
        let s = self.up(n, |d, x| d.tag(x) == "select").filter(|s| self.reader.is_none() && !d.has(*s, "disabled"))?;
        let (mut all, mut at) = (Vec::new(), 0);
        d.gather(s, &mut |d, o| {
            if d.tag(o) == "option" {
                let text = d.text(o).trim().to_string();
                if d.has(o, "selected") {
                    at = all.len();
                }
                all.push((d.get(o, "value").map_or_else(|| text.clone(), String::from), text));
            }
        });
        Some((d.node(s).key, all, at))
    }

    pub fn choose(&mut self, key: u32, value: &str, net: &mut Net, store: &Store) {
        if let Some(f) = self.asks_in.take().and_then(|id| self.frames.get(&id)).cloned() {
            return f.tab.borrow_mut().choose(key, value, net, store);
        }
        self.call(&format!("__page.values([[{key},{}]],[])", quote(value)));
        self.settle(net, store);
    }

    /// A click.
    pub fn press(&mut self, x: i32, y: i32, apart: bool, net: &mut Net, store: &Store) {
        self.jumps = 0;
        if let Some((_, f, x, y)) = self.frame_at(x, y) {
            self.call("__page.framePressed()");
            return f.tab.borrow_mut().press(x, y, apart, net, store);
        }
        let Some((n, _)) = self.node_at(x, y) else { return };
        if self.reader.is_some() {
            if let Some(l) = self.link(n) {
                if apart { self.acts.push(Act::Open(l)) } else { self.go(&l, How::Visit, net, store) }
            }
            return;
        }
        let d = &self.page.dom;
        if d.tag(n) == "input" && d.get(n, "type") == Some("range") {
            if let Some(h) = Page::hit(&self.hits, x, y) {
                let num = |a: &str, v: f32| d.get(n, a).and_then(|s| s.parse().ok()).unwrap_or(v);
                let (least, most, step) = (num("min", 0.0), num("max", 100.0), num("step", 1.0).max(0.0001));
                let t = ((x - h.rect.x - 7) as f32 / (h.rect.w - 14).max(1) as f32).clamp(0.0, 1.0);
                let v = least + justpage::value::floor(t * (most - least) / step + 0.5) * step;
                let key = self.key_of(n);
                return self.choose(key, &format!("{v}"), net, store);
            }
        }
        let key = self.key_of(n);
        self.film_press(n, x, y);
        if key != 0 {
            self.call(&format!("__page.press({key},{x},{y},{apart})"));
            self.settle(net, store);
            self.follow_focus();
        }
    }

    // ------------------------------------------------------------- the keys

    fn caret_moved(&mut self) {
        if let (Some(e), Some(n)) = (&self.edit, self.page.dom.focus) {
            self.page.follow(n, e.line.at);
            self.painted = None;
        }
    }

    fn typed(&mut self, net: &mut Net, store: &Store) {
        let Some(e) = &self.edit else { return };
        let code = format!("__page.values([[{},{}]],[])", e.key, quote(&e.line.string()));
        self.call(&code);
        self.settle(net, store);
        self.caret_moved();
    }

    /// A key for the page. False when it has no use for it.
    pub fn key(&mut self, k: &KeyEvent, net: &mut Net, store: &Store) -> bool {
        self.jumps = 0;
        if self.reader.is_some() {
            return false;
        }
        if let Some(f) = self.active_frame() {
            return f.tab.borrow_mut().key(k, net, store);
        }
        let (name, code) = names(k);
        let plain = matches!(k.key, Key::Up | Key::Down | Key::Escape | Key::Tab | Key::PageUp | Key::PageDown);
        if self.edit.is_none() || plain {
            if name.is_empty() || self.js.is_none() {
                return false;
            }
            let on = self.call(&format!("__page.key({},{},{{ctrlKey:{},altKey:{},shiftKey:{}}})", quote(&name), quote(&code), k.ctrl, k.alt, k.shift));
            self.settle(net, store);
            self.follow_focus();
            if on.as_deref() == Some("false") {
                self.column = None;
                return true;
            }
            if self.writing_here() {
                match k.key {
                    Key::Up | Key::Down | Key::Home | Key::End if self.move_caret(k) => {
                        if matches!(k.key, Key::Home | Key::End) {
                            self.column = None;
                        }
                        self.settle(net, store);
                        return true;
                    }
                    Key::Char('v' | 'V') if k.ctrl => {
                        if let Ok(s) = justrt::process::paste() {
                            self.call(&format!("__page.paste({})", quote(&s)));
                            self.settle(net, store);
                        }
                        return true;
                    }
                    Key::Escape => return false,
                    _ => {}
                }
            }
        }
        let Some(e) = &mut self.edit else {
            return k.key == Key::Tab && self.next_field(k.shift);
        };
        match k.key {
            Key::Tab => return self.next_field(k.shift),
            Key::Escape => {
                self.blur();
                return true;
            }
            Key::Enter if !e.area || k.ctrl => {
                let code = format!("__page.submit({})", e.key);
                self.call(&code);
                self.settle(net, store);
                self.follow_focus();
                return true;
            }
            Key::Up | Key::Down if e.area => {
                if let Some(n) = self.page.dom.focus {
                    e.line.at = self.page.line_of(n, e.line.at, k.key == Key::Down);
                    if !k.shift {
                        e.line.from = e.line.at;
                    }
                    self.caret_moved();
                }
                return true;
            }
            _ => {}
        }
        match e.line.key(k, e.area) {
            Did::Nothing => false,
            Did::Moved => {
                self.caret_moved();
                true
            }
            Did::Typed => {
                self.typed(net, store);
                true
            }
        }
    }

    fn next_field(&mut self, back: bool) -> bool {
        let Some(root) = self.page.root() else { return false };
        let mut all = Vec::new();
        self.page.dom.gather(root, &mut |d, n| {
            if is_text_field(d, n) && !d.has(n, "disabled") {
                all.push(n);
            }
        });
        all.retain(|n| self.page.place_of(*n).is_some());
        let now = self.page.dom.focus.and_then(|f| all.iter().position(|n| *n == f));
        let to = match now {
            None if all.is_empty() => return false,
            None => 0,
            Some(i) if back => (i + all.len() - 1) % all.len(),
            Some(i) => (i + 1) % all.len(),
        };
        let n = all[to];
        self.focus(n);
        if let Some(e) = &mut self.edit {
            e.line.from = 0;
        }
        let key = self.page.dom.node(n).key;
        self.call(&format!("__page.press({key},0,0,false)"));
        self.next = 0;
        if let Some(p) = self.page.place_of(n) {
            let h = self.view().1 as f32;
            if p.1 < self.scroll.1 || p.1 + p.3 > self.scroll.1 + h {
                self.scroll.1 = (p.1 - h / 3.0).max(0.0);
                self.aim = self.scroll.1;
            }
        }
        true
    }

    // --------------------------------------------------------------- the rest

    pub fn toggle_reader(&mut self) {
        if self.reader.take().is_none() {
            let made = self.page.root().and_then(|r| pages::reader(&self.page.dom, r, &self.page.base, &self.title));
            let Some(v) = made else {
                self.acts.push(Act::Say(String::from("In questa pagina non c'è un testo da leggere.")));
                return;
            };
            let mut p = crate::blank_page();
            p.load(&v, &self.url);
            self.reader = Some(p);
        }
        self.scroll = (0.0, 0.0);
        self.aim = 0.0;
        self.chosen = None;
        self.painted = None;
    }

    pub fn find(&mut self, text: &str, h: i32, on: isize) -> (usize, usize) {
        let shelf = core::mem::take(&mut self.shelf);
        let from = self.scroll.1;
        let page = self.shown();
        let new = text.to_lowercase();
        let changed = page.needle != new;
        page.needle = new;
        let all = page.seek(&shelf);
        self.shelf = shelf;
        self.painted = None;
        if all.is_empty() {
            return (0, 0);
        }
        let middle = h as f32 / 3.0;
        let here = from + middle;
        let i = if changed {
            all.iter().position(|y| *y >= from).unwrap_or(0)
        } else if on > 0 {
            all.iter().position(|y| *y > here + 1.0).unwrap_or(0)
        } else if on < 0 {
            all.iter().rposition(|y| *y < here - 1.0).unwrap_or(all.len() - 1)
        } else {
            all.iter().position(|y| *y >= here - 1.0).unwrap_or(0)
        };
        self.scroll.1 = (all[i] - middle).max(0.0);
        self.aim = self.scroll.1;
        self.scrolled = true;
        (i + 1, all.len())
    }

    /// Whether the page is one to write in the history, once.
    pub fn remember(&mut self) -> bool {
        self.phase == Phase::Live && !core::mem::replace(&mut self.seen, true)
    }

    pub fn copied(&self) -> Option<String> {
        let c = self.chosen?;
        Some(self.reader.as_ref().unwrap_or(&self.page).copy(&self.shelf, c)).filter(|t| !t.is_empty())
    }

    pub fn icon(&self, size: i32) -> Option<Rc<Canvas>> {
        if self.icon.is_empty() { None } else { self.shelf.get(&self.icon, size, size) }
    }

    /// The tab goes to the back: what can be made again is let go.
    pub fn rest_back(&mut self) {
        self.canvas = None;
        self.painted = None;
        for f in self.frames.values() {
            f.rest_back();
        }
    }
}

/// A key's name and place, as scripts know them.
fn names(k: &KeyEvent) -> (String, String) {
    let same = |s: &str| (String::from(s), String::from(s));
    match k.key {
        Key::Char(' ') => (String::from(" "), String::from("Space")),
        Key::Char(c) if c.is_ascii_alphabetic() => (c.to_string(), format!("Key{}", c.to_ascii_uppercase())),
        Key::Char(c) if c.is_ascii_digit() => (c.to_string(), format!("Digit{c}")),
        Key::Char(c) => (c.to_string(), String::new()),
        Key::Enter => same("Enter"),
        Key::Backspace => same("Backspace"),
        Key::Delete => same("Delete"),
        Key::Tab => same("Tab"),
        Key::Escape => same("Escape"),
        Key::Up => same("ArrowUp"),
        Key::Down => same("ArrowDown"),
        Key::Left => same("ArrowLeft"),
        Key::Right => same("ArrowRight"),
        Key::Home => same("Home"),
        Key::End => same("End"),
        Key::PageUp => same("PageUp"),
        Key::PageDown => same("PageDown"),
        _ => (String::new(), String::new()),
    }
}

/// The page, for a script that asks how it looks in the middle of its work.
struct Near<'a> {
    page: &'a mut Page,
    shelf: &'a mut Shelf,
    boards: &'a mut Boards,
    url: &'a str,
    origin: &'a str,
    look: Look,
    changed: bool,
    /// Timers of the page ran after it was last asked what it did.
    woken: bool,
    places: Option<Vec<(u32, f32, f32, f32, f32)>>,
    hits: Option<Vec<Hit>>,
}

impl Near<'_> {
    fn asked(&mut self, what: u32, said: &str, data: &[u8]) -> Option<Vec<u8>> {
        match what {
            24 => {
                self.woken = true;
                None
            }
            4..=9 | 22 | 23 => self.look(what, said).map(String::into_bytes),
            10 => net::wait(said, self.url, self.origin),
            11 | 12 => net::data(what, said, self.origin),
            13..=21 => self.drawn(what, said, data),
            _ => crate::ask::host(what, said, data),
        }
    }

    /// The page's own drawings, `board.rs`.
    fn drawn(&mut self, what: u32, said: &str, data: &[u8]) -> Option<Vec<u8>> {
        let mut words = said.split(' ');
        let mut num = || words.next().and_then(|w| w.parse::<i64>().ok()).unwrap_or(0);
        match what {
            13 => self.boards.run(said, &self.page.meter(), self.shelf),
            14 => {
                let (id, x, y, w) = (num() as u32, num() as i32, num() as i32, num() as i32);
                let part = Rect::new(num() as i32, num() as i32, num() as i32, num() as i32);
                self.boards.write(id, (x, y), w, part, data);
            }
            15 => {
                let id = num() as u32;
                return self.boards.read(id, Rect::new(num() as i32, num() as i32, num() as i32, num() as i32));
            }
            16 => {
                let (font, text) = said.split_once('\n')?;
                return Some(self.boards.measure(font, text, &self.page.meter()).into_bytes());
            }
            17 => return justpage::value::color(said).map(|c| c.to_string().into_bytes()),
            18 => {
                let id = num() as u32;
                let (kind, quality) = (words.next()?, words.next()?.parse().unwrap_or(-1.0));
                return self.boards.file(id, kind, quality);
            }
            19 => return self.boards.inside(said)?.then(|| alloc::vec![1]),
            20 => {
                let c = if justimage::svg::sniff(data) { justimage::svg::decode(data) } else { justimage::decode(data) }?;
                self.boards.put(num() as u32, &c)?;
                return Some(format!("{} {}", c.pixel_width(), c.pixel_height()).into_bytes());
            }
            _ => {
                self.shelf.put(said, data);
                let (w, h) = self.shelf.size(said)?;
                return Some(format!("{w} {h}").into_bytes());
            }
        }
        None
    }

    fn look(&mut self, what: u32, said: &str) -> Option<String> {
        if what == 4 {
            // What changed since.
            let v = justjson::parse(said)?;
            if !v.get("dom").is_null() {
                self.page.load(v.get("dom"), self.url);
            } else {
                self.page.patch(v.get("patch"));
            }
            self.changed = true;
            return Some(String::new());
        }
        self.page.root()?;
        let a = self.look.area;
        if self.page.refresh(a.w as f32, a.h as f32, !justkit::color::light(), self.shelf) {
            // It is to be painted anew, and its scripts told.
            self.changed = true;
            (self.places, self.hits) = (None, None);
        }
        let mut words = said.splitn(3, ' ');
        let mut num = || words.next().and_then(|w| w.parse::<f32>().ok()).unwrap_or(0.0);
        Some(match what {
            // Where an element is.
            5 => {
                let key = num() as u32;
                let page = &*self.page;
                let all = self.places.get_or_insert_with(|| page.places(self.look.scroll));
                all.binary_search_by_key(&key, |p| p.0).map_or_else(|_| String::new(), |i| format!("{:.2},{:.2},{:.2},{:.2}", all[i].1, all[i].2, all[i].3, all[i].4))
            }
            6 => {
                let (key, part) = (num() as u32, num() as u8);
                self.page.says(key, part, words.next()?)?
            }
            7 => {
                let key = num() as u32;
                let v = self.page.inside(key)?;
                format!("{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{}", v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], self.page.holder(key).unwrap_or(0))
            }
            // A script scrolls the page, or an element of it.
            22 => {
                let (key, x, y) = (num() as u32, num(), num());
                if key == 0 {
                    self.look.scroll = (x, y);
                } else {
                    self.page.scrolls.insert(key, (x, y));
                    self.changed = true;
                }
                (self.places, self.hits) = (None, None);
                String::new()
            }
            // What is seen of some elements: "root 8 numbers|keys".
            23 => {
                let (how, keys) = said.split_once('|')?;
                let v: Vec<f32> = how.split(' ').map(|w| w.parse().unwrap_or(0.0)).collect();
                let more = core::array::from_fn(|i| (v.get(1 + 2 * i).copied().unwrap_or(0.0), v.get(2 + 2 * i).copied().unwrap_or(0.0)));
                let keys: Vec<u32> = keys.split(' ').filter_map(|k| k.parse().ok()).collect();
                let page = &*self.page;
                let all = self.places.get_or_insert_with(|| page.places(self.look.scroll));
                let mut out = String::new();
                for one in page.seen_of(all, self.look.scroll, v[0] as u32, more, &keys) {
                    if let Some((r, part)) = one {
                        for x in r.iter().chain(part.iter().flatten()) {
                            out.push_str(&format!("{x:.2} "));
                        }
                    }
                    out.push('|');
                }
                out
            }
            8 => {
                let (x, y) = (num() as i32, num() as i32);
                let (page, shelf, look) = (&*self.page, &*self.shelf, self.look);
                let hits = self.hits.get_or_insert_with(|| page.hits(shelf, look));
                let mut keys: Vec<String> = Vec::new();
                for h in hits.iter().rev().filter(|h| h.rect.contains(x, y)) {
                    let k = format!("{}", page.dom.node(h.node).key);
                    if !keys.contains(&k) {
                        keys.push(k);
                    }
                }
                keys.join(",")
            }
            _ => self.page.shown_text(num() as u32)?,
        })
    }
}
