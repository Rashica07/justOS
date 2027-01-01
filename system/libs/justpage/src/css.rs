//! Stylesheets: reading them, and finding the rules an element matches.

use crate::style::Prop;
use crate::value::{self, split, words, Units};
use crate::{Dom, NodeId};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

pub type Atom = u32;

/// Names as numbers: 0 is no name.
pub struct Atoms {
    map: BTreeMap<Rc<str>, Atom>,
    names: Vec<Rc<str>>,
}

impl Default for Atoms {
    fn default() -> Atoms {
        Atoms { map: BTreeMap::new(), names: Vec::from([Rc::from("")]) }
    }
}

impl Atoms {
    pub fn of(&mut self, s: &str) -> Atom {
        if let Some(a) = self.map.get(s) {
            return *a;
        }
        let name: Rc<str> = Rc::from(s);
        self.names.push(name.clone());
        let a = self.names.len() as Atom - 1;
        self.map.insert(name, a);
        a
    }

    pub fn find(&self, s: &str) -> Atom {
        self.map.get(s).copied().unwrap_or(0)
    }

    pub fn name(&self, a: Atom) -> &str {
        &self.names[a as usize]
    }
}

#[derive(Clone, Debug)]
pub struct Decl {
    pub prop: Prop,
    /// The name of a custom property.
    pub var: Atom,
    pub value: Rc<str>,
    pub important: bool,
    /// Uses `var()`.
    pub vars: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Comb {
    Inside,
    Child,
    Next,
    After,
    /// From a `::part()` to the element whose shadow root has it.
    Host,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Itself,
    Before,
    After,
    Placeholder,
    Marker,
    /// A pseudo-element that is not drawn.
    Other,
}

#[derive(Clone, Debug)]
struct AttrTest {
    name: Atom,
    op: u8,
    value: String,
    fold: bool,
}

#[derive(Clone, Debug)]
enum Pseudo {
    Nth { a: i32, b: i32, of_type: bool, last: bool },
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Has(Vec<(Comb, Selector)>),
    Host(Vec<Selector>),
    Slotted(Vec<Selector>),
    Part(Vec<Atom>),
    Root,
    Empty,
    Hover,
    Focus,
    FocusWithin,
    Active,
    Checked,
    Disabled,
    Enabled,
    Link,
    NoText,
    Required,
    Optional,
    Open,
    Never,
}

#[derive(Clone, Debug, Default)]
struct Compound {
    tag: Atom,
    id: Atom,
    classes: Vec<Atom>,
    attrs: Vec<AttrTest>,
    pseudos: Vec<Pseudo>,
}

/// Compounds from the element itself outwards, each with how it relates to
/// the one before it.
#[derive(Clone, Debug)]
pub struct Selector {
    parts: Vec<(Comb, Compound)>,
    weight: u32,
    pub part: Part,
}

pub struct Rule {
    selector: Selector,
    pub decls: Rc<Vec<Decl>>,
    layer: u16,
    order: u32,
    conds: Rc<Vec<Cond>>,
    /// The tag whose shadow roots the rule is for (0: the page).
    scope: Atom,
}

#[derive(Clone, Debug)]
enum Cond {
    Media(String),
    Container(String),
    Off,
}

/// What `@media` asks about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Env {
    pub w: f32,
    pub h: f32,
    pub dark: bool,
    /// How large a pixel of CSS is.
    pub zoom: f32,
}

/// A typeface the page brings.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    /// In small letters.
    pub name: String,
    pub urls: Vec<Rc<str>>,
    /// The weights it has, from and to.
    pub weight: (u16, u16),
    pub italic: bool,
    /// The letters it is for; none for all.
    pub ranges: Rc<[(u32, u32)]>,
}

fn font_face(body: &str) -> Option<FontFace> {
    let mut f = FontFace { name: String::new(), urls: Vec::new(), weight: (400, 400), italic: false, ranges: Rc::from([]) };
    for d in split(body, b';') {
        let Some((name, v)) = d.split_once(':') else { continue };
        let v = v.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "font-family" => f.name = value::unquote(v).to_ascii_lowercase(),
            "font-style" => f.italic = v.starts_with("italic") || v.starts_with("oblique"),
            "font-weight" => {
                let mut w = v.split_whitespace().map(|w| match w {
                    "bold" => 700,
                    w => value::num(w).map_or(400, |n| n as u16),
                });
                let a = w.next()?;
                f.weight = (a, w.next().unwrap_or(a));
            }
            "src" => {
                // The last one counts, unless there is nothing in it for us.
                let mut urls = Vec::new();
                for s in split(v, b',') {
                    // Nothing has to come between the address and `format`.
                    let Some(rest) = s.trim().strip_prefix("url(").map(str::trim_start) else { continue };
                    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
                    let Some((u, kind)) = (match quote {
                        Some(q) => rest[1..].split_once(q),
                        None => rest.split_once(')'),
                    }) else {
                        continue;
                    };
                    let old = ["embedded-opentype", "svg", "collection"].iter().any(|k| kind.contains(k));
                    if !old && !u.split(['?', '#']).next().unwrap_or("").ends_with(".eot") {
                        urls.push(Rc::from(u.trim()));
                    }
                }
                if !urls.is_empty() {
                    f.urls = urls;
                }
            }
            "unicode-range" => {
                let one = |r: &str| {
                    let r = r.trim().strip_prefix("U+").or_else(|| r.trim().strip_prefix("u+"))?;
                    let (a, b) = r.split_once('-').unwrap_or((r, r));
                    Some((u32::from_str_radix(&a.replace('?', "0"), 16).ok()?, u32::from_str_radix(&b.replace('?', "F"), 16).ok()?))
                };
                f.ranges = v.split(',').filter_map(one).collect();
            }
            _ => {}
        }
    }
    (!f.name.is_empty() && !f.urls.is_empty()).then_some(f)
}

/// Every stylesheet of a page.
#[derive(Default)]
pub struct Sheets {
    pub rules: Vec<Rule>,
    layers: Vec<String>,
    pub frames: BTreeMap<String, crate::motion::Frames>,
    /// The initial values of `@property`.
    pub initial: BTreeMap<Atom, Rc<str>>,
    /// Those of them that are not inherited, in order.
    pub lone: Vec<Atom>,
    /// The typefaces the page brings.
    pub typefaces: Vec<FontFace>,
    pub hover: bool,
    /// Some `:has()` reaches where [`Sheets::asks`] does not look.
    pub has: bool,
    /// The parts of selectors with a `:has()`, and for which roots.
    anchors: Vec<(Compound, Atom)>,
    index: Index,
}

/// What is looked up first: the rules of each scope.
#[derive(Default)]
struct Index {
    scopes: BTreeMap<Atom, Names>,
    /// The `:host` rules, by the tag of the host.
    hosts: BTreeMap<Atom, Vec<u32>>,
    slotted: Vec<u32>,
    parts: Vec<u32>,
}

#[derive(Default)]
struct Names {
    ids: BTreeMap<Atom, Vec<u32>>,
    classes: BTreeMap<Atom, Vec<u32>>,
    tags: BTreeMap<Atom, Vec<u32>>,
    rest: Vec<u32>,
}

/// A rule an element matches.
pub struct Match {
    pub key: u64,
    pub rule: u32,
    pub part: Part,
}

const NO_LAYER: u16 = 0x3FFF;

pub fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        out.push(' ');
        rest = rest[i + 2..].split_once("*/").map_or("", |(_, r)| r);
    }
    out.push_str(rest);
    out.replace("<!--", "").replace("-->", "")
}

/// The index of the first of `stop` in `s` outside quotes, parentheses and
/// brackets.
fn scan(s: &str, stop: &[u8]) -> Option<usize> {
    let b = s.as_bytes();
    let (mut i, mut deep) = (0, 0i32);
    while i < b.len() {
        match b[i] {
            c if deep <= 0 && stop.contains(&c) => return Some(i),
            b'\\' => i += 1,
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    i += 1 + usize::from(b[i] == b'\\');
                }
            }
            // An unquoted address may hold anything.
            b'(' if b[..i].ends_with(b"url") && !matches!(b.get(i + 1), Some(b'"' | b'\'')) => {
                while i < b.len() && b[i] != b')' {
                    i += 1;
                }
            }
            b'(' | b'[' => deep += 1,
            b')' | b']' => deep -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

/// Splits what follows a `{` into the block and what comes after it.
fn block(s: &str) -> (&str, &str) {
    let b = s.as_bytes();
    let (mut i, mut deep) = (0, 1);
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q && b[i] != b'\n' {
                    i += 1 + usize::from(b[i] == b'\\');
                }
            }
            b'{' => deep += 1,
            b'}' => {
                deep -= 1;
                if deep == 0 {
                    return (&s[..i], &s[i + 1..]);
                }
            }
            _ => {}
        }
        i += 1;
    }
    (s, "")
}

struct Place<'a> {
    parent: Option<&'a str>,
    conds: Rc<Vec<Cond>>,
    layer: &'a str,
    scope: Atom,
}

pub fn decls(text: &str, atoms: &mut Atoms) -> Vec<Decl> {
    split(text, b';').into_iter().filter_map(|d| decl(d, atoms)).collect()
}

fn decl(text: &str, atoms: &mut Atoms) -> Option<Decl> {
    let (name, value) = text.split_once(':')?;
    let (name, mut value) = (name.trim(), value.trim());
    let mut important = false;
    if let Some(i) = value.rfind('!') {
        if value[i + 1..].trim().eq_ignore_ascii_case("important") {
            important = true;
            value = value[..i].trim_end();
        }
    }
    let vars = value.contains("var(") || value.contains("env(");
    if name.starts_with("--") {
        return Some(Decl { prop: Prop::Custom, var: atoms.of(name), value: Rc::from(value), important, vars });
    }
    let prop = Prop::named(name)?;
    if value.is_empty() {
        return None;
    }
    Some(Decl { prop, var: 0, value: Rc::from(value), important, vars })
}

impl Sheets {
    /// Adds a stylesheet; what it `@import`s is pushed to `imports`, with
    /// its media.
    pub fn add(&mut self, css: &str, media: &str, scope: Atom, atoms: &mut Atoms, imports: &mut Vec<(String, String)>) {
        let css = strip_comments(css);
        let conds = if media.is_empty() { Vec::new() } else { Vec::from([Cond::Media(String::from(media))]) };
        let place = Place { parent: None, conds: Rc::new(conds), layer: "", scope };
        self.read(&css, &place, atoms, imports, 0);
    }

    fn layer(&mut self, name: &str) -> u16 {
        if name.is_empty() {
            return NO_LAYER;
        }
        match self.layers.iter().position(|l| l == name) {
            Some(i) => i as u16,
            None => {
                self.layers.push(String::from(name));
                self.layers.len() as u16 - 1
            }
        }
    }

    fn read(&mut self, css: &str, at: &Place<'_>, atoms: &mut Atoms, imports: &mut Vec<(String, String)>, deep: u32) {
        let mut own: Vec<Decl> = Vec::new();
        let mut rest = css.trim_start();
        while !rest.is_empty() && deep < 32 {
            if let Some(r) = rest.strip_prefix([';', '}']) {
                rest = r.trim_start();
                continue;
            }
            let custom = rest.starts_with("--");
            let i = scan(rest, if custom { b";" } else { b";{}" }).unwrap_or(rest.len());
            let head = rest[..i].trim();
            if rest.as_bytes().get(i) != Some(&b'{') {
                rest = rest.get(i + 1..).unwrap_or("").trim_start();
                if let Some(h) = head.strip_prefix('@') {
                    self.statement(h, at, imports);
                } else if at.parent.is_some() {
                    own.extend(decl(head, atoms));
                }
                continue;
            }
            let (body, after) = block(&rest[i + 1..]);
            rest = after.trim_start();
            // What came before a nested rule goes before it.
            if !own.is_empty() {
                self.rule(at.parent.unwrap_or(""), core::mem::take(&mut own), at, atoms);
            }
            if let Some(h) = head.strip_prefix('@') {
                self.at_rule(h, body, at, atoms, imports, deep);
                continue;
            }
            let selector = match at.parent {
                None => String::from(head),
                Some(p) => nested(head, p),
            };
            if body.contains('{') {
                let inside = Place { parent: Some(&selector), conds: at.conds.clone(), layer: at.layer, scope: at.scope };
                self.read(body, &inside, atoms, imports, deep + 1);
            } else {
                let d = decls(body, atoms);
                self.rule(&selector, d, at, atoms);
            }
        }
        if !own.is_empty() {
            self.rule(at.parent.unwrap_or(""), own, at, atoms);
        }
    }

    fn statement(&mut self, head: &str, at: &Place<'_>, imports: &mut Vec<(String, String)>) {
        if let Some(names) = head.strip_prefix("layer") {
            for n in split(names, b',') {
                self.layer(&joined(at.layer, n));
            }
        } else if let Some(what) = head.strip_prefix("import") {
            let w = words(what);
            let Some(first) = w.first() else { return };
            let url = value::call(first).map_or(*first, |(_, a)| a);
            let media: Vec<&str> = w[1..].iter().filter(|m| !m.starts_with("layer") && !m.starts_with("supports")).copied().collect();
            imports.push((value::unquote(url), media.join(" ")));
        }
    }

    fn at_rule(&mut self, head: &str, body: &str, at: &Place<'_>, atoms: &mut Atoms, imports: &mut Vec<(String, String)>, deep: u32) {
        let end = head.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(head.len());
        let (name, what) = (&head[..end], head[end..].trim());
        let with = |c: Cond| {
            let mut all = (*at.conds).clone();
            all.push(c);
            Rc::new(all)
        };
        let mut place = Place { parent: at.parent, conds: at.conds.clone(), layer: at.layer, scope: at.scope };
        let layer;
        match name {
            "media" => place.conds = with(Cond::Media(String::from(what))),
            "container" => place.conds = with(Cond::Container(String::from(what))),
            "supports" => {
                if !supports(what) {
                    return;
                }
            }
            "layer" => {
                layer = if what.is_empty() { joined(at.layer, &format!("#{}", self.layers.len())) } else { joined(at.layer, what) };
                self.layer(&layer);
                place.layer = &layer;
            }
            "scope" | "document" | "-moz-document" | "starting-style" => place.conds = with(Cond::Off),
            "keyframes" | "-webkit-keyframes" => {
                let mut rest = body;
                let mut all = Vec::new();
                while let Some(i) = rest.find('{') {
                    let (b, after) = block(&rest[i + 1..]);
                    for s in split(&rest[..i], b',') {
                        let place = match s.trim() {
                            "from" => 0.0,
                            "to" => 1.0,
                            s => match s.strip_suffix('%').and_then(value::num) {
                                Some(n) if (0.0..=100.0).contains(&n) => n / 100.0,
                                _ => continue,
                            },
                        };
                        let mut own = decls(b, atoms);
                        let ease = own.iter().rev().find(|d| d.prop == Prop::AnimationEase).and_then(|d| crate::motion::Ease::read(&d.value));
                        own.retain(|d| d.prop != Prop::AnimationEase && !d.important);
                        all.push(crate::motion::Stop { at: place, ease, decls: own });
                    }
                    rest = after;
                }
                self.frames.insert(value::unquote(what), Rc::new(crate::motion::sorted(all)));
                return;
            }
            "font-face" => {
                if let Some(f) = font_face(body).filter(|_| !at.conds.iter().any(|c| matches!(c, Cond::Off))) {
                    self.typefaces.push(f);
                }
                return;
            }
            "property" => {
                for d in split(body, b';') {
                    match d.split_once(':').map(|(n, v)| (n.trim(), v.trim())) {
                        Some(("initial-value", v)) => _ = self.initial.insert(atoms.of(what), Rc::from(v)),
                        Some(("inherits", "false")) => {
                            let a = atoms.of(what);
                            if let Err(i) = self.lone.binary_search(&a) {
                                self.lone.insert(i, a);
                            }
                        }
                        _ => {}
                    }
                }
                return;
            }
            _ => return,
        }
        self.read(body, &place, atoms, imports, deep + 1);
    }

    fn rule(&mut self, selector: &str, decls: Vec<Decl>, at: &Place<'_>, atoms: &mut Atoms) {
        if decls.is_empty() {
            return;
        }
        let decls = Rc::new(decls);
        let layer = self.layer(at.layer);
        for s in split(selector, b',') {
            let Some(selector) = parse_selector(s, atoms, 0) else { continue };
            if selector.part == Part::Other {
                continue;
            }
            self.hover |= uses(&selector, &|p| matches!(p, Pseudo::Hover | Pseudo::Active));
            let has = |p: &Pseudo| matches!(p, Pseudo::Has(_));
            for (_, c) in &selector.parts {
                if c.pseudos.iter().any(|p| has(p) || within(p, &has)) {
                    self.anchors.push((c.clone(), at.scope));
                    self.has |= c.pseudos.iter().any(|p| match p {
                        Pseudo::Not(l) | Pseudo::Is(l) | Pseudo::Host(l) | Pseudo::Slotted(l) => l.iter().any(|s| s.parts.len() > 1 && uses(s, &has)),
                        _ => false,
                    });
                }
            }
            let order = self.rules.len() as u32;
            self.rules.push(Rule { selector, decls: decls.clone(), layer, order, conds: at.conds.clone(), scope: at.scope });
        }
    }

    /// Sorts the rules that hold in `env` by what they need to match.
    pub fn index(&mut self, env: &Env) {
        let mut ix = Index::default();
        let mut known: BTreeMap<usize, bool> = BTreeMap::new();
        for (i, r) in self.rules.iter().enumerate() {
            let holds = *known.entry(Rc::as_ptr(&r.conds) as usize).or_insert_with(|| {
                r.conds.iter().all(|c| match c {
                    Cond::Media(m) => media(m, env),
                    // Each element has its own: asked when it matches.
                    Cond::Container(_) => true,
                    Cond::Off => false,
                })
            });
            if !holds {
                continue;
            }
            let first = &r.selector.parts[0].1;
            let i = i as u32;
            let has = |test: fn(&Pseudo) -> bool| first.pseudos.iter().any(test);
            if has(|p| matches!(p, Pseudo::Host(_))) {
                ix.hosts.entry(r.scope).or_default().push(i);
                continue;
            }
            if has(|p| matches!(p, Pseudo::Part(_))) {
                ix.parts.push(i);
                continue;
            }
            if has(|p| matches!(p, Pseudo::Slotted(_))) {
                ix.slotted.push(i);
                continue;
            }
            let ix = ix.scopes.entry(r.scope).or_default();
            if first.id != 0 {
                ix.ids.entry(first.id).or_default().push(i);
            } else if let Some(c) = first.classes.first() {
                ix.classes.entry(*c).or_default().push(i);
            } else if first.tag != 0 {
                ix.tags.entry(first.tag).or_default().push(i);
            } else {
                ix.rest.push(i);
            }
        }
        self.index = ix;
    }

    /// Which of the `:has()` of the page hold for `n`, as one number: when
    /// it changes, `n` and what is in and after it look different.
    pub fn asks(&self, dom: &Dom, n: NodeId) -> u32 {
        let mut all = 0u32;
        for (i, (c, scope)) in self.anchors.iter().enumerate() {
            if compound_hits(dom, n, c, *scope) {
                all ^= (i as u32 + 1).wrapping_mul(0x9E37_79B1);
            }
        }
        all
    }

    pub fn asking(&self) -> bool {
        !self.anchors.is_empty()
    }

    /// The rules `n` matches, weakest first.
    pub fn matches(&self, dom: &Dom, n: NodeId, env: &Env, out: &mut Vec<Match>) {
        out.clear();
        let node = dom.node(n);
        let mut look = |list: Option<&Vec<u32>>| {
            for &i in list.into_iter().flatten() {
                let r = &self.rules[i as usize];
                if hits(dom, n, &r.selector, r.scope) && r.conds.iter().all(|c| if let Cond::Container(q) = c { container(q, dom, n, env) } else { true }) {
                    // The page around a component has the last word on it.
                    let near = if r.scope == node.scope {
                        1
                    } else if r.selector.parts[0].1.pseudos.iter().any(|p| matches!(p, Pseudo::Part(_))) {
                        2
                    } else {
                        0
                    };
                    let key = near << 62 | (r.layer as u64) << 48 | (r.selector.weight as u64) << 24 | r.order as u64;
                    out.push(Match { key, rule: i, part: r.selector.part });
                }
            }
        };
        if let Some(ix) = self.index.scopes.get(&node.scope) {
            look(Some(&ix.rest));
            look(ix.tags.get(&node.tag));
            for c in &node.classes {
                look(ix.classes.get(c));
            }
            if node.id != 0 {
                look(ix.ids.get(&node.id));
            }
        }
        look(self.index.hosts.get(&node.tag));
        look(Some(&self.index.slotted));
        if node.scope != 0 && dom.get(n, "part").is_some() {
            look(Some(&self.index.parts));
        }
        out.sort_unstable_by_key(|m| m.key);
    }
}

fn joined(a: &str, b: &str) -> String {
    if a.is_empty() { String::from(b) } else { format!("{a}.{b}") }
}

/// A selector inside the rule for `parent`.
fn nested(head: &str, parent: &str) -> String {
    let around = if split(parent, b',').len() > 1 { format!(":is({parent})") } else { String::from(parent) };
    let mut out = String::new();
    for (i, s) in split(head, b',').into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        if s.contains('&') {
            // After another part of a compound, a type can't follow.
            let mut last = ' ';
            for c in s.chars() {
                if c == '&' {
                    if matches!(last, ' ' | '>' | '+' | '~' | '(' | ',') { out.push_str(&around) } else { out.push_str(&format!(":is({parent})")) }
                } else {
                    out.push(c);
                }
                last = c;
            }
        } else {
            out.push_str(&around);
            out.push(' ');
            out.push_str(s);
        }
    }
    out
}

// --------------------------------------------------------------- conditions

/// `not`, `and`, `or` and parentheses around what `atom` answers.
fn boolean(s: &str, atom: &dyn Fn(&str) -> bool) -> bool {
    let w = words(s);
    if w.is_empty() {
        return true;
    }
    if w[0].eq_ignore_ascii_case("not") {
        return !boolean(&w[1..].join(" "), atom);
    }
    let (mut all, mut any, mut or) = (true, false, false);
    for t in w {
        match t {
            "and" | "AND" | "And" => {}
            "or" | "OR" => or = true,
            _ => {
                let v = match t.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
                    Some(inner) if inner.trim_start().starts_with('(') || inner.trim_start().starts_with("not ") => boolean(inner, atom),
                    Some(inner) => atom(inner.trim()),
                    None => atom(t),
                };
                all &= v;
                any |= v;
            }
        }
    }
    if or { any } else { all }
}

fn supports(s: &str) -> bool {
    let s = s.replace("not(", "not (").replace(")and", ") and").replace(")or", ") or");
    boolean(&s, &|t| {
        if let Some(sel) = t.strip_prefix("selector(") {
            return !sel.contains("::") && !sel.contains(":-moz") || sel.contains("::before");
        }
        let Some((name, v)) = t.split_once(':') else { return false };
        let (name, v) = (name.trim(), v.trim());
        if name.starts_with("--") {
            return true;
        }
        if v.contains("from ") || v == "subgrid" || v.starts_with("env(") {
            return false;
        }
        if name.contains("color") {
            return value::color(v).is_some();
        }
        Prop::named(name).is_some()
    })
}

pub fn media(query: &str, env: &Env) -> bool {
    split(query, b',').iter().any(|q| {
        let q = q.trim().strip_prefix("only ").unwrap_or(q.trim()).replace("and(", "and (").replace(")and", ") and");
        boolean(&q, &|t| match t.to_ascii_lowercase().as_str() {
            "screen" | "all" | "" => true,
            "print" | "speech" | "tty" | "tv" | "projection" | "handheld" | "braille" | "embossed" | "aural" => false,
            f => feature(f, env),
        })
    })
}

/// Whether the nearest container `n` is in answers `query`.
fn container(query: &str, dom: &Dom, n: NodeId, env: &Env) -> bool {
    let from = query.find('(').unwrap_or(0);
    // `style(…)` and `scroll-state(…)` are not known.
    let head = query[..from].trim_end();
    if head.ends_with("style") || head.ends_with("state") {
        return false;
    }
    let (name, rest) = match head.split_once(' ') {
        _ if head.is_empty() || head == "not" => ("", query),
        Some((name, _)) => (name, query[name.len()..].trim_start()),
        None => (head, &query[from..]),
    };
    // Only some know how tall they are.
    let least = if ["height", "block-size", "aspect", "orient"].iter().any(|w| rest.contains(w)) { 2 } else { 1 };
    let mut at = dom.parent(n);
    while let Some(k) = at {
        if let Some(l) = &dom.node(k).looks {
            let s = &l.own;
            if s.holds >= least && (name.is_empty() || s.holds_name.as_ref().is_some_and(|h| h.split(' ').any(|h| h == name))) {
                let size = if s.hold.0 > 0.0 { s.hold } else { (env.w, env.h) };
                return media(rest, &Env { w: size.0, h: size.1, ..*env });
            }
        }
        at = dom.parent(k);
    }
    false
}

fn feature(f: &str, env: &Env) -> bool {
    let env = &Env { w: env.w / env.zoom, h: env.h / env.zoom, ..*env };
    let u = Units { em: 16.0, rem: 16.0, vw: env.w / 100.0, vh: env.h / 100.0, px: 1.0, cw: env.w / 100.0, ch: env.h / 100.0 };
    let size = |s: &str| value::len(s, &u).and_then(|l| l.at(0.0)).or_else(|| value::num(s));
    let actual = |name: &str| match name {
        "width" | "device-width" | "inline-size" => Some(env.w),
        "height" | "device-height" | "block-size" => Some(env.h),
        "aspect-ratio" => Some(env.w / env.h.max(1.0)),
        "resolution" | "-webkit-device-pixel-ratio" | "device-pixel-ratio" => Some(1.0),
        "color" => Some(8.0),
        "color-index" | "monochrome" | "grid" => Some(0.0),
        _ => None,
    };
    if f.contains(['<', '>']) || (f.contains('=') && !f.contains(':')) {
        // `400px <= width < 700px`
        let mut parts: Vec<&str> = Vec::new();
        let mut ops: Vec<&str> = Vec::new();
        let mut rest = f;
        while let Some(i) = rest.find(['<', '>', '=']) {
            parts.push(rest[..i].trim());
            let n = if rest[i + 1..].starts_with('=') { 2 } else { 1 };
            ops.push(&rest[i..i + n]);
            rest = &rest[i + n..];
        }
        parts.push(rest.trim());
        return ops.iter().enumerate().all(|(i, op)| {
            let v = |s: &str| actual(s).or_else(|| size(s));
            let (Some(a), Some(b)) = (v(parts[i]), v(parts[i + 1])) else { return false };
            match *op {
                "<" => a < b,
                "<=" => a <= b,
                ">" => a > b,
                ">=" => a >= b,
                _ => a == b,
            }
        });
    }
    let Some((name, v)) = f.split_once(':') else {
        return match f {
            "hover" | "any-hover" | "pointer" | "any-pointer" | "scripting" | "color-gamut" => true,
            _ => actual(f).is_some_and(|v| v != 0.0),
        };
    };
    let (name, v) = (name.trim(), v.trim());
    let ratio = |v: &str| match v.split_once('/') {
        Some((a, b)) => Some(value::num(a)? / value::num(b)?.max(1e-6)),
        None => v.strip_suffix("dppx").or(v.strip_suffix('x')).and_then(value::num).or_else(|| v.strip_suffix("dpi").and_then(value::num).map(|d| d / 96.0)).or_else(|| size(v)),
    };
    if let Some(n) = name.strip_prefix("min-").or_else(|| name.strip_prefix("-webkit-min-").filter(|_| true)) {
        let n = if n.starts_with("device-pixel") || n.starts_with("resolution") { "resolution" } else { n };
        return matches!((actual(n), ratio(v)), (Some(a), Some(b)) if a >= b - 0.001);
    }
    if let Some(n) = name.strip_prefix("max-").or_else(|| name.strip_prefix("-webkit-max-")) {
        let n = if n.starts_with("device-pixel") || n.starts_with("resolution") { "resolution" } else { n };
        return matches!((actual(n), ratio(v)), (Some(a), Some(b)) if a <= b + 0.001);
    }
    match name {
        "prefers-color-scheme" => (v == "dark") == env.dark,
        "prefers-reduced-motion" => v == "no-preference",
        "prefers-contrast" | "prefers-reduced-transparency" | "prefers-reduced-data" => v == "no-preference",
        "orientation" => (v == "landscape") == (env.w >= env.h),
        "hover" | "any-hover" => v == "hover",
        "pointer" | "any-pointer" => v == "fine",
        "display-mode" => v == "browser",
        "scripting" => v == "enabled",
        "forced-colors" | "inverted-colors" => v == "none",
        "color-gamut" => v == "srgb",
        "update" => v == "fast",
        _ => matches!((actual(name), ratio(v)), (Some(a), Some(b)) if a == b),
    }
}

// ---------------------------------------------------------------- selectors

fn name_end(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1 + s[i + 1..].chars().next().map_or(0, char::len_utf8),
            c if c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c >= 128 => i += 1,
            _ => break,
        }
    }
    i.min(s.len())
}

fn parse_list(s: &str, atoms: &mut Atoms, deep: u32) -> Vec<Selector> {
    split(s, b',').into_iter().filter_map(|s| parse_selector(s, atoms, deep + 1)).collect()
}

fn heaviest(list: &[Selector]) -> u32 {
    list.iter().map(|s| s.weight).max().unwrap_or(0)
}

const ID: u32 = 1 << 16;
const CLASS: u32 = 1 << 8;

pub fn parse_selector(s: &str, atoms: &mut Atoms, deep: u32) -> Option<Selector> {
    if deep > 12 {
        return None;
    }
    let mut parts: Vec<(Comb, Compound)> = Vec::new();
    let mut weight = 0u32;
    let mut part = Part::Itself;
    let mut c = Compound::default();
    let mut comb = Comb::Inside;
    let mut any = false;
    let mut rest = s.trim();
    while let Some(first) = rest.chars().next() {
        if first.is_ascii_whitespace() || matches!(first, '>' | '+' | '~') {
            let after = rest.trim_start();
            let next = after.chars().next()?;
            let (k, after) = match next {
                '>' => (Comb::Child, &after[1..]),
                '+' => (Comb::Next, &after[1..]),
                '~' => (Comb::After, &after[1..]),
                _ => (Comb::Inside, after),
            };
            if !any {
                return None;
            }
            parts.push((comb, core::mem::take(&mut c)));
            comb = k;
            any = false;
            rest = after.trim_start();
            continue;
        }
        any = true;
        match first {
            '*' => rest = rest[1..].strip_prefix('|').unwrap_or(&rest[1..]),
            '#' => {
                let n = name_end(&rest[1..]);
                if n == 0 {
                    return None;
                }
                c.id = atoms.of(&value::unescape(&rest[1..=n]));
                weight += ID;
                rest = &rest[n + 1..];
            }
            '.' => {
                let n = name_end(&rest[1..]);
                if n == 0 {
                    return None;
                }
                c.classes.push(atoms.of(&value::unescape(&rest[1..=n])));
                weight += CLASS;
                rest = &rest[n + 1..];
            }
            '[' => {
                let end = 1 + scan(&rest[1..], b"]")?;
                c.attrs.push(attr_test(&rest[1..end], atoms)?);
                weight += CLASS;
                rest = &rest[end + 1..];
            }
            ':' => {
                let element = rest[1..].starts_with(':');
                let body = &rest[1 + usize::from(element)..];
                let n = name_end(body);
                let name = body[..n].to_ascii_lowercase();
                let (args, after) = if body[n..].starts_with('(') {
                    let end = n + 1 + scan(&body[n + 1..], b")")?;
                    (body[n + 1..end].trim(), &body[end + 1..])
                } else {
                    ("", &body[n..])
                };
                rest = after;
                if element || matches!(name.as_str(), "before" | "after" | "first-line" | "first-letter") {
                    weight += 1;
                    match name.as_str() {
                        "before" => part = Part::Before,
                        "after" => part = Part::After,
                        "placeholder" | "-webkit-input-placeholder" => part = Part::Placeholder,
                        "marker" => part = Part::Marker,
                        "part" => {
                            parts.push((comb, core::mem::take(&mut c)));
                            comb = Comb::Host;
                            c.pseudos.push(Pseudo::Part(args.split_ascii_whitespace().map(|a| atoms.of(a)).collect()));
                        }
                        "slotted" => {
                            let l = parse_list(args, atoms, deep);
                            weight += heaviest(&l);
                            c.pseudos.push(Pseudo::Slotted(l));
                        }
                        _ => part = Part::Other,
                    }
                    continue;
                }
                let p = match name.as_str() {
                    "not" | "is" | "where" | "matches" | "-webkit-any" | "-moz-any" => {
                        let l = parse_list(args, atoms, deep);
                        if name != "where" {
                            weight += heaviest(&l);
                        }
                        if name == "not" { Pseudo::Not(l) } else { Pseudo::Is(l) }
                    }
                    "has" => {
                        let mut l = Vec::new();
                        for s in split(args, b',') {
                            let (k, s) = match s.as_bytes().first()? {
                                b'>' => (Comb::Child, &s[1..]),
                                b'+' => (Comb::Next, &s[1..]),
                                b'~' => (Comb::After, &s[1..]),
                                _ => (Comb::Inside, s),
                            };
                            l.extend(parse_selector(s, atoms, deep + 1).map(|s| (k, s)));
                        }
                        weight += l.iter().map(|(_, s)| s.weight).max().unwrap_or(0);
                        Pseudo::Has(l)
                    }
                    "host" | "host-context" => {
                        let l = parse_list(args, atoms, deep);
                        weight += CLASS + heaviest(&l);
                        c.pseudos.push(Pseudo::Host(l));
                        continue;
                    }
                    _ => {
                        weight += CLASS;
                        simple(&name, args)?
                    }
                };
                c.pseudos.push(p);
            }
            _ => {
                let n = name_end(rest);
                if n == 0 {
                    return None;
                }
                if let Some(after) = rest[n..].strip_prefix('|') {
                    rest = after;
                    continue;
                }
                c.tag = atoms.of(&value::unescape(&rest[..n]).to_ascii_lowercase());
                weight += 1;
                rest = &rest[n..];
            }
        }
    }
    if !any {
        return None;
    }
    parts.push((comb, c));
    // Each now says how it relates to the one after it: turned round, how
    // the one before it is found.
    parts.reverse();
    let combs: Vec<Comb> = parts.iter().map(|p| p.0).collect();
    for (i, p) in parts.iter_mut().enumerate().skip(1) {
        p.0 = combs[i - 1];
    }
    Some(Selector { parts, weight, part })
}

fn attr_test(s: &str, atoms: &mut Atoms) -> Option<AttrTest> {
    let s = s.trim();
    let n = name_end(s);
    let name = atoms.of(&s[..n].to_ascii_lowercase());
    let rest = s[n..].trim();
    if rest.is_empty() {
        return Some(AttrTest { name, op: 0, value: String::new(), fold: false });
    }
    let eq = rest.find('=')?;
    let op = if eq == 0 { b'=' } else { rest.as_bytes()[0] };
    let v = rest[eq + 1..].trim();
    let quoted = v.starts_with(['"', '\'']);
    let (v, flag) = match v.rfind(if quoted { &v[..1] } else { " " }) {
        Some(i) if quoted => (&v[..=i], v[i + 1..].trim()),
        Some(i) => (&v[..i], v[i + 1..].trim()),
        None => (v, ""),
    };
    let fold = flag.eq_ignore_ascii_case("i") || atoms.name(name) == "type";
    Some(AttrTest { name, op, value: value::unquote(v), fold })
}

fn simple(name: &str, args: &str) -> Option<Pseudo> {
    let nth = |a, b, of_type, last| Pseudo::Nth { a, b, of_type, last };
    Some(match name {
        "first-child" => nth(0, 1, false, false),
        "last-child" => nth(0, 1, false, true),
        "first-of-type" => nth(0, 1, true, false),
        "last-of-type" => nth(0, 1, true, true),
        "only-child" => Pseudo::Is(Vec::from([only(false)])),
        "only-of-type" => Pseudo::Is(Vec::from([only(true)])),
        "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
            let (a, b) = formula(args.split(" of ").next().unwrap_or(""))?;
            nth(a, b, name.ends_with("of-type"), name.contains("last"))
        }
        "root" => Pseudo::Root,
        "empty" => Pseudo::Empty,
        "hover" => Pseudo::Hover,
        "focus" | "focus-visible" => Pseudo::Focus,
        "focus-within" => Pseudo::FocusWithin,
        "active" => Pseudo::Active,
        "checked" => Pseudo::Checked,
        "disabled" => Pseudo::Disabled,
        "enabled" => Pseudo::Enabled,
        "link" | "any-link" => Pseudo::Link,
        "placeholder-shown" | "-moz-placeholder" => Pseudo::NoText,
        "required" => Pseudo::Required,
        "optional" => Pseudo::Optional,
        "open" | "popover-open" | "modal" => Pseudo::Open,
        "defined" | "read-write" | "valid" | "in-range" | "scope" | "dir" | "lang" => {
            if matches!(name, "dir" if args == "rtl") {
                Pseudo::Never
            } else if name == "lang" {
                Pseudo::Never
            } else {
                Pseudo::Is(Vec::from([anything()]))
            }
        }
        "visited" | "target" | "target-within" | "indeterminate" | "invalid" | "user-invalid" | "user-valid" | "out-of-range" | "read-only"
        | "default" | "autofill" | "-webkit-autofill" | "fullscreen" | "-webkit-full-screen" | "playing" | "paused" => Pseudo::Never,
        _ => return None,
    })
}

fn anything() -> Selector {
    Selector { parts: Vec::from([(Comb::Inside, Compound::default())]), weight: 0, part: Part::Itself }
}

fn only(of_type: bool) -> Selector {
    let mut s = anything();
    for last in [false, true] {
        s.parts[0].1.pseudos.push(Pseudo::Nth { a: 0, b: 1, of_type, last });
    }
    s
}

/// `an+b`.
fn formula(s: &str) -> Option<(i32, i32)> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    match s.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    let Some((a, b)) = s.split_once('n') else { return s.trim_start_matches('+').parse().ok().map(|b| (0, b)) };
    let a = match a {
        "" | "+" => 1,
        "-" => -1,
        a => a.trim_start_matches('+').parse().ok()?,
    };
    let b = if b.is_empty() { 0 } else { b.trim_start_matches('+').parse().ok()? };
    Some((a, b))
}

fn uses(s: &Selector, test: &dyn Fn(&Pseudo) -> bool) -> bool {
    s.parts.iter().flat_map(|(_, c)| &c.pseudos).any(|p| test(p) || within(p, test))
}

fn within(p: &Pseudo, test: &dyn Fn(&Pseudo) -> bool) -> bool {
    match p {
        Pseudo::Not(l) | Pseudo::Is(l) | Pseudo::Host(l) | Pseudo::Slotted(l) => l.iter().any(|s| uses(s, test)),
        Pseudo::Has(l) => l.iter().any(|(_, s)| uses(s, test)),
        _ => false,
    }
}

/// Whether `n` matches a rule for the shadow roots of `scope` (0: the page).
fn hits(dom: &Dom, n: NodeId, s: &Selector, scope: Atom) -> bool {
    let node = dom.node(n);
    if node.scope != scope {
        // Only `:host` and `::slotted` reach out of their root.
        let out = s.parts[0].1.pseudos.iter().any(|p| matches!(p, Pseudo::Host(_) | Pseudo::Slotted(_) | Pseudo::Part(_)));
        if !out {
            return false;
        }
    }
    selector_hits(dom, n, s, scope)
}

pub fn selector_hits(dom: &Dom, n: NodeId, s: &Selector, scope: Atom) -> bool {
    compound_hits(dom, n, &s.parts[0].1, scope) && outer_hits(dom, n, s, 1, scope)
}

fn outer_hits(dom: &Dom, n: NodeId, s: &Selector, i: usize, scope: Atom) -> bool {
    let Some((comb, c)) = s.parts.get(i) else { return true };
    match comb {
        Comb::Child => dom.parent(n).is_some_and(|p| compound_hits(dom, p, c, scope) && outer_hits(dom, p, s, i + 1, scope)),
        Comb::Inside => {
            let mut at = dom.parent(n);
            while let Some(p) = at {
                if compound_hits(dom, p, c, scope) && outer_hits(dom, p, s, i + 1, scope) {
                    return true;
                }
                at = dom.parent(p);
            }
            false
        }
        Comb::Next => dom.before(n).is_some_and(|p| compound_hits(dom, p, c, scope) && outer_hits(dom, p, s, i + 1, scope)),
        Comb::After => {
            let mut at = dom.before(n);
            while let Some(p) = at {
                if compound_hits(dom, p, c, scope) && outer_hits(dom, p, s, i + 1, scope) {
                    return true;
                }
                at = dom.before(p);
            }
            false
        }
        Comb::Host => part_of(dom, n, &s.parts[i - 1].1, scope).is_some_and(|p| compound_hits(dom, p, c, scope) && outer_hits(dom, p, s, i + 1, scope)),
    }
}

/// The element whose shadow root has `n`.
fn host(dom: &Dom, n: NodeId) -> Option<NodeId> {
    let scope = dom.node(n).scope;
    core::iter::successors(dom.parent(n), |p| dom.parent(*p)).find(|p| scope != 0 && dom.node(*p).shadow && dom.node(*p).tag == scope)
}

/// The element that the rules of `scope` know `n` by, as the part `c` asks for.
fn part_of(dom: &Dom, n: NodeId, c: &Compound, scope: Atom) -> Option<NodeId> {
    let wanted = c.pseudos.iter().find_map(|p| if let Pseudo::Part(l) = p { Some(l) } else { None })?;
    let mut names: Vec<&str> = dom.get(n, "part")?.split_ascii_whitespace().collect();
    let own = dom.node(n).scope == scope;
    let mut at = host(dom, n)?;
    while !own && dom.node(at).scope != scope {
        let given = dom.get(at, "exportparts")?;
        names = given.split(',').filter_map(|e| {
            let (from, to) = e.split_once(':').unwrap_or((e, e));
            names.contains(&from.trim()).then(|| to.trim())
        }).collect();
        at = host(dom, at)?;
    }
    wanted.iter().all(|w| names.contains(&dom.atoms.name(*w))).then_some(at)
}

fn compound_hits(dom: &Dom, n: NodeId, c: &Compound, scope: Atom) -> bool {
    let node = dom.node(n);
    (c.tag == 0 || c.tag == node.tag)
        && (c.id == 0 || c.id == node.id)
        && c.classes.iter().all(|k| node.classes.contains(k))
        && c.attrs.iter().all(|a| {
            let Some(v) = node.attr(a.name) else { return false };
            if a.op == 0 {
                return true;
            }
            let low;
            let (v, w) = if a.fold {
                low = (v.to_ascii_lowercase(), a.value.to_ascii_lowercase());
                (low.0.as_str(), low.1.as_str())
            } else {
                (v, a.value.as_str())
            };
            match a.op {
                b'=' => v == w,
                b'~' => v.split_ascii_whitespace().any(|x| x == w),
                b'^' => !w.is_empty() && v.starts_with(w),
                b'$' => !w.is_empty() && v.ends_with(w),
                b'*' => !w.is_empty() && v.contains(w),
                b'|' => v == w || (v.starts_with(w) && v[w.len()..].starts_with('-')),
                _ => false,
            }
        })
        && c.pseudos.iter().all(|p| pseudo_hits(dom, n, p, scope))
}

fn pseudo_hits(dom: &Dom, n: NodeId, p: &Pseudo, scope: Atom) -> bool {
    let node = dom.node(n);
    let control = || matches!(dom.tag(n), "input" | "select" | "textarea" | "button" | "option" | "fieldset" | "optgroup");
    match p {
        Pseudo::Nth { a, b, of_type, last } => {
            let mut i = 1;
            let mut at = n;
            while let Some(s) = if *last { dom.after(at) } else { dom.before(at) } {
                at = s;
                if !of_type || dom.node(s).tag == node.tag {
                    i += 1;
                }
                if *a == 0 && i > *b {
                    return false;
                }
            }
            let d = i - b;
            if *a == 0 { d == 0 } else { d % a == 0 && d / a >= 0 }
        }
        Pseudo::Not(l) => !l.iter().any(|s| selector_hits(dom, n, s, scope)),
        Pseudo::Is(l) => l.iter().any(|s| selector_hits(dom, n, s, scope)),
        Pseudo::Has(l) => l.iter().any(|(k, s)| match k {
            Comb::Next => dom.after(n).is_some_and(|m| selector_hits(dom, m, s, scope)),
            Comb::After => {
                let mut at = dom.after(n);
                while let Some(m) = at {
                    if selector_hits(dom, m, s, scope) {
                        return true;
                    }
                    at = dom.after(m);
                }
                false
            }
            _ => below(dom, n, s, *k == Comb::Child, scope),
        }),
        Pseudo::Host(l) => node.shadow && node.tag == scope && (l.is_empty() || l.iter().any(|s| selector_hits(dom, n, s, scope))),
        Pseudo::Slotted(l) => core::iter::successors(dom.parent(n), |p| dom.parent(*p)).take_while(|p| dom.tag(*p) == "slot").any(|p| dom.node(p).scope == scope) && l.iter().any(|s| selector_hits(dom, n, s, scope)),
        // Whose it is, is asked on the way to its host.
        Pseudo::Part(_) => dom.get(n, "part").is_some(),
        Pseudo::Root => node.parent.is_none(),
        Pseudo::Empty => node.kids.is_empty(),
        Pseudo::Hover => dom.hover.contains(&n),
        Pseudo::Active => dom.pressed && dom.hover.contains(&n),
        Pseudo::Focus => dom.focus == Some(n),
        Pseudo::FocusWithin => {
            let mut at = dom.focus;
            while let Some(f) = at {
                if f == n {
                    return true;
                }
                at = dom.parent(f);
            }
            false
        }
        Pseudo::Checked => dom.has(n, "checked") || (dom.tag(n) == "option" && dom.has(n, "selected")),
        Pseudo::Disabled => control() && dom.has(n, "disabled"),
        Pseudo::Enabled => control() && !dom.has(n, "disabled"),
        Pseudo::Link => dom.tag(n) == "a" && dom.has(n, "href"),
        Pseudo::NoText => dom.has(n, "placeholder") && dom.get(n, "value").unwrap_or("").is_empty(),
        Pseudo::Required => dom.has(n, "required"),
        Pseudo::Optional => control() && !dom.has(n, "required"),
        Pseudo::Open => dom.has(n, "open") || dom.has(n, "data-popover-open"),
        Pseudo::Never => false,
    }
}

fn below(dom: &Dom, n: NodeId, s: &Selector, direct: bool, scope: Atom) -> bool {
    dom.node(n).kids.iter().any(|&k| dom.node(k).tag != 0 && (selector_hits(dom, k, s, scope) || (!direct && below(dom, k, s, false, scope))))
}
