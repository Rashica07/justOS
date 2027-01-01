//! Boxes: what the document becomes once styled, and where each one goes.
//!
//! Every box knows its place inside its parent's, so moving one moves all it
//! holds. What is positioned absolutely hangs from the box it is placed by.

use crate::inline::{self, is_right, Item, Run, What};
use crate::style::{Align, Display, Flow, Item as Piece, Piece as Content, Place, Pos, Side, Style, Track};
use crate::text::{line_height, Meter};
use crate::value::Len;
use crate::{Dom, NodeId, Page, Pictures};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

pub type Id = usize;

#[derive(Debug)]
pub enum Kind {
    Block,
    Lines(Run),
    Flex,
    Grid,
    Table,
    /// A picture, by name, and its own size: width, height, their ratio.
    Picture(Rc<str>, Option<f32>, Option<f32>, Option<f32>),
    Control(Control),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Field,
    Area,
    Select,
    Check,
    Radio,
    Range,
    Bar,
}

#[derive(Debug)]
pub struct Bx {
    pub node: Option<NodeId>,
    pub style: Rc<Style>,
    pub parent: Id,
    pub kids: Vec<Id>,
    /// Where its border starts, from its parent's.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub kind: Kind,
    pub marker: Option<String>,
    /// The opacity of what is between it and the box it hangs from.
    pub fade: f32,
    /// Border and padding.
    pub edge: [f32; 4],
    margin: [Option<f32>; 4],
    last: Option<(u32, u32, u32)>,
    memo: Vec<((u32, u32, u32), f32)>,
    around: Option<(f32, f32)>,
    /// Whether a child's height is a share of its own.
    leans: bool,
    /// Table cells: how many columns and rows.
    spans: (usize, usize),
    /// How much room its insides take, when it scrolls.
    pub inside: (f32, f32),
    /// What it paints, all it holds included: left, top, right, bottom.
    pub reach: [f32; 4],
    /// For a stacking context: what is painted in it apart, in order.
    pub layers: Vec<Id>,
    pub layered: bool,
    /// How far its shadows go past it.
    pub spill: f32,
}

impl Bx {
    /// A margin, once it is known.
    pub fn side(&self, i: usize) -> f32 {
        self.margin[i].unwrap_or(0.0)
    }

    /// Whether its insides are painted together, apart from the rest.
    pub fn context(&self) -> bool {
        let s = &self.style;
        s.opacity < 1.0 || self.fade < 1.0 || s.moved() || s.pos == Pos::Fixed || s.pos == Pos::Sticky || s.z.is_some() || !matches!(s.mask, crate::style::Img::None) || s.cut.is_some() || !s.filter.is_empty()
    }

    pub fn scrolls(&self) -> bool {
        self.style.flow[0] == Flow::Scroll || self.style.flow[1] == Flow::Scroll
    }

    pub fn clips(&self) -> bool {
        self.style.flow[0] != Flow::Visible || self.style.flow[1] != Flow::Visible
    }
}

#[derive(Default)]
pub struct Boxes {
    pub all: Vec<Bx>,
}

impl Boxes {
    /// Like [`Boxes::swap`]; gives the places of the page that look different for it:
    /// `None` when that is not known.
    pub fn swap_seen(&mut self, by: &BTreeMap<usize, Rc<Style>>, spots: &BTreeMap<usize, crate::paint::Spot>, dom: &Dom) -> Option<Vec<[f32; 4]>> {
        let mut ids = Vec::new();
        let mut known = true;
        for (i, b) in self.all.iter().enumerate() {
            if by.contains_key(&(Rc::as_ptr(&b.style) as usize)) {
                known &= b.style.moving || b.style.motion.is_some();
                // Theirs is the background of the window.
                known &= !b.node.is_some_and(|n| matches!(dom.tag(n), "html" | "body"));
                ids.push(i);
            }
            if let Kind::Lines(run) = &b.kind {
                known &= !run.spans.iter().any(|s| !Rc::ptr_eq(&s.style, &b.style) && by.contains_key(&(Rc::as_ptr(&s.style) as usize)));
            }
        }
        let mut out = Vec::new();
        let look = |all: &[Bx], out: &mut Vec<[f32; 4]>| {
            for i in &ids {
                let (Some(p), b) = (spots.get(i), &all[*i]) else { continue };
                if p.tilted {
                    return false;
                }
                let q = turned(b);
                let k = b.spill + 1.0;
                out.push([q[0] - b.x + p.x - k, q[1] - b.y + p.y - k, q[2] - b.x + p.x + k, q[3] - b.y + p.y + k]);
            }
            true
        };
        known &= look(&self.all, &mut out);
        self.swap(by);
        known &= look(&self.all, &mut out);
        known.then_some(out)
    }

    /// Puts styles that only look different in place of the old ones.
    pub fn swap(&mut self, by: &BTreeMap<usize, Rc<Style>>) {
        for b in &mut self.all {
            if let Some(s) = by.get(&(Rc::as_ptr(&b.style) as usize)) {
                b.style = s.clone();
            }
            if let Kind::Lines(run) = &mut b.kind {
                for sp in &mut run.spans {
                    if let Some(s) = by.get(&(Rc::as_ptr(&sp.style) as usize)) {
                        sp.style = s.clone();
                    }
                }
            }
        }
        // What is painted apart may have changed.
        finish(&mut self.all);
    }
}

/// The floats of a block, and the room they leave.
#[derive(Default)]
pub struct Floats {
    /// Top, bottom, inner edge.
    left: Vec<(f32, f32, f32)>,
    right: Vec<(f32, f32, f32)>,
}

impl Floats {
    /// What is free from `y` down `h`, between `a` and `b`.
    pub fn room(&self, y: f32, h: f32, a: f32, b: f32) -> (f32, f32) {
        let hit = |f: &&(f32, f32, f32)| f.0 < y + h - 0.01 && f.1 > y + 0.01;
        let l = self.left.iter().filter(hit).map(|f| f.2).fold(a, f32::max);
        let r = self.right.iter().filter(hit).map(|f| f.2).fold(b, f32::min);
        (l, r.max(l))
    }

    /// Where the first float still there at `y` ends.
    pub fn next_edge(&self, y: f32) -> Option<f32> {
        let below = self.left.iter().chain(&self.right).filter(|f| f.0 <= y + 0.01 && f.1 > y + 0.01).map(|f| f.1);
        below.fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.min(v))))
    }

    pub fn bottom(&self, side: Side) -> f32 {
        let end = |v: &Vec<(f32, f32, f32)>| v.iter().map(|f| f.1).fold(0.0, f32::max);
        match side {
            Side::None => 0.0,
            Side::Left => end(&self.left),
            Side::Right => end(&self.right),
            Side::Both => end(&self.left).max(end(&self.right)),
        }
    }

    /// Places `id`, already laid out, between `a` and `b` at `y` or below.
    /// `ox`, `oy` is where its parent's insides start.
    #[allow(clippy::too_many_arguments)]
    pub fn place(&mut self, l: &mut Lay<'_>, id: Id, a: f32, b: f32, y: f32, ox: f32, oy: f32) {
        let bx = &l.b[id];
        let (w, h) = (bx.w + bx.side(1) + bx.side(3), bx.h + bx.side(0) + bx.side(2));
        // Never above one that came before.
        let before = self.left.iter().chain(&self.right).map(|f| f.0).fold(y, f32::max);
        let mut y = before.max(self.bottom(bx.style.clear));
        loop {
            let (lo, hi) = self.room(y, h.max(1.0), a, b);
            if hi - lo + 0.01 >= w || (hi - lo) >= b - a - 0.01 {
                let x = if is_right(&bx.style) { hi - w } else { lo };
                let (ml, mt) = (bx.side(3), bx.side(0));
                if is_right(&bx.style) {
                    self.right.push((y, y + h, x));
                } else {
                    self.left.push((y, y + h, x + w));
                }
                l.b[id].x = x - ox + ml;
                l.b[id].y = y - oy + mt;
                return;
            }
            y = match self.next_edge(y) {
                Some(n) => n,
                None => y + 1.0,
            };
        }
    }
}

/// Margins that touch become one: the largest, and the most negative.
#[derive(Clone, Copy, Default)]
struct Touching(f32, f32);

impl Touching {
    fn add(&mut self, m: f32) {
        self.0 = self.0.max(m);
        self.1 = self.1.min(m);
    }

    fn join(&mut self, o: Touching) {
        self.0 = self.0.max(o.0);
        self.1 = self.1.min(o.1);
    }

    fn sum(self) -> f32 {
        self.0 + self.1
    }
}

pub struct Lay<'a> {
    pub b: Vec<Bx>,
    dom: &'a Dom,
    pub meter: &'a Meter,
    pics: &'a dyn Pictures,
    zoom: f32,
    base: &'a str,
    counters: BTreeMap<String, Vec<i32>>,
    /// The boxes absolute ones may hang from, outermost first, with the
    /// opacity gathered since each.
    holders: Vec<(Id, f32)>,
}

/// Collects the children of a box.
struct Sink {
    id: Id,
    kids: Vec<Id>,
    run: Option<Run>,
    /// Flex and grid: each child on its own.
    laid: bool,
}

impl Page {
    pub(crate) fn lay_out(&mut self, root: NodeId, pics: &dyn Pictures) {
        let boxes = core::mem::take(&mut self.boxes.all);
        drop(boxes);
        let (w, h) = (self.env.w, self.env.h);
        let mut l = Lay { b: Vec::new(), dom: &self.dom, meter: &self.meter, pics, zoom: self.env.zoom, base: &self.base, counters: BTreeMap::new(), holders: Vec::new() };
        // The window: what is fixed hangs from it.
        let window = Style { display: Display::FlowRoot, pos: Pos::Relative, ..Style::default() };
        let top = l.new_box(None, Rc::new(window), 0);
        l.holders.push((top, 1.0));
        let mut sink = Sink { id: top, kids: Vec::new(), run: None, laid: false };
        l.element(root, 0, &mut sink);
        l.finish_sink(sink);
        l.frame(top, w);
        // Shares of a height are of the window; the page is as tall as it is.
        l.lay(top, w, Some(h), Some(h));
        l.b[top].h = l.b[top].inside.1;
        l.hang(top, w, h);
        finish(&mut l.b);
        let mut all = l.b;
        let r = all.first().map_or([0.0; 4], |b| b.reach);
        self.height = all[0].h.max(r[3]);
        self.width = r[2].max(w);
        // The page's own background covers the window.
        if let Some(b) = all.get_mut(0) {
            b.h = self.height;
        }
        self.boxes.all = all;
    }
}

fn block_level(d: Display) -> bool {
    !matches!(d, Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineGrid | Display::InlineTable | Display::Contents)
}

impl Lay<'_> {
    /// How large a picture is on this page.
    fn size_of(&self, name: &str) -> Option<(f32, f32)> {
        self.pics.size(name).map(|s| (s.0 * self.zoom, s.1 * self.zoom))
    }

    fn new_box(&mut self, node: Option<NodeId>, style: Rc<Style>, parent: Id) -> Id {
        let kind = match style.display {
            Display::Flex | Display::InlineFlex => Kind::Flex,
            Display::Grid | Display::InlineGrid => Kind::Grid,
            Display::Table | Display::InlineTable => Kind::Table,
            _ => Kind::Block,
        };
        self.b.push(Bx {
            node,
            style,
            parent,
            kids: Vec::new(),
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            kind,
            marker: None,
            fade: 1.0,
            edge: [0.0; 4],
            margin: [Some(0.0); 4],
            last: None,
            memo: Vec::new(),
            around: None,
            leans: false,
            spans: (1, 1),
            inside: (0.0, 0.0),
            reach: [0.0; 4],
            layers: Vec::new(),
            layered: false,
            spill: 0.0,
        });
        self.b.len() - 1
    }

    // ------------------------------------------------ from nodes to boxes

    /// Whether something in an inline element stands on lines of its own.
    fn holds_block(&self, n: NodeId) -> bool {
        self.dom.node(n).kids.iter().any(|&k| {
            let Some(l) = &self.dom.node(k).looks else { return false };
            let s = &l.own;
            if s.display == Display::None || s.out_of_flow() || s.float != Side::None || self.dom.tag(k) == "br" {
                return false;
            }
            block_level(s.display) || matches!(s.display, Display::Inline | Display::Contents) && self.holds_block(k)
        })
    }

    /// Whether something absolute hangs from an inline element.
    fn holds_abs(&self, n: NodeId) -> bool {
        self.dom.node(n).kids.iter().any(|&k| self.dom.node(k).looks.as_ref().is_some_and(|l| l.own.display != Display::None && (l.own.pos == Pos::Absolute || l.own.pos == Pos::Static && self.holds_abs(k))))
            || self.dom.node(n).looks.as_ref().is_some_and(|l| [&l.before, &l.after].into_iter().flatten().any(|p| p.pos == Pos::Absolute))
    }

    fn element(&mut self, n: NodeId, span: usize, to: &mut Sink) {
        let node = self.dom.node(n);
        if node.tag == 0 {
            if !node.text.is_empty() {
                let from = to.run.as_ref().map_or(0, |r| r.text.len()) as u32;
                self.text(&node.text, span, to);
                if let Some(r) = &mut to.run {
                    r.marks.push((from, n));
                }
            }
            return;
        }
        let Some(looks) = node.looks.clone() else { return };
        let s = looks.own.clone();
        if s.display == Display::None || s.display == Display::Column {
            return;
        }
        for (name, v) in &s.counter_reset {
            self.counters.entry(name.clone()).or_default().push(*v);
        }
        for (name, v) in &s.counter_add {
            let all = self.counters.entry(name.clone()).or_default();
            match all.last_mut() {
                Some(c) => *c += v,
                None => all.push(*v),
            }
        }
        let tag = self.dom.tag(n);
        if tag == "br" {
            let run = self.run(to);
            run.marks.push((run.text.len() as u32, n));
            run.new_line();
            return;
        }
        if s.display == Display::Contents {
            self.inside(n, span, to);
            return;
        }
        let whole = self.whole(n, tag, &s);
        let mut display = s.display;
        if display == Display::Inline && whole.is_none() {
            if to.laid || self.holds_block(n) {
                display = Display::Block;
            } else if s.opacity < 1.0 || s.bg_text || s.pos != Pos::Static && self.holds_abs(n) {
                display = Display::InlineBlock;
            }
        }
        if display == Display::Inline && whole.is_none() && !s.out_of_flow() && s.float == Side::None {
            self.run(to);
            let up = span.min(to.run.as_ref().map_or(0, |r| r.spans.len() - 1));
            let me = self.run(to).open(Some(n), s.clone(), up);
            self.inside(n, me, to);
            // Blocks inside are never here, so the run is the same one.
            if let Some(r) = &mut to.run {
                r.close(me);
            }
            return;
        }
        if to.laid && !block_level(display) {
            display = Display::Block;
        }
        let id = self.new_box(Some(n), s.clone(), to.id);
        if let Some(k) = whole {
            self.b[id].kind = k;
        } else {
            let holds = s.pos != Pos::Static;
            if holds {
                self.holders.push((id, 1.0));
            } else if s.opacity < 1.0 {
                if let Some(h) = self.holders.last_mut() {
                    h.1 *= s.opacity;
                }
            }
            if matches!(self.b[id].kind, Kind::Table) {
                self.table(id, n);
            } else {
                let laid = matches!(self.b[id].kind, Kind::Flex | Kind::Grid);
                let mut sink = Sink { id, kids: Vec::new(), run: None, laid };
                if display == Display::ListItem {
                    self.mark(id, n, &looks, &mut sink);
                }
                self.inside(n, 0, &mut sink);
                self.finish_sink(sink);
            }
            if holds {
                self.holders.pop();
            } else if s.opacity < 1.0 {
                if let Some(h) = self.holders.last_mut() {
                    h.1 /= s.opacity.max(0.0001);
                }
            }
        }
        self.put(id, span, block_level(display), to);
    }

    /// Puts a box among its siblings, or in the text it is in.
    fn put(&mut self, id: Id, span: usize, block: bool, to: &mut Sink) {
        let s = self.b[id].style.clone();
        if s.out_of_flow() {
            // It hangs from the box that places it; a mark stays here.
            let mark = self.new_box(None, Rc::new(Style { pos: Pos::Absolute, ..Style::default() }), to.id);
            self.b[mark].spans = (id, 0);
            let (holder, fade) = if s.pos == Pos::Fixed { (0, 1.0) } else { *self.holders.last().unwrap_or(&(0, 1.0)) };
            self.b[id].parent = holder;
            self.b[id].fade = fade;
            self.b[id].spans = (mark, 0);
            self.b[holder].kids.push(id);
            match &mut to.run {
                Some(r) => r.items.push(Item::Abs(mark)),
                None => to.kids.push(mark),
            }
        } else if s.float != Side::None && !to.laid {
            match &mut to.run {
                Some(r) if !r.blank() => r.items.push(Item::Float(id)),
                _ => to.kids.push(id),
            }
        } else if block {
            self.flush(to);
            to.kids.push(id);
        } else {
            let up = span.min(to.run.as_ref().map_or(0, |r| r.spans.len() - 1));
            self.run(to).atom(id, up);
        }
    }

    fn text(&mut self, text: &str, span: usize, to: &mut Sink) {
        let blank = text.bytes().all(|b| matches!(b, b' ' | b'\n' | b'\t' | b'\r'));
        if blank && to.run.is_none() && (to.laid || !matches!(self.b[to.id].style.space, crate::style::Space::Pre | crate::style::Space::PreWrap)) {
            return;
        }
        let meter = self.meter;
        let run = self.run(to);
        let span = span.min(run.spans.len() - 1);
        run.push(span, text, meter);
    }

    fn run<'s>(&mut self, to: &'s mut Sink) -> &'s mut Run {
        let b = &self.b[to.id];
        to.run.get_or_insert_with(|| Run::new(b.node, b.style.clone()))
    }

    /// Ends the text before a block: it becomes a box of its own.
    fn flush(&mut self, to: &mut Sink) {
        let Some(mut run) = to.run.take() else { return };
        if run.blank() {
            to.kids.extend(run.items.iter().filter_map(|i| if let Item::Abs(id) = i { Some(*id) } else { None }));
            return;
        }
        let style = Rc::new(Style { display: Display::Block, ..self.b[to.id].style.child() });
        // Where it is decides how its lines are set, not what it looks like.
        run.spans[0].style = style.clone();
        let id = self.new_box(None, style, to.id);
        self.adopt(&run, id);
        self.b[id].kind = Kind::Lines(run);
        to.kids.push(id);
    }

    fn adopt(&mut self, run: &Run, id: Id) {
        for i in &run.items {
            if let Item::Atom { id: k, .. } | Item::Float(k) | Item::Abs(k) = i {
                self.b[*k].parent = id;
            }
        }
    }

    fn finish_sink(&mut self, mut to: Sink) {
        let id = to.id;
        if to.kids.is_empty() && !to.laid {
            if let Some(run) = to.run.take() {
                self.adopt(&run, id);
                self.b[id].kind = Kind::Lines(run);
            }
        } else {
            self.flush(&mut to);
        }
        for &k in &to.kids {
            self.b[k].parent = id;
        }
        let leans = to.kids.iter().any(|&k| self.b[k].style.h.relative() || self.b[k].style.min_h.relative());
        let inline = if let Kind::Lines(r) = &self.b[id].kind { r.items.iter().any(|i| matches!(i, Item::Atom { id, .. } if self.b[*id].style.h.relative())) } else { false };
        let b = &mut self.b[id];
        b.leans = leans || inline;
        // Absolute ones, already there, are painted after.
        to.kids.append(&mut b.kids);
        b.kids = to.kids;
    }

    /// The children of `n`, with what CSS adds before and after them.
    fn inside(&mut self, n: NodeId, span: usize, to: &mut Sink) {
        let looks = self.dom.node(n).looks.clone();
        let (before, after) = looks.map_or((None, None), |l| (l.before, l.after));
        let depth: BTreeMap<String, usize> = self.counters.iter().map(|(k, v)| (k.clone(), v.len())).collect();
        if let Some(s) = before {
            self.added(n, s, span, to);
        }
        for i in 0..self.dom.node(n).kids.len() {
            self.element(self.dom.node(n).kids[i], span, to);
        }
        if let Some(s) = after {
            self.added(n, s, span, to);
        }
        for (k, v) in &mut self.counters {
            v.truncate(depth.get(k).copied().unwrap_or(0).max(1));
        }
    }

    /// `::before` or `::after`.
    fn added(&mut self, n: NodeId, s: Rc<Style>, span: usize, to: &mut Sink) {
        for (name, v) in &s.counter_add {
            let all = self.counters.entry(name.clone()).or_default();
            match all.last_mut() {
                Some(c) => *c += v,
                None => all.push(*v),
            }
        }
        let mut text = String::new();
        let mut url = None;
        for p in s.content.iter().flatten() {
            match p {
                Content::Text(t) => text.push_str(t),
                Content::Attr(a) => text.push_str(self.dom.get(n, a).unwrap_or("")),
                Content::Counter(c) => text.push_str(&self.counters.get(c).and_then(|v| v.last()).unwrap_or(&0).to_string()),
                Content::Url(u) => url = Some(u.clone()),
            }
        }
        if s.display == Display::Inline && !s.out_of_flow() && s.float == Side::None && url.is_none() && !to.laid {
            self.run(to);
            let up = span.min(to.run.as_ref().map_or(0, |r| r.spans.len() - 1));
            let me = self.run(to).open(Some(n), s, up);
            self.text(&text, me, to);
            if let Some(r) = &mut to.run {
                r.close(me);
            }
            return;
        }
        let id = self.new_box(Some(n), s.clone(), to.id);
        if let Some(u) = url {
            let size = self.size_of(&u);
            self.b[id].kind = Kind::Picture(u, size.map(|s| s.0), size.map(|s| s.1), size.map(|s| s.0 / s.1.max(1.0)));
        } else {
            let mut sink = Sink { id, kids: Vec::new(), run: None, laid: matches!(self.b[id].kind, Kind::Flex | Kind::Grid) };
            if !text.is_empty() {
                self.text(&text, 0, &mut sink);
            }
            self.finish_sink(sink);
        }
        self.put(id, span, block_level(s.display) || to.laid, to);
    }

    /// The bullet or the number of a list item.
    fn mark(&mut self, id: Id, n: NodeId, looks: &crate::Looks, to: &mut Sink) {
        let s = &looks.own;
        let number = |me: &Self| {
            let d = me.dom;
            let mut i = 1;
            let Some(p) = d.parent(n) else { return 1 };
            let reversed = d.has(p, "reversed");
            let items = || d.node(p).kids.iter().copied().filter(|k| d.tag(*k) == "li");
            if let Some(v) = d.get(p, "start").and_then(|v| v.trim().parse::<i32>().ok()) {
                i = v;
            } else if reversed {
                i = items().count() as i32;
            }
            for k in items() {
                if let Some(v) = d.get(k, "value").and_then(|v| v.trim().parse::<i32>().ok()) {
                    i = v;
                }
                if k == n {
                    break;
                }
                i += if reversed { -1 } else { 1 };
            }
            i
        };
        let marker = looks.marker.as_ref().and_then(|m| m.content.as_ref()).map(|c| c.iter().filter_map(|p| if let Content::Text(t) = p { Some(t.as_str()) } else { None }).collect::<String>());
        let text = match marker {
            Some(t) => t,
            None => match s.list {
                0 => return,
                1 => String::from("•"),
                2 => String::from("◦"),
                3 => String::from("▪"),
                9 => String::from(if self.dom.parent(n).is_some_and(|p| self.dom.has(p, "open")) { "▾ " } else { "▸ " }),
                k => format!("{}.", numeral(number(self), k)),
            },
        };
        if s.list_inside {
            let text = if text.ends_with(' ') { text } else { format!("{text} ") };
            self.text(&text, 0, to);
        } else {
            self.b[id].marker = Some(text);
        }
    }

    /// An element shown whole: a picture, or a control of a form.
    fn whole(&mut self, n: NodeId, tag: &str, s: &Style) -> Option<Kind> {
        let d = self.dom;
        let attr = |name: &str| d.get(n, name).and_then(crate::value::number).filter(|v| !v.1.starts_with('%')).map(|v| v.0);
        let picture = |name: String, size: Option<(f32, f32)>| {
            let (w, h) = (size.map(|s| s.0), size.map(|s| s.1));
            // Until it is there, its attributes tell its shape.
            let ratio = size.filter(|s| s.1 > 0.0).map(|s| s.0 / s.1).or_else(|| attr("width").zip(attr("height")).filter(|(_, h)| *h > 0.0).map(|(w, h)| w / h));
            Some(Kind::Picture(Rc::from(name.as_str()), w, h, ratio))
        };
        Some(match tag {
            "img" => {
                let src = d.get(n, "src").filter(|s| !s.is_empty());
                let name = src.map(|u| if u.starts_with("data:") { String::from(u) } else { crate::absolute(self.base, u) }).unwrap_or_default();
                let state = self.pics.state(&name);
                // Its words, where there is no picture.
                if let Some(alt) = d.get(n, "alt").filter(|a| !a.trim().is_empty() && (src.is_none() || state == Some(false))) {
                    let mut run = Run::new(Some(n), Rc::new(s.clone()));
                    run.push(0, alt, self.meter);
                    return Some(Kind::Lines(run));
                }
                // One that may wait is asked for when it comes into sight, if
                // its room is known.
                if state.is_none() && d.get(n, "loading") == Some("lazy") && attr("width").is_some() && attr("height").is_some() {
                    return picture(name, None);
                }
                let dense = attr("data-density").filter(|k| *k > 0.0).unwrap_or(1.0);
                let size = self.size_of(&name).map(|s| (s.0 / dense, s.1 / dense));
                return picture(name, size);
            }
            "input" => match d.get(n, "type").unwrap_or("text").to_ascii_lowercase().as_str() {
                "hidden" => return None,
                "checkbox" => Kind::Control(Control::Check),
                "radio" => Kind::Control(Control::Radio),
                "range" => Kind::Control(Control::Range),
                "image" => {
                    let name = crate::absolute(self.base, d.get(n, "src").unwrap_or(""));
                    let size = self.size_of(&name);
                    return picture(name, size);
                }
                t @ ("submit" | "reset" | "button" | "file") => {
                    // As a button: text in the middle.
                    let text = d.get(n, "value").filter(|v| t != "file" || !v.is_empty()).unwrap_or(match t {
                        "submit" => "Submit",
                        "reset" => "Reset",
                        "file" => "Choose file…",
                        _ => "",
                    });
                    let mut style = s.clone();
                    style.text_align = Align::Center;
                    style.space = crate::style::Space::NoWrap;
                    let mut run = Run::new(Some(n), Rc::new(style));
                    run.push(0, text, self.meter);
                    Kind::Lines(run)
                }
                _ => Kind::Control(Control::Field),
            },
            "textarea" => Kind::Control(Control::Area),
            "select" => Kind::Control(Control::Select),
            "progress" | "meter" => Kind::Control(Control::Bar),
            "svg" => {
                let text = d.text(n);
                let shape = |i: usize| d.get(n, "viewBox").or(d.get(n, "viewbox")).and_then(|v| v.split([' ', ',']).filter(|p| !p.is_empty()).nth(i)).and_then(crate::value::num);
                let ratio = shape(2).zip(shape(3)).filter(|(_, h)| *h > 0.0).map(|(w, h)| w / h);
                let c = s.color;
                let hex = format!("#{:06x}", c & 0xFF_FFFF);
                let mut text = text.replace("currentColor", &hex).replace("currentcolor", &hex);
                // What CSS says goes for the whole picture.
                let mut extra = String::new();
                if let Some(f) = s.fill.map(|f| s.shade(f)) {
                    extra.push_str(&if f == 0 { String::from(" fill=\"none\"") } else { format!(" fill=\"#{:06x}\"", f & 0xFF_FFFF) });
                }
                if let Some(f) = s.stroke.map(|f| s.shade(f)) {
                    extra.push_str(&if f == 0 { String::from(" stroke=\"none\"") } else { format!(" stroke=\"#{:06x}\"", f & 0xFF_FFFF) });
                }
                if !extra.is_empty() && text.starts_with("<svg") {
                    text.insert_str(4, &extra);
                }
                Kind::Picture(Rc::from(format!("svg:{text}").as_str()), attr("width"), attr("height"), ratio.or(attr("width").zip(attr("height")).map(|(w, h)| w / h.max(1.0))))
            }
            "video" | "canvas" | "iframe" | "embed" | "object" | "audio" => {
                let film = d.get(n, "data-film").map(String::from);
                let poster = film.or_else(|| d.get(n, if tag == "canvas" { "data-picture" } else { "poster" }).filter(|p| !p.is_empty()).map(|p| if p.starts_with("data:") { String::from(p) } else { crate::absolute(self.base, p) })).unwrap_or_default();
                let size = if tag == "video" { self.size_of(&poster) } else { None };
                let (w, h) = (attr("width").or(size.map(|s| s.0)).unwrap_or(300.0), attr("height").or(size.map(|s| s.1)).unwrap_or(if tag == "audio" { 40.0 } else { 150.0 }));
                if tag == "audio" && !d.has(n, "controls") {
                    return Some(Kind::Picture(Rc::from(""), Some(0.0), Some(0.0), None));
                }
                let ratio = if matches!(tag, "video" | "canvas") && h > 0.0 { Some(w / h) } else { None };
                Kind::Picture(Rc::from(poster.as_str()), Some(w), Some(h), ratio)
            }
            _ => return None,
        })
    }

    // -------------------------------------------------------------- tables

    /// The rows of a table: its children, each holding its cells.
    fn table(&mut self, id: Id, n: NodeId) {
        let mut rows: [Vec<Id>; 3] = Default::default();
        let mut captions = Vec::new();
        self.rows(id, n, 1, &mut rows, &mut captions);
        let below = |l: &Self, c: Id| l.b[c].style.caption_below;
        let mut kids: Vec<Id> = captions.iter().copied().filter(|c| !below(self, *c)).collect();
        kids.extend(rows.into_iter().flatten());
        kids.extend(captions.iter().copied().filter(|c| below(self, *c)));
        let mut hung = core::mem::take(&mut self.b[id].kids);
        kids.append(&mut hung);
        self.b[id].kids = kids;
    }

    fn rows(&mut self, table: Id, n: NodeId, group: usize, rows: &mut [Vec<Id>; 3], captions: &mut Vec<Id>) {
        // Cells with no row around them share one.
        let mut loose: Vec<NodeId> = Vec::new();
        for i in 0..self.dom.node(n).kids.len() {
            let k = self.dom.node(n).kids[i];
            let Some(looks) = self.dom.node(k).looks.clone() else {
                loose.push(k);
                continue;
            };
            let s = looks.own;
            match s.display {
                Display::None | Display::Column => {}
                Display::RowGroup | Display::HeadGroup | Display::FootGroup => {
                    self.loose(table, &mut loose, &mut rows[group]);
                    let g = match s.display {
                        Display::HeadGroup => 0,
                        Display::FootGroup => 2,
                        _ => 1,
                    };
                    self.rows(table, k, g, rows, captions);
                }
                Display::Row => {
                    self.loose(table, &mut loose, &mut rows[group]);
                    let row = self.new_box(Some(k), s.clone(), table);
                    let holds = s.pos != Pos::Static;
                    if holds {
                        self.holders.push((row, 1.0));
                    }
                    let kids = self.dom.node(k).kids.clone();
                    let mut cells = self.cells_of(row, &kids);
                    if holds {
                        self.holders.pop();
                    }
                    cells.append(&mut self.b[row].kids);
                    self.b[row].kids = cells;
                    rows[group].push(row);
                }
                Display::Caption => {
                    let mut sink = Sink { id: table, kids: Vec::new(), run: None, laid: false };
                    self.element(k, 0, &mut sink);
                    captions.append(&mut sink.kids);
                }
                _ => loose.push(k),
            }
        }
        self.loose(table, &mut loose, &mut rows[group]);
    }

    /// A row for what has none around it.
    fn loose(&mut self, table: Id, nodes: &mut Vec<NodeId>, rows: &mut Vec<Id>) {
        let nodes = core::mem::take(nodes);
        if nodes.iter().any(|&n| !self.blank(n)) {
            let row = self.plain_row(table);
            let mut cells = self.cells_of(row, &nodes);
            cells.append(&mut self.b[row].kids);
            self.b[row].kids = cells;
            rows.push(row);
        }
    }

    fn blank(&self, n: NodeId) -> bool {
        let n = self.dom.node(n);
        n.looks.is_none() && n.text.trim().is_empty()
    }

    /// The cells of a row: what is between two of them shares one.
    fn cells_of(&mut self, row: Id, nodes: &[NodeId]) -> Vec<Id> {
        let mut out = Vec::new();
        let mut i = 0;
        let is = |l: &Self, n: NodeId| l.dom.node(n).looks.as_ref().map(|l| l.own.display);
        while i < nodes.len() {
            if self.blank(nodes[i]) || is(self, nodes[i]) == Some(Display::None) {
                i += 1;
                continue;
            }
            let from = i;
            i += 1;
            if is(self, nodes[from]) != Some(Display::Cell) {
                while i < nodes.len() && is(self, nodes[i]) != Some(Display::Cell) {
                    i += 1;
                }
            }
            out.push(self.cell(row, &nodes[from..i]));
        }
        out
    }

    fn plain_row(&mut self, table: Id) -> Id {
        let s = Style { display: Display::Row, ..self.b[table].style.child() };
        self.new_box(None, Rc::new(s), table)
    }

    fn cell(&mut self, row: Id, nodes: &[NodeId]) -> Id {
        let n = nodes[0];
        let is = self.dom.node(n).looks.as_ref().is_some_and(|l| l.own.display == Display::Cell);
        let id = if is {
            let mut sink = Sink { id: row, kids: Vec::new(), run: None, laid: true };
            self.element(n, 0, &mut sink);
            sink.kids.pop()
        } else {
            None
        };
        let id = id.unwrap_or_else(|| {
            let s = Style { display: Display::Cell, ..self.b[row].style.child() };
            let id = self.new_box(None, Rc::new(s), row);
            let mut sink = Sink { id, kids: Vec::new(), run: None, laid: false };
            for &n in nodes {
                self.element(n, 0, &mut sink);
            }
            self.finish_sink(sink);
            id
        });
        let count = |name: &str| if is { self.dom.get(n, name).and_then(crate::value::number).map_or(1, |v| (v.0 as usize).clamp(1, 1000)) } else { 1 };
        self.b[id].spans = (count("colspan"), count("rowspan"));
        self.b[id].parent = row;
        id
    }

    // --------------------------------------------------------------- sizes

    /// Works out the edges of `id` in a block `w` wide.
    fn frame(&mut self, id: Id, w: f32) {
        let s = self.b[id].style.clone();
        let b = &mut self.b[id];
        let mut edge = [0.0; 4];
        for i in 0..4 {
            edge[i] = s.edge(i) + s.padding[i].px(w).max(0.0);
            b.margin[i] = if s.margin[i].auto() { None } else { Some(s.margin[i].px(w)) };
        }
        if s.display == Display::Row {
            edge = [0.0; 4];
        }
        if edge != b.edge {
            b.edge = edge;
            b.last = None;
            b.memo.clear();
        }
    }

    fn across(&self, id: Id) -> f32 {
        self.b[id].edge[1] + self.b[id].edge[3]
    }

    fn down(&self, id: Id) -> f32 {
        self.b[id].edge[0] + self.b[id].edge[2]
    }

    /// A width of the style as one of the border box.
    fn wide(&mut self, id: Id, l: &Len, base: Option<f32>) -> Option<f32> {
        let extra = if self.b[id].style.border_box { 0.0 } else { self.across(id) };
        match l {
            Len::Auto => None,
            // What a picture holds is the picture.
            Len::Min | Len::Max | Len::Fit if matches!(self.b[id].kind, Kind::Picture(..)) => None,
            Len::Min => Some(self.around(id).0),
            Len::Max => Some(self.around(id).1),
            Len::Fit => {
                let (a, b) = self.around(id);
                Some(base.map_or(b, |w| b.min(w).max(a)))
            }
            l => l.at_opt(base).map(|v| (v + extra).max(self.across(id))),
        }
    }

    fn tall(&self, id: Id, l: &Len, base: Option<f32>) -> Option<f32> {
        let extra = if self.b[id].style.border_box { 0.0 } else { self.down(id) };
        match l {
            Len::Auto | Len::Min | Len::Max | Len::Fit => None,
            l => l.at_opt(base).map(|v| (v + extra).max(self.down(id))),
        }
    }

    fn hold_w(&mut self, id: Id, w: f32, base: Option<f32>) -> f32 {
        let s = self.b[id].style.clone();
        let w = self.wide(id, &s.max_w, base).map_or(w, |m| w.min(m));
        self.wide(id, &s.min_w, base).map_or(w, |m| w.max(m))
    }

    fn hold_h(&self, id: Id, h: f32, base: Option<f32>) -> f32 {
        let s = &self.b[id].style;
        let h = self.tall(id, &s.max_h, base).map_or(h, |m| h.min(m));
        self.tall(id, &s.min_h, base).map_or(h, |m| h.max(m))
    }

    /// The least and most width `id` wants, its margins too.
    pub fn outer(&mut self, id: Id) -> (f32, f32) {
        self.frame(id, 0.0);
        let m = self.b[id].side(1) + self.b[id].side(3);
        let (a, b) = self.asked(id);
        (a + m, b + m)
    }

    /// The least and most width of its border box, its own width counted.
    fn asked(&mut self, id: Id) -> (f32, f32) {
        let s = self.b[id].style.clone();
        let whole = matches!(self.b[id].kind, Kind::Picture(..));
        if whole {
            let (w, _) = self.picture(id, None, None);
            // One that may shrink asks for nothing.
            let least = if s.max_w.relative() || s.w.relative() { 0.0 } else { w };
            return (least, w);
        }
        let (a, b) = match self.wide(id, &s.w, None) {
            Some(w) => (w, w),
            None => self.around(id),
        };
        (self.hold_w(id, a, None), self.hold_w(id, b, None))
    }

    /// The width of what `id` holds, at the least and at the most, edges
    /// counted.
    fn around(&mut self, id: Id) -> (f32, f32) {
        if let Some(a) = self.b[id].around {
            return a;
        }
        let e = self.across(id);
        let s = self.b[id].style.clone();
        let (a, b) = match &mut self.b[id].kind {
            Kind::Lines(run) => {
                let run = core::mem::take(run);
                let r = inline::widths(self, &run);
                self.b[id].kind = Kind::Lines(run);
                r
            }
            Kind::Control(c) => {
                let c = *c;
                let w = self.control(id, c).0;
                (w, w)
            }
            Kind::Picture(..) => {
                let w = self.picture(id, None, None).0 - e;
                (w, w)
            }
            Kind::Table => {
                let cols = self.columns(id);
                let gaps = if s.collapse { 0.0 } else { s.spacing.0 * (cols.len() + 1) as f32 };
                // A column with a share wants a table in which it is that.
                let (mut most, mut share, mut rest) = (cols.iter().map(|c| c.1).sum::<f32>(), 0.0f32, 0.0f32);
                for c in &cols {
                    let p = c.2.min(100.0 - share);
                    if p > 0.0 {
                        most = most.max(c.1 * 100.0 / p);
                        share += p;
                    } else {
                        rest += c.1;
                    }
                }
                if rest > 0.0 && share > 0.0 && share < 99.9 {
                    most = most.max(rest * 100.0 / (100.0 - share));
                }
                (cols.iter().map(|c| c.0).sum::<f32>() + gaps, most.min(1e5) + gaps)
            }
            Kind::Grid => self.grid_widths(id),
            kind => {
                let flex = matches!(kind, Kind::Flex) && !s.column;
                let kids = self.flowing(id);
                let gap = s.col_gap.px(0.0) * kids.len().saturating_sub(1) as f32;
                let (mut least, mut most, mut floats) = (0.0f32, 0.0f32, 0.0f32);
                for k in kids {
                    let (a, b) = self.outer(k);
                    if flex {
                        most += b;
                        if s.wrap { least = least.max(a) } else { least += a }
                    } else if self.b[k].style.float != Side::None {
                        least = least.max(a);
                        floats += b;
                        most = most.max(floats);
                    } else {
                        if self.b[k].style.clear != Side::None {
                            floats = 0.0;
                        }
                        least = least.max(a);
                        most = most.max(b);
                    }
                }
                if flex {
                    most += gap;
                    least += if s.wrap { 0.0 } else { gap };
                }
                (least, most.max(least))
            }
        };
        let r = (a + e, b.max(a) + e);
        self.b[id].around = Some(r);
        r
    }

    /// The children that take room.
    fn flowing(&self, id: Id) -> Vec<Id> {
        self.b[id].kids.iter().copied().filter(|&k| !self.b[k].style.out_of_flow()).collect()
    }

    /// How large a control's insides are.
    fn control(&mut self, id: Id, c: Control) -> (f32, f32) {
        let s = self.b[id].style.clone();
        let face = self.meter.face(&s);
        let line = line_height(&s, &face).max(face.ascent + face.descent);
        let n = self.b[id].node;
        let count = |name: &str| n.and_then(|n| self.dom.get(n, name)).and_then(crate::value::number).map(|v| v.0);
        match c {
            Control::Field => (count("size").map_or(170.0 * s.size / 13.333, |c| c * s.size * 0.55), line),
            Control::Area => (count("cols").unwrap_or(20.0) * s.size * 0.6, count("rows").unwrap_or(2.0) * line),
            Control::Select => {
                let mut w: f32 = 20.0;
                if let Some(n) = n {
                    self.dom.gather(n, &mut |d, k| {
                        if d.tag(k) == "option" {
                            w = w.max(self.meter.width(&face, &s, d.text(k).trim()));
                        }
                    });
                }
                (w + 20.0, line)
            }
            Control::Check | Control::Radio => (13.0, 13.0),
            Control::Range => (129.0, 16.0),
            Control::Bar => (160.0, 16.0),
        }
    }

    /// The size of a picture's border box.
    fn picture(&mut self, id: Id, bw: Option<f32>, bh: Option<f32>) -> (f32, f32) {
        self.picture_as(id, bw, bh, None)
    }

    /// The same, `set` wide if that is already settled.
    fn picture_as(&mut self, id: Id, bw: Option<f32>, bh: Option<f32>, set: Option<f32>) -> (f32, f32) {
        let Kind::Picture(name, nw, nh, ratio) = &self.b[id].kind else { return (0.0, 0.0) };
        let (nw, nh, svg) = (*nw, *nh, name.starts_with("svg:"));
        let s = self.b[id].style.clone();
        let ratio = s.aspect.or(*ratio).filter(|r| *r > 0.0);
        let (ex, ey) = (self.across(id), self.down(id));
        let w = set.or_else(|| self.wide(id, &s.w, bw));
        let h = self.tall(id, &s.h, bh);
        let by_w = |w: f32| ratio.map(|r| (w - ex) / r + ey);
        let by_h = |h: f32| ratio.map(|r| (h - ey) * r + ex);
        let own_w = nw.map(|v| v + ex).or_else(|| nh.and_then(|h| by_h(h + ey)));
        let mut ww = match (w, h) {
            (Some(w), _) => w,
            (None, Some(h)) => by_h(h).or(own_w).unwrap_or(ex),
            _ => match own_w {
                Some(w) => w,
                // A drawing with only a shape fills its place.
                None if svg => bw.filter(|_| ratio.is_some()).unwrap_or(300.0),
                None => ex,
            },
        };
        let held = if set.is_some() { ww } else { self.hold_w(id, ww, bw) };
        let changed = held != ww;
        ww = held;
        let mut hh = match h {
            Some(h) => h,
            None if w.is_some() || changed || nh.is_none() => by_w(ww).or(nh.map(|v| v + ey)).unwrap_or(if svg { 150.0 } else { ey }),
            None => nh.unwrap_or(0.0) + ey,
        };
        let held = self.hold_h(id, hh, bh);
        if held != hh {
            hh = held;
            if w.is_none() {
                if let Some(v) = by_h(hh) {
                    ww = self.hold_w(id, v, bw);
                }
            }
        }
        (ww.max(ex), hh.max(ey))
    }

    // -------------------------------------------------------------- layout

    /// Lays out `id`, `w` wide, on its own: no float reaches in or out.
    /// `h` when its height is settled; `base` is what shares of a height are
    /// of. Returns how tall it is.
    fn lay(&mut self, id: Id, w: f32, h: Option<f32>, base: Option<f32>) -> f32 {
        let bits = |v: Option<f32>| v.map_or(u32::MAX, f32::to_bits);
        let key = (w.to_bits(), bits(h), bits(base));
        if self.b[id].last == Some(key) {
            return self.b[id].h;
        }
        // Only taller: what flows from the top stays where it is.
        if let (Some(h), Some(l)) = (h, self.b[id].last) {
            let b = &self.b[id];
            let button = self.centers(id);
            if l.0 == key.0 && l.1 == u32::MAX && !b.leans && (matches!(b.kind, Kind::Block | Kind::Lines(_)) && !button || (h - b.h).abs() < 0.01) {
                self.b[id].h = h;
                self.b[id].last = Some(key);
                return h;
            }
        }
        self.contents(id, w, h, base, &mut Floats::default(), 0.0, 0.0);
        let out = self.b[id].h;
        self.b[id].last = Some(key);
        if self.b[id].memo.len() < 6 {
            self.b[id].memo.push((key, out));
        }
        out
    }

    /// How tall `id` would be, `w` wide.
    fn measure(&mut self, id: Id, w: f32, base: Option<f32>) -> f32 {
        let key = (w.to_bits(), u32::MAX, base.map_or(u32::MAX, f32::to_bits));
        if let Some((_, h)) = self.b[id].memo.iter().find(|m| m.0 == key) {
            return *h;
        }
        self.lay(id, w, None, base)
    }

    /// Buttons keep what they hold in the middle.
    fn centers(&self, id: Id) -> bool {
        self.b[id].node.is_some_and(|n| matches!(self.dom.tag(n), "button" | "input")) && matches!(self.b[id].kind, Kind::Block | Kind::Lines(_))
    }

    /// Whether floats stay inside `id`, and margins too.
    fn closed(&self, id: Id) -> bool {
        let b = &self.b[id];
        let s = &b.style;
        !matches!(b.kind, Kind::Block | Kind::Lines(_))
            || s.clips()
            || s.float != Side::None
            || s.out_of_flow()
            || !matches!(s.display, Display::Block | Display::ListItem | Display::Inline)
            || s.columns > 1
            || id <= 1
            || matches!(self.b[b.parent].kind, Kind::Flex | Kind::Grid)
    }

    #[allow(clippy::too_many_arguments)]
    fn contents(&mut self, id: Id, w: f32, h: Option<f32>, base: Option<f32>, floats: &mut Floats, ox: f32, oy: f32) -> Touching {
        let s = self.b[id].style.clone();
        let e = self.b[id].edge;
        let (ex, ey) = (e[1] + e[3], e[0] + e[2]);
        self.b[id].w = w;
        let iw = (w - ex).max(0.0);
        let set = h.or_else(|| self.tall(id, &s.h, base).map(|v| self.hold_h(id, v, base)));
        let set = set.or_else(|| s.aspect.filter(|_| s.h.auto() && !matches!(self.b[id].kind, Kind::Picture(..))).map(|r| self.hold_h(id, w / r, base)));
        let mut ih = set.map(|v| (v - ey).max(0.0));
        if ih.is_none() && s.display == Display::Inline && matches!(self.b[id].kind, Kind::Block) {
            // An inline element around blocks is not what they measure by.
            ih = base;
        }
        let mut out = Touching::default();
        let mut inside_w = iw;
        let (news, closed) = (s.columns > 1 && self.b[id].kids.len() > 1, self.closed(id));
        let inner = match &mut self.b[id].kind {
            Kind::Lines(run) => {
                let mut run = core::mem::take(run);
                let mut own = Floats::default();
                let closed = self.closed(id);
                let y = if closed { inline::lines(self, id, &mut run, iw, ih, &mut own, 0.0, 0.0) } else { inline::lines(self, id, &mut run, iw, ih, floats, ox + e[3], oy + e[0]) };
                for line in &mut run.lines {
                    for f in &line.frags {
                        inside_w = inside_w.max(f.x + f.w);
                    }
                    line.y += e[0];
                    for f in &mut line.frags {
                        f.x += e[3];
                    }
                    for b in &mut line.boxes {
                        b.x += e[3];
                    }
                }
                for i in &run.items {
                    if let Item::Atom { id: k, .. } | Item::Float(k) | Item::Abs(k) = i {
                        self.b[*k].x += e[3];
                        self.b[*k].y += e[0];
                    }
                }
                self.b[id].kind = Kind::Lines(run);
                y.max(own.bottom(Side::Both))
            }
            Kind::Control(c) => {
                let c = *c;
                self.control(id, c).1
            }
            Kind::Picture(..) => {
                let (_, ph) = self.picture_as(id, Some(w), base, Some(w));
                ph - ey
            }
            Kind::Flex => self.flex(id, iw, ih),
            Kind::Grid => self.grid(id, iw, ih),
            Kind::Table => self.lay_table(id, iw, ih),
            Kind::Block if news => self.newspaper(id, iw, s.columns as usize),
            Kind::Block if closed => {
                let mut own = Floats::default();
                let (y, carry) = self.blocks(id, iw, ih, &mut own, e[3], e[0]);
                (y + carry.sum()).max(own.bottom(Side::Both) - e[0])
            }
            Kind::Block => {
                let (y, carry) = self.blocks(id, iw, ih, floats, ox + e[3], oy + e[0]);
                if e[2] == 0.0 && set.is_none() && s.min_h.auto() {
                    out = carry;
                    y
                } else {
                    y + carry.sum()
                }
            }
        };
        self.b[id].inside = (inside_w + ex, inner + ey);
        let full = match set {
            Some(v) if h.is_none() && s.aspect.is_some() && s.h.auto() && !s.clips() => v.max(inner + ey),
            Some(v) => v,
            None => self.hold_h(id, inner + ey, base),
        };
        // A least or a most height is as good as a height for what is
        // centred, stretched or shrunk in it.
        if set.is_none() && (full - inner - ey).abs() > 0.01 {
            match self.b[id].kind {
                Kind::Flex => _ = self.flex(id, iw, Some(full - ey)),
                Kind::Grid if full > inner + ey => _ = self.grid(id, iw, Some(full - ey)),
                _ => {}
            }
        }
        self.b[id].h = full;
        if self.centers(id) && full > inner + ey {
            self.shift(id, (full - inner - ey) / 2.0);
        }
        out
    }

    /// Moves down all that `id` holds.
    fn shift(&mut self, id: Id, by: f32) {
        for i in 0..self.b[id].kids.len() {
            let k = self.b[id].kids[i];
            self.b[k].y += by;
        }
        if let Kind::Lines(run) = &mut self.b[id].kind {
            for l in &mut run.lines {
                l.y += by;
            }
            let kids: Vec<Id> = run.items.iter().filter_map(|i| if let Item::Atom { id, .. } | Item::Float(id) | Item::Abs(id) = i { Some(*id) } else { None }).collect();
            for k in kids {
                self.b[k].y += by;
            }
        }
    }

    /// Whether margins go through it as if it were not there.
    fn hollow(&self, id: Id) -> bool {
        let b = &self.b[id];
        if self.closed(id) || b.edge[0] + b.edge[2] > 0.0 || !b.style.h.auto() && b.style.h != crate::value::ZERO || b.style.min_h.px(1.0) > 0.0 && !b.style.min_h.auto() || b.style.aspect.is_some() {
            return false;
        }
        match &b.kind {
            Kind::Lines(r) => r.blank(),
            _ => b.kids.iter().all(|&k| self.b[k].style.out_of_flow() || self.b[k].style.float != Side::None || self.hollow(k)),
        }
    }

    /// The margin above `id`, with those of its first children that touch it.
    fn above(&mut self, id: Id) -> Touching {
        let mut m = Touching::default();
        m.add(self.b[id].side(0));
        if self.closed(id) || self.b[id].edge[0] > 0.0 || !matches!(self.b[id].kind, Kind::Block) {
            return m;
        }
        for i in 0..self.b[id].kids.len() {
            let k = self.b[id].kids[i];
            if self.b[k].style.out_of_flow() || self.b[k].style.float != Side::None {
                continue;
            }
            // Shares of a width are rare in a margin above.
            self.frame(k, self.b[id].w.max(0.0));
            m.join(self.above(k));
            if !self.hollow(k) {
                break;
            }
            m.add(self.b[k].side(2));
        }
        m
    }

    /// Blocks one under the other. Returns how far they go, and the margin
    /// left over. `ox`, `oy` is where the insides start among the floats.
    fn blocks(&mut self, id: Id, iw: f32, ih: Option<f32>, floats: &mut Floats, ox: f32, oy: f32) -> (f32, Touching) {
        let e = self.b[id].edge;
        let center = self.b[id].style.text_align == Align::Center && self.b[id].node.is_some_and(|n| self.centred(n));
        let mut y = 0.0;
        let mut carry = Touching::default();
        // The first margin is already outside.
        let mut top = !self.closed(id) && e[0] == 0.0;
        for i in 0..self.b[id].kids.len() {
            let k = self.b[id].kids[i];
            let s = self.b[k].style.clone();
            if s.out_of_flow() {
                self.b[k].x = e[3];
                self.b[k].y = e[0] + y + if top { 0.0 } else { carry.sum() };
                continue;
            }
            if s.float != Side::None {
                self.float(k, iw, ih);
                let at = y + if top { 0.0 } else { carry.sum() };
                floats.place(self, k, ox, ox + iw, oy + at, ox - e[3], oy - e[0]);
                continue;
            }
            self.b[k].w = iw;
            self.frame(k, iw);
            let above = self.above(k);
            let hollow = self.hollow(k);
            let mut ky = y;
            if !top {
                carry.join(above);
                ky += carry.sum();
            }
            if s.clear != Side::None {
                let free = floats.bottom(s.clear) - oy;
                if free > ky {
                    ky = free;
                    top = false;
                }
            }
            // One closed to floats goes beside them.
            let closed = self.closed(k);
            let (mut lo, mut hi) = (ox, ox + iw);
            if closed {
                (lo, hi) = floats.room(oy + ky, 1.0, ox, ox + iw);
                if hi - lo < iw {
                    let least = self.outer(k).0;
                    self.frame(k, iw);
                    // A width of its own does not give way.
                    let need = match self.wide(k, &s.w, Some(iw)) {
                        Some(w) => self.hold_w(k, w, Some(iw)) + self.b[k].side(1) + self.b[k].side(3),
                        None => least,
                    };
                    while hi - lo < need.min(iw) - 0.01 {
                        let Some(n) = floats.next_edge(oy + ky) else { break };
                        ky = n - oy;
                        (lo, hi) = floats.room(oy + ky, 1.0, ox, ox + iw);
                    }
                }
            }
            let room = hi - lo;
            let (w, x) = self.across_of(k, iw, room, ih, center);
            self.b[k].x = e[3] + lo - ox + x;
            self.b[k].y = e[0] + ky;
            let left = if closed {
                self.lay(k, w, None, ih);
                Touching::default()
            } else {
                self.b[k].last = None;
                self.contents(k, w, None, ih, floats, lo + x, oy + ky)
            };
            if hollow {
                carry.add(self.b[k].side(2));
                carry.join(left);
                if top {
                    // All of it is in the margin above.
                    carry = Touching::default();
                }
                continue;
            }
            top = false;
            y = ky + self.b[k].h;
            carry = left;
            carry.add(self.b[k].side(2));
        }
        (y, carry)
    }

    /// Whether HTML, and not CSS, asks for what is in `n` to be in the middle:
    /// blocks are then, not only text.
    fn centred(&self, mut n: NodeId) -> bool {
        loop {
            let d = self.dom.node(n);
            if d.looks.as_ref().is_none_or(|l| l.own.text_align != Align::Center) {
                return false;
            }
            let tag = self.dom.tag(n);
            if tag == "center" || matches!(tag, "div" | "td" | "th" | "tr" | "tbody") && self.dom.get(n, "align").is_some_and(|a| a.eq_ignore_ascii_case("center") || a.eq_ignore_ascii_case("middle")) {
                return true;
            }
            let Some(up) = d.parent else { return false };
            n = up;
        }
    }

    /// How wide a block is in `room`, and where it starts.
    fn across_of(&mut self, k: Id, iw: f32, room: f32, ih: Option<f32>, center: bool) -> (f32, f32) {
        let s = self.b[k].style.clone();
        let (ml, mr) = (self.b[k].margin[3], self.b[k].margin[1]);
        let auto = room - ml.unwrap_or(0.0) - mr.unwrap_or(0.0);
        let w = match &self.b[k].kind {
            Kind::Picture(..) => self.picture(k, Some(iw), ih).0,
            Kind::Table | Kind::Control(_) if s.w.auto() => {
                let (a, b) = self.around(k);
                let w = b.min(auto).max(a);
                self.hold_w(k, w, Some(iw))
            }
            _ => {
                let mut w = self.wide(k, &s.w, Some(iw)).unwrap_or(auto);
                if s.w.auto() {
                    // A shape and a height give the width.
                    if let Some(v) = s.aspect.zip(self.tall(k, &s.h, ih)).map(|(r, h)| h * r) {
                        w = v;
                    }
                    let button = self.b[k].node.is_some_and(|n| matches!(self.dom.tag(n), "button" | "input" | "fieldset" | "dialog"));
                    if button && self.dom.tag(self.b[k].node.unwrap_or(0)) != "fieldset" {
                        let (a, b) = self.around(k);
                        w = b.min(auto).max(a);
                    }
                }
                self.hold_w(k, w, Some(iw))
            }
        };
        let left = room - w - ml.unwrap_or(0.0) - mr.unwrap_or(0.0);
        let rtl = self.b[self.b[k].parent].style.rtl;
        let x = match (ml, mr) {
            (None, None) => (left / 2.0).max(0.0),
            (None, Some(_)) => left.max(0.0),
            (Some(l), Some(_)) if center => l + (left / 2.0).max(0.0),
            (Some(l), Some(_)) if rtl => l + left,
            (Some(l), _) => l,
        };
        (w, x)
    }

    /// Lays out a float: as wide as what it holds.
    pub fn float(&mut self, id: Id, iw: f32, ih: Option<f32>) {
        self.frame(id, iw);
        self.snug(id, iw, ih);
    }

    /// Lays out something in a line.
    pub fn atom(&mut self, id: Id, iw: f32, ih: Option<f32>) {
        self.frame(id, iw);
        self.snug(id, iw, ih);
    }

    pub fn atom_width(&mut self, id: Id, iw: f32, ih: Option<f32>) -> f32 {
        self.frame(id, iw);
        self.snug_width(id, iw, ih) + self.b[id].side(1) + self.b[id].side(3)
    }

    fn snug_width(&mut self, id: Id, iw: f32, ih: Option<f32>) -> f32 {
        if matches!(self.b[id].kind, Kind::Picture(..)) {
            return self.picture(id, Some(iw), ih).0;
        }
        let s = self.b[id].style.clone();
        let w = match self.wide(id, &s.w, Some(iw)) {
            Some(w) => w,
            None => match s.aspect.zip(self.tall(id, &s.h, ih)) {
                Some((r, h)) => h * r,
                None => {
                    let (a, b) = self.around(id);
                    let room = iw - self.b[id].side(1) - self.b[id].side(3);
                    b.min(room).max(a)
                }
            },
        };
        self.hold_w(id, w, Some(iw))
    }

    fn snug(&mut self, id: Id, iw: f32, ih: Option<f32>) {
        let w = self.snug_width(id, iw, ih);
        self.lay(id, w, None, ih);
    }

    /// Where the first line of text is, from the top of `id`.
    fn first_base(&self, id: Id) -> Option<f32> {
        let b = &self.b[id];
        match &b.kind {
            Kind::Lines(r) => r.lines.first().map(|l| l.y + l.base),
            Kind::Picture(..) => None,
            Kind::Control(c) => self.control_base(id, *c),
            _ => b.kids.iter().filter(|k| !self.b[**k].style.out_of_flow()).find_map(|&k| self.first_base(k).map(|v| v + self.b[k].y)),
        }
    }

    fn control_base(&self, id: Id, c: Control) -> Option<f32> {
        let b = &self.b[id];
        let f = self.meter.face(&b.style);
        match c {
            Control::Field | Control::Select => Some((b.h - f.ascent - f.descent) / 2.0 + f.ascent),
            Control::Check | Control::Radio => Some(b.h - 2.0),
            _ => None,
        }
    }

    /// Where the last line is: what an inline block stands on.
    pub fn last_base(&self, id: Id) -> Option<f32> {
        let b = &self.b[id];
        if b.style.clips() && !matches!(b.kind, Kind::Control(_)) && !self.centers(id) {
            return None;
        }
        match &b.kind {
            Kind::Lines(r) => r.lines.last().map(|l| l.y + l.base),
            Kind::Picture(..) => None,
            Kind::Control(c) => self.control_base(id, *c),
            Kind::Block => b.kids.iter().rev().filter(|k| !self.b[**k].style.out_of_flow() && self.b[**k].style.float == Side::None).find_map(|&k| self.last_base(k).map(|v| v + self.b[k].y)),
            _ => self.first_base(id),
        }
    }

    // ---------------------------------------------------------------- flex

    fn flex(&mut self, id: Id, iw: f32, ih: Option<f32>) -> f32 {
        let s = self.b[id].style.clone();
        let e = self.b[id].edge;
        let col = s.column;
        let main = if col { ih } else { Some(iw) };
        let (gm, gc) = if col { (s.row_gap.px(ih.unwrap_or(0.0)), s.col_gap.px(iw)) } else { (s.col_gap.px(iw), s.row_gap.px(ih.unwrap_or(0.0))) };
        let mut marks = Vec::new();
        for &k in &self.b[id].kids {
            // Where an absolute one would be, for want of a place.
            if self.b[k].style.out_of_flow() && self.b[k].node.is_none() {
                marks.push(k);
            }
        }
        for k in marks {
            (self.b[k].x, self.b[k].y) = (e[3], e[0]);
        }
        let mut kids = self.flowing(id);
        if kids.iter().any(|k| self.b[*k].style.order != 0) {
            kids.sort_by_key(|k| self.b[*k].style.order);
        }
        struct It {
            id: Id,
            base: f32,
            least: f32,
            most: f32,
            size: f32,
            margin: f32,
            cross: f32,
            stretch: bool,
            done: bool,
        }
        let stretches = |a: Align, auto: bool| matches!(a, Align::Normal | Align::Stretch | Align::Auto) && auto;
        let align_of = |l: &Self, k: Id| match l.b[k].style.align_self {
            Align::Auto => s.align_items,
            a => a,
        };
        let mut items: Vec<It> = Vec::with_capacity(kids.len());
        for k in kids {
            self.frame(k, iw);
            let ks = self.b[k].style.clone();
            let whole = matches!(self.b[k].kind, Kind::Picture(..));
            let clips = ks.clips();
            let auto_cross = if col { ks.w.auto() && self.b[k].margin[1].is_some() && self.b[k].margin[3].is_some() } else { ks.h.auto() && self.b[k].margin[0].is_some() && self.b[k].margin[2].is_some() };
            let stretch = stretches(align_of(self, k), auto_cross);
            let (base, least, most, cross);
            if col {
                // The width first.
                let room = iw - self.b[k].side(1) - self.b[k].side(3);
                let w = if whole && !stretch {
                    self.picture(k, Some(iw), ih).0
                } else if stretch && !s.wrap {
                    self.hold_w(k, room, Some(iw))
                } else {
                    self.snug_width(k, iw, ih)
                };
                cross = w;
                let tall = match &ks.basis {
                    Len::Auto => self.tall(k, &ks.h, ih),
                    Len::Max | Len::Min | Len::Fit => None,
                    b => self.tall(k, b, ih),
                };
                let natural = |l: &mut Self| if whole { l.by_shape(k, w, ih) } else { l.measure(k, w, ih) };
                base = match tall {
                    Some(t) => t,
                    None => {
                        // Its own height, not what the style would hold it to.
                        natural(self)
                    }
                };
                let floor = if clips {
                    0.0
                } else {
                    let n = natural(self);
                    self.tall(k, &ks.h, ih).map_or(n, |t| n.min(t))
                };
                least = self.tall(k, &ks.min_h, ih).unwrap_or(floor);
                most = self.tall(k, &ks.max_h, ih).unwrap_or(f32::INFINITY);
            } else {
                let spec = self.wide(k, &ks.w, Some(iw));
                let shaped = |l: &mut Self| if whole { Some(l.picture(k, Some(iw), ih).0) } else { ks.aspect.zip(l.tall(k, &ks.h, ih)).map(|(r, h)| h * r) };
                base = match &ks.basis {
                    Len::Auto => match spec.or_else(|| shaped(self)) {
                        Some(w) => w,
                        None => self.around(k).1,
                    },
                    Len::Max => self.around(k).1,
                    b => {
                        let b = b.clone();
                        self.wide(k, &b, Some(iw)).unwrap_or(0.0)
                    }
                };
                let floor = if clips {
                    0.0
                } else {
                    let a = if whole { shaped(self).unwrap_or(0.0) } else { self.around(k).0 };
                    let a = if whole && ks.max_w.relative() { 0.0 } else { a };
                    spec.map_or(a, |w| a.min(w))
                };
                least = self.wide(k, &ks.min_w, Some(iw)).unwrap_or(floor);
                most = self.wide(k, &ks.max_w, Some(iw)).unwrap_or(f32::INFINITY);
                cross = 0.0;
            }
            let margin = if col { self.b[k].side(0) + self.b[k].side(2) } else { self.b[k].side(1) + self.b[k].side(3) };
            let size = base.min(most).max(least);
            items.push(It { id: k, base, least, most, size, margin, cross, stretch, done: false });
        }
        // Into lines.
        let mut lines: Vec<core::ops::Range<usize>> = Vec::new();
        let mut start = 0;
        let mut used = 0.0;
        for (i, it) in items.iter().enumerate() {
            let need = it.size + it.margin;
            if s.wrap && i > start && main.is_some_and(|m| used + gm + need > m + 0.01) {
                lines.push(start..i);
                start = i;
                used = 0.0;
            }
            used += need + if i > start { gm } else { 0.0 };
        }
        if start < items.len() {
            lines.push(start..items.len());
        }
        // The room left goes to those that grow, or comes from those that shrink.
        for r in &lines {
            let line = &mut items[r.clone()];
            let gaps = gm * (line.len() - 1) as f32;
            let Some(m) = main else { continue };
            let sum: f32 = line.iter().map(|i| i.size + i.margin).sum::<f32>() + gaps;
            let grow = sum < m;
            for it in line.iter_mut() {
                let st = &self.b[it.id].style;
                let k = if grow { st.grow } else { st.shrink };
                it.done = k == 0.0 || (grow && it.base > it.size) || (!grow && it.base < it.size);
            }
            for _ in 0..line.len() + 1 {
                let mut free = m - gaps;
                let (mut total, mut share) = (0.0, 0.0);
                for it in line.iter() {
                    free -= it.margin + if it.done { it.size } else { it.base };
                    if !it.done {
                        let st = &self.b[it.id].style;
                        share += if grow { st.grow } else { st.shrink };
                        total += if grow { st.grow } else { st.shrink * it.base };
                    }
                }
                if total <= 0.0 || (grow && free <= 0.0) || (!grow && free >= 0.0) {
                    for it in line.iter_mut().filter(|i| !i.done) {
                        it.size = it.base.min(it.most).max(it.least);
                    }
                    break;
                }
                if share < 1.0 {
                    free *= share;
                }
                let mut off = 0.0;
                for it in line.iter_mut().filter(|i| !i.done) {
                    let st = &self.b[it.id].style;
                    let k = if grow { st.grow } else { st.shrink * it.base };
                    let want = it.base + free * k / total;
                    it.size = want.min(it.most).max(it.least);
                    off += it.size - want;
                }
                let mut settled = true;
                for it in line.iter_mut().filter(|i| !i.done) {
                    let st = &self.b[it.id].style;
                    let k = if grow { st.grow } else { st.shrink * it.base };
                    let want = it.base + free * k / total;
                    let v = it.size - want;
                    if off.abs() < 0.01 || (off > 0.0 && v > 0.0) || (off < 0.0 && v < 0.0) {
                        it.done = true;
                    } else {
                        settled = false;
                    }
                }
                if settled {
                    break;
                }
            }
        }
        // How tall each line is.
        let limit = if col { Some(iw) } else { ih };
        let mut across: Vec<f32> = Vec::new();
        for r in &lines {
            let mut most = 0.0f32;
            let (mut up, mut low) = (0.0f32, 0.0f32);
            for it in &mut items[r.clone()] {
                if !col {
                    let k = it.id;
                    it.cross = if matches!(self.b[k].kind, Kind::Picture(..)) {
                        let t = self.tall(k, &self.b[k].style.h.clone(), ih);
                        t.unwrap_or_else(|| self.by_shape(k, it.size, ih))
                    } else {
                        self.measure(k, it.size, ih)
                    };
                }
                let k = it.id;
                let m = if col { self.b[k].side(1) + self.b[k].side(3) } else { self.b[k].side(0) + self.b[k].side(2) };
                if !col && align_of(self, k) == Align::Baseline {
                    self.lay(k, it.size, None, ih);
                    let b = self.first_base(k).unwrap_or(it.cross) + self.b[k].side(0);
                    up = up.max(b);
                    low = low.max(it.cross + m - b);
                }
                most = most.max(it.cross + m);
            }
            across.push(most.max(up + low));
        }
        let gaps = gc * lines.len().saturating_sub(1) as f32;
        let total: f32 = across.iter().sum::<f32>() + gaps;
        let mut at = 0.0;
        let mut step = 0.0;
        if let Some(l) = limit {
            if !s.wrap && lines.len() == 1 {
                across[0] = l;
            } else if !lines.is_empty() {
                let free = l - total;
                match s.align_content {
                    Align::Normal | Align::Stretch if free > 0.0 => {
                        let each = free / lines.len() as f32;
                        across.iter_mut().for_each(|a| *a += each);
                    }
                    a => (at, step) = spread(a, free, lines.len()),
                }
            }
        }
        // And each in its place.
        let mut longest = 0.0f32;
        let order: Vec<usize> = if s.wrap_reverse { (0..lines.len()).rev().collect() } else { (0..lines.len()).collect() };
        for li in order {
            let r = lines[li].clone();
            let line = &items[r.clone()];
            let gaps = gm * (line.len() - 1) as f32;
            let sum: f32 = line.iter().map(|i| i.size + i.margin).sum::<f32>() + gaps;
            longest = longest.max(sum);
            // A column without a height is as tall as what it holds.
            let free = main.map_or(0.0, |m| m - sum);
            let autos: usize = line.iter().map(|i| { let m = &self.b[i.id].margin; if col { usize::from(m[0].is_none()) + usize::from(m[2].is_none()) } else { usize::from(m[1].is_none()) + usize::from(m[3].is_none()) } }).sum();
            let (mut pos, mut between) = if autos > 0 { (0.0, 0.0) } else { spread(s.justify, free, line.len()) };
            if !free.is_finite() {
                (pos, between) = (0.0, 0.0);
            }
            let each = if autos > 0 && free > 0.0 { free / autos as f32 } else { 0.0 };
            let up = if !col && line.iter().any(|i| align_of(self, i.id) == Align::Baseline) {
                line.iter().filter(|i| align_of(self, i.id) == Align::Baseline).map(|i| self.first_base(i.id).unwrap_or(i.cross) + self.b[i.id].side(0)).fold(0.0, f32::max)
            } else {
                0.0
            };
            let span = main.unwrap_or(sum);
            for i in r.clone() {
                let it = &items[i];
                let k = it.id;
                let m = self.b[k].margin;
                let (m0, m1) = if col { (m[0], m[2]) } else { (m[3], m[1]) };
                let (c0, c1) = if col { (m[3], m[1]) } else { (m[0], m[2]) };
                pos += m0.unwrap_or(each);
                let mut cross = it.cross;
                let room = across[li] - c0.unwrap_or(0.0) - c1.unwrap_or(0.0);
                if it.stretch {
                    cross = if col { self.hold_w(k, room, Some(iw)) } else { self.hold_h(k, room, ih) };
                }
                if matches!(self.b[k].kind, Kind::Picture(..)) {
                    let (w, h) = if col { (cross, it.size) } else { (it.size, cross) };
                    (self.b[k].w, self.b[k].h) = (w, h);
                } else if col {
                    self.lay(k, cross, Some(it.size), ih);
                } else if it.stretch {
                    self.lay(k, it.size, Some(cross), ih);
                } else {
                    self.lay(k, it.size, None, ih);
                }
                let gap = across[li] - cross - c0.unwrap_or(0.0) - c1.unwrap_or(0.0);
                let c = match (c0, c1) {
                    (None, None) => gap.max(0.0) / 2.0,
                    (None, _) => gap.max(0.0),
                    (Some(a), None) => a,
                    (Some(a), Some(_)) => {
                        a + match align_of(self, k) {
                            Align::Center => gap / 2.0,
                            Align::End => gap,
                            Align::Baseline if !col => up - self.first_base(k).unwrap_or(cross) - a,
                            _ if s.wrap_reverse => gap,
                            _ => 0.0,
                        }
                    }
                };
                let p = if s.reverse != (s.rtl && !col) { span - pos - it.size } else { pos };
                (self.b[k].x, self.b[k].y) = if col { (e[3] + at + c, e[0] + p) } else { (e[3] + p, e[0] + at + c) };
                pos += it.size + m1.unwrap_or(each) + gm + between;
            }
            at += across[li] + gc + step;
        }
        if col {
            longest
        } else {
            total
        }
    }

    /// The height of a picture `w` wide.
    fn by_shape(&mut self, k: Id, w: f32, ih: Option<f32>) -> f32 {
        let Kind::Picture(_, _, nh, ratio) = &self.b[k].kind else { return 0.0 };
        let (nh, ratio) = (*nh, self.b[k].style.aspect.or(*ratio));
        let (ex, ey) = (self.across(k), self.down(k));
        let h = match ratio.filter(|r| *r > 0.0) {
            Some(r) => (w - ex) / r + ey,
            None => nh.unwrap_or(0.0) + ey,
        };
        self.hold_h(k, h, ih)
    }

    // ---------------------------------------------------------------- grid

    /// Where each child goes: `(id, row, column, rows, columns)`, and how
    /// many rows and columns there are.
    fn grid_places(&mut self, id: Id, g: &crate::style::Grid, cols: usize, rows: usize, named: &Named) -> (Vec<(Id, [usize; 4])>, usize, usize, usize, usize) {
        let mut kids = self.flowing(id);
        kids.sort_by_key(|k| self.b[*k].style.order);
        let (ncol, nrow) = (cols.max(1), rows.max(1));
        // Lines before the first become the first ones.
        let resolve = |a: &Place, b: &Place, n: usize, names: &[(String, usize)]| -> (Option<i32>, i32) {
            let line = |p: &Place, start: bool| match p {
                Place::Line(v) if *v > 0 => Some(*v - 1),
                Place::Line(v) if *v < 0 => Some(n as i32 + 1 + *v),
                Place::Named(s) => {
                    let at = |t: &str| names.iter().find(|x| x.0 == t).map(|x| x.1 as i32);
                    at(&format!("{s}-{}", if start { "start" } else { "end" })).or_else(|| at(s))
                }
                _ => None,
            };
            let span = |p: &Place| if let Place::Span(v) = p { Some(*v) } else { None };
            match (line(a, true), line(b, false)) {
                (Some(x), Some(y)) if y > x => (Some(x), y - x),
                (Some(x), Some(y)) if y < x => (Some(y), x - y),
                (Some(x), _) => (Some(x), span(b).unwrap_or(1)),
                (None, Some(y)) => {
                    let k = span(a).unwrap_or(1);
                    (Some(y - k), k)
                }
                _ => (None, span(a).or(span(b)).unwrap_or(1)),
            }
        };
        let mut wants = Vec::new();
        let (mut low_r, mut low_c) = (0, 0);
        for k in kids {
            let p = &self.b[k].style.place;
            let (r, rs) = resolve(&p[0], &p[2], rows, &named.rows);
            let (c, cs) = resolve(&p[1], &p[3], cols, &named.cols);
            low_r = low_r.min(r.unwrap_or(0));
            low_c = low_c.min(c.unwrap_or(0));
            wants.push((k, r, c, rs.clamp(1, 1000), cs.clamp(1, 1000)));
        }
        let mut taken: Vec<Vec<bool>> = Vec::new();
        let by_col = g.by_column;
        let mut across = if by_col { nrow } else { ncol + (-low_c) as usize };
        for w in &wants {
            let (at, n) = if by_col { (w.1.map(|v| v - low_r), w.3) } else { (w.2.map(|v| v - low_c), w.4) };
            across = across.max((at.unwrap_or(0).max(0) + n) as usize).min(1000);
        }
        let mut out: Vec<(Id, [usize; 4])> = Vec::new();
        let mut put = |taken: &mut Vec<Vec<bool>>, k: Id, m: usize, c: usize, ms: usize, cs: usize| {
            while taken.len() < m + ms {
                taken.push(vec![false; across]);
            }
            for r in &mut taken[m..m + ms] {
                for x in &mut r[c.min(across)..(c + cs).min(across)] {
                    *x = true;
                }
            }
            out.push((k, if by_col { [c, m, cs, ms] } else { [m, c, ms, cs] }));
        };
        let free = |taken: &Vec<Vec<bool>>, m: usize, c: usize, ms: usize, cs: usize| c + cs <= across && (m..m + ms).all(|r| taken.get(r).is_none_or(|r| !r[c..c + cs].iter().any(|x| *x)));
        // Those with a place, then those with a row, then the rest.
        let axes = |w: &(Id, Option<i32>, Option<i32>, i32, i32)| {
            let (r, c) = (w.1.map(|v| (v - low_r).max(0) as usize), w.2.map(|v| (v - low_c).max(0) as usize));
            if by_col { (c, r, w.4 as usize, w.3 as usize) } else { (r, c, w.3 as usize, w.4 as usize) }
        };
        for w in &wants {
            if let (Some(m), Some(c), ms, cs) = axes(w) {
                put(&mut taken, w.0, m.min(2000), c, ms, cs);
            }
        }
        for w in &wants {
            if let (Some(m), None, ms, cs) = axes(w) {
                let c = (0..across).find(|c| free(&taken, m, *c, ms, cs)).unwrap_or(0);
                put(&mut taken, w.0, m.min(2000), c, ms, cs);
            }
        }
        let (mut m, mut c) = (0, 0);
        for w in &wants {
            match axes(w) {
                (None, Some(at), ms, cs) => {
                    if g.dense {
                        m = 0;
                    } else if at < c {
                        m += 1;
                    }
                    c = at;
                    while !free(&taken, m, c, ms, cs) && m < 5000 && at + cs <= across {
                        m += 1;
                    }
                    put(&mut taken, w.0, m, at, ms, cs);
                }
                (None, None, ms, cs) => {
                    if g.dense {
                        (m, c) = (0, 0);
                    }
                    while !free(&taken, m, c, ms, cs) && m < 5000 {
                        c += 1;
                        if c + cs > across {
                            c = 0;
                            m += 1;
                        }
                    }
                    put(&mut taken, w.0, m, c, ms, cs);
                    c += cs;
                }
                _ => {}
            }
        }
        let rows = out.iter().map(|p| p.1[0] + p.1[2]).max().unwrap_or(0).max(rows + (-low_r) as usize);
        let cols = out.iter().map(|p| p.1[1] + p.1[3]).max().unwrap_or(0).max(cols + (-low_c) as usize);
        (out, rows, cols, (-low_r) as usize, (-low_c) as usize)
    }

    fn grid_widths(&mut self, id: Id) -> (f32, f32) {
        let s = self.b[id].style.clone();
        let g = s.grid.clone().unwrap_or_default();
        let gap = s.col_gap.px(0.0);
        let (cols, names) = open_tracks(&g.cols, None, gap);
        let (rows, rnames) = open_tracks(&g.rows, None, 0.0);
        let named = named(&g, names, rnames);
        let (places, _, n, _, low) = self.grid_places(id, &g, cols.len().max(g.areas.iter().map(Vec::len).max().unwrap_or(0)), rows.len().max(g.areas.len()), &named);
        let tracks = all_tracks(&cols, &g.auto_cols, n, low);
        let mut least = vec![0.0f32; n];
        let mut most = vec![0.0f32; n];
        for (i, t) in tracks.iter().enumerate() {
            match t {
                Track::Size(l) if !l.relative() && !l.auto() => (least[i], most[i]) = (l.px(0.0), l.px(0.0)),
                Track::Range(a, b, _) => {
                    least[i] = a.at_opt(None).unwrap_or(0.0);
                    most[i] = b.at_opt(None).unwrap_or(0.0).max(least[i]);
                }
                _ => {}
            }
        }
        let mut wide = places.clone();
        wide.sort_by_key(|p| p.1[3]);
        for (k, p) in wide {
            let (mut a, b) = self.outer(k);
            // What scrolls does not hold its column open.
            let ks = &self.b[k].style;
            if ks.clips() && ks.min_w.auto() && ks.w.auto() {
                a = 0.0;
            }
            for (v, want, small) in [(&mut least, a, true), (&mut most, b, false)] {
                let r = p[1]..p[1] + p[3];
                // A settled `minmax()` side does not grow with what it holds.
                let set = |l: &Len| !l.relative() && !l.auto() && l.at_opt(None).is_some();
                let open: Vec<usize> = r.clone().filter(|i| !matches!(&tracks[*i], Track::Size(l) if !l.relative() && !l.auto()) && !matches!(&tracks[*i], Track::Range(l, m, f) if if small { set(l) } else { *f == 0.0 && set(m) })).collect();
                let have: f32 = v[r].iter().sum::<f32>() + gap * (p[3] - 1) as f32;
                if want > have && !open.is_empty() {
                    let each = (want - have) / open.len() as f32;
                    for i in open {
                        v[i] += each;
                    }
                }
            }
        }
        // Equal shares are as wide as the widest needs.
        let fr = tracks.iter().enumerate().filter_map(|(i, t)| if let Track::Fr(f) | Track::Range(_, _, f) = t { Some((i, *f)) } else { None }).filter(|t| t.1 > 0.0);
        let one = fr.clone().map(|(i, f)| most[i] / f).fold(0.0, f32::max);
        for (i, f) in fr {
            most[i] = most[i].max(one * f);
        }
        let gaps = gap * n.saturating_sub(1) as f32;
        (least.iter().sum::<f32>() + gaps, most.iter().sum::<f32>() + gaps)
    }

    fn grid(&mut self, id: Id, iw: f32, ih: Option<f32>) -> f32 {
        let s = self.b[id].style.clone();
        let e = self.b[id].edge;
        let g = s.grid.clone().unwrap_or_default();
        let (gx, gy) = (s.col_gap.px(iw), s.row_gap.px(ih.unwrap_or(0.0)));
        let (cols, names) = open_tracks(&g.cols, Some(iw), gx);
        let (rows, rnames) = open_tracks(&g.rows, ih, gy);
        let named = named(&g, names, rnames);
        let (cn, rn) = (cols.len().max(g.areas.iter().map(Vec::len).max().unwrap_or(0)), rows.len().max(g.areas.len()));
        let (places, nr, nc, lr, lc) = self.grid_places(id, &g, cn, rn, &named);
        for (k, _) in &places {
            self.frame(*k, iw);
        }
        // Empty columns that fit what is there go away.
        let mut ct = all_tracks(&cols, &g.auto_cols, nc, lc);
        if g.cols.iter().any(|t| matches!(t, Piece::Fill(true, _))) {
            for (i, t) in ct.iter_mut().enumerate() {
                if !places.iter().any(|p| p.1[1] <= i && i < p.1[1] + p.1[3]) {
                    *t = Track::Size(crate::value::ZERO);
                }
            }
        }
        let real = ct.iter().enumerate().filter(|(i, t)| **t != Track::Size(crate::value::ZERO) || places.iter().any(|p| p.1[1] == *i)).count();
        let mut asks = Vec::new();
        for (k, p) in &places {
            let (a, b) = self.asked(*k);
            let m = self.b[*k].side(1) + self.b[*k].side(3);
            let a = if self.b[*k].style.clips() && self.b[*k].style.w.auto() { 0.0 } else { a };
            asks.push((p[1], p[3], a + m, b + m));
        }
        let hidden = nc - real;
        let widths = size_tracks(&ct, &asks, Some(iw + gx * hidden as f32), gx, matches!(s.justify, Align::Normal | Align::Stretch));
        let total: f32 = widths.iter().sum::<f32>() + gx * real.saturating_sub(1) as f32;
        let (x0, dx) = spread(s.justify, iw - total, real.max(1));
        let xs = starts(&widths, gx + dx, x0, |i| ct[i] == Track::Size(crate::value::ZERO) && hidden > 0);
        let across = |p: &[usize; 4]| xs[p[1] + p[3] - 1] + widths[p[1] + p[3] - 1] - xs[p[1]];
        // The rows, once the widths are known.
        let mut asks = Vec::new();
        for (k, p) in &places {
            let (w, _) = self.cell_width(*k, across(p), &s, ih);
            let m = self.b[*k].side(0) + self.b[*k].side(2);
            let ks = self.b[*k].style.clone();
            let h = if matches!(self.b[*k].kind, Kind::Picture(..)) {
                let t = self.tall(*k, &ks.h, None);
                t.unwrap_or_else(|| self.by_shape(*k, w, None))
            } else {
                self.measure(*k, w, None)
            };
            asks.push((p[0], p[2], h + m, h + m));
        }
        let rt = all_tracks(&rows, &g.auto_rows, nr, lr);
        let stretch = matches!(s.align_content, Align::Normal | Align::Stretch);
        let gaps = gy * nr.saturating_sub(1) as f32;
        let mut heights = size_tracks(&rt, &asks, ih, gy, stretch);
        let mut total: f32 = heights.iter().sum::<f32>() + gaps;
        let least = self.hold_h(id, 0.0, None) - self.down(id);
        let room = ih.or((least > total + 0.5).then_some(least));
        if ih.is_none() && room.is_some() {
            heights = size_tracks(&rt, &asks, room, gy, stretch);
            total = heights.iter().sum::<f32>() + gaps;
        }
        let (y0, dy) = room.map_or((0.0, 0.0), |h| spread(s.align_content, h - total, nr.max(1)));
        let ys = starts(&heights, gy + dy, y0, |_| false);
        for (k, p) in &places {
            let (k, room_w) = (*k, across(p));
            let room_h = ys[p[0] + p[2] - 1] + heights[p[0] + p[2] - 1] - ys[p[0]];
            let ks = self.b[k].style.clone();
            let (w, dx) = self.cell_width(k, room_w, &s, ih);
            let align = match ks.align_self {
                Align::Auto => s.align_items,
                a => a,
            };
            let m = self.b[k].margin;
            let free = room_h - m[0].unwrap_or(0.0) - m[2].unwrap_or(0.0);
            let whole = matches!(self.b[k].kind, Kind::Picture(..));
            let fill = matches!(align, Align::Normal | Align::Stretch | Align::Auto) && ks.h.auto() && m[0].is_some() && m[2].is_some() && !(whole && align == Align::Normal) && ks.aspect.is_none();
            if whole {
                let h = if fill { free } else { self.tall(k, &ks.h, Some(room_h)).unwrap_or_else(|| self.by_shape(k, w, Some(room_h))) };
                (self.b[k].w, self.b[k].h) = (w, h);
            } else if fill {
                let h = self.hold_h(k, free, Some(room_h));
                self.lay(k, w, Some(h), Some(room_h));
            } else {
                self.lay(k, w, None, Some(room_h));
            }
            let left = free - self.b[k].h;
            let dy = match (m[0], m[2]) {
                (None, None) => left / 2.0,
                (None, _) => left,
                (Some(t), _) => t + match align {
                    Align::Center => left / 2.0,
                    Align::End => left,
                    _ => 0.0,
                },
            };
            self.b[k].x = e[3] + xs[p[1]] + dx;
            self.b[k].y = e[0] + ys[p[0]] + dy;
        }
        for i in 0..self.b[id].kids.len() {
            let k = self.b[id].kids[i];
            if self.b[k].style.out_of_flow() && self.b[k].node.is_none() {
                (self.b[k].x, self.b[k].y) = (e[3], e[0]);
            }
        }
        total
    }

    /// How wide a child of a grid is in its cell, and how far in it starts.
    fn cell_width(&mut self, k: Id, room: f32, grid: &Style, ih: Option<f32>) -> (f32, f32) {
        let ks = self.b[k].style.clone();
        let m = self.b[k].margin;
        let free = room - m[1].unwrap_or(0.0) - m[3].unwrap_or(0.0);
        let align = match ks.justify_self {
            Align::Auto => grid.justify_items,
            a => a,
        };
        let whole = matches!(self.b[k].kind, Kind::Picture(..));
        let fill = matches!(align, Align::Normal | Align::Stretch | Align::Auto) && ks.w.auto() && m[1].is_some() && m[3].is_some() && !whole;
        let w = if whole {
            self.picture(k, Some(room), ih).0
        } else if fill && !(ks.aspect.is_some() && !ks.h.auto()) {
            self.hold_w(k, free, Some(room))
        } else {
            self.snug_width(k, room, ih)
        };
        let left = free - w;
        let x = match (m[3], m[1]) {
            (None, None) => left / 2.0,
            (None, _) => left,
            (Some(a), _) => a + match align {
                Align::Center => left / 2.0,
                Align::End => left,
                _ => 0.0,
            },
        };
        (w, x)
    }

    // --------------------------------------------------------------- table

    /// The cells of a table: `(cell, row, column, columns, rows)`.
    fn cells(&self, id: Id) -> (Vec<(Id, usize, usize, usize, usize)>, usize, Vec<Id>) {
        let rows: Vec<Id> = self.b[id].kids.iter().copied().filter(|k| self.b[*k].style.display == Display::Row && !self.b[*k].style.out_of_flow()).collect();
        let mut out = Vec::new();
        let mut busy: Vec<usize> = Vec::new();
        let mut cols = 0;
        for (r, row) in rows.iter().enumerate() {
            let mut c = 0;
            for &k in &self.b[*row].kids {
                if self.b[k].style.out_of_flow() {
                    continue;
                }
                let (cs, rs) = self.b[k].spans;
                while busy.get(c).is_some_and(|b| *b > 0) {
                    c += 1;
                }
                if busy.len() < c + cs {
                    busy.resize(c + cs, 0);
                }
                for b in &mut busy[c..c + cs] {
                    *b = rs;
                }
                out.push((k, r, c, cs, rs.min(rows.len() - r)));
                c += cs;
            }
            busy.iter_mut().for_each(|b| *b = b.saturating_sub(1));
            cols = cols.max(busy.len());
        }
        (out, cols, rows)
    }

    /// The least and most width of each column, and its share if it has one.
    fn columns(&mut self, id: Id) -> Vec<(f32, f32, f32)> {
        let (cells, n, _) = self.cells(id);
        let gap = if self.b[id].style.collapse { 0.0 } else { self.b[id].style.spacing.0 };
        let mut out = vec![(0.0f32, 0.0f32, 0.0f32); n];
        // What `<col>` says.
        if let Some(t) = self.b[id].node {
            let mut c = 0;
            self.dom.gather(t, &mut |d, k| {
                if d.tag(k) == "col" && c < n {
                    if let Some(l) = &d.node(k).looks {
                        match &l.own.w {
                            Len::Lin(px, p) if *p == 0.0 => out[c].1 = *px,
                            Len::Lin(_, p) => out[c].2 = *p,
                            _ => {}
                        }
                    }
                    c += d.get(k, "span").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1);
                }
            });
        }
        let mut cells = cells;
        cells.sort_by_key(|c| c.3);
        for (k, _, c, cs, _) in cells {
            self.frame(k, 0.0);
            let s = self.b[k].style.clone();
            let (a, b) = self.around(k);
            let set = self.wide(k, &s.w, None);
            let (a, b) = (a.max(self.wide(k, &s.min_w, None).unwrap_or(0.0)), set.map_or(b, |w| w.max(a)));
            let b = self.wide(k, &s.max_w, None).map_or(b, |m| b.min(m)).max(a);
            let r = c..c + cs;
            if let Len::Lin(_, p) = s.w {
                if p > 0.0 && cs == 1 {
                    out[c].2 = out[c].2.max(p);
                }
            }
            let gaps = gap * (cs - 1) as f32;
            let have = out[r.clone()].iter().fold((0.0, 0.0), |x, o| (x.0 + o.0, x.1 + o.1));
            if cs == 1 {
                out[c].0 = out[c].0.max(a);
                out[c].1 = out[c].1.max(b);
            } else {
                for o in &mut out[r] {
                    let k = if have.1 > 0.0 { o.1 / have.1 } else { 1.0 / cs as f32 };
                    o.0 += (a - gaps - have.0).max(0.0) * k;
                    o.1 += (b - gaps - have.1).max(0.0) * k;
                }
            }
        }
        for o in &mut out {
            o.1 = o.1.max(o.0);
        }
        out
    }

    fn lay_table(&mut self, id: Id, iw: f32, ih: Option<f32>) -> f32 {
        let s = self.b[id].style.clone();
        let e = self.b[id].edge;
        let (cells, n, rows) = self.cells(id);
        let (gx, gy) = if s.collapse { (0.0, 0.0) } else { s.spacing };
        let mut cols = self.columns(id);
        let room = (iw - gx * (n + 1) as f32).max(0.0);
        if s.fixed_table && !s.w.auto() {
            // The first row decides.
            let mut set = vec![None; n];
            for (k, r, c, cs, _) in &cells {
                if *r == 0 {
                    self.frame(*k, iw);
                    let w = self.b[*k].style.w.clone();
                    let w = self.wide(*k, &w, Some(iw));
                    for x in &mut set[*c..*c + *cs] {
                        *x = w.map(|w| w / *cs as f32);
                    }
                }
            }
            for (c, o) in cols.iter().enumerate() {
                if o.2 > 0.0 && set[c].is_none() {
                    set[c] = Some(room * o.2 / 100.0);
                }
            }
            let known: f32 = set.iter().flatten().sum();
            let open = set.iter().filter(|x| x.is_none()).count();
            for (c, x) in set.iter().enumerate() {
                cols[c].0 = x.unwrap_or(((room - known) / open.max(1) as f32).max(0.0));
            }
            if open == 0 && known > 0.0 {
                cols.iter_mut().for_each(|c| c.0 *= room / known);
            }
        } else {
            // Shares first, then between the least and the most.
            for c in cols.iter_mut().filter(|c| c.2 > 0.0) {
                let w = (room * c.2 / 100.0).max(c.0);
                (c.0, c.1) = (w, w);
            }
            let least: f32 = cols.iter().map(|c| c.0).sum();
            let most: f32 = cols.iter().map(|c| c.1).sum();
            if room >= most {
                let open: f32 = cols.iter().filter(|c| c.2 == 0.0).map(|c| c.1).sum();
                let any = open > 0.0;
                for c in &mut cols {
                    let k = if any { if c.2 == 0.0 { c.1 / open } else { 0.0 } } else if most > 0.0 { c.1 / most } else { 1.0 / n.max(1) as f32 };
                    c.0 = c.1 + (room - most) * k;
                }
            } else if room > least {
                let k = (room - least) / (most - least);
                for c in &mut cols {
                    c.0 += (c.1 - c.0) * k;
                }
            }
        }
        let mut xs = Vec::with_capacity(n + 1);
        let mut x = gx;
        for c in &cols {
            xs.push(x);
            x += c.0 + gx;
        }
        // How tall each row is.
        let mut heights: Vec<f32> = rows.iter().map(|r| { let h = self.b[*r].style.h.clone(); h.at_opt(ih).unwrap_or(0.0) }).collect();
        let mut order = cells.clone();
        order.sort_by_key(|c| c.4);
        for (k, r, c, cs, rs) in &order {
            let w = cols[*c..c + cs].iter().map(|c| c.0).sum::<f32>() + gx * (cs - 1) as f32;
            self.frame(*k, iw);
            self.b[*k].last = None;
            let h = self.lay(*k, w, None, None);
            let have: f32 = heights[*r..r + rs].iter().sum::<f32>() + gy * (rs - 1) as f32;
            if h > have {
                heights[r + rs - 1] += h - have;
            }
        }
        let mut y = 0.0;
        // Captions above, the rows, captions below.
        let mut below = Vec::new();
        for i in 0..self.b[id].kids.len() {
            let k = self.b[id].kids[i];
            if self.b[k].style.out_of_flow() || self.b[k].style.display == Display::Row {
                continue;
            }
            self.frame(k, iw);
            let m = self.b[k].side(1) + self.b[k].side(3);
            self.lay(k, iw - m, None, None);
            if self.b[k].style.caption_below {
                below.push(k);
                continue;
            }
            self.b[k].x = e[3] + self.b[k].side(3);
            self.b[k].y = e[0] + y + self.b[k].side(0);
            y += self.b[k].h + self.b[k].side(0) + self.b[k].side(2);
        }
        let sum: f32 = heights.iter().sum::<f32>() + gy * (rows.len() + 1) as f32;
        if let Some(h) = ih.filter(|h| *h > sum + y && !rows.is_empty()) {
            let total: f32 = heights.iter().sum();
            let extra = h - sum - y;
            let count = heights.len() as f32;
            for v in &mut heights {
                *v += if total > 0.0 { extra * *v / total } else { extra / count };
            }
        }
        y += gy;
        let mut ys = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            ys.push(y);
            let b = &mut self.b[*row];
            (b.x, b.y, b.w, b.h) = (e[3] + gx, e[0] + y, iw - 2.0 * gx, heights[r]);
            y += heights[r] + gy;
        }
        for (k, r, c, cs, rs) in &cells {
            let h = heights[*r..r + rs].iter().sum::<f32>() + gy * (rs - 1) as f32;
            let w = cols[*c..c + cs].iter().map(|c| c.0).sum::<f32>() + gx * (cs - 1) as f32;
            let natural = self.b[*k].h;
            if self.b[*k].leans {
                self.lay(*k, w, Some(h), Some(h));
            }
            let b = &self.b[*k];
            let content = b.inside.1.min(natural);
            let dy = match b.style.valign {
                crate::style::VAlign::Middle => (h - content) / 2.0,
                crate::style::VAlign::Bottom => h - content,
                _ => 0.0,
            };
            if dy > 0.0 && !b.leans {
                self.shift(*k, dy);
            }
            let b = &mut self.b[*k];
            b.last = None;
            (b.x, b.y, b.w, b.h) = (xs[*c] - gx, 0.0, w, h);
        }
        for k in below {
            self.b[k].x = e[3] + self.b[k].side(3);
            self.b[k].y = e[0] + y + self.b[k].side(0);
            y += self.b[k].h + self.b[k].side(0) + self.b[k].side(2);
        }
        y
    }

    /// Text in columns: the children shared out among them.
    fn newspaper(&mut self, id: Id, iw: f32, n: usize) -> f32 {
        let s = self.b[id].style.clone();
        let e = self.b[id].edge;
        let gap = if s.col_gap == crate::value::ZERO { s.size } else { s.col_gap.px(iw) };
        let w = (iw - gap * (n - 1) as f32) / n as f32;
        let kids = self.flowing(id);
        let mut total = 0.0;
        for &k in &kids {
            self.frame(k, w);
            let (kw, x) = self.across_of(k, w, w, None, false);
            self.lay(k, kw, None, None);
            self.b[k].x = x;
            total += self.b[k].h + self.b[k].side(0) + self.b[k].side(2);
        }
        let aim = total / n as f32;
        let (mut c, mut y, mut most) = (0, 0.0, 0.0f32);
        for &k in &kids {
            let h = self.b[k].h + self.b[k].side(0) + self.b[k].side(2);
            if y > 0.0 && y + h / 2.0 > aim && c + 1 < n {
                c += 1;
                y = 0.0;
            }
            self.b[k].x += e[3] + c as f32 * (w + gap);
            self.b[k].y = e[0] + y + self.b[k].side(0);
            y += h;
            most = most.max(y);
        }
        most
    }

    // ------------------------------------------------------------ absolute

    /// Places what hangs from `id`, and from all it holds.
    fn hang(&mut self, id: Id, vw: f32, vh: f32) {
        let kids = self.b[id].kids.clone();
        for &k in &kids {
            if !(self.b[k].style.out_of_flow() && self.b[k].node.is_some()) {
                continue;
            }
            let s = self.b[k].style.clone();
            let hold = &self.b[id];
            // Inside the border of the box it hangs from.
            let b = if id == 0 { [0.0; 4] } else { [hold.style.edge(0), hold.style.edge(1), hold.style.edge(2), hold.style.edge(3)] };
            let (bw, bh) = if id == 0 { (vw, vh) } else { (hold.w - b[1] - b[3], hold.h - b[0] - b[2]) };
            self.frame(k, bw);
            let side = |i: usize, base: f32| s.inset[i].at_opt(Some(base));
            let (t, r, bo, l) = (side(0, bh), side(1, bw), side(2, bh), side(3, bw));
            let m = self.b[k].margin;
            let mut mark = (0.0, 0.0);
            if (t.is_none() && bo.is_none()) || (l.is_none() && r.is_none()) {
                let mut at = self.b[k].spans.0;
                while at != id && at != 0 {
                    mark.0 += self.b[at].x;
                    mark.1 += self.b[at].y;
                    at = self.b[at].parent;
                }
            }
            let whole = matches!(self.b[k].kind, Kind::Picture(..));
            let room = bw - l.unwrap_or(0.0) - r.unwrap_or(0.0) - m[1].unwrap_or(0.0) - m[3].unwrap_or(0.0);
            let tall_room = bh - t.unwrap_or(0.0) - bo.unwrap_or(0.0) - m[0].unwrap_or(0.0) - m[2].unwrap_or(0.0);
            let (w, h);
            if whole {
                let (pw, ph) = self.picture(k, Some(bw), Some(bh));
                (w, h) = (pw, Some(ph));
                (self.b[k].w, self.b[k].h) = (pw, ph);
            } else {
                let set = self.wide(k, &s.w, Some(bw)).or(if l.is_some() && r.is_some() && !matches!(self.b[k].kind, Kind::Control(_) | Kind::Table) { Some(room) } else { None });
                let shaped = s.aspect.zip(self.tall(k, &s.h, Some(bh)).or(if t.is_some() && bo.is_some() { Some(tall_room) } else { None })).map(|(a, h)| a * h);
                w = match if s.w.auto() { shaped.or(set) } else { set } {
                    Some(w) => w,
                    None => {
                        let (a, b) = self.around(k);
                        let room = if l.is_none() && r.is_none() { bw - mark.0 } else { room };
                        b.min(room.max(0.0)).max(a)
                    }
                };
                h = if s.h.auto() && t.is_some() && bo.is_some() && s.aspect.is_none() { Some(self.hold_h(k, tall_room, Some(bh))) } else { None };
                let w = self.hold_w(k, w, Some(bw));
                self.lay(k, w, h, Some(bh));
            }
            let (w, h) = (self.b[k].w.max(if whole { w } else { 0.0 }), self.b[k].h.max(if whole { h.unwrap_or(0.0) } else { 0.0 }));
            let along = |a: Option<f32>, z: Option<f32>, m0: Option<f32>, m1: Option<f32>, size: f32, room: f32, mark: f32, start: f32| match (a, z) {
                (Some(a), Some(z)) => {
                    let free = room - a - z - size - m0.unwrap_or(0.0) - m1.unwrap_or(0.0);
                    start + a + match (m0, m1) {
                        (None, None) => free / 2.0,
                        (None, Some(_)) => free,
                        (Some(m), _) => m,
                    }
                }
                (Some(a), None) => start + a + m0.unwrap_or(0.0),
                (None, Some(z)) => start + room - z - size - m1.unwrap_or(0.0),
                _ => mark + m0.unwrap_or(0.0),
            };
            // In a flex box or a grid, where the only child would be.
            let p = &self.b[self.b[self.b[k].spans.0].parent];
            if matches!(p.kind, Kind::Flex | Kind::Grid) && self.b[k].spans.0 != 0 {
                let ps = &p.style;
                let (fw, fh) = (p.w - p.edge[1] - p.edge[3] - w - m[1].unwrap_or(0.0) - m[3].unwrap_or(0.0), p.h - p.edge[0] - p.edge[2] - h - m[0].unwrap_or(0.0) - m[2].unwrap_or(0.0));
                let or = |a: Align, b: Align| if a == Align::Auto { b } else { a };
                let cross = or(s.align_self, ps.align_items);
                let (ax, ay) = match p.kind {
                    Kind::Grid => (or(s.justify_self, ps.justify_items), cross),
                    _ if ps.column => (cross, ps.justify),
                    _ => (ps.justify, cross),
                };
                mark.0 += spread(ax, fw, 1).0;
                mark.1 += spread(ay, fh, 1).0;
            }
            self.b[k].x = along(l, r, m[3], m[1], w, bw, mark.0, b[3]);
            self.b[k].y = along(t, bo, m[0], m[2], h, bh, mark.1, b[0]);
        }
        for k in kids {
            self.hang(k, vw, vh);
        }
        // What is in lines hangs from its box, not from the list.
        if let Kind::Lines(run) = &self.b[id].kind {
            let inner: Vec<Id> = run.items.iter().filter_map(|i| if let Item::Atom { id, .. } | Item::Float(id) = i { Some(*id) } else { None }).collect();
            for k in inner {
                self.hang(k, vw, vh);
            }
        }
    }
}

fn numeral(n: i32, kind: u8) -> String {
    match kind {
        5 | 6 if n > 0 => {
            let mut out = Vec::new();
            let mut n = n;
            while n > 0 {
                out.push((b'a' + ((n - 1) % 26) as u8) as char);
                n = (n - 1) / 26;
            }
            let s: String = out.into_iter().rev().collect();
            if kind == 6 { s.to_uppercase() } else { s }
        }
        7 | 8 if (1..4000).contains(&n) => {
            let mut out = String::new();
            let mut n = n;
            for (v, r) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
                while n >= v {
                    out.push_str(r);
                    n -= v;
                }
            }
            if kind == 8 { out.to_uppercase() } else { out }
        }
        _ => n.to_string(),
    }
}

/// Where the first of `n` goes, and what is added between them.
fn spread(a: Align, free: f32, n: usize) -> (f32, f32) {
    let n = n as f32;
    match a {
        Align::Center => (free / 2.0, 0.0),
        Align::End => (free, 0.0),
        Align::Between if free > 0.0 && n > 1.0 => (0.0, free / (n - 1.0)),
        Align::Around if free > 0.0 => (free / n / 2.0, free / n),
        Align::Evenly if free > 0.0 => (free / (n + 1.0), free / (n + 1.0)),
        _ => (0.0, 0.0),
    }
}

// ----------------------------------------------------------------- tracks

struct Named {
    cols: Vec<(String, usize)>,
    rows: Vec<(String, usize)>,
}

fn named(g: &crate::style::Grid, mut cols: Vec<(String, usize)>, mut rows: Vec<(String, usize)>) -> Named {
    for (r, line) in g.areas.iter().enumerate() {
        for (c, name) in line.iter().enumerate() {
            if name.starts_with('.') {
                continue;
            }
            let edge = |v: &mut Vec<(String, usize)>, end: &str, at: usize, far: bool| {
                let name = format!("{name}-{end}");
                match v.iter_mut().find(|x| x.0 == name) {
                    Some(x) => x.1 = if far { x.1.max(at) } else { x.1.min(at) },
                    None => v.push((name, at)),
                }
            };
            edge(&mut cols, "start", c, false);
            edge(&mut cols, "end", c + 1, true);
            edge(&mut rows, "start", r, false);
            edge(&mut rows, "end", r + 1, true);
        }
    }
    Named { cols, rows }
}

/// The tracks a template stands for, with the names of its lines.
fn open_tracks(items: &[Piece], room: Option<f32>, gap: f32) -> (Vec<Track>, Vec<(String, usize)>) {
    let mut out = Vec::new();
    let mut names = Vec::new();
    let fixed = |t: &Track| match t {
        Track::Size(l) => l.at_opt(room).unwrap_or(0.0),
        Track::Range(a, b, _) => b.at_opt(room).or(a.at_opt(room)).unwrap_or(0.0).max(a.at_opt(room).unwrap_or(0.0)),
        _ => 0.0,
    };
    let others: f32 = items.iter().map(|i| if let Piece::One(t) = i { fixed(t) + gap } else { 0.0 }).sum();
    for i in items {
        match i {
            Piece::Name(n) => names.push((n.clone(), out.len())),
            Piece::One(t) => out.push(t.clone()),
            Piece::Fill(_, inside) => {
                let one: f32 = inside.iter().map(|t| fixed(t) + gap).sum();
                let times = match room {
                    Some(r) if one > 0.0 => (((r - others + gap + 0.01) / one) as usize).clamp(1, 1000),
                    _ => 1,
                };
                for _ in 0..times {
                    out.extend(inside.iter().cloned());
                }
            }
        }
    }
    (out, names)
}

fn all_tracks(set: &[Track], auto: &[Track], n: usize, before: usize) -> Vec<Track> {
    let other = |i: usize| if auto.is_empty() { Track::Size(Len::Auto) } else { auto[i % auto.len()].clone() };
    (0..n).map(|i| if i < before { other(i) } else { set.get(i - before).cloned().unwrap_or_else(|| other((i - before).saturating_sub(set.len()))) }).collect()
}

fn starts(sizes: &[f32], gap: f32, from: f32, hidden: impl Fn(usize) -> bool) -> Vec<f32> {
    let mut at = from;
    sizes
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let x = at;
            at += s + if hidden(i) { 0.0 } else { gap };
            x
        })
        .collect()
}

/// How large each track is. `asks` are `(first, count, least, most)`.
fn size_tracks(tracks: &[Track], asks: &[(usize, usize, f32, f32)], room: Option<f32>, gap: f32, stretch: bool) -> Vec<f32> {
    let n = tracks.len();
    let mut size = vec![0.0f32; n];
    let mut limit = vec![f32::INFINITY; n];
    let mut fr = vec![0.0f32; n];
    // Which grow with what is in them: at the least, at the most.
    let mut least = vec![false; n];
    let mut most = vec![false; n];
    let mut autos = vec![false; n];
    for (i, t) in tracks.iter().enumerate() {
        let known = |l: &Len| l.at_opt(room);
        match t {
            Track::Size(l) => match (l, known(l)) {
                (_, Some(v)) => (size[i], limit[i]) = (v, v),
                (Len::Min, _) => (least[i], limit[i]) = (true, 0.0),
                (Len::Max, _) => (least[i], most[i], limit[i]) = (true, true, 0.0),
                _ => (least[i], most[i], autos[i]) = (true, true, true),
            },
            Track::Fr(f) => (fr[i], least[i]) = (*f, true),
            Track::Range(a, b, f) => {
                match known(a) {
                    Some(v) => size[i] = v,
                    None => least[i] = true,
                }
                fr[i] = *f;
                if *f == 0.0 {
                    match known(b) {
                        Some(v) => limit[i] = v.max(size[i]),
                        None => {
                            most[i] = !matches!(b, Len::Min);
                            autos[i] = b.auto();
                        }
                    }
                }
            }
            Track::FitTo(l) => {
                (least[i], most[i]) = (true, true);
                limit[i] = known(l).unwrap_or(f32::INFINITY);
            }
        }
    }
    let mut order: Vec<&(usize, usize, f32, f32)> = asks.iter().collect();
    order.sort_by_key(|a| a.1);
    let mut wish = size.clone();
    for (from, count, a, b) in order {
        let r = *from..(from + count).min(n);
        if *count > 1 && r.clone().any(|i| fr[i] > 0.0) {
            continue;
        }
        let gaps = gap * (count - 1) as f32;
        for (v, want, who) in [(&mut size, *a, &least), (&mut wish, *b, &most)] {
            let have: f32 = v[r.clone()].iter().sum::<f32>() + gaps;
            let open: Vec<usize> = r.clone().filter(|i| who[*i]).collect();
            if want > have && !open.is_empty() {
                let each = (want - have) / open.len() as f32;
                for i in open {
                    v[i] += each;
                }
            }
        }
    }
    let gaps = gap * n.saturating_sub(1) as f32;
    let mut free = room.map(|r| r - gaps - size.iter().sum::<f32>());
    // Towards the most they want, as far as there is room.
    for i in 0..n {
        wish[i] = if limit[i].is_finite() && !most[i] { limit[i].max(size[i]) } else if limit[i].is_finite() && limit[i] > 0.0 { wish[i].min(limit[i]).max(size[i]) } else { wish[i].max(size[i]) };
        if fr[i] > 0.0 {
            wish[i] = size[i];
        }
    }
    match free {
        None => size = wish.clone(),
        Some(f) if f > 0.0 => {
            let mut f = f;
            for _ in 0..n + 1 {
                let open: Vec<usize> = (0..n).filter(|i| wish[*i] - size[*i] > 0.01).collect();
                if open.is_empty() || f < 0.01 {
                    break;
                }
                let each = f / open.len() as f32;
                for i in open {
                    let add = each.min(wish[i] - size[i]);
                    size[i] += add;
                    f -= add;
                }
            }
            free = Some(f);
        }
        _ => {}
    }
    let total: f32 = fr.iter().sum();
    if total > 0.0 {
        match room {
            Some(r) => {
                // One share, unless a track needs more than its own.
                let mut fixed = vec![false; n];
                loop {
                    let rest: f32 = r - gaps - (0..n).filter(|i| fr[*i] == 0.0 || fixed[*i]).map(|i| size[i]).sum::<f32>();
                    let sum: f32 = (0..n).filter(|i| fr[*i] > 0.0 && !fixed[*i]).map(|i| fr[i]).sum();
                    if sum <= 0.0 {
                        break;
                    }
                    let one = (rest / sum.max(1.0)).max(0.0);
                    let over: Vec<usize> = (0..n).filter(|i| fr[*i] > 0.0 && !fixed[*i] && size[*i] > one * fr[*i] + 0.01).collect();
                    if over.is_empty() {
                        for i in 0..n {
                            if fr[i] > 0.0 && !fixed[i] {
                                size[i] = one * fr[i];
                            }
                        }
                        break;
                    }
                    for i in over {
                        fixed[i] = true;
                    }
                }
            }
            None => {
                let mut one = 0.0f32;
                for (from, count, _, b) in asks {
                    if *count == 1 && fr[*from] > 0.0 {
                        one = one.max(b / fr[*from]);
                    }
                }
                for i in 0..n {
                    if fr[i] > 0.0 {
                        size[i] = size[i].max(one * fr[i]);
                    }
                }
            }
        }
    } else if let Some(f) = free.filter(|f| *f > 0.0 && stretch) {
        let open = autos.iter().filter(|a| **a).count();
        if open > 0 {
            for i in 0..n {
                if autos[i] {
                    size[i] += f / open as f32;
                }
            }
        }
    }
    size
}

// ------------------------------------------------------ after the layout

/// Works out how far each box reaches, and what is painted apart.
fn finish(b: &mut [Bx]) {
    if b.is_empty() {
        return;
    }
    let mut layers = Vec::new();
    measure(b, 0, &mut layers);
    let z = |b: &[Bx], i: &Id| b[*i].style.z.unwrap_or(0);
    // Those at the same height, as the page has them: boxes are made in that
    // order, while an absolute one hangs after its siblings.
    layers.sort_by_key(|i| (z(b, i), *i));
    b[0].layers = layers;
}

/// The boxes right inside `id`, in the order they are painted.
pub fn held(b: &[Bx], id: Id) -> Vec<Id> {
    let mut out = b[id].kids.clone();
    if let Kind::Lines(run) = &b[id].kind {
        out.extend(run.items.iter().filter_map(|i| if let Item::Atom { id, .. } | Item::Float(id) = i { Some(*id) } else { None }));
    }
    out
}

fn measure(b: &mut [Bx], id: Id, layers: &mut Vec<Id>) {
    let s = b[id].style.clone();
    let mut r = [0.0, 0.0, b[id].w, b[id].h];
    let laid = {
        let p = &b[b[id].parent];
        matches!(p.kind, Kind::Flex | Kind::Grid) && s.z.is_some()
    };
    let context = id == 0 || b[id].context() && (s.pos != Pos::Static || s.opacity < 1.0 || b[id].fade < 1.0 || laid || !s.filter.is_empty() || !matches!(s.mask, crate::style::Img::None) || s.cut.is_some());
    b[id].layered = id != 0 && (context || s.pos != Pos::Static);
    // Before what is in it.
    if b[id].layered {
        layers.push(id);
    }
    let mut own = Vec::new();
    let mut far = [0.0f32, 0.0, 0.0, 0.0];
    let mut deep = 0.0f32;
    for k in held(b, id) {
        // A mark has no box.
        if b[k].node.is_none() && b[k].style.out_of_flow() {
            continue;
        }
        if context { measure(b, k, &mut own) } else { measure(b, k, layers) }
        let c = &b[k];
        deep = deep.max(c.spill);
        let mut q = [c.x + c.reach[0], c.y + c.reach[1], c.x + c.reach[2], c.y + c.reach[3]];
        if c.style.moved() {
            q = turned(c);
        }
        if c.style.pos == Pos::Fixed && id == 0 {
            continue;
        }
        far = [far[0].min(q[0]), far[1].min(q[1]), far[2].max(q[2]), far[3].max(q[3])];
        if !(c.style.hidden_clip && c.style.out_of_flow()) {
            r = [r[0].min(q[0]), r[1].min(q[1]), r[2].max(q[2]), r[3].max(q[3])];
        }
    }
    if let Kind::Lines(run) = &b[id].kind {
        for l in &run.lines {
            r[3] = r[3].max(l.y + l.h);
            for f in &l.frags {
                if let What::Text(..) = f.what {
                    r[2] = r[2].max(f.x + f.w);
                    far[2] = far[2].max(f.x + f.w);
                }
                r[0] = r[0].min(f.x);
            }
            far[3] = far[3].max(l.y + l.h);
        }
    }
    // The far border comes after all that is inside.
    b[id].inside = ((far[2] + s.edge(1)).max(b[id].w), (far[3] + s.edge(2)).max(b[id].h));
    if b[id].inside.1 > b[id].h {
        b[id].inside.1 += s.padding[2].px(0.0);
    }
    if s.clips() && id != 0 {
        r = [0.0, 0.0, b[id].w, b[id].h];
    }
    if s.hidden_clip && s.out_of_flow() {
        r = [0.0; 4];
    }
    let mut grow = 0.0f32;
    for sh in &s.shadows {
        grow = grow.max(sh.blur + sh.spread + sh.x.abs().max(sh.y.abs()));
    }
    for f in &s.filter {
        match f {
            crate::style::Fx::Blur(r) => grow = grow.max(r * 2.5),
            crate::style::Fx::Shadow(sh) => grow = grow.max(sh.blur * 2.0 + sh.x.abs().max(sh.y.abs())),
            _ => {}
        }
    }
    if s.outline_on {
        grow = grow.max(s.outline + s.outline_offset.max(0.0));
    }
    if b[id].marker.is_some() {
        r[0] -= 60.0;
    }
    b[id].reach = r;
    b[id].spill = grow.max(if s.clips() { 0.0 } else { deep });
    if context && id != 0 {
        own.sort_by_key(|i| (b[*i].style.z.unwrap_or(0), *i));
        b[id].layers = own;
    } else if id == 0 {
        layers.append(&mut own);
    } else {
        b[id].layers.clear();
    }
}

/// The box around a transformed one, in its parent.
fn turned(c: &Bx) -> [f32; 4] {
    let (m, dx, dy) = c.style.transform(c.w, c.h);
    let (ox, oy) = (c.style.origin.0.px(c.w), c.style.origin.1.px(c.h));
    let mut q = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for (px, py) in [(c.reach[0], c.reach[1]), (c.reach[2], c.reach[1]), (c.reach[0], c.reach[3]), (c.reach[2], c.reach[3])] {
        let (ux, uy) = (px - ox, py - oy);
        let x = c.x + ox + dx + m[0] * ux + m[2] * uy;
        let y = c.y + oy + dy + m[1] * ux + m[3] * uy;
        q = [q[0].min(x), q[1].min(y), q[2].max(x), q[3].max(y)];
    }
    q
}
