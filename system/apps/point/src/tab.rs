//! A tab: the page in it, its scripts, and what both are waiting for.

use crate::film::Films;
use crate::line::{Did, Line};
use crate::net::{self, is_text, Ask, Done, Got, Net, Want};
use crate::pages::{self, OWN};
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
    origin: String,
    sources: BTreeMap<String, Source>,
    /// Requests of the scripts for a file that is coming already.
    waiting: Vec<(i64, String)>,
    asked: BTreeSet<String>,
    asked_count: usize,
    sessions: BTreeMap<String, String>,
    local: Option<String>,
    local_saved: u64,
    canvas: Option<Canvas>,
    /// What the canvas shows is right, for this scroll.
    painted: Option<(f32, f32)>,
    paint_ms: u64,
    places: bool,
    jumps: u8,
    /// Where to scroll once the page is tall enough.
    restore: Option<(f32, f32)>,
    fresh: bool,
    scrolled: bool,
    /// It is in the history.
    seen: bool,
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
            jumps: 0,
            restore: None,
            fresh: false,
            scrolled: false,
            seen: true,
        }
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
        let kind = got.header("content-type").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let place = got.header("content-disposition");
        let named = place.split(';').filter_map(|p| p.trim().strip_prefix("filename=")).map(|n| n.trim_matches('"').to_string()).next();
        let name = named.unwrap_or_else(|| file_name(&got.url));
        let text = kind.starts_with("text/") || kind.is_empty() || ["json", "xml", "javascript"].iter().any(|k| kind.contains(k));
        let from = if url.contains('#') && !got.url.contains('#') { format!("{}#{}", got.url, url.split_once('#').map_or("", |p| p.1)) } else { got.url.clone() };
        if place.trim_start().to_ascii_lowercase().starts_with("attachment") || !(text || kind.starts_with("image/")) {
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
        self.origin = String::from(net::origin(url));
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
        self.films.clear();
        self.wires.clear();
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
        let quiet = own || !store.javascript;
        let cookies = Value::Obj(net.jar.seen(url, net::now()).into_iter().map(|(k, v)| (String::from(k), Value::string(v))).collect());
        let session = self.sessions.get(&self.origin).map_or("{}", String::as_str);
        let local = if quiet { String::from("{}") } else { store.site(&self.origin) };
        let (w, h) = crate::view();
        let language = net.languages.split(',').next().unwrap_or("it");
        let code = format!(
            "__page.load({},{},{{view:{{width:{w},height:{h},dark:{}}},language:{},local:{local},session:{session},cookies:{cookies},quiet:{quiet}}})",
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
            if self.asked.insert(url.clone()) {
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
                let data = d.got.ok().filter(|g| g.status < 400).map_or_else(|| Rc::new(Vec::new()), |g| g.body);
                if self.shelf.put(&d.url, &data) {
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

    pub fn call(&mut self, code: &str) -> Option<String> {
        match self.js.as_mut()?.eval(code) {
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
        if self.own || !self.icon.is_empty() {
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
        let Some(v) = self.call(&format!("__page.{what}()")).and_then(|t| justjson::parse(&t)) else {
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
        if let Some(u) = v.get("url").as_str() {
            self.moved(u, v.get("at").as_i64().unwrap_or(0) as usize);
        }
        let mut changed = false;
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
            } else {
                self.wire(c, net);
            }
        }
        for c in v.get("films").as_array() {
            self.film(c);
        }
        if let Some(on) = v.get("full").as_bool() {
            self.full = on;
            self.painted = None;
        }
        if v.get("places").as_bool() == Some(true) {
            self.places = true;
        }
        let s = v.get("scroll");
        if !s.is_null() {
            self.scroll_to(s);
        }
        let wait = v.get("next").as_f64().unwrap_or(0.0);
        // A page whose turns are slow gets fewer: the computer stays free.
        let took = now_ms() - start;
        self.next = if wait > 0.0 { now_ms() + (wait as u64).max(took * 2) } else { u64::MAX };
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
    pub fn draw(&mut self, w: i32, h: i32, scale: i32, caret: bool, net: &mut Net, store: &Store) -> Option<&Canvas> {
        let dark = !justkit::color::light();
        if self.phase == Phase::Styles && self.asked_count > 0 && self.canvas.is_some() && now_ms() < self.since + STYLES_MS {
            // The page before it stays, rather than one without its looks.
            return self.canvas.as_ref();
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
        if laid && self.places && self.reader.is_none() {
            self.measure(w, h, dark);
        }
        let page = self.reader.as_ref().unwrap_or(&self.page);
        let old = self.canvas.take().filter(|c| c.w == w && c.h == h && c.scale() == scale);
        let whole = old.is_none() || laid || self.painted.is_none();
        let mut c = old.unwrap_or_else(|| Canvas::new_at(w, h, 0xFFFF_FFFF, scale));
        let caret = self.edit.as_ref().filter(|_| caret).map(|e| (e.line.at, e.line.from));
        let look = Look { area: Rect::new(0, 0, w, h), scroll: self.scroll, caret, chosen: self.chosen };
        if !whole && self.painted.is_some_and(|from| page.paint_scrolled(&mut c, &self.shelf, look, from)) {
            self.hits_old = true;
        } else {
            self.hits = page.paint(&mut c, &self.shelf, look);
            self.hits_old = false;
            self.paint_ms = now_ms() - start;
        }
        self.painted = Some(self.scroll);
        self.canvas = Some(c);
        self.typefaces(net, store);
        self.pictures(net, store);
        self.canvas.as_ref()
    }

    /// Paints the films again and nothing else: where they are, and the
    /// canvas of the page.
    pub fn draw_films(&mut self) -> Option<(Vec<Rect>, &Canvas)> {
        if self.reader.is_some() || self.hits_old {
            return None;
        }
        let at = self.films.take_dirty(&self.page, &self.hits);
        let c = self.canvas.as_mut()?;
        let look = Look { area: Rect::new(0, 0, c.w, c.h), scroll: self.scroll, caret: None, chosen: self.chosen };
        let old = c.clip();
        for r in &at {
            c.set_clip(*r);
            self.page.paint(c, &self.shelf, look);
        }
        c.set_clip(old);
        Some((at, c))
    }

    /// How long the page takes to paint: a slow one does not glide.
    pub fn slow(&self) -> bool {
        self.paint_ms > 45
    }

    /// Tells the scripts where everything is.
    fn measure(&mut self, w: i32, h: i32, dark: bool) {
        let mut code = String::from("__page.boxes({");
        for (k, x, y, bw, bh) in self.page.places() {
            code.push_str(&format!("{k}:[{x:.1},{y:.1},{bw:.1},{bh:.1}],"));
        }
        code.push_str(&format!("}},{{width:{w},height:{h},scroll:{},dark:{dark}}})", self.scroll.1));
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
            self.restore = Some((x, y));
        } else if !s.at(3).is_null() {
            self.page.scrolls.insert(id, (x, y));
        } else {
            let (w, h) = crate::view();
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
        let Some((n, _)) = self.node_at(x, y).filter(|_| self.reader.is_none()) else { return false };
        if !is_text_field(&self.page.dom, n) || self.page.dom.has(n, "disabled") {
            return false;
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
        let Some(n) = self.page.dom.focus else { return };
        let at = self.page.letter_at(&self.hits, n, x, y);
        if let Some(e) = &mut self.edit {
            if e.line.at != at {
                e.line.at = at;
                self.painted = None;
            }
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
        self.call(&format!("__page.values([[{key},{}]],[])", quote(value)));
        self.settle(net, store);
    }

    /// A click.
    pub fn press(&mut self, x: i32, y: i32, apart: bool, net: &mut Net, store: &Store) {
        self.jumps = 0;
        let Some((n, _)) = self.node_at(x, y) else { return };
        if self.reader.is_some() {
            if let Some(l) = self.link(n) {
                if apart { self.acts.push(Act::Open(l)) } else { self.go(&l, How::Visit, net, store) }
            }
            return;
        }
        let d = &self.page.dom;
        if let Some(f) = self.up(n, |d, x| d.tag(x) == "iframe") {
            if let Some(s) = d.get(f, "src").filter(|s| !s.is_empty()) {
                self.acts.push(Act::Open(absolute(&self.page.base, s)));
                return;
            }
        }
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
                return true;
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
            let h = crate::view().1 as f32;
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
