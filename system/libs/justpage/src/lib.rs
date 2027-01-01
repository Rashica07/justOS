//! Web pages for justOS: the document as the page's scripts leave it,
//! stylesheets, layout and painting. No network and no scripts here: the
//! program that shows the page brings the files and runs the code.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub(crate) mod clip;
pub mod board;
pub mod caret;
pub mod css;
mod inline;
mod layout;
mod paint;
pub mod motion;
pub mod player;
mod says;
pub mod shelf;
pub mod style;
pub mod text;
pub mod value;

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use css::{Atom, Atoms, Decl, Env, Match, Part, Sheets};
use justgfx::{Canvas, Fonts};
use justjson::Value;
use layout::Boxes;
pub use paint::{Hit, Look, field_text};
use style::{Ctx, Prop, Style};
use text::Meter;

pub type NodeId = usize;

/// The pictures of a page, by address.
pub trait Pictures {
    /// How large it is; `None` until it is there.
    fn size(&self, name: &str) -> Option<(f32, f32)>;
    /// Whether it is there, without asking for it: false for one that could
    /// not be had, `None` while nobody knows.
    fn state(&self, _name: &str) -> Option<bool> {
        None
    }
    /// The picture, for a place `w` by `h`.
    fn get(&self, name: &str, w: i32, h: i32) -> Option<Rc<Canvas>>;
    /// The film that plays in the element with this key.
    fn film(&self, _key: u32) -> Option<&dyn player::Film> {
        None
    }
}

#[derive(Default)]
pub struct Node {
    /// 0 for text.
    pub tag: Atom,
    pub id: Atom,
    pub classes: Vec<Atom>,
    pub attrs: Vec<(Atom, String)>,
    pub kids: Vec<NodeId>,
    pub parent: Option<NodeId>,
    pub text: String,
    /// The page's own number for it.
    pub key: u32,
    /// The tag of the shadow root it is in.
    pub scope: Atom,
    pub shadow: bool,
    at: usize,
    pub(crate) looks: Option<Looks>,
    /// How large it is inside, for a container.
    pub(crate) room: Option<(f32, f32)>,
    /// The `:has()` that held when it was styled.
    asked: u32,
}

impl Node {
    pub fn attr(&self, name: Atom) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }
}

/// The styles of an element and of what CSS adds to it.
#[derive(Clone)]
pub(crate) struct Looks {
    pub own: Rc<Style>,
    pub before: Option<Rc<Style>>,
    pub after: Option<Rc<Style>>,
    pub marker: Option<Rc<Style>>,
    pub placeholder: Option<u32>,
}

/// The document.
#[derive(Default)]
pub struct Dom {
    nodes: Vec<Node>,
    free: Vec<NodeId>,
    keys: BTreeMap<u32, NodeId>,
    pub atoms: Atoms,
    pub hover: Vec<NodeId>,
    pub pressed: bool,
    pub focus: Option<NodeId>,
}

impl Dom {
    pub fn node(&self, n: NodeId) -> &Node {
        &self.nodes[n]
    }

    pub fn parent(&self, n: NodeId) -> Option<NodeId> {
        self.nodes[n].parent
    }

    pub fn tag(&self, n: NodeId) -> &str {
        self.atoms.name(self.nodes[n].tag)
    }

    pub fn get(&self, n: NodeId, name: &str) -> Option<&str> {
        match self.atoms.find(name) {
            0 => None,
            a => self.nodes[n].attr(a),
        }
    }

    pub fn has(&self, n: NodeId, name: &str) -> bool {
        self.get(n, name).is_some()
    }

    pub fn by_key(&self, key: u32) -> Option<NodeId> {
        self.keys.get(&key).copied()
    }

    /// The element before `n` among its siblings.
    pub fn before(&self, n: NodeId) -> Option<NodeId> {
        let node = &self.nodes[n];
        let kids = &self.nodes[node.parent?].kids;
        kids[..node.at.min(kids.len())].iter().rev().copied().find(|&k| self.nodes[k].tag != 0)
    }

    pub fn after(&self, n: NodeId) -> Option<NodeId> {
        let node = &self.nodes[n];
        let kids = &self.nodes[node.parent?].kids;
        kids.get(node.at + 1..)?.iter().copied().find(|&k| self.nodes[k].tag != 0)
    }

    pub fn set(&mut self, n: NodeId, name: &str, value: Option<&str>) {
        let a = self.atoms.of(name);
        match name {
            "id" => self.nodes[n].id = value.map_or(0, |v| self.atoms.of(v)),
            "class" => self.nodes[n].classes = value.unwrap_or("").split_ascii_whitespace().map(|c| self.atoms.of(c)).collect(),
            _ => {}
        }
        let node = &mut self.nodes[n];
        match value {
            None => node.attrs.retain(|(k, _)| *k != a),
            Some(v) => match node.attrs.iter_mut().find(|(k, _)| *k == a) {
                Some(x) => x.1 = String::from(v),
                None => node.attrs.push((a, String::from(v))),
            },
        }
    }

    /// All the text in `n`.
    pub fn text(&self, n: NodeId) -> String {
        let mut out = String::new();
        self.gather(n, &mut |d, k| out.push_str(&d.nodes[k].text));
        out
    }

    /// Calls `f` for `n` and everything in it, in order.
    pub fn gather(&self, n: NodeId, f: &mut dyn FnMut(&Dom, NodeId)) {
        f(self, n);
        for &k in &self.nodes[n].kids {
            self.gather(k, f);
        }
    }

    fn add(&mut self, node: Node) -> NodeId {
        match self.free.pop() {
            Some(i) => {
                self.nodes[i] = node;
                i
            }
            None => {
                self.nodes.push(node);
                self.nodes.len() - 1
            }
        }
    }

    fn drop_tree(&mut self, n: NodeId) {
        let node = core::mem::take(&mut self.nodes[n]);
        if self.keys.get(&node.key) == Some(&n) {
            self.keys.remove(&node.key);
        }
        for k in node.kids {
            self.drop_tree(k);
        }
        self.hover.retain(|h| *h != n);
        if self.focus == Some(n) {
            self.focus = None;
        }
        self.free.push(n);
    }

    /// Takes what `v` keeps out of where it is, not to be dropped with it.
    fn keep(&mut self, v: &Value) {
        for k in v.at(2).as_array() {
            match k.as_i64().and_then(|k| self.by_key(k as u32)) {
                Some(n) => {
                    if let Some(p) = self.nodes[n].parent {
                        self.nodes[p].kids.retain(|k| *k != n);
                    }
                }
                None => self.keep(k),
            }
        }
    }

    /// Builds what `[tag, attributes, children, key]` or a string describe;
    /// a number among the children is an element that stays as it is.
    fn build(&mut self, v: &Value, parent: Option<NodeId>, at: usize, scope: Atom, deep: u32) -> NodeId {
        // One the page has kept, by its key.
        if let Some(k) = v.as_i64().and_then(|k| self.by_key(k as u32)) {
            (self.nodes[k].parent, self.nodes[k].at) = (parent, at);
            return k;
        }
        let Value::Arr(parts) = v else {
            return self.add(Node { text: String::from(v.str()), parent, at, scope, ..Node::default() });
        };
        let tag = self.atoms.of(v.at(0).str());
        let mut node = Node { tag, parent, at, scope, key: v.at(3).as_i64().unwrap_or(0) as u32, ..Node::default() };
        if let Value::Obj(attrs) = v.at(1) {
            for (k, val) in attrs {
                match k.as_str() {
                    "id" => node.id = self.atoms.of(val.str()),
                    "class" => node.classes = val.str().split_ascii_whitespace().map(|c| self.atoms.of(c)).collect(),
                    "data-shadow" => node.shadow = true,
                    _ => {}
                }
                node.attrs.push((self.atoms.of(k), String::from(val.str())));
            }
        }
        // What a slot shows belongs to the page around the shadow root.
        let inner = if node.shadow {
            tag
        } else if scope != 0 && self.atoms.name(tag) == "slot" {
            let mut up = parent;
            while let Some(p) = up.filter(|p| !self.nodes[*p].shadow || self.nodes[*p].tag != scope) {
                up = self.nodes[p].parent;
            }
            up.map_or(0, |p| self.nodes[p].scope)
        } else {
            scope
        };
        let key = node.key;
        let n = self.add(node);
        if key != 0 {
            self.keys.insert(key, n);
        }
        if deep < 600 {
            if let Some(Value::Arr(list)) = parts.get(2) {
                let kids = list.iter().enumerate().map(|(i, k)| self.build(k, Some(n), i, inner, deep + 1)).collect();
                self.nodes[n].kids = kids;
            }
        }
        n
    }
}

/// `link` as an absolute address, from a page at `base`.
pub fn absolute(base: &str, link: &str) -> String {
    let link = link.trim();
    let scheme = link.find(':').is_some_and(|i| i > 0 && link[..i].bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) && link.as_bytes()[0].is_ascii_alphabetic());
    if scheme {
        return String::from(link);
    }
    let from = base.find("://").map_or(0, |i| i + 3);
    let host_end = base[from..].find(['/', '?', '#']).map_or(base.len(), |i| from + i);
    if let Some(rest) = link.strip_prefix("//") {
        return format!("{}//{rest}", &base[..from.saturating_sub(2)]);
    }
    let bare = |s: &str| String::from(&s[..s.find(['?', '#']).unwrap_or(s.len())]);
    if link.is_empty() {
        return String::from(base.split('#').next().unwrap_or(base));
    }
    if link.starts_with('#') {
        return format!("{}{link}", base.split('#').next().unwrap_or(base));
    }
    if link.starts_with('?') {
        return format!("{}{link}", bare(base));
    }
    let (path, tail) = link.split_at(link.find(['?', '#']).unwrap_or(link.len()));
    let mut parts: Vec<&str> = Vec::new();
    let whole;
    if path.starts_with('/') {
        whole = String::from(path);
    } else {
        let old = bare(&base[host_end..]);
        whole = format!("{}/{path}", old.rsplit_once('/').map_or("", |(a, _)| a));
    }
    let last = whole.rsplit('/').next().unwrap_or("");
    for p in whole.split('/').skip(1) {
        match p {
            "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let mut out = format!("{}/{}", &base[..host_end], parts.join("/"));
    if matches!(last, "." | "..") && !out.ends_with('/') {
        out.push('/');
    }
    out.push_str(tail);
    out
}

/// A stylesheet with the addresses in it made absolute.
fn rebased(css: &str, base: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("url(") {
        out.push_str(&rest[..i + 4]);
        rest = &rest[i + 4..];
        let quote = rest.trim_start().chars().next().filter(|c| *c == '"' || *c == '\'');
        let end = match quote {
            Some(q) => {
                let open = rest.find(q).unwrap_or(0) + 1;
                rest[open..].find(q).map(|e| (open, open + e))
            }
            None => rest.find(')').map(|e| (0, e)),
        };
        let Some((a, b)) = end else { break };
        let link = rest[a..b].trim();
        out.push('"');
        if link.starts_with("data:") || link.starts_with('#') {
            out.push_str(&if quote.is_none() { link.replace('"', "%22") } else { link.replace('"', "\\\"") });
        } else {
            out.push_str(&absolute(base, link).replace('"', "%22"));
        }
        out.push('"');
        rest = if quote.is_some() { rest[b + 1..].trim_start() } else { &rest[b..] };
    }
    out.push_str(rest);
    out
}

/// A page that is shown.
pub struct Page {
    pub dom: Dom,
    root: Option<NodeId>,
    /// Its address, or what `<base>` says.
    pub base: String,
    pub env: Env,
    /// The zoom it was laid out for.
    zoomed: f32,
    /// Stylesheets the program brought: empty when they could not be had.
    files: BTreeMap<String, String>,
    /// CSS of the program's own: what it hides.
    pub extra: String,
    sheets: Sheets,
    /// What `sheets` was read from; nothing when that is no longer so.
    sheets_of: Option<Vec<Source>>,
    styled: bool,
    boxed: bool,
    pub(crate) boxes: Boxes,
    pub(crate) meter: Meter,
    /// How far the insides of elements that scroll are.
    pub scrolls: BTreeMap<u32, (f32, f32)>,
    /// What is looked for in the page, in small letters: shown marked.
    pub needle: String,
    /// What stayed in place on the screen when the page was last painted.
    pub(crate) stuck: core::cell::RefCell<Vec<justgfx::Rect>>,
    /// How tall the page is.
    pub height: f32,
    pub width: f32,
    motions: motion::Motions,
    /// Styles just left.
    worn: Vec<Rc<Style>>,
    /// Where what may move was last painted.
    pub(crate) spots: core::cell::RefCell<BTreeMap<usize, paint::Spot>>,
}

/// A stylesheet of the page: its address, or its text; the media it is for,
/// and the tag of the element whose shadow root has it.
type Source = (Option<String>, String, String, Atom);

/// What came of reading the stylesheets again.
enum Read {
    Same,
    /// Only rules for the shadow roots of these tags.
    More(Vec<Atom>),
    New,
}

impl Page {
    pub fn new(fonts: Option<&'static Fonts>) -> Page {
        Page {
            dom: Dom::default(),
            root: None,
            base: String::new(),
            env: Env { w: 1000.0, h: 700.0, dark: false, zoom: 1.0 },
            zoomed: 1.0,
            files: BTreeMap::new(),
            extra: String::new(),
            sheets: Sheets::default(),
            sheets_of: None,
            styled: false,
            boxed: false,
            boxes: Boxes::default(),
            meter: Meter::new(fonts),
            scrolls: BTreeMap::new(),
            needle: String::new(),
            stuck: Default::default(),
            height: 0.0,
            width: 0.0,
            motions: Default::default(),
            worn: Vec::new(),
            spots: Default::default(),
        }
    }

    /// How wide text is on this page, and with which typefaces.
    pub fn meter(&self) -> &Meter {
        &self.meter
    }

    /// Shows another document, as the page's scripts describe it.
    pub fn load(&mut self, document: &Value, url: &str) {
        let focus = self.dom.focus.map(|f| self.dom.node(f).key);
        let atoms = core::mem::take(&mut self.dom.atoms);
        self.dom = Dom { atoms, ..Dom::default() };
        self.root = None;
        for v in document.as_array() {
            if matches!(v, Value::Arr(_)) {
                self.root = Some(self.dom.build(v, None, 0, 0, 0));
                break;
            }
        }
        self.dom.focus = focus.and_then(|k| self.dom.by_key(k));
        self.base = String::from(url);
        if let Some(b) = self.find("base").and_then(|b| self.dom.get(b, "href")) {
            self.base = absolute(url, b);
        }
        self.styled = false;
        self.boxed = false;
    }

    /// Puts new pieces in place of old ones: `[[key, node], …]`, or gives an
    /// element new attributes (null: takes one away): `[key, 0, {…}]`.
    pub fn patch(&mut self, pieces: &Value) {
        let mut around: Vec<NodeId> = Vec::new();
        let mut tops: Vec<NodeId> = Vec::new();
        let mut sheets = false;
        for p in pieces.as_array() {
            if let Value::Obj(attrs) = p.at(2) {
                let Some(n) = p.at(0).as_i64().and_then(|k| self.dom.by_key(k as u32)) else { continue };
                for (k, v) in attrs {
                    self.dom.set(n, k, (!v.is_null()).then(|| v.str()));
                }
                let top = self.dom.node(n).parent.unwrap_or(n);
                if !around.contains(&top) {
                    around.push(top);
                }
                continue;
            }
            let Some(old) = p.at(0).as_i64().and_then(|k| self.dom.by_key(k as u32)) else { continue };
            let (parent, at, scope) = {
                let n = self.dom.node(old);
                (n.parent, n.at, n.scope)
            };
            let focus = self.dom.focus.map(|f| self.dom.node(f).key);
            self.dom.keep(p.at(1));
            sheets |= self.holds_sheets(old);
            self.dom.drop_tree(old);
            let new = self.dom.build(p.at(1), parent, at, scope, 0);
            if self.dom.focus.is_none() {
                self.dom.focus = focus.and_then(|k| self.dom.by_key(k));
            }
            match parent {
                Some(q) => self.dom.nodes[q].kids[at] = new,
                None => self.root = Some(new),
            }
            sheets |= self.holds_sheets(new);
            // What follows a piece may look different because of it.
            let top = parent.unwrap_or(new);
            if !tops.contains(&top) {
                tops.push(top);
            }
            self.boxed = false;
        }
        if self.styled && sheets {
            match self.read_sheets() {
                Read::Same => {}
                Read::More(tags) => {
                    let Some(root) = self.root else { return };
                    self.dom.gather(root, &mut |d, n| {
                        if d.node(n).shadow && tags.contains(&d.node(n).tag) && !tops.contains(&n) {
                            tops.push(n);
                        }
                    });
                }
                Read::New => self.styled = false,
            }
        }
        if self.styled && !tops.is_empty() {
            tops.retain(|n| self.dom.node(*n).tag != 0);
            tops = tops.into_iter().map(|n| self.reach(n)).collect();
            tops.sort_unstable();
            tops.dedup();
            let all = tops.clone();
            // Those in another of them come with it.
            tops.retain(|n| !core::iter::successors(self.dom.parent(*n), |k| self.dom.parent(*k)).any(|k| all.contains(&k)));
            for n in tops {
                self.restyle(n);
            }
        }
        if around.len() > 16 {
            around = self.root.into_iter().collect();
        }
        for n in around {
            // One replaced just now is styled anew already.
            if self.dom.node(n).tag != 0 {
                self.again(n);
            }
        }
    }

    fn holds_sheets(&self, n: NodeId) -> bool {
        let mut any = false;
        self.dom.gather(n, &mut |d, k| any |= matches!(d.tag(k), "style" | "link"));
        any
    }

    pub fn find(&self, tag: &str) -> Option<NodeId> {
        let a = self.dom.atoms.find(tag);
        let mut found = None;
        if let Some(r) = self.root.filter(|_| a != 0) {
            self.dom.gather(r, &mut |d, n| {
                if found.is_none() && d.node(n).tag == a {
                    found = Some(n);
                }
            });
        }
        found
    }

    // ------------------------------------------------------------- styles

    /// The stylesheets of the page: `(address or none, text, media, scope)`.
    fn sources(&self) -> Vec<Source> {
        let mut out = Vec::new();
        let Some(r) = self.root else { return out };
        let own = |s: &str| String::from(s);
        self.dom.gather(r, &mut |d, n| {
            let node = d.node(n);
            if node.tag == 0 {
                return;
            }
            let media = d.get(n, "media").unwrap_or("");
            // A scoped sheet names the tag of its host.
            let scope = d.get(n, "data-scope").map_or(node.scope, |t| d.atoms.find(t));
            match d.tag(n) {
                "style" if !d.has(n, "disabled") => out.push((None, d.text(n), own(media), scope)),
                "link" if !d.has(n, "disabled") => {
                    let rel = d.get(n, "rel").unwrap_or("").to_ascii_lowercase();
                    let sheet = rel.split_ascii_whitespace().any(|r| r == "stylesheet") && !rel.contains("alternate");
                    if let Some(h) = d.get(n, "href").filter(|h| sheet && !h.is_empty()) {
                        out.push((Some(absolute(&self.base, h)), String::new(), own(media), scope));
                    }
                }
                _ => {}
            }
        });
        out
    }

    /// Stylesheets the page needs and has not been given.
    pub fn wanted(&mut self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (url, text, media, _) in self.sources() {
            // One for paper is not worth waiting for.
            if !media.is_empty() && !css::media(&media, &self.env) {
                continue;
            }
            self.wants(url, &text, &self.base, 0, &mut out);
        }
        out
    }

    fn wants(&self, url: Option<String>, text: &str, base: &str, deep: u32, out: &mut Vec<String>) {
        if deep > 4 {
            return;
        }
        let (text, base) = match &url {
            Some(u) => match self.files.get(u) {
                Some(t) => (t.as_str(), u.as_str()),
                None => {
                    if !out.contains(u) {
                        out.push(u.clone());
                    }
                    return;
                }
            },
            None => (text, base),
        };
        if !text.contains("@import") {
            return;
        }
        let mut imports = Vec::new();
        Sheets::default().add(text, "", 0, &mut Atoms::default(), &mut imports);
        for (link, _) in imports {
            self.wants(Some(absolute(base, &link)), "", base, deep + 1, out);
        }
    }

    /// The stylesheet at `url` ("" when it can't be had).
    pub fn bring(&mut self, url: &str, css: &str) {
        self.files.insert(String::from(url), String::from(css));
        self.sheets_of = None;
        self.styled = false;
    }

    pub fn has_file(&self, url: &str) -> bool {
        self.files.contains_key(url)
    }

    fn read_sheet(&mut self, url: Option<&str>, text: &str, media: &str, scope: Atom, deep: u32, done: &mut BTreeSet<String>) {
        let (text, base) = match url {
            Some(u) => {
                if deep > 4 || !done.insert(format!("{deep}{u}")) {
                    return;
                }
                (self.files.get(u).cloned().unwrap_or_default(), String::from(u))
            }
            None => (String::from(text), self.base.clone()),
        };
        let text = rebased(&text, &base);
        if text.contains("@import") {
            let mut imports = Vec::new();
            Sheets::default().add(&text, "", 0, &mut Atoms::default(), &mut imports);
            for (link, m) in imports {
                self.read_sheet(Some(&absolute(&base, &link)), "", &m, scope, deep + 1, done);
            }
        }
        self.sheets.add(&text, media, scope, &mut self.dom.atoms, &mut Vec::new());
    }

    fn read_sheets(&mut self) -> Read {
        // Elements of a kind bring the same ones: each is read once.
        let mut sources: Vec<Source> = Vec::new();
        let mut seen: BTreeSet<Source> = BTreeSet::new();
        for s in self.sources() {
            if s.3 == 0 || seen.insert(s.clone()) {
                sources.push(s);
            }
        }
        sources.sort_by_key(|s| s.3);
        if let Some(had) = &self.sheets_of {
            if *had == sources {
                return Read::Same;
            }
            // New kinds of elements alone do not change how the others look;
            // the rules of those that are gone do no harm.
            let of = |list: &[Source], scope: Atom| list.iter().filter(|s| s.3 == scope).cloned().collect::<Vec<_>>();
            let mut more: Vec<Atom> = sources.iter().map(|s| s.3).filter(|s| *s != 0).collect();
            more.dedup();
            let same = of(had, 0) == of(&sources, 0) && more.iter().all(|s| matches!(of(had, *s), h if h.is_empty() || h == of(&sources, *s)));
            if same {
                more.retain(|s| !had.iter().any(|h| h.3 == *s));
                let new: Vec<Source> = sources.into_iter().filter(|s| more.contains(&s.3)).collect();
                if new.is_empty() {
                    return Read::Same;
                }
                let mut done = BTreeSet::new();
                for (u, t, m, s) in &new {
                    self.read_sheet(u.as_deref(), t, m, *s, 0, &mut done);
                }
                if self.sheets.typefaces.is_empty() {
                    if let Some(had) = &mut self.sheets_of {
                        had.extend(new);
                        had.sort_by_key(|s| s.3);
                    }
                    self.sheets.index(&self.env);
                    return if more.is_empty() { Read::Same } else { Read::More(more) };
                }
                self.sheets_of = None;
                return self.read_sheets();
            }
        }
        self.sheets_of = Some(sources.clone());
        self.sheets = Sheets::default();
        let extra = self.extra.clone();
        self.sheets.add(&extra, "", 0, &mut self.dom.atoms, &mut Vec::new());
        let mut done = BTreeSet::new();
        for (u, t, m, s) in sources {
            self.read_sheet(u.as_deref(), &t, &m, s, 0, &mut done);
        }
        self.sheets.index(&self.env);
        let web = core::mem::take(&mut self.sheets.typefaces);
        self.meter.typefaces(web);
        Read::New
    }

    /// The system's typefaces, better than the atlas.
    pub fn own_fonts(&mut self, own: Option<Rc<text::Own>>) {
        self.meter.own = own;
    }

    /// The typefaces text needed when it was last laid out, not here yet.
    pub fn wanted_fonts(&self) -> Vec<String> {
        self.meter.wanted()
    }

    /// Brings a typeface: nothing for one that could not be had.
    pub fn bring_font(&mut self, url: &str, data: &[u8]) {
        self.meter.put(url, data);
        self.boxed = false;
    }

    fn root_size(&self) -> f32 {
        self.root.and_then(|r| self.dom.node(r).looks.as_ref()).map_or(16.0, |l| l.own.size)
    }

    /// What to style anew when something changed in `n`: more than that when
    /// a `:has()` above it holds no more, or does now.
    fn reach(&self, n: NodeId) -> NodeId {
        if self.sheets.has {
            return self.root.unwrap_or(n);
        }
        if !self.sheets.asking() {
            return n;
        }
        let changed = |k: NodeId| self.dom.node(k).tag != 0 && self.dom.node(k).asked != self.sheets.asks(&self.dom, k);
        let (mut top, mut at) = (n, n);
        while let Some(p) = self.dom.parent(at) {
            if self.dom.node(p).kids.iter().any(|k| changed(*k)) {
                top = p;
            }
            at = p;
        }
        if changed(at) { at } else { top }
    }

    fn restyle(&mut self, n: NodeId) {
        let n = self.reach(n);
        let above = self.dom.parent(n).and_then(|p| self.dom.node(p).looks.as_ref().map(|l| l.own.clone()));
        let above = above.unwrap_or_else(|| Rc::new(Style { family: style::Family::Serif, size: 16.0 * self.env.zoom, ..Style::default() }));
        let mut found = Vec::new();
        self.style(n, &above, &mut found);
    }

    fn style(&mut self, n: NodeId, parent: &Rc<Style>, found: &mut Vec<Match>) {
        if self.dom.node(n).tag == 0 {
            return;
        }
        let looks = self.looks(n, parent, found);
        let own = looks.own.clone();
        self.dom.nodes[n].looks = Some(looks);
        if self.sheets.asking() {
            self.dom.nodes[n].asked = self.sheets.asks(&self.dom, n);
        }
        if own.display == style::Display::None {
            if !self.motions.none() {
                let mut keys = Vec::new();
                self.dom.gather(n, &mut |d, k| keys.push(d.node(k).key));
                keys.into_iter().for_each(|k| self.motions.forget(k));
            }
            return;
        }
        for i in 0..self.dom.node(n).kids.len() {
            let k = self.dom.node(n).kids[i];
            self.style(k, &own, found);
        }
    }

    fn looks(&mut self, n: NodeId, parent: &Rc<Style>, found: &mut Vec<Match>) -> Looks {
        self.sheets.matches(&self.dom, n, &self.env, found);
        let inline = self.dom.get(n, "style").map(String::from).map(|s| {
            let text = if s.contains("url(") { rebased(&s, &self.base) } else { s };
            css::decls(&text, &mut self.dom.atoms)
        });
        let hints = self.hints(n);
        let hints = css::decls(&hints, &mut self.dom.atoms);
        let mut base = parent.child();
        let tag = self.dom.tag(n);
        let kind = if tag == "input" { self.dom.get(n, "type").unwrap_or("") } else { "" };
        style::ua(if matches!(kind, "checkbox" | "radio" | "range") { kind } else { tag }, &mut base);
        if let "ul" | "ol" | "menu" | "dir" = self.dom.tag(n) {
            let mut deep = 0;
            let mut at = n;
            while let Some(p) = self.dom.parent(at) {
                deep += matches!(self.dom.tag(p), "ul" | "ol" | "menu" | "dir") as u8;
                at = p;
            }
            if deep > 0 {
                (base.margin[0], base.margin[2]) = (value::ZERO, value::ZERO);
            }
            if self.dom.tag(n) != "ol" {
                base.list = 1 + deep.min(2);
            }
        }
        let root = if self.root == Some(n) { 16.0 } else { self.root_size() };
        let mut list: Vec<&Decl> = Vec::new();
        let sheets = &self.sheets;
        let collect = |part: Part| {
            let mut out: Vec<&Decl> = Vec::new();
            for strong in [false, true] {
                for m in found.iter().filter(|m| m.part == part) {
                    out.extend(sheets.rules[m.rule as usize].decls.iter().filter(|d| d.important == strong));
                }
                if part == Part::Itself {
                    out.extend(inline.iter().flatten().filter(|d| d.important == strong));
                }
            }
            out
        };
        list.extend(hints.iter());
        list.extend(collect(Part::Itself));
        let mut own = self.computed(&list, base, parent, root);
        self.settle(n, &mut own, parent);
        if own.holds > 0 {
            // As it came out last; before that, the one around it.
            let (w, h) = self.dom.node(n).room.unwrap_or((0.0, 0.0));
            own.hold = (if w > 0.0 { w } else { own.held.0 }, if h > 0.0 && own.holds == 2 { h } else { own.held.1 });
        }
        if self.dom.has(n, "data-full") {
            own.over_all();
        }
        let extra = |own: &Style, part: Part| {
            let l = collect(part);
            if l.is_empty() {
                return None;
            }
            Some(self.computed(&l, own.child(), own, root))
        };
        let shown = |s: &Style| s.content.is_some() && s.display != style::Display::None;
        let before = extra(&own, Part::Before).filter(shown);
        let after = extra(&own, Part::After).filter(shown);
        let marker = extra(&own, Part::Marker).map(Rc::new);
        let placeholder = extra(&own, Part::Placeholder).map(|s| value::fade(s.color, s.opacity));
        let own = self.moved(n, 0, own, parent, root);
        Looks {
            before: before.map(|s| self.moved(n, 1, s, &own, root)),
            after: after.map(|s| self.moved(n, 2, s, &own, root)),
            marker,
            placeholder,
            own,
        }
    }

    fn computed(&self, list: &[&Decl], mut s: Style, parent: &Style, root: f32) -> Style {
        let atoms = &self.dom.atoms;
        let initial = &self.sheets.initial;
        style::define(&mut s, list, initial, &self.sheets.lone, atoms);
        let ua = s.clone();
        let cx = Ctx { parent, ua: &ua, root, vw: self.env.w / 100.0, vh: self.env.h / 100.0, px: self.env.zoom };
        // The size of the text first: other lengths follow it.
        let first = |p: Prop| matches!(p, Prop::FontSize | Prop::Font | Prop::FontFamily);
        let sized = list.iter().any(|d| matches!(d.prop, Prop::FontSize | Prop::Font));
        let was = if sized { parent.fixed() } else { s.fixed() };
        for pass in [true, false] {
            for d in list.iter().filter(|d| d.prop != Prop::Custom && (first(d.prop) == pass)) {
                if d.vars {
                    if let Some(v) = style::resolve(&d.value, s.vars.0.as_deref(), initial, atoms, 0) {
                        s.apply(d.prop, v.trim(), &cx);
                    }
                } else {
                    s.apply(d.prop, &d.value, &cx);
                }
            }
            if pass {
                s.fit_mono(was);
            }
        }
        s
    }

    /// `s` as a keyframe changes it.
    fn said(&self, s: &Style, decls: &[Decl], parent: &Style, root: f32) -> Style {
        let atoms = &self.dom.atoms;
        let initial = &self.sheets.initial;
        let cx = Ctx { parent, ua: parent, root, vw: self.env.w / 100.0, vh: self.env.h / 100.0, px: self.env.zoom };
        let mut out = s.clone();
        for d in decls.iter().filter(|d| d.prop != Prop::Custom) {
            if let Some(v) = style::resolve(&d.value, s.vars.0.as_deref(), initial, atoms, 0) {
                out.apply(d.prop, v.trim(), &cx);
            }
        }
        out
    }

    /// The style as it is now, on its way to `own`.
    fn moved(&mut self, n: NodeId, part: u8, own: Style, parent: &Style, root: f32) -> Rc<Style> {
        if own.motion.is_none() && self.motions.none() {
            return Rc::new(own);
        }
        let mut m = core::mem::take(&mut self.motions);
        let out = m.settle(self.dom.node(n).key, part, own, &self.sheets.frames, &|s, d| self.said(s, d, parent, root));
        self.motions = m;
        out
    }

    /// The time, in milliseconds: until there is one nothing moves.
    pub fn clock(&mut self, now: f64) {
        self.motions.now = Some(now);
    }

    /// The page has just been painted: what moves in it starts.
    pub fn seen(&mut self) {
        self.motions.begin();
    }

    /// When something moves next, by [`Page::clock`].
    pub fn moves(&self) -> f64 {
        self.motions.next()
    }

    /// What happened to animations and transitions since the last time.
    pub fn told(&mut self) -> Vec<motion::Told> {
        core::mem::take(&mut self.motions.told)
    }

    /// Moves what is on its way: what to paint again, `None` for all of it.
    pub fn advance(&mut self) -> Option<Vec<justgfx::Rect>> {
        let mut out = Some(Vec::new());
        if !self.styled {
            return out;
        }
        let all = self.motions.step();
        self.wear(all, &mut out);
        out
    }

    fn wear(&mut self, all: Vec<((u32, u8), Rc<Style>)>, out: &mut Option<Vec<justgfx::Rect>>) {
        let mut swaps: BTreeMap<usize, Rc<Style>> = BTreeMap::new();
        for ((key, part), s) in all {
            let Some(n) = self.dom.by_key(key) else { continue };
            let Some(l) = &mut self.dom.nodes[n].looks else { continue };
            let place = match part {
                0 => Some(&mut l.own),
                1 => l.before.as_mut(),
                _ => l.after.as_mut(),
            };
            let Some(place) = place else { continue };
            let was = core::mem::replace(place, s.clone());
            if part == 0 && !was.same_for_kids(&s) {
                // What is in it changes with it.
                self.again(n);
                *out = None;
            } else if !was.same_shape(&s) {
                self.boxed = false;
                *out = None;
            }
            swaps.insert(Rc::as_ptr(&was) as usize, s);
            // Its address must not be another's before the boxes are done.
            self.worn.push(was);
        }
        if self.boxed && !swaps.is_empty() {
            let areas = self.swap_seen(&swaps);
            match (out.as_mut(), areas) {
                (Some(o), Some(a)) => o.extend(a),
                _ => *out = None,
            }
        }
        self.worn.clear();
    }

    /// Does what a script says of the animations of an element.
    pub fn animate(&mut self, v: &Value) -> Option<Vec<justgfx::Rect>> {
        let mut out = Some(Vec::new());
        let key = v.get("id").as_i64().unwrap_or(0) as u32;
        let n = v.get("n").as_i64().unwrap_or(0);
        let Some(node) = self.dom.by_key(key) else { return out };
        let Some(own) = self.dom.node(node).looks.as_ref().map(|l| l.own.clone()) else { return out };
        let num = |k: &str, or: f64| v.get(k).as_f64().unwrap_or(or);
        let shown = if v.get("stop").is_null() {
            let mut stops = Vec::new();
            for f in v.get("frames").as_array() {
                let decls = css::decls(f.at(1).str(), &mut self.dom.atoms);
                stops.push(motion::Stop { at: f.at(0).as_f64().unwrap_or(0.0) as f32, ease: motion::Ease::read(f.at(2).str()), decls });
            }
            let count = num("count", -1.0);
            let timing = motion::Timing {
                last: num("last", 0.0),
                delay: num("delay", 0.0),
                ease: motion::Ease::Curve(0.0, 0.0, 1.0, 1.0),
                count: if count < 0.0 { f64::INFINITY } else { count },
                way: num("way", 0.0) as u8,
                fill: num("fill", 0.0) as u8,
                whole: motion::Ease::read(v.get("ease").str()),
            };
            let above = self.dom.parent(node).and_then(|p| self.dom.node(p).looks.as_ref().map(|l| l.own.clone())).unwrap_or_default();
            let root = self.root_size();
            let mut m = core::mem::take(&mut self.motions);
            let s = m.play(key, n, &own, Rc::new(motion::sorted(stops)), timing, num("at", 0.0), num("held", 0.0) != 0.0, &|s, d| self.said(s, d, &above, root));
            self.motions = m;
            Some(s)
        } else {
            self.motions.stop(key, n)
        };
        if let Some(s) = shown {
            self.wear(Vec::from([((key, 0), s)]), &mut out);
        }
        out
    }

    /// What the attributes of old pages say, as declarations.
    fn hints(&self, n: NodeId) -> String {
        let d = &self.dom;
        let node = d.node(n);
        let mut out = String::new();
        if node.attrs.is_empty() {
            return out;
        }
        let tag = d.tag(n);
        let size = |v: &str| {
            let v = v.trim();
            if v.ends_with('%') { String::from(v) } else { format!("{}px", value::number(v).map_or(0.0, |x| x.0)) }
        };
        for (a, v) in &node.attrs {
            let name = d.atoms.name(*a);
            match (name, tag) {
                ("width", "img" | "table" | "td" | "th" | "col" | "iframe" | "video" | "canvas" | "hr" | "object" | "embed" | "svg") if value::number(v).is_some() => out.push_str(&format!("width:{};", size(v))),
                ("height", "img" | "table" | "td" | "th" | "tr" | "iframe" | "video" | "canvas" | "object" | "embed" | "svg") if value::number(v).is_some() => out.push_str(&format!("height:{};", size(v))),
                ("bgcolor", _) => out.push_str(&format!("background-color:{};", hash(v))),
                ("background", "body" | "table" | "td") => out.push_str(&format!("background-image:url(\"{}\");", absolute(&self.base, v))),
                ("color", "font") => out.push_str(&format!("color:{};", hash(v))),
                ("text", "body") => out.push_str(&format!("color:{};", hash(v))),
                ("size", "font") => {
                    let k = value::number(v).map_or(3.0, |x| x.0) + if v.starts_with(['+', '-']) { 3.0 } else { 0.0 };
                    let s = ["x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large"];
                    out.push_str(&format!("font-size:{};", s[(k as usize).clamp(1, 7) - 1]));
                }
                ("face", "font") => out.push_str(&format!("font-family:{v};")),
                ("align", "img" | "table") if v != "center" => out.push_str(&format!("float:{v};")),
                ("align", "table") => out.push_str("margin-left:auto;margin-right:auto;"),
                ("align", _) => out.push_str(&format!("text-align:{};", v.to_ascii_lowercase())),
                ("valign", _) => out.push_str(&format!("vertical-align:{};", v.to_ascii_lowercase())),
                ("border", "table" | "img") if value::number(v).is_some_and(|x| x.0 > 0.0) => out.push_str(&format!("border:{}px solid gray;", value::number(v).map_or(1.0, |x| x.0))),
                ("cellspacing", "table") => out.push_str(&format!("border-spacing:{};", size(v))),
                ("nowrap", "td" | "th") => out.push_str("white-space:nowrap;"),
                ("dir", _) => out.push_str(&format!("direction:{v};")),
                ("hidden", _) => out.push_str("display:none;"),
                ("popover", _) if !d.has(n, "data-popover-open") => out.push_str("display:none;"),
                ("type", "ol" | "ul" | "li") => out.push_str(match v.as_str() {
                    "a" => "list-style-type:lower-alpha;",
                    "A" => "list-style-type:upper-alpha;",
                    "i" => "list-style-type:lower-roman;",
                    "I" => "list-style-type:upper-roman;",
                    _ => "",
                }),
                ("open", "dialog") => out.push_str("display:block;"),
                ("data-modal", "dialog") => out.push_str("position:fixed;top:0;bottom:0;margin:auto;"),
                ("href", "a" | "area") => out.push_str("color:#0000ee;text-decoration:underline;cursor:pointer;"),
                _ => {}
            }
        }
        if matches!(tag, "td" | "th") {
            let table = core::iter::successors(d.parent(n), |p| d.parent(*p)).find(|p| d.tag(*p) == "table");
            if let Some(t) = table {
                if let Some(p) = d.get(t, "cellpadding") {
                    out.insert_str(0, &format!("padding:{};", size(p)));
                }
                if d.get(t, "border").and_then(value::number).is_some_and(|x| x.0 > 0.0) {
                    out.insert_str(0, "border:1px solid gray;");
                }
            }
        }
        if tag == "input" && d.get(n, "type") == Some("hidden") {
            out.push_str("display:none;");
        }
        out
    }

    /// What follows from the whole style, or from where the element is.
    fn settle(&self, n: NodeId, s: &mut Style, parent: &Style) {
        use style::{Display as D, Side};
        let d = &self.dom;
        // Inside a closed `<details>` only its summary shows.
        if let Some(p) = d.parent(n).filter(|p| d.tag(*p) == "details" && !d.has(*p, "open")) {
            let first = d.node(p).kids.iter().copied().find(|k| d.tag(*k) == "summary");
            if first != Some(n) {
                s.display = D::None;
            }
        }
        let laid = matches!(parent.display, D::Flex | D::InlineFlex | D::Grid | D::InlineGrid);
        if laid {
            s.float = Side::None;
        }
        if s.out_of_flow() {
            s.float = Side::None;
        }
        if laid || s.out_of_flow() || s.float != Side::None || self.root == Some(n) {
            s.display = match s.display {
                D::Inline | D::InlineBlock | D::RowGroup | D::HeadGroup | D::FootGroup | D::Row | D::Cell | D::Caption => D::Block,
                D::InlineFlex => D::Flex,
                D::InlineGrid => D::Grid,
                D::InlineTable => D::Table,
                x => x,
            };
        }
        s.lift();
        // An underline does not reach into boxes of their own.
        if matches!(s.display, D::InlineBlock | D::InlineFlex | D::InlineGrid | D::InlineTable) || s.out_of_flow() || s.float != Side::None {
            if s.lines == parent.lines && d.tag(n) != "a" {
                s.lines = 0;
            }
        }
    }

    /// The `<html>` element.
    pub fn root(&self) -> Option<NodeId> {
        self.root
    }

    /// Styles and lays the page out for a window `w` by `h`, if something
    /// changed. True when it did.
    pub fn refresh(&mut self, w: f32, h: f32, dark: bool, pictures: &dyn Pictures) -> bool {
        let env = Env { w, h, dark, zoom: self.env.zoom };
        if env != self.env || self.zoomed != env.zoom {
            self.zoomed = env.zoom;
            self.env = env;
            self.sheets_of = None;
            self.styled = false;
        }
        let Some(root) = self.root else {
            // Nothing of what was shown before is left.
            self.boxes = Boxes::default();
            return false;
        };
        if !self.styled {
            self.read_sheets();
            self.restyle(root);
            self.styled = true;
            self.boxed = false;
        }
        if self.boxed {
            return false;
        }
        self.lay_out(root, pictures);
        // What is in a container may look different now that its size is
        // known, and change other sizes in turn.
        for _ in 0..3 {
            let all = self.containers();
            if all.is_empty() {
                break;
            }
            for n in all {
                self.restyle(n);
            }
            self.lay_out(root, pictures);
        }
        self.spots.borrow_mut().clear();
        if !self.motions.none() {
            let dom = &self.dom;
            self.motions.keep(|k| dom.by_key(k).is_some());
        }
        self.boxed = true;
        true
    }

    /// Remembers how large the containers came out: those that changed.
    fn containers(&mut self) -> Vec<NodeId> {
        let mut out = Vec::new();
        for b in self.boxes.all.iter().filter(|b| b.style.holds > 0) {
            let Some(n) = b.node else { continue };
            let size = ((b.w - b.edge[1] - b.edge[3]).max(0.0), (b.h - b.edge[0] - b.edge[2]).max(0.0));
            let was = self.dom.node(n).room.unwrap_or((0.0, 0.0));
            if (was.0 - size.0).abs() > 0.5 || b.style.holds == 2 && (was.1 - size.1).abs() > 0.5 {
                self.dom.nodes[n].room = Some(size);
                out.push(n);
            }
        }
        out
    }

    /// Something that is not in the document changed its size.
    pub fn stale(&mut self) {
        self.boxed = false;
    }

    /// The pointer is over `n`, or nothing. True when the page looks
    /// different for it.
    pub fn point(&mut self, n: Option<NodeId>) -> bool {
        let mut over = Vec::new();
        let mut at = n;
        while let Some(x) = at {
            over.push(x);
            at = self.dom.parent(x);
        }
        if over == self.dom.hover {
            return false;
        }
        let old = core::mem::replace(&mut self.dom.hover, over);
        if !self.sheets.hover {
            return false;
        }
        // From the outermost element that changed.
        let new = &self.dom.hover;
        let common = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
        let tops: Vec<NodeId> = [&old, new].iter().filter_map(|l| l.len().checked_sub(common + 1).map(|i| l[i])).collect();
        let mut changed = false;
        for t in tops {
            // A sibling's look may depend on it.
            changed |= self.again(self.dom.parent(t).unwrap_or(t));
        }
        changed
    }

    /// Something about how `n` is used changed: its focus, its value.
    pub fn touch(&mut self, n: NodeId) {
        self.again(self.dom.parent(n).unwrap_or(n));
    }

    /// Styles `n` again; lays the page out again only if it has to.
    fn again(&mut self, n: NodeId) -> bool {
        if !self.styled {
            return false;
        }
        let mut old: Vec<(NodeId, Looks)> = Vec::new();
        let top = self.reach(n);
        self.dom.gather(top, &mut |d, k| {
            if let Some(l) = &d.node(k).looks {
                old.push((k, l.clone()));
            }
        });
        self.restyle(top);
        let mut changed = false;
        let mut shape = false;
        let mut swaps: BTreeMap<usize, Rc<Style>> = BTreeMap::new();
        for (k, was) in old {
            let Some(is) = &self.dom.node(k).looks else { continue };
            let pairs = [(Some(&was.own), Some(&is.own)), (was.before.as_ref(), is.before.as_ref()), (was.after.as_ref(), is.after.as_ref())];
            for (a, b) in pairs {
                match (a, b) {
                    (Some(a), Some(b)) => {
                        if **a != **b {
                            changed = true;
                            shape |= !a.same_shape(b);
                        }
                        swaps.insert(Rc::as_ptr(a) as usize, b.clone());
                    }
                    (None, None) => {}
                    _ => (changed, shape) = (true, true),
                }
            }
        }
        if shape {
            self.boxed = false;
        } else if changed {
            self.boxes.swap(&swaps);
        }
        changed
    }
}

/// Colors of old attributes may lack their `#`.
fn hash(v: &str) -> String {
    let v = v.trim();
    if v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()) { format!("#{v}") } else { String::from(v) }
}
