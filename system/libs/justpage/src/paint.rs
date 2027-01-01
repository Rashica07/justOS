//! Drawing a page that has been laid out, and finding what is under a point.

use crate::inline::{Run, What};
use crate::layout::{held, Bx, Control, Id, Kind};
use crate::style::{Align, Family, Fit, Flow, Fx, Img, Pos, Stop, Style};
use crate::text::{Face, Meter};
use justimage::svg;
use crate::value::{self, Len, CLEAR};
use crate::{Dom, NodeId, Page, Pictures};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use justgfx::{Canvas, Rect};

/// Something on the screen that can be pointed at, the last one on top.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub rect: Rect,
    pub node: NodeId,
    /// How far its insides can scroll, across and down.
    pub scroll: Option<(f32, f32)>,
    /// Shown with a hand.
    pub hand: bool,
}

/// How the page is looked at.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Where on the canvas.
    pub area: Rect,
    pub scroll: (f32, f32),
    /// In the focused field: where the caret is and where the selection
    /// started, in letters. `None` when the caret blinks off.
    pub caret: Option<(usize, usize)>,
    /// The text chosen with the pointer, from a point of the page to another.
    pub chosen: Option<[f32; 4]>,
}

const NO_CLIP: Rect = Rect { x: 0, y: 0, w: 0, h: 0 };

/// Where something that may move is painted, before its own transform.
#[derive(Clone, Copy)]
pub(crate) struct Spot {
    pub x: f32,
    pub y: f32,
    /// On something that is turned.
    pub tilted: bool,
}

pub(crate) struct Painter<'a> {
    spots: BTreeMap<usize, Spot>,
    tilted: bool,
    pub(crate) b: &'a [Bx],
    dom: &'a Dom,
    meter: &'a Meter,
    pics: &'a dyn Pictures,
    scrolls: &'a BTreeMap<u32, (f32, f32)>,
    look: Look,
    pub(crate) hits: Vec<Hit>,
    /// What can be seen, in units of the canvas painted on.
    clip: Rect,
    /// Where what stays in place while the page scrolls is.
    stuck: Vec<Rect>,
    /// What is looked for in the page, in small letters.
    needle: &'a str,
    /// The text that is chosen, when it is that which is wanted.
    copy: Option<String>,
    copied: (Id, f32),
    /// How far down the page the text looked for is.
    found: Option<Vec<f32>>,
    /// Painted without a trace: only its hits count.
    pub(crate) ghost: bool,
    /// Where the canvas painted on starts, in the window.
    off: (i32, i32),
    /// All text in this color.
    ink: Option<u32>,
    base: &'a str,
    /// Where the texts are, when that is wanted.
    pub(crate) texts: Option<Vec<(Id, f32, f32)>>,
}

fn near(x: f32) -> i32 {
    value::round(x)
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    let (l, t) = (near(x), near(y));
    Rect::new(l, t, near(x + w) - l, near(y + h) - t)
}

fn thick(c: u32) -> bool {
    c >> 24 != 0
}

/// Left, top, and either right and bottom or width and height.
type Side4 = (f32, f32, f32, f32);
type Placed = BTreeMap<u32, Side4>;
/// An element and where it is: key, x, y, w, h.
pub type Place = (u32, f32, f32, f32, f32);

/// Where the sticky `b` goes, that is at `(x, y)` in `hold`, itself at
/// `(hx, hy)`, when `view` is what is seen of its scroller.
fn stuck(hold: &Bx, b: &Bx, (hx, hy): (f32, f32), (mut x, mut y): (f32, f32), view: Side4) -> (f32, f32) {
    let s = &b.style;
    if let Some(t) = s.inset[0].at_opt(Some(view.3)) {
        let most = hy + hold.h - hold.edge[2] - b.h;
        y = y.max((view.1 + t).min(most.max(y)));
    } else if let Some(v) = s.inset[2].at_opt(Some(view.3)) {
        let least = hy + hold.edge[0];
        y = y.min((view.1 + view.3 - v - b.h).max(least.min(y)));
    }
    if let Some(l) = s.inset[3].at_opt(Some(view.2)) {
        let most = hx + hold.w.max(hold.inside.0) - b.w;
        x = x.max((view.0 + l).min(most.max(x)));
    }
    (x, y)
}

/// How long the marks of a dashed or dotted line are, and what is between.
fn pieces(kind: u8, w: f32) -> (f32, f32) {
    match kind {
        2 => (w, w),
        _ if w >= 3.0 => (w * 2.0, w),
        _ => (w * 3.0, w * 2.0),
    }
}

impl Page {
    /// Paints the page and says what can be pointed at.
    pub fn paint(&self, c: &mut Canvas, pics: &dyn Pictures, look: Look) -> Vec<Hit> {
        let mut p = self.painter(pics, look);
        p.clip = look.area.intersect(&c.clip());
        let p_whole = p.clip == look.area;
        let old = c.clip();
        c.set_clip(look.area.intersect(&old));
        c.fill(look.area, 0xFFFF_FFFF);
        if !p.b.is_empty() {
            p.window(c);
        }
        c.set_clip(old);
        self.keep_spots(p.spots, p_whole);
        *self.stuck.borrow_mut() = p.stuck;
        p.hits
    }

    /// The text of the page from a point of it to another.
    pub fn copy(&self, pics: &dyn Pictures, chosen: [f32; 4]) -> String {
        let (y0, y1) = (chosen[1].min(chosen[3]) - 100.0, chosen[1].max(chosen[3]) + 100.0);
        let mut p = self.over(pics, y0, y1);
        p.look.chosen = Some(chosen);
        p.copy = Some(String::new());
        p.context(&mut Canvas::new(1, 1, 0), 0, 0.0, -y0);
        p.copy.unwrap_or_default()
    }

    /// How far down the page the text of [`Page::needle`] is, each time.
    pub fn seek(&self, pics: &dyn Pictures) -> Vec<f32> {
        if self.needle.is_empty() || self.boxes.all.is_empty() {
            return Vec::new();
        }
        let mut p = self.over(pics, 0.0, self.height);
        p.found = Some(Vec::new());
        p.context(&mut Canvas::new(1, 1, 0), 0, 0.0, 0.0);
        let mut all = p.found.unwrap_or_default();
        all.sort_by(f32::total_cmp);
        all.dedup();
        all
    }

    /// What can be pointed at, as [`Page::paint`] finds it, without painting.
    pub fn hits(&self, pics: &dyn Pictures, look: Look) -> Vec<Hit> {
        let mut p = self.painter(pics, look);
        p.ghost = true;
        if !p.b.is_empty() {
            p.window(&mut Canvas::new(1, 1, 0));
        }
        self.keep_spots(p.spots, true);
        p.hits
    }

    /// Whether something stays at the top while the page scrolls.
    pub fn has_bar(&self) -> bool {
        self.stuck.borrow().iter().any(|r| r.y <= 0 && r.w as f32 > self.env.w / 2.0 && r.h > 20)
    }

    /// One that goes over a piece of the page without painting it.
    fn over<'a>(&'a self, pics: &'a dyn Pictures, y0: f32, y1: f32) -> Painter<'a> {
        let area = Rect::new(0, 0, near(self.env.w), near(y1 - y0));
        let mut p = self.painter(pics, Look { area, scroll: (0.0, y0), caret: None, chosen: None });
        p.ghost = true;
        p
    }

    pub(crate) fn painter<'a>(&'a self, pics: &'a dyn Pictures, look: Look) -> Painter<'a> {
        Painter {
            spots: BTreeMap::new(),
            tilted: false,
            b: &self.boxes.all,
            dom: &self.dom,
            meter: &self.meter,
            pics,
            scrolls: &self.scrolls,
            look,
            hits: Vec::new(),
            clip: look.area,
            stuck: Vec::new(),
            needle: &self.needle,
            copy: None,
            copied: (0, 0.0),
            texts: None,
            found: None,
            ghost: false,
            off: (0, 0),
            ink: None,
            base: &self.base,
        }
    }

    fn keep_spots(&self, new: BTreeMap<usize, Spot>, whole: bool) {
        let mut all = self.spots.borrow_mut();
        if whole { *all = new } else { all.extend(new) }
    }

    /// Changes the styles of boxes; the places that look different for it.
    pub(crate) fn swap_seen(&mut self, by: &BTreeMap<usize, alloc::rc::Rc<Style>>) -> Option<Vec<Rect>> {
        let all = self.boxes.swap_seen(by, &self.spots.borrow(), &self.dom)?;
        Some(all.iter().map(|q| rect(q[0], q[1], q[2] - q[0], q[3] - q[1])).collect())
    }

    /// Paints what comes into view when the page goes from the scroll `from`
    /// to that of `look`, on a canvas that shows it as it was: what is still
    /// seen is moved. False when it is all to be painted anew.
    pub fn paint_scrolled(&self, c: &mut Canvas, pics: &dyn Pictures, look: Look, from: (f32, f32)) -> bool {
        let area = look.area;
        let dy = near(from.1) - near(look.scroll.1);
        if from.0 != look.scroll.0 || dy.abs() >= area.h * 2 / 3 || area != Rect::new(0, 0, c.w, c.h) {
            return false;
        }
        let strip = if dy > 0 { Rect::new(0, 0, area.w, dy) } else { Rect::new(0, area.h + dy, area.w, -dy) };
        // What does not go along with the page leaves its place to it.
        let mut again = alloc::vec![strip];
        for s in self.stuck.borrow().iter() {
            let r = s.union(&s.offset(0, dy)).union(&s.offset(0, -dy)).grow(2).intersect(&area);
            if r.is_empty() {
                continue;
            }
            match again.iter_mut().find(|a| a.overlaps(&r)) {
                Some(a) => *a = a.union(&r),
                None => again.push(r),
            }
        }
        if again.iter().map(|r| r.w as i64 * r.h as i64).sum::<i64>() > area.w as i64 * area.h as i64 * 2 / 3 {
            return false;
        }
        let row = c.pixel_width() as usize;
        let by = dy.unsigned_abs() as usize * c.scale() as usize * row;
        let len = c.px.len();
        if dy > 0 {
            c.px.copy_within(..len - by, by);
        } else {
            c.px.copy_within(by.., 0);
        }
        let old = c.clip();
        for r in again {
            c.set_clip(r);
            self.paint(c, pics, look);
        }
        c.set_clip(old);
        true
    }

    /// The element at a point of the canvas.
    pub fn hit(hits: &[Hit], x: i32, y: i32) -> Option<&Hit> {
        hits.iter().rev().find(|h| h.rect.contains(x, y))
    }

    /// Scrolls what is under a point; false when nothing there can.
    pub fn scroll_at(&mut self, hits: &[Hit], x: i32, y: i32, dx: f32, dy: f32) -> bool {
        let Some(top) = Page::hit(hits, x, y).map(|h| h.node) else { return false };
        let mut at = Some(top);
        while let Some(n) = at {
            if let Some((mx, my)) = hits.iter().rev().find(|h| h.node == n && h.scroll.is_some()).and_then(|h| h.scroll) {
                let e = self.scrolls.entry(self.dom.node(n).key).or_default();
                let was = *e;
                e.0 = (e.0 + dx).clamp(0.0, mx);
                e.1 = (e.1 + dy).clamp(0.0, my);
                if *e != was {
                    return true;
                }
            }
            at = self.dom.parent(n);
        }
        false
    }

    /// Where every element is in the page scrolled by `scroll`:
    /// `(key, x, y, w, h)`.
    pub fn places(&self, scroll: (f32, f32)) -> Vec<Place> {
        let mut out = Placed::new();
        if !self.boxes.all.is_empty() {
            let view = (scroll.0, scroll.1, self.env.w, self.env.h);
            self.place(0, 0.0, 0.0, view, view, &mut out);
        }
        out.into_iter().filter(|(k, _)| *k != 0).map(|(k, r)| (k, r.0, r.1, r.2 - r.0, r.3 - r.1)).collect()
    }

    /// `window` is what the window shows, `view` what the nearest scroller
    /// does: x, y, w, h.
    fn place(&self, id: Id, x: f32, y: f32, window: Side4, view: Side4, out: &mut Placed) {
        let b = &self.boxes.all[id];
        let mut add = |n: Option<NodeId>, r: Side4| {
            if let Some(n) = n {
                out.entry(self.dom.node(n).key).and_modify(|o| *o = (o.0.min(r.0), o.1.min(r.1), o.2.max(r.2), o.3.max(r.3))).or_insert(r);
            }
        };
        if id != 0 {
            add(b.node, (x, y, x + b.w, y + b.h));
        }
        let (sx, sy) = b.node.and_then(|n| self.scrolls.get(&self.dom.node(n).key)).copied().unwrap_or((0.0, 0.0));
        if let Kind::Lines(run) = &b.kind {
            for l in &run.lines {
                for s in &l.boxes {
                    let (px, py) = (x + s.x - sx, y + l.y + s.y - sy);
                    add(run.spans[s.span as usize].node, (px, py, px + s.w, py + s.h));
                }
            }
        }
        let view = if id != 0 && b.scrolls() { (x, y, b.w, b.h) } else { view };
        let (x, y) = (x - sx, y - sy);
        for k in held(&self.boxes.all, id) {
            let c = &self.boxes.all[k];
            let s = &c.style;
            let (mut cx, mut cy) = (x + c.x, y + c.y);
            if s.pos == Pos::Fixed {
                (cx, cy) = (window.0 + c.x, window.1 + c.y);
            } else if s.pos == Pos::Sticky {
                (cx, cy) = stuck(b, c, (x, y), (cx, cy), view);
            }
            if !s.moved() {
                self.place(k, cx, cy, window, view, out);
                continue;
            }
            let (m, dx, dy) = s.transform(c.w, c.h);
            if m == [1.0, 0.0, 0.0, 1.0] {
                self.place(k, cx + dx, cy + dy, window, view, out);
                continue;
            }
            // Turned or resized around a point: what is around the result.
            let mut own = Placed::new();
            self.place(k, cx, cy, window, view, &mut own);
            let (ox, oy) = (cx + s.origin.0.px(c.w), cy + s.origin.1.px(c.h));
            for (key, r) in own {
                let mut to = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for (px, py) in [(r.0, r.1), (r.2, r.1), (r.0, r.3), (r.2, r.3)] {
                    let (px, py) = (px - ox, py - oy);
                    let (qx, qy) = (ox + dx + m[0] * px + m[2] * py, oy + dy + m[1] * px + m[3] * py);
                    to = (to.0.min(qx), to.1.min(qy), to.2.max(qx), to.3.max(qy));
                }
                out.entry(key).and_modify(|o| *o = (o.0.min(to.0), o.1.min(to.1), o.2.max(to.2), o.3.max(to.3))).or_insert(to);
            }
        }
    }

    /// Where `n` is in the page, if it is shown.
    pub fn place_of(&self, n: NodeId) -> Option<(f32, f32, f32, f32)> {
        let key = self.dom.node(n).key;
        self.places((0.0, 0.0)).into_iter().find(|p| p.0 == key).map(|p| (p.1, p.2, p.3, p.4))
    }

    /// The letter of the field `n` nearest to a point of the canvas.
    pub fn letter_at(&self, hits: &[Hit], n: NodeId, x: i32, y: i32) -> usize {
        let Some(h) = hits.iter().rev().find(|h| h.node == n) else { return 0 };
        let Some(b) = self.boxes.all.iter().find(|b| b.node == Some(n) && matches!(b.kind, Kind::Control(_))) else { return 0 };
        let face = self.meter.face(&b.style);
        let text = field_text(&self.dom, n);
        let shown = hidden(&self.dom, n, &text);
        let (sx, sy) = self.scrolls.get(&self.dom.node(n).key).copied().unwrap_or((0.0, 0.0));
        let area = matches!(b.kind, Kind::Control(Control::Area));
        let lines = field_lines(&self.meter, &face, &b.style, &shown, if area { b.w - b.edge[1] - b.edge[3] } else { f32::INFINITY });
        let line = crate::text::line_height(&b.style, &face).max(1.0);
        let i = if area { (((y - h.rect.y) as f32 + sy - b.edge[0]) / line).max(0.0) as usize } else { 0 };
        let (from, to) = lines[i.min(lines.len() - 1)];
        let mut at = b.edge[3] - sx;
        for (k, ch) in shown.chars().enumerate().skip(from).take(to - from) {
            let w = self.meter.letter(&face, ch) + b.style.letter;
            if at + w / 2.0 > (x - h.rect.x) as f32 {
                return k;
            }
            at += w;
        }
        to
    }

    /// Brings the caret of a field in sight.
    pub fn follow(&mut self, n: NodeId, caret: usize) {
        let Some(b) = self.boxes.all.iter().find(|b| b.node == Some(n) && matches!(b.kind, Kind::Control(_))) else { return };
        let face = self.meter.face(&b.style);
        let text = hidden(&self.dom, n, &field_text(&self.dom, n));
        let area = matches!(b.kind, Kind::Control(Control::Area));
        let (iw, ih) = (b.w - b.edge[1] - b.edge[3], b.h - b.edge[0] - b.edge[2]);
        let lines = field_lines(&self.meter, &face, &b.style, &text, if area { iw } else { f32::INFINITY });
        let i = lines.iter().rposition(|l| l.0 <= caret).unwrap_or(0);
        let before: String = text.chars().skip(lines[i].0).take(caret - lines[i].0).collect();
        let x = self.meter.width(&face, &b.style, &before);
        let line = crate::text::line_height(&b.style, &face);
        let e = self.scrolls.entry(self.dom.node(n).key).or_default();
        if area {
            let y = i as f32 * line;
            *e = (0.0, e.1.min(y).max(y + line - ih).max(0.0));
        } else {
            *e = (e.0.min(x).max(x + 2.0 - iw).max(0.0), 0.0);
        }
    }

    /// Moves `letter` up or down one line of a text area.
    pub fn line_of(&self, n: NodeId, letter: usize, down: bool) -> usize {
        let Some(b) = self.boxes.all.iter().find(|b| b.node == Some(n)) else { return letter };
        let face = self.meter.face(&b.style);
        let text = field_text(&self.dom, n);
        let lines = field_lines(&self.meter, &face, &b.style, &text, b.w - b.edge[1] - b.edge[3]);
        let i = lines.iter().rposition(|l| l.0 <= letter).unwrap_or(0);
        let column = letter - lines[i].0;
        let to = if down { i + 1 } else { i.wrapping_sub(1) };
        match lines.get(to) {
            Some(l) => (l.0 + column).min(l.1),
            None if down => text.chars().count(),
            None => 0,
        }
    }
}

/// What is written in a field.
pub fn field_text(d: &Dom, n: NodeId) -> String {
    if d.tag(n) == "textarea" { d.text(n) } else { String::from(d.get(n, "value").unwrap_or("")) }
}

fn hidden(d: &Dom, n: NodeId, text: &str) -> String {
    if d.get(n, "type") == Some("password") { text.chars().map(|_| '•').collect() } else { String::from(text) }
}

/// The lines of a text area, as spans of letters.
fn field_lines(m: &Meter, f: &Face, s: &Style, text: &str, width: f32) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut from, mut w, mut word) = (0, 0.0, None);
    let mut n = 0;
    for (i, c) in text.chars().enumerate() {
        n = i + 1;
        if c == '\n' {
            out.push((from, i));
            (from, w, word) = (i + 1, 0.0, None);
            continue;
        }
        let cw = m.letter(f, c) + s.letter;
        if w + cw > width && i > from {
            let cut = word.filter(|k| *k > from).unwrap_or(i);
            out.push((from, cut));
            w = text.chars().skip(cut).take(i - cut).map(|c| m.letter(f, c) + s.letter).sum();
            (from, word) = (cut, None);
        }
        w += cw;
        if c == ' ' {
            word = Some(i + 1);
        }
    }
    out.push((from, n));
    out
}

impl Painter<'_> {
    fn clip_to(&mut self, c: &mut Canvas, r: Rect) -> Rect {
        let old = self.clip;
        self.clip = r.intersect(&old);
        self.apply(c);
        old
    }

    fn unclip(&mut self, c: &mut Canvas, old: Rect) {
        self.clip = old;
        self.apply(c);
    }

    fn apply(&self, c: &mut Canvas) {
        c.set_clip(if self.ghost { NO_CLIP } else { self.clip });
    }

    fn hit(&mut self, r: Rect, node: Option<NodeId>, s: &Style, scroll: Option<(f32, f32)>) {
        let Some(node) = node.filter(|_| !s.untouchable && s.visible) else { return };
        let rect = r.intersect(&self.clip).offset(self.off.0, self.off.1);
        if !rect.is_empty() {
            self.hits.push(Hit { rect, node, scroll, hand: s.pointer });
        }
    }

    fn scroll_of(&self, id: Id) -> (f32, f32) {
        self.b[id].node.and_then(|n| self.scrolls.get(&self.dom.node(n).key)).copied().unwrap_or((0.0, 0.0))
    }

    pub(crate) fn window(&mut self, c: &mut Canvas) {
        let a = self.look.area;
        let (x, y) = (a.x as f32 - self.look.scroll.0, a.y as f32 - self.look.scroll.1);
        // The background of the page: the root's, or the body's.
        let root = self.b[0].kids.first().copied();
        let body = root.and_then(|r| self.b[r].kids.iter().copied().find(|k| self.b[*k].node.is_some_and(|n| self.dom.tag(n) == "body")));
        let has = |id: Id| self.b[id].style.bg != CLEAR || self.b[id].style.bg_images.iter().any(|i| *i != Img::None);
        if let Some(id) = [root, body].into_iter().flatten().find(|i| has(*i)) {
            let b = &self.b[id];
            let s = b.style.clone();
            c.fill(a, s.shade(s.bg));
            self.images(c, &s, rect(x, y, self.b[0].w.max(a.w as f32), self.b[0].h.max(a.h as f32)));
        }
        self.context(c, 0, x, y);
    }

    /// Whether any of `id`, at `x`, `y`, can be seen.
    fn seen(&self, id: Id, x: f32, y: f32) -> bool {
        let b = &self.b[id];
        let r = b.reach;
        let k = b.spill;
        let own = rect(x + r[0] - k, y + r[1] - k, r[2] - r[0] + 2.0 * k, r[3] - r[1] + 2.0 * k);
        own.overlaps(&self.clip)
    }

    fn spot(&mut self, id: Id, s: &Style, x: f32, y: f32) {
        if s.moving || s.motion.is_some() {
            let spot = Spot { x: x + self.off.0 as f32, y: y + self.off.1 as f32, tilted: self.tilted };
            self.spots.entry(id).or_insert(spot);
        }
    }

    /// Paints `id` and what it holds, with its opacity and its transform.
    fn layer(&mut self, c: &mut Canvas, id: Id, x: f32, y: f32) {
        let s = self.b[id].style.clone();
        let (bw, bh) = (self.b[id].w, self.b[id].h);
        self.spot(id, &s, x, y);
        let (mut x, mut y) = (x, y);
        let opacity = s.opacity * self.b[id].fade;
        if opacity < 0.004 && !self.ghost {
            self.ghost = true;
            self.apply(c);
            self.context(c, id, x, y);
            self.ghost = false;
            self.apply(c);
            return;
        }
        let mut turn = None;
        if s.moved() {
            let (m, dx, dy) = s.transform(bw, bh);
            x += dx;
            y += dy;
            if (m[0] - 1.0).abs() + m[1].abs() + m[2].abs() + (m[3] - 1.0).abs() > 0.001 {
                turn = Some((m, x + s.origin.0.px(bw), y + s.origin.1.px(bh)));
            }
        }
        let masked = s.mask != Img::None;
        let cut = s.cut.clone().filter(|_| !(s.hidden_clip && s.out_of_flow()));
        if turn.is_none() && (self.ghost || opacity >= 0.996 && !masked && cut.is_none() && s.filter.is_empty()) {
            self.context(c, id, x, y);
            return;
        }
        let r = self.b[id].reach;
        let k = self.b[id].spill;
        let whole = rect(x + r[0] - k, y + r[1] - k, r[2] - r[0] + 2.0 * k, r[3] - r[1] + 2.0 * k);
        // On a sheet of its own, no larger than what is seen of it.
        let part = if turn.is_none() { whole.intersect(&self.clip.grow(near(k).min(300))) } else { Rect::new(whole.x, whole.y, whole.w.min(3000), whole.h.min(3000)) };
        if part.is_empty() {
            return;
        }
        if let Some((m, _, _)) = turn {
            if (m[0] * m[3] - m[1] * m[2]).abs() < 0.0001 {
                return;
            }
        }
        let mut sheet = Canvas::new_layer_at(part.w, part.h, c.scale());
        let (clip, off) = (self.clip, self.off);
        self.clip = Rect::new(0, 0, part.w, part.h);
        self.off = (off.0 + part.x, off.1 + part.y);
        let first = self.hits.len();
        let ghost = core::mem::take(&mut self.ghost);
        self.apply(&mut sheet);
        let tilted = self.tilted;
        self.tilted |= turn.is_some();
        self.context(&mut sheet, id, x - part.x as f32, y - part.y as f32);
        self.tilted = tilted;
        self.ghost = ghost;
        self.off = off;
        self.clip = clip;
        self.apply(c);
        if masked {
            self.masking(&mut sheet, &s, rect(x - part.x as f32, y - part.y as f32, bw, bh));
        }
        if !ghost {
            for f in &s.filter {
                filtered(&mut sheet, *f, &s);
            }
            if let Some(k) = cut {
                let line: Vec<(f32, f32)> = k.outline(bw, bh).into_iter().map(|p| (p.0 + x - part.x as f32, p.1 + y - part.y as f32)).collect();
                crate::clip::cut(&mut sheet, &line);
            }
        }
        let alpha = near(opacity.min(1.0) * 255.0) as u32;
        match turn {
            None if ghost => {}
            None => c.draw_image(&sheet, part.x, part.y, alpha),
            Some((m, ox, oy)) => {
                turned(c, &sheet, part, m, (ox, oy), alpha);
                // Where it is pointed at moves too.
                for h in &mut self.hits[first..] {
                    let q = h.rect.offset(-off.0, -off.1);
                    let mut e = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                    for (px, py) in [(q.x, q.y), (q.right(), q.y), (q.x, q.bottom()), (q.right(), q.bottom())] {
                        let (ux, uy) = (px as f32 - ox, py as f32 - oy);
                        let (vx, vy) = (ox + m[0] * ux + m[2] * uy, oy + m[1] * ux + m[3] * uy);
                        e = [e[0].min(vx), e[1].min(vy), e[2].max(vx), e[3].max(vy)];
                    }
                    h.rect = rect(e[0], e[1], e[2] - e[0], e[3] - e[1]).intersect(&clip).offset(off.0, off.1);
                }
            }
        }
    }

    /// Keeps of `sheet` what the mask of `s` covers.
    fn masking(&mut self, sheet: &mut Canvas, s: &Style, r: Rect) {
        let mut mask = Canvas::new_layer_at(sheet.w, sheet.h, sheet.scale());
        let mut look = Style { bg_images: alloc::vec![s.mask.clone()], bg_size: alloc::vec![s.mask_size.clone()], ..Style::default() };
        look.bg_repeat.push((false, false));
        look.bg_pos.push(s.mask_pos.clone());
        if let Img::Url(u) = &s.mask {
            // Until it is there nothing shows, rather than a square.
            if self.pics.size(u).is_none() {
                *sheet = mask;
                return;
            }
        }
        let clip = core::mem::replace(&mut self.clip, Rect::new(0, 0, sheet.w, sheet.h));
        self.images(&mut mask, &look, r);
        self.clip = clip;
        for y in 0..sheet.pixel_height() {
            for x in 0..sheet.pixel_width() {
                let (p, a) = (sheet.pixel(x, y), mask.pixel(x, y) >> 24);
                sheet.set_pixel(x, y, (p & 0xFF_FFFF) | ((p >> 24) * a / 255) << 24);
            }
        }
    }

    /// Paints a box, then what is under, in and over it.
    fn context(&mut self, c: &mut Canvas, id: Id, x: f32, y: f32) {
        if id != 0 {
            self.own(c, id, x, y);
        }
        let b = self.b;
        let layers = &b[id].layers;
        let below = layers.iter().take_while(|i| b[**i].style.z.unwrap_or(0) < 0).count();
        for &i in &layers[..below] {
            self.apart(c, id, i, x, y);
        }
        self.insides(c, id, x, y);
        for &i in &layers[below..] {
            self.apart(c, id, i, x, y);
        }
    }

    /// Paints `i`, which is somewhere in `id`, at its place and inside what
    /// clips it.
    fn apart(&mut self, c: &mut Canvas, id: Id, i: Id, x: f32, y: f32) {
        let b = self.b;
        // The way down to it.
        let mut way = alloc::vec![i];
        let mut at = b[i].parent;
        while at != id && at != 0 {
            way.push(at);
            at = b[at].parent;
        }
        let old = self.clip;
        let mut rounds: Vec<(Rect, [i32; 4])> = Vec::new();
        let (mut px, mut py) = (x, y);
        if b[i].style.pos == Pos::Fixed {
            let a = self.look.area;
            (px, py) = ((a.x - self.off.0) as f32 + b[i].x, (a.y - self.off.1) as f32 + b[i].y);
        } else {
            let mut from = id;
            // The part of the nearest scroller that is seen.
            let mut view = self.look.area.offset(-self.off.0, -self.off.1);
            for &k in way.iter().rev() {
                let f = &b[from];
                if from != 0 && f.clips() {
                    let r = rect(px, py, f.w, f.h);
                    self.clip = self.clip.intersect(&r);
                    let rads = radii(&f.style, r);
                    if rads.iter().any(|v| *v > 2) {
                        rounds.push((r, rads));
                    }
                    if f.scrolls() {
                        view = r;
                    }
                    let (sx, sy) = self.scroll_of(from);
                    px -= sx;
                    py -= sy;
                }
                let (hx, hy) = (px, py);
                px += b[k].x;
                py += b[k].y;
                if b[k].style.pos == Pos::Sticky {
                    let v = (view.x as f32, view.y as f32, view.w as f32, view.h as f32);
                    (px, py) = stuck(&b[from], &b[k], (hx, hy), (px, py), v);
                } else if k != i && b[k].style.moved() {
                    let (_, dx, dy) = b[k].style.transform(b[k].w, b[k].h);
                    px += dx;
                    py += dy;
                }
                from = k;
            }
        }
        let shown = !self.ghost && b[i].style.opacity * b[i].fade >= 0.004 && (b[i].style.visible || !b[i].kids.is_empty() || !b[i].layers.is_empty());
        if shown && way.iter().any(|&k| matches!(b[k].style.pos, Pos::Fixed | Pos::Sticky)) {
            let (r, k) = (b[i].reach, b[i].spill);
            self.stuck.push(rect(px + r[0] - k, py + r[1] - k, r[2] - r[0] + 2.0 * k, r[3] - r[1] + 2.0 * k).offset(self.off.0, self.off.1));
        }
        let moved = b[i].style.moved();
        if !self.clip.is_empty() && (moved || self.seen(i, px, py) || !b[i].layers.is_empty()) {
            self.apply(c);
            self.rounded(c, &rounds, i, px, py);
        }
        self.unclip(c, old);
    }

    /// Paints `i` inside the round corners of what is around it.
    fn rounded(&mut self, c: &mut Canvas, rounds: &[(Rect, [i32; 4])], i: Id, x: f32, y: f32) {
        if let Some(((r, rads), rest)) = rounds.split_first() {
            if self.ghost {
                self.rounded(c, rest, i, x, y);
            } else {
                c.with_round_corners(*r, *rads, |c| self.rounded(c, rest, i, x, y));
            }
        } else if self.b[i].context() {
            self.layer(c, i, x, y);
        } else {
            self.own(c, i, x, y);
            self.insides(c, i, x, y);
        }
    }

    /// The background, the border and the shadows of a box.
    fn own(&mut self, c: &mut Canvas, id: Id, x: f32, y: f32) {
        let b = &self.b[id];
        let s = b.style.clone();
        let r = rect(x, y, b.w, b.h);
        self.spot(id, &s, x, y);
        if !s.visible || s.hidden_clip && s.out_of_flow() {
            return;
        }
        if s.bg_text {
            return;
        }
        let page = b.node.is_some_and(|n| matches!(self.dom.tag(n), "html")) || b.node.is_some_and(|n| self.dom.tag(n) == "body") && !self.b[b.parent].style.bg_images.iter().any(|i| *i != Img::None) && self.b[b.parent].style.bg == CLEAR;
        if self.seen(id, x, y) {
            let check = matches!(b.kind, Kind::Control(Control::Check | Control::Radio | Control::Range | Control::Bar)) && !s.plain;
            if s.behind > 0.5 && !self.ghost {
                let part = r.intersect(&self.clip);
                if !part.is_empty() {
                    let mut under = c.crop(part);
                    softened(&mut under, s.behind);
                    c.with_round_corners(r, radii(&s, r), |c| c.draw_image(&under, part.x, part.y, 255));
                }
            }
            if !check {
                self.surface(c, &s, r, !page);
            }
        }
        let scroll = b.scrolls().then(|| {
            let far = |i: usize, v: f32, own: f32| if s.flow[i] == Flow::Scroll { (v - own).max(0.0) } else { 0.0 };
            (far(0, b.inside.0, b.w), far(1, b.inside.1, b.h))
        });
        self.hit(r, b.node, &s, scroll.filter(|v| v.0 > 0.5 || v.1 > 0.5));
    }

    /// Paints how the box `r` looks, its insides apart.
    fn surface(&mut self, c: &mut Canvas, s: &Style, r: Rect, background: bool) {
        if r.w < 0 || r.h < 0 {
            return;
        }
        let rads = radii(s, r);
        for sh in s.shadows.iter().rev().filter(|_| background) {
            self.shadow(c, s, r, rads, sh);
        }
        let bg = s.shade(s.bg);
        if background && thick(bg) {
            c.fill_round_corners(r, rads, bg);
        }
        if background && s.bg_images.iter().any(|i| *i != Img::None) {
            if rads == [0; 4] {
                self.images(c, s, r);
            } else {
                let clip = self.clip;
                self.clip = clip.intersect(&r);
                c.with_round_corners(r, rads, |c| self.images(c, s, r));
                self.unclip(c, clip);
            }
        }
        for sh in s.shadows.iter().filter(|sh| sh.inset && sh.blur <= 1.0) {
            let color = s.shade(sh.color);
            let (w, x, y) = (near(sh.spread), near(sh.x), near(sh.y));
            if w > 0 {
                c.stroke_round_corners(r, rads, w, color);
            }
            if y != 0 {
                c.fill(Rect::new(r.x, if y > 0 { r.y } else { r.bottom() + y }, r.w, y.abs()), color);
            }
            if x != 0 {
                c.fill(Rect::new(if x > 0 { r.x } else { r.right() + x }, r.y, x.abs(), r.h), color);
            }
        }
        self.border(c, s, r, rads);
        if s.outline_on && s.outline > 0.0 && thick(s.shade(s.outline_color)) {
            let d = near(s.outline_offset + s.outline);
            let grow = |v: i32| if v > 0 { v + d } else { 0 };
            c.stroke_round_corners(r.grow(d), rads.map(grow), near(s.outline).max(1), s.shade(s.outline_color));
        }
    }

    fn shadow(&mut self, c: &mut Canvas, s: &Style, r: Rect, rads: [i32; 4], sh: &crate::style::Shadow) {
        if sh.inset {
            return;
        }
        let color = s.shade(sh.color);
        let k = near(sh.spread);
        let base = r.grow(k).offset(near(sh.x), near(sh.y));
        let round = rads.map(|v| if v > 0 { (v + k).max(0) } else { 0 });
        if !thick(color) || base.is_empty() {
            return;
        }
        if sh.blur < 1.0 {
            if k > 0 && base == r.grow(k) {
                c.stroke_round_corners(base, rads.map(|v| if v > 0 { v + k } else { 0 }), k, color);
            } else {
                // Only what sticks out of the box shows.
                let old = self.clip;
                for part in around(base.union(&r), r) {
                    let was = self.clip_to(c, part);
                    c.fill_round_corners(base, round, color);
                    self.unclip(c, was);
                }
                self.unclip(c, old);
            }
            return;
        }
        // Fading out over the blur, half of it inside the edge.
        let size = near(sh.blur).max(1);
        let scale = c.scale();
        let up = |v: i32| (v * scale) as f32;
        let area = base.grow(size).intersect(&self.clip);
        if area.is_empty() || self.ghost {
            return;
        }
        let (l, t, rr, bb) = (up(base.x), up(base.y), up(base.right()), up(base.bottom()));
        let rad = up(round.iter().copied().max().unwrap_or(0)).min((rr - l).min(bb - t) / 2.0) + up(size) / 2.0;
        let rad = rad.min((rr - l).min(bb - t) / 2.0).max(0.0);
        let half = up(size);
        let inner = Rect::new(r.x * scale, r.y * scale, r.w * scale, r.h * scale);
        let solid = rads.iter().copied().max().unwrap_or(0) * scale;
        let alpha = (color >> 24) as f32;
        for py in area.y * scale..area.bottom() * scale {
            let fy = py as f32 + 0.5;
            let dy = (t + rad - fy).max(fy - (bb - rad)).max(0.0);
            let row = py >= inner.y && py < inner.bottom();
            let deep = row && py >= inner.y + solid && py < inner.bottom() - solid;
            let mut px = area.x * scale;
            while px < area.right() * scale {
                if row && px >= inner.x + if deep { 0 } else { solid } && px < inner.right() - if deep { 0 } else { solid } {
                    px = inner.right() - if deep { 0 } else { solid };
                    continue;
                }
                let fx = px as f32 + 0.5;
                let dx = (l + rad - fx).max(fx - (rr - rad)).max(0.0);
                let d = if dx == 0.0 { dy } else if dy == 0.0 { dx } else { justmath::sqrt((dx * dx + dy * dy) as f64) as f32 } - rad;
                // From all at `-half` to none at `half`, in an S.
                let u = ((half - d) / (2.0 * half)).clamp(0.0, 1.0);
                let a = alpha * u * u * (3.0 - 2.0 * u);
                if a >= 1.0 {
                    c.blend_pixel(px, py, (color & 0xFF_FFFF) | (a as u32) << 24);
                }
                px += 1;
            }
        }
    }

    fn border(&mut self, c: &mut Canvas, s: &Style, r: Rect, rads: [i32; 4]) {
        let w = [0, 1, 2, 3].map(|i| near(s.edge(i)));
        if w == [0; 4] {
            return;
        }
        let color = [0, 1, 2, 3].map(|i| s.shade(s.border_color[i]));
        if r.w <= w[1] + w[3] && r.h <= w[0] + w[2] && w[1] + w[3] > 2 {
            // Nothing but borders: the arrows of old pages.
            let (l, t) = (r.x + w[3], r.y + w[0]);
            let corner = [(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())];
            for i in 0..4 {
                if w[i] > 0 && thick(color[i]) {
                    c.triangle([corner[i], corner[(i + 1) % 4], (l, t)], color[i]);
                }
            }
            return;
        }
        let same = w.iter().all(|x| *x == w[0]) && color.iter().all(|x| *x == color[0]);
        let kind = s.lines_of;
        if kind != [0; 4] && r.w > 0 && r.h > 0 {
            self.border_lines(c, r, rads, w, color, kind, same);
            return;
        }
        if same {
            if thick(color[0]) {
                c.stroke_round_corners(r, rads, w[0], color[0]);
            }
            return;
        }
        let bars = [
            Rect::new(r.x, r.y, r.w, w[0]),
            Rect::new(r.right() - w[1], r.y + w[0], w[1], r.h - w[0] - w[2]),
            Rect::new(r.x, r.bottom() - w[2], r.w, w[2]),
            Rect::new(r.x, r.y + w[0], w[3], r.h - w[0] - w[2]),
        ];
        let draw = |c: &mut Canvas| {
            for i in 0..4 {
                if w[i] == 0 || !thick(color[i]) {
                    continue;
                }
                c.fill(bars[i], color[i]);
            }
        };
        if rads == [0; 4] {
            draw(c);
        } else {
            c.ring(r, rads, w, color);
        }
    }

    /// Borders that are not all plain.
    #[allow(clippy::too_many_arguments)]
    fn border_lines(&self, c: &mut Canvas, r: Rect, rads: [i32; 4], w: [i32; 4], color: [u32; 4], kind: [u8; 4], same: bool) {
        // The light comes from the top left: what is lit, what is not.
        let shade = |c: u32, up: bool| {
            let most = f32::from((c >> 16 & 255).max(c >> 8 & 255).max(c & 255) as u8) / 255.0;
            if most == 0.0 {
                return if up { c | 0x54_5454 } else { c };
            }
            let k = if up { (most + 0.33).min(1.0) / most } else { ((most - 0.33) / most).max(0.0) };
            [16, 8, 0].iter().fold(c & 0xFF00_0000, |o, s| o | (((c >> s & 255) as f32 * k + 0.5) as u32).min(255) << s)
        };
        let inner = |r: Rect, w: [i32; 4]| Rect::new(r.x + w[3], r.y + w[0], r.w - w[1] - w[3], r.h - w[0] - w[2]);
        if kind.iter().all(|k| *k >= 3) {
            // Two lines, one in the other.
            let out = w.map(|w| if kind[0] == 3 { (w + 1) / 3 } else { (w + 1) / 2 });
            let lit = |outside: bool| {
                [0, 1, 2, 3].map(|i| match kind[i] {
                    3 => color[i],
                    k => shade(color[i], (matches!(i, 1 | 2) != (k == 5 || k == 7)) == (outside || k >= 6)),
                })
            };
            let whole = kind.iter().all(|k| *k >= 6) || w.iter().all(|w| *w < 2);
            if whole {
                c.ring(r, rads, w, lit(true));
                return;
            }
            c.ring(r, rads, if kind[0] == 3 && w[0].max(w[1]).max(w[2]).max(w[3]) < 3 { w } else { out }, lit(true));
            let gap = [0, 1, 2, 3].map(|i| if kind[i] == 3 { w[i] - out[i] } else { out[i] });
            let rads = [0, 1, 2, 3].map(|i| (rads[i] - gap[i].max(gap[(i + 3) % 4])).max(0));
            c.ring(inner(r, gap), rads, [0, 1, 2, 3].map(|i| w[i] - gap[i]), lit(false));
            return;
        }
        if same && kind.iter().all(|k| *k == kind[0]) && rads != [0; 4] {
            // Around the corners: the middle of the line, in pieces.
            let (h, t) = (w[0] as f32 / 2.0, w[0] as f32);
            let q = [r.x as f32 + h, r.y as f32 + h, r.right() as f32 - h, r.bottom() as f32 - h];
            let k = rads.map(|v| (v.min(r.w / 2).min(r.h / 2) as f32 - h).max(0.0));
            let mut line: Vec<(f32, f32)> = Vec::new();
            for (i, (x, y)) in [(q[0] + k[0], q[1] + k[0]), (q[2] - k[1], q[1] + k[1]), (q[2] - k[2], q[3] - k[2]), (q[0] + k[3], q[3] - k[3])].into_iter().enumerate() {
                for n in 0..=8 {
                    let a = core::f64::consts::FRAC_PI_2 * (i as f64 + 2.0 + f64::from(n) / 8.0);
                    line.push((x + k[i] * justmath::cos(a) as f32, y + k[i] * justmath::sin(a) as f32));
                }
            }
            line.push(line[0]);
            let far = |a: (f32, f32), b: (f32, f32)| justmath::sqrt(f64::from((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1))) as f32;
            let long: f32 = line.windows(2).map(|p| far(p[0], p[1])).sum();
            let (on, off) = pieces(kind[0], t);
            let n = ((long / (on + off) + 0.5) as i32).max(1);
            let step = long / n as f32;
            // A point on the line, as far as `d` along it.
            let point = |mut d: f32| {
                for p in line.windows(2) {
                    let l = far(p[0], p[1]);
                    if d <= l && l > 0.0 {
                        return (p[0].0 + (p[1].0 - p[0].0) * d / l, p[0].1 + (p[1].1 - p[0].1) * d / l);
                    }
                    d -= l;
                }
                line[0]
            };
            let k = f64::from(c.scale());
            let mut path = svg::Path::new(0.1);
            for i in 0..n {
                let from = i as f32 * step;
                let dots = if kind[0] == 2 { 1 } else { (on / 2.0) as i32 + 1 };
                for j in 0..=dots {
                    let (x, y) = point(from + if kind[0] == 2 { 0.0 } else { on * j as f32 / dots as f32 });
                    let p = ((f64::from(x) - f64::from(r.x)) * k, (f64::from(y) - f64::from(r.y)) * k);
                    if j == 0 { path.move_to(p) } else { path.line_to((p.0 + 0.01, p.1)) }
                }
            }
            let all = svg::stroke(&path, f64::from(t) * k, if kind[0] == 2 { svg::Cap::Round } else { svg::Cap::Butt }, svg::Join::Round);
            let mut own = Canvas::new_at(r.w, r.h, 0, c.scale());
            let (pw, ph) = (own.pixel_width() as usize, own.pixel_height() as usize);
            svg::scan(pw, ph, &all, false, &mut |y, x, cover| {
                for (p, v) in own.px[y * pw + x..].iter_mut().zip(cover) {
                    *p = value::fade(color[0], *v);
                }
            });
            c.draw_image(&own, r.x, r.y, 255);
            return;
        }
        // One side at a time.
        for i in 0..4 {
            if w[i] == 0 || !thick(color[i]) {
                continue;
            }
            let b = match i {
                0 => Rect::new(r.x, r.y, r.w, w[0]),
                1 => Rect::new(r.right() - w[1], r.y, w[1], r.h),
                2 => Rect::new(r.x, r.bottom() - w[2], r.w, w[2]),
                _ => Rect::new(r.x, r.y, w[3], r.h),
            };
            let along = i % 2 == 0;
            match kind[i] {
                1 | 2 => {
                    let long = if along { b.w } else { b.h } as f32;
                    let (on, off) = pieces(kind[i], w[i] as f32);
                    let n = (((long - on) / (on + off) + 0.5) as i32).max(1);
                    for k in 0..=n {
                        let (x0, x1) = ((long - on) * k as f32 / n as f32, on);
                        let d = if along { rect(b.x as f32 + x0, b.y as f32, x1, b.h as f32) } else { rect(b.x as f32, b.y as f32 + x0, b.w as f32, x1) };
                        if kind[i] == 2 && w[i] > 2 {
                            c.fill_round(d, w[i] / 2, color[i]);
                        } else {
                            c.fill(d, color[i]);
                        }
                    }
                }
                3 if w[i] > 2 => {
                    let t = (w[i] + 1) / 3;
                    for at in [0, w[i] - t] {
                        c.fill(if along { Rect::new(b.x, b.y + at, b.w, t) } else { Rect::new(b.x + at, b.y, t, b.h) }, color[i]);
                    }
                }
                _ => c.fill(b, color[i]),
            }
        }
    }

    /// The pictures of a background, the first on top.
    fn images(&mut self, c: &mut Canvas, s: &Style, r: Rect) {
        for (i, img) in s.bg_images.iter().enumerate().rev() {
            if *img == Img::None {
                continue;
            }
            let pick = |n: usize| if n == 0 { 0 } else { i % n };
            let own = if let Img::Url(u) = img { self.pics.size(u) } else { None };
            if own.is_none() && matches!(img, Img::Url(_)) {
                continue;
            }
            let (bw, bh) = (r.w as f32, r.h as f32);
            let ratio = own.map(|(w, h)| w / h.max(0.01));
            let (w, h) = match s.bg_size.get(pick(s.bg_size.len())).unwrap_or(&Fit::Size(Len::Auto, Len::Auto)) {
                f @ (Fit::Cover | Fit::Contain) => match ratio {
                    Some(k) => if (bw / k >= bh) == (*f == Fit::Cover) { (bw, bw / k) } else { (bh * k, bh) },
                    None => (bw, bh),
                },
                Fit::Size(a, b) => match (a.at_opt(Some(bw)), b.at_opt(Some(bh))) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) => (a, ratio.map_or(bh, |k| a / k)),
                    (None, Some(b)) => (ratio.map_or(bw, |k| b * k), b),
                    _ => own.unwrap_or((bw, bh)),
                },
            };
            if w < 0.5 || h < 0.5 {
                continue;
            }
            let zero = (value::ZERO, value::ZERO);
            let pos = s.bg_pos.get(pick(s.bg_pos.len())).unwrap_or(&zero);
            let (px, py) = (pos.0.px(bw - w), pos.1.px(bh - h));
            let (rx, ry) = s.bg_repeat.get(pick(s.bg_repeat.len())).copied().unwrap_or((true, true));
            let old = self.clip_to(c, r);
            let (mut ys, y1) = if ry && h < bh + py.abs() { (py - value::floor(py / h + 1.0) * h, bh) } else { (py, py + 0.1) };
            let mut count = 0;
            while ys < y1 && count < 20_000 {
                let (mut xs, x1) = if rx && w < bw + px.abs() { (px - value::floor(px / w + 1.0) * w, bw) } else { (px, px + 0.1) };
                while xs < x1 && count < 20_000 {
                    count += 1;
                    let to = rect(r.x as f32 + xs, r.y as f32 + ys, w, h);
                    if to.overlaps(&self.clip) {
                        match img {
                            Img::Url(u) => self.picture(c, u, to),
                            g => self.gradient(c, s, g, to),
                        }
                    }
                    xs += w;
                }
                ys += h;
            }
            self.unclip(c, old);
        }
    }

    fn picture(&mut self, c: &mut Canvas, name: &str, to: Rect) {
        if to.is_empty() || !to.overlaps(&self.clip) {
            return;
        }
        let film = name.strip_prefix("film:").and_then(|k| self.pics.film(k.parse().ok()?));
        let img = match film {
            Some(_) if self.ghost => None,
            Some(f) => f.show(to.w, to.h, c.scale()),
            None => self.pics.get(name, to.w, to.h),
        };
        let Some(img) = img else { return };
        if img.w == to.w && img.h == to.h {
            c.draw_image(&img, to.x, to.y, 255);
        } else {
            c.draw_scaled(&img, to, 255);
        }
    }

    fn gradient(&mut self, c: &mut Canvas, s: &Style, g: &Img, r: Rect) {
        let k = c.scale();
        let area = Rect::new(r.x * k, r.y * k, r.w * k, r.h * k).intersect(&c.pixel_clip());
        if area.is_empty() || r.is_empty() {
            return;
        }
        let (w, h) = (r.w as f32, r.h as f32);
        let at = |x: i32, y: i32| ((x as f32 + 0.5) / k as f32 - r.x as f32, (y as f32 + 0.5) / k as f32 - r.y as f32);
        let mut fill = |table: &[u32; 257], t: &dyn Fn(f32, f32) -> f32, again: bool| {
            let solid = table.iter().all(|c| c >> 24 == 255);
            for y in area.y..area.bottom() {
                for x in area.x..area.right() {
                    let (px, py) = at(x, y);
                    let mut v = t(px, py);
                    if again {
                        v -= value::floor(v);
                    }
                    let p = table[(v.clamp(0.0, 1.0) * 256.0) as usize];
                    if solid { c.set_pixel(x, y, p) } else if p >> 24 != 0 { c.blend_pixel(x, y, p) }
                }
            }
        };
        match g {
            Img::Linear(angle, corner, stops, again) => {
                let (dx, dy) = match corner {
                    // Towards a corner: square to the other diagonal.
                    Some((x, y)) => {
                        let n = justmath::sqrt((w * w + h * h) as f64) as f32;
                        (*x as f32 * h / n, *y as f32 * w / n)
                    }
                    None => {
                        let a = (*angle).to_radians() as f64;
                        (justmath::sin(a) as f32, -justmath::cos(a) as f32)
                    }
                };
                let len = (w * dx).abs() + (h * dy).abs();
                let (table, end) = ramp(s, stops, len, *again);
                let len = len.max(0.001) * end;
                let start = -len / 2.0 / end;
                fill(&table, &|x, y| ((x - w / 2.0) * dx + (y - h / 2.0) * dy - start) / len, *again);
            }
            Img::Radial(circle, center, stops, size) => {
                let (cx, cy) = (center.0.px(w), center.1.px(h));
                let (fx, fy) = (cx.max(w - cx).max(0.01), cy.max(h - cy).max(0.01));
                let (rx, ry) = match (size, circle) {
                    (Some(r), _) => (*r, *r),
                    (_, true) => {
                        let d = justmath::sqrt((fx * fx + fy * fy) as f64) as f32;
                        (d, d)
                    }
                    _ => (fx * 1.4142, fy * 1.4142),
                };
                let (table, end) = ramp(s, stops, rx, false);
                let (rx, ry) = (rx.max(0.01) * end, ry.max(0.01) * end);
                fill(&table, &|x, y| {
                    let (a, b) = ((x - cx) / rx, (y - cy) / ry);
                    let q = a * a + b * b;
                    if q >= 1.0 { 1.0 } else { justmath::sqrt(q as f64) as f32 }
                }, false);
            }
            Img::Conic(from, center, stops) => {
                let (cx, cy) = (center.0.px(w), center.1.px(h));
                let (table, _) = ramp(s, stops, 100.0, false);
                let from = from / 360.0;
                fill(&table, &|x, y| {
                    let a = justmath::atan2((x - cx) as f64, (cy - y) as f64) as f32 / core::f32::consts::TAU - from;
                    a - value::floor(a)
                }, false);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------- insides

    fn insides(&mut self, c: &mut Canvas, id: Id, x: f32, y: f32) {
        let all = self.b;
        let b = &all[id];
        let s = b.style.clone();
        if s.hidden_clip && s.out_of_flow() || id != 0 && !self.seen(id, x, y) {
            return;
        }
        if s.bg_text && self.ink.is_none() && s.bg_images.iter().any(|i| *i != Img::None) {
            self.inked(c, id, x, y);
            return;
        }
        if let Some(m) = &b.marker {
            self.marker(c, id, m, x, y);
        }
        let old = self.clip;
        let (mut x, mut y) = (x, y);
        if b.clips() && id != 0 {
            let e = |i: usize| s.edge(i);
            let r = rect(x + e(3), y + e(0), b.w - e(1) - e(3), b.h - e(0) - e(2));
            // Only one way may be cut.
            let r = Rect::new(if s.flow[0] == Flow::Visible { -10_000 } else { r.x }, r.y, if s.flow[0] == Flow::Visible { 30_000 } else { r.w }, r.h);
            let rads = radii(&s, r);
            let round = rads.iter().any(|v| *v > 2) && b.kids.len() + 1 > 0 && s.flow[0] != Flow::Visible;
            self.clip_to(c, r);
            if self.clip.is_empty() {
                self.unclip(c, old);
                return;
            }
            let (sx, sy) = self.scroll_of(id);
            let bars = (x, y);
            x -= sx;
            y -= sy;
            if round && !self.ghost {
                c.with_round_corners(r, rads, |c| self.fill(c, id, x, y));
            } else {
                self.fill(c, id, x, y);
            }
            self.unclip(c, old);
            self.bars(c, id, bars.0, bars.1);
            return;
        }
        self.fill(c, id, x, y);
    }

    /// Thin bars at the edges of what scrolls.
    fn bars(&mut self, c: &mut Canvas, id: Id, x: f32, y: f32) {
        let b = &self.b[id];
        if b.style.no_bars {
            return;
        }
        let (sx, sy) = self.scroll_of(id);
        let ink = 0x6680_8080;
        if b.style.flow[1] == Flow::Scroll && b.inside.1 > b.h + 1.0 && b.h > 30.0 {
            let len = (b.h * b.h / b.inside.1).max(20.0);
            let at = (b.h - len) * (sy / (b.inside.1 - b.h)).clamp(0.0, 1.0);
            c.fill_round(rect(x + b.w - 7.0, y + at + 2.0, 5.0, len - 4.0), 2, ink);
        }
        if b.style.flow[0] == Flow::Scroll && b.inside.0 > b.w + 1.0 && b.w > 30.0 && b.h > 60.0 {
            let len = (b.w * b.w / b.inside.0).max(20.0);
            let at = (b.w - len) * (sx / (b.inside.0 - b.w)).clamp(0.0, 1.0);
            c.fill_round(rect(x + at + 2.0, y + b.h - 7.0, len - 4.0, 5.0), 2, ink);
        }
    }

    fn fill(&mut self, c: &mut Canvas, id: Id, x: f32, y: f32) {
        let all = self.b;
        let b = &all[id];
        match &b.kind {
            Kind::Lines(run) => self.lines(c, id, run, x, y),
            Kind::Picture(name, ..) => self.whole(c, id, name, x, y),
            Kind::Control(k) => self.control(c, id, *k, x, y),
            _ => {
                // Long lists are mostly out of sight.
                let mut floats = Vec::new();
                for &k in &b.kids {
                    let o = &all[k];
                    if o.layered || o.style.out_of_flow() {
                        continue;
                    }
                    if o.style.float != crate::style::Side::None {
                        floats.push(k);
                        continue;
                    }
                    self.child(c, k, x + o.x, y + o.y);
                }
                for k in floats {
                    self.child(c, k, x + all[k].x, y + all[k].y);
                }
            }
        }
    }

    fn child(&mut self, c: &mut Canvas, k: Id, x: f32, y: f32) {
        if self.seen(k, x, y) {
            self.own(c, k, x, y);
            self.insides(c, k, x, y);
        }
    }

    /// Text filled with the background of its box.
    fn inked(&mut self, c: &mut Canvas, id: Id, x: f32, y: f32) {
        let b = &self.b[id];
        let s = b.style.clone();
        let part = rect(x, y, b.w, b.h).grow(2).intersect(&self.clip);
        if part.is_empty() {
            return;
        }
        let k = c.scale();
        let (mut letters, mut paint) = (Canvas::new_layer_at(part.w, part.h, k), Canvas::new_layer_at(part.w, part.h, k));
        let (clip, off) = (self.clip, self.off);
        self.clip = Rect::new(0, 0, part.w, part.h);
        self.off = (off.0 + part.x, off.1 + part.y);
        self.ink = Some(0xFFFF_FFFF);
        self.apply(&mut letters);
        let (dx, dy) = (x - part.x as f32, y - part.y as f32);
        self.insides(&mut letters, id, dx, dy);
        self.ink = None;
        self.images(&mut paint, &s, rect(dx, dy, b.w, b.h));
        self.clip = clip;
        self.off = off;
        self.apply(c);
        for py in 0..letters.pixel_height() {
            for px in 0..letters.pixel_width() {
                let a = letters.pixel(px, py) >> 24;
                if a > 0 {
                    let p = paint.pixel(px, py);
                    c.blend_pixel(px + part.x * k, py + part.y * k, (p & 0xFF_FFFF) | ((p >> 24) * a / 255) << 24);
                }
            }
        }
    }

    fn marker(&mut self, c: &mut Canvas, id: Id, m: &str, x: f32, y: f32) {
        let b = &self.b[id];
        let s = b.style.clone();
        if !s.visible {
            return;
        }
        let f = self.meter.face(&s);
        let base = self.first_line(id).unwrap_or(b.edge[0] + f.ascent);
        if s.family != Family::Icons {
            let w = self.meter.width(&f, &s, m);
            self.word(c, &s, &f, m, x - w - if m.len() > 3 || m.ends_with('.') { 5.0 } else { 9.0 }, y + base, s.color);
        }
    }

    fn first_line(&self, id: Id) -> Option<f32> {
        let b = &self.b[id];
        if let Kind::Lines(r) = &b.kind {
            return r.lines.first().map(|l| l.y + l.base);
        }
        b.kids.iter().filter(|k| !self.b[**k].style.out_of_flow()).find_map(|k| self.first_line(*k).map(|v| v + self.b[*k].y))
    }

    fn lines(&mut self, c: &mut Canvas, id: Id, run: &Run, x: f32, y: f32) {
        let all = self.b;
        if let Some(t) = &mut self.texts {
            t.push((id, x, y));
        }
        for l in &run.lines {
            let top = y + l.y;
            // Letters may stick out of their line a little.
            if top - l.h > self.clip.bottom() as f32 || top + 2.0 * l.h.max(1.0) < self.clip.y as f32 {
                let far = l.frags.iter().any(|f| matches!(f.what, What::Atom(k) if self.seen(k, x + all[k].x, y + all[k].y)));
                if !far {
                    continue;
                }
            }
            for sb in &l.boxes {
                let span = &run.spans[sb.span as usize];
                let s = span.style.clone();
                let r = rect(x + sb.x, top + sb.y, sb.w, sb.h);
                let plain = s.bg == CLEAR && s.bg_images.is_empty() && s.border_on == [false; 4] && s.shadows.is_empty() && !s.outline_on;
                if !plain && s.visible && self.ink.is_none() {
                    if sb.first && sb.last {
                        self.surface(c, &s, r, true);
                    } else {
                        // Cut where the line ends: no border there.
                        let mut s = (*s).clone();
                        if !sb.first {
                            s.border_on[3] = false;
                            (s.radius[0], s.radius[3]) = (value::ZERO, value::ZERO);
                        }
                        if !sb.last {
                            s.border_on[1] = false;
                            (s.radius[1], s.radius[2]) = (value::ZERO, value::ZERO);
                        }
                        self.surface(c, &s, r, true);
                    }
                }
                self.hit(r, span.node, &s, None);
            }
            for f in &l.frags {
                match f.what {
                    What::Atom(k) => {
                        if !all[k].layered {
                            self.child(c, k, x + all[k].x, y + all[k].y);
                        }
                    }
                    What::Text(from, to) => {
                        let s = &run.spans[f.span as usize].style;
                        if !s.visible {
                            continue;
                        }
                        let face = self.meter.face(s);
                        let text = &run.text[from as usize..to as usize];
                        let base = top + f.base;
                        let color = self.ink.unwrap_or(s.color);
                        if self.look.chosen.is_some() || !self.needle.is_empty() {
                            self.mark(c, id, s, &face, text, (x + f.x, top, l.h));
                        }
                        if let Some(sh) = s.text_shadow.filter(|sh| sh.blur < 4.0 && self.ink.is_none()) {
                            self.word(c, s, &face, text, x + f.x + sh.x, base + sh.y, value::fade(s.shade(sh.color), 0.6));
                        }
                        self.word(c, s, &face, text, x + f.x, base, color);
                        if f.dots {
                            self.word(c, s, &face, "…", x + f.x + f.w, base, color);
                        }
                        if s.lines != 0 && thick(color) {
                            let line = value::settle(s.line_color, color);
                            let h = near(s.size / 16.0).max(1);
                            let mut bar = |dy: f32| c.fill(Rect::new(near(x + f.x), near(base + dy), near(x + f.x + f.w) - near(x + f.x), h), line);
                            if s.lines & 1 != 0 {
                                bar(s.size * 0.1 + 1.0);
                            }
                            if s.lines & 2 != 0 {
                                bar(-s.size * 0.9);
                            }
                            if s.lines & 4 != 0 {
                                bar(-s.size * 0.3);
                            }
                        }
                    }
                }
            }
        }
        // Floats among the text.
        for i in &run.items {
            if let crate::inline::Item::Float(k) = i {
                if !all[*k].layered {
                    self.child(c, *k, x + all[*k].x, y + all[*k].y);
                }
            }
        }
        let _ = id;
    }

    /// Colors what is chosen, or found, of a piece of text at `at` (its line
    /// is as tall as the third number).
    fn mark(&mut self, c: &mut Canvas, id: Id, s: &Style, f: &Face, text: &str, at: (f32, f32, f32)) {
        let (x, y, h) = at;
        let mut lay = |p: &Self, from: usize, to: usize, color: u32| {
            if from < to && !p.ghost {
                let a = x + p.meter.width(f, s, &text[..from]);
                c.fill(rect(a, y, p.meter.width(f, s, &text[from..to]), h), color);
            }
        };
        // Where it is in the page.
        let (area, scroll) = (self.look.area, self.look.scroll);
        let (px, py) = (x + (self.off.0 - area.x) as f32 + scroll.0, y + (self.off.1 - area.y) as f32 + scroll.1);
        if !self.needle.is_empty() {
            let low = text.to_lowercase();
            if low.len() == text.len() {
                for (i, w) in low.match_indices(self.needle) {
                    lay(self, i, i + w.len(), 0xFFFF_E066);
                    if let Some(all) = &mut self.found {
                        all.push(py);
                    }
                }
            }
        }
        let Some([ax, ay, bx, by]) = self.look.chosen else { return };
        // The byte of the text a point is at: before or after the line, all.
        let place = |qx: f32, qy: f32| {
            if qy < py {
                return 0;
            }
            if qy >= py + h {
                return text.len();
            }
            let mut w = px;
            for (i, ch) in text.char_indices() {
                let one = self.meter.letter(f, ch) + s.letter;
                if qx < w + one / 2.0 {
                    return i;
                }
                w += one;
            }
            text.len()
        };
        let (a, b) = (place(ax, ay), place(bx, by));
        let (from, to) = (a.min(b), a.max(b));
        if from == to {
            return;
        }
        lay(self, from, to, 0x6633_99FF);
        if let Some(out) = &mut self.copy {
            if !out.is_empty() && self.copied != (id, py) {
                let line = (self.copied.1 - py).abs() < 2.0;
                out.push(if self.copied.0 == id || line { ' ' } else { '\n' });
            }
            out.push_str(&text[from..to]);
            self.copied = (id, py);
        }
    }

    /// Draws `text` with its baseline at `y`.
    #[allow(clippy::too_many_arguments)]
    fn word(&mut self, c: &mut Canvas, s: &Style, f: &Face, text: &str, x: f32, y: f32, color: u32) {
        if !self.ghost && thick(color) {
            self.meter.draw(c, s, f, text, (x, y), color);
        }
    }

    /// A picture, or something else shown whole.
    fn whole(&mut self, c: &mut Canvas, id: Id, name: &str, x: f32, y: f32) {
        let b = &self.b[id];
        let s = b.style.clone();
        if !s.visible {
            return;
        }
        let e = b.edge;
        let r = rect(x + e[3], y + e[0], b.w - e[1] - e[3], b.h - e[0] - e[2]);
        let tag = b.node.map_or("", |n| self.dom.tag(n));
        if r.is_empty() || !r.overlaps(&self.clip) {
            return;
        }
        let old = self.clip_to(c, r);
        let film = b.node.and_then(|n| self.pics.film(self.dom.node(n).key));
        let controls = matches!(tag, "video" | "audio") && b.node.is_some_and(|n| self.dom.has(n, "controls"));
        let size = if name.is_empty() { None } else { self.pics.size(name) };
        if tag == "video" && size.is_none() && controls {
            c.fill(r, 0xFF10_1014);
        }
        if let Some((w, h)) = size.or(if name.starts_with("svg:") { Some((r.w as f32, r.h as f32)) } else { None }) {
            let (bw, bh) = (r.w as f32, r.h as f32);
            let ratio = w / h.max(0.01);
            let (dw, dh) = if s.cover {
                if bw / ratio >= bh { (bw, bw / ratio) } else { (bh * ratio, bh) }
            } else {
                match s.fit {
                    Align::Center => if bw / ratio <= bh { (bw, bw / ratio) } else { (bh * ratio, bh) },
                    Align::Start => (w, h),
                    _ => (bw, bh),
                }
            };
            let to = rect(r.x as f32 + s.object_pos.0.px(bw - dw), r.y as f32 + s.object_pos.1.px(bh - dh), dw, dh);
            let rads = radii(&s, r);
            if rads == [0; 4] {
                self.picture(c, name, to);
            } else {
                c.with_round_corners(r, rads, |c| self.picture(c, name, to));
            }
        } else if tag == "img" && r.h > 12 {
            // What it shows, in words.
            if let Some(alt) = b.node.and_then(|n| self.dom.get(n, "alt")).filter(|a| !a.is_empty()) {
                let f = self.meter.face(&s);
                self.word(c, &s, &f, alt, r.x as f32 + 2.0, r.y as f32 + f.ascent, value::fade(s.color, 0.7));
            }
        }
        match tag {
            "video" | "audio" if controls => {
                let state = film.map(|f| f.state()).unwrap_or_default();
                if let Some(fonts) = self.meter.fonts.filter(|_| !state.bare) {
                    crate::player::draw(c, fonts, r, tag == "audio", state);
                }
            }
            "iframe" if film.is_some() => {}
            "iframe" | "embed" | "object" => {
                c.fill(r, 0xFFF6_F6F8);
                let link = b.node.and_then(|n| self.dom.get(n, "title").filter(|t| !t.is_empty()).or(self.dom.get(n, "src"))).unwrap_or("");
                if r.h > 30 && !link.is_empty() {
                    let f = self.meter.face(&s);
                    let text = format!("▸ {link}");
                    self.word(c, &s, &f, &text, r.x as f32 + 10.0, r.y as f32 + 10.0 + f.ascent, 0xFF55_5B66);
                }
            }
            _ => {}
        }
        self.unclip(c, old);
        let _ = self.base;
    }

    fn control(&mut self, c: &mut Canvas, id: Id, k: Control, x: f32, y: f32) {
        let b = &self.b[id];
        let s = b.style.clone();
        let Some(n) = b.node.filter(|_| s.visible) else { return };
        let e = b.edge;
        let r = rect(x, y, b.w, b.h);
        let d = self.dom;
        let accent = s.accent.filter(|c| thick(*c)).unwrap_or(0xFF00_67D0);
        let off = d.has(n, "disabled");
        let f = self.meter.face(&s);
        match k {
            Control::Field | Control::Area => {
                let (iw, ih) = (b.w - e[1] - e[3], b.h - e[0] - e[2]);
                let text = field_text(d, n);
                let focused = d.focus == Some(n);
                let line = crate::text::line_height(&s, &f).max(1.0);
                let old = self.clip_to(c, rect(x + e[3] - 1.0, y + e[0], iw + 2.0, ih));
                let area = k == Control::Area;
                let (sx, sy) = self.scrolls.get(&d.node(n).key).copied().unwrap_or((0.0, 0.0));
                let left = x + e[3] - sx;
                let top = if area { y + e[0] - sy } else { y + (b.h - line) / 2.0 + (e[0] - e[2]) / 2.0 };
                let base = (line - f.ascent - f.descent) / 2.0 + f.ascent;
                if text.is_empty() {
                    if let Some(p) = d.get(n, "placeholder") {
                        let tone = d.node(n).looks.as_ref().and_then(|l| l.placeholder).unwrap_or(0xFF75_7575);
                        self.word(c, &s, &f, p, left, top + base, tone);
                    }
                }
                let shown = hidden(d, n, &text);
                let kind = d.get(n, "type").unwrap_or("");
                if kind == "color" {
                    c.fill(rect(x + e[3], y + e[0], iw, ih), value::color(&text).unwrap_or(0xFF00_0000));
                    self.unclip(c, old);
                    return;
                }
                let lines = field_lines(self.meter, &f, &s, &shown, if area { iw } else { f32::INFINITY });
                let chars: Vec<char> = shown.chars().collect();
                let part = |a: usize, b: usize| chars[a.min(chars.len())..b.min(chars.len())].iter().collect::<String>();
                let center = match s.text_align {
                    Align::Center if !area => ((iw - self.meter.width(&f, &s, &shown)) / 2.0).max(0.0),
                    Align::End if !area => (iw - self.meter.width(&f, &s, &shown)).max(0.0),
                    _ => 0.0,
                };
                for (i, (from, to)) in lines.iter().enumerate() {
                    let ly = top + i as f32 * line;
                    if let Some((at, start)) = self.look.caret.filter(|_| focused) {
                        let (a, z) = (at.min(start).max(*from), at.max(start).min(*to));
                        if a < z {
                            let x0 = left + center + self.meter.width(&f, &s, &part(*from, a));
                            let w = self.meter.width(&f, &s, &part(a, z));
                            c.fill(rect(x0, ly, w, line), 0x6633_99FF);
                        }
                        let last = i + 1 == lines.len() || lines[i + 1].0 > at;
                        if at >= *from && at <= *to && last {
                            let x0 = left + center + self.meter.width(&f, &s, &part(*from, at));
                            c.fill(Rect::new(near(x0), near(ly + base - f.ascent), 1, near(f.ascent + f.descent)), s.color);
                        }
                    }
                    self.word(c, &s, &f, &part(*from, *to), left + center, ly + base, if off { value::fade(s.color, 0.5) } else { s.color });
                }
                self.unclip(c, old);
            }
            Control::Select => {
                let mut text = None;
                let mut first = None;
                d.gather(n, &mut |d, k| {
                    if d.tag(k) == "option" {
                        let t = || d.get(k, "label").map_or_else(|| d.text(k), String::from);
                        if first.is_none() {
                            first = Some(t());
                        }
                        if d.has(k, "selected") {
                            text = Some(t());
                        }
                    }
                });
                let text = text.or(first).unwrap_or_default();
                let old = self.clip_to(c, Rect::new(r.x, r.y, r.w - if s.plain { 0 } else { 18 }, r.h));
                let words: Vec<&str> = text.split_whitespace().collect();
                self.word(c, &s, &f, &words.join(" "), x + e[3], y + (b.h - f.ascent - f.descent) / 2.0 + f.ascent, s.color);
                self.unclip(c, old);
                if !s.plain {
                    let (cx, cy) = (r.right() - 11, r.y + r.h / 2);
                    c.line(cx - 4, cy - 2, cx, cy + 2, 1, s.color);
                    c.line(cx, cy + 2, cx + 4, cy - 2, 1, s.color);
                }
            }
            Control::Check | Control::Radio if !s.plain => {
                let on = d.has(n, "checked");
                let rad = if k == Control::Radio { r.w.min(r.h) / 2 } else { 3 };
                c.fill_round(r, rad, if on { if off { 0xFFB0_B4BA } else { accent } } else { 0xFFFF_FFFF });
                if !on {
                    c.stroke_round(r, rad, 1, 0xFF76_7680);
                } else if k == Control::Radio {
                    c.fill_circle(r.x + r.w / 2, r.y + r.h / 2, (r.w / 5).max(2), 0xFFFF_FFFF);
                } else {
                    let p = |a: i32, b: i32| (r.x + r.w * a / 13, r.y + r.h * b / 13);
                    let (q, m, z) = (p(3, 6), p(5, 9), p(10, 4));
                    c.line(q.0, q.1, m.0, m.1, 2, 0xFFFF_FFFF);
                    c.line(m.0, m.1, z.0, z.1, 2, 0xFFFF_FFFF);
                }
            }
            Control::Range | Control::Bar => {
                let num = |a: &str, v: f32| d.get(n, a).and_then(value::num).unwrap_or(v);
                let least = num("min", 0.0);
                let most = num("max", if k == Control::Range { 100.0 } else { 1.0 });
                let v = num("value", if k == Control::Range { (least + most) / 2.0 } else { 0.0 });
                let t = if most > least { ((v - least) / (most - least)).clamp(0.0, 1.0) } else { 0.0 };
                let bar = if k == Control::Range { Rect::new(r.x, r.y + r.h / 2 - 2, r.w, 4) } else { r };
                c.fill_round(bar, bar.h / 2, 0xFFE0_E2E6);
                c.fill_round(Rect::new(bar.x, bar.y, near(bar.w as f32 * t), bar.h), bar.h / 2, accent);
                if k == Control::Range {
                    c.fill_circle(r.x + 7 + near((r.w - 14) as f32 * t), r.y + r.h / 2, 7, accent);
                }
            }
            _ => {}
        }
        let _ = off;
    }
}

/// Blurs `c`, a large blur on a small copy: nobody can tell.
fn softened(c: &mut Canvas, by: f32) {
    let k = if by > 24.0 { 8 } else if by > 8.0 { 4 } else { 1 };
    if k == 1 || c.w < 8 * k || c.h < 8 * k {
        c.blur(near(by).max(1));
        return;
    }
    let (w, h) = (c.w, c.h);
    let mut small = c.scaled(w.div_euclid(k), h.div_euclid(k));
    small.blur(near(by / k as f32).max(1));
    *c = small.scaled(w, h);
}

fn filtered(c: &mut Canvas, f: Fx, s: &Style) {
    // Each color out of the three it was made of.
    let mut mix = [[1.0f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let (mut plus, mut keep) = (0.0, 1.0);
    match f {
        Fx::Blur(r) => {
            if r >= 0.5 {
                softened(c, r);
            }
            return;
        }
        Fx::Shadow(sh) => {
            let mut under = Canvas::new_layer_at(c.w, c.h, c.scale());
            under.draw_tinted(c, near(sh.x), near(sh.y), s.shade(sh.color));
            if sh.blur >= 1.0 {
                softened(&mut under, sh.blur);
            }
            under.draw_image(c, 0, 0, 255);
            *c = under;
            return;
        }
        Fx::Bright(n) => (0..3).for_each(|i| mix[i][i] = n),
        Fx::Contrast(n) => {
            (0..3).for_each(|i| mix[i][i] = n);
            plus = 127.5 * (1.0 - n);
        }
        Fx::Invert(n) => {
            (0..3).for_each(|i| mix[i][i] = 1.0 - 2.0 * n);
            plus = 255.0 * n;
        }
        Fx::Opacity(n) => keep = n,
        Fx::Saturate(n) => {
            let g = [0.213, 0.715, 0.072];
            (0..9).for_each(|k| mix[k / 3][k % 3] = g[k % 3] * (1.0 - n) + if k / 3 == k % 3 { n } else { 0.0 });
        }
        Fx::Sepia(n) => {
            let g = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]];
            (0..9).for_each(|k| mix[k / 3][k % 3] = g[k / 3][k % 3] * n + if k / 3 == k % 3 { 1.0 - n } else { 0.0 });
        }
        Fx::Hue(d) => {
            let a = d.to_radians() as f64;
            let (si, co) = (justmath::sin(a) as f32, justmath::cos(a) as f32);
            let g = [0.213, 0.715, 0.072];
            let t = [[-0.213, -0.715, 0.928], [0.143, 0.140, -0.283], [-0.787, 0.715, 0.072]];
            (0..9).for_each(|k| {
                let one = if k / 3 == k % 3 { 1.0 } else { 0.0 };
                mix[k / 3][k % 3] = g[k % 3] + (one - g[k % 3]) * co + t[k / 3][k % 3] * si;
            });
        }
    }
    for y in 0..c.pixel_height() {
        for x in 0..c.pixel_width() {
            let p = c.pixel(x, y);
            if p >> 24 == 0 {
                continue;
            }
            let v = [(p >> 16 & 255) as f32, (p >> 8 & 255) as f32, (p & 255) as f32];
            let o = mix.map(|m| (m[0] * v[0] + m[1] * v[1] + m[2] * v[2] + plus).clamp(0.0, 255.0) as u32);
            c.set_pixel(x, y, (((p >> 24) as f32 * keep) as u32) << 24 | o[0] << 16 | o[1] << 8 | o[2]);
        }
    }
}

/// The parts of `all` outside `hole`.
fn around(all: Rect, hole: Rect) -> [Rect; 4] {
    [
        Rect::new(all.x, all.y, all.w, hole.y - all.y),
        Rect::new(all.x, hole.bottom(), all.w, all.bottom() - hole.bottom()),
        Rect::new(all.x, hole.y, hole.x - all.x, hole.h),
        Rect::new(hole.right(), hole.y, all.right() - hole.right(), hole.h),
    ]
}

fn radii(s: &Style, r: Rect) -> [i32; 4] {
    let least = r.w.min(r.h) as f32;
    [0, 1, 2, 3].map(|i| near(s.radius[i].px(least).clamp(0.0, least.max(0.0) / 2.0)))
}

/// The colors of a gradient, evenly from its start to its end, and where the
/// end is (past 1 for a gradient that stops short when it repeats).
fn ramp(s: &Style, stops: &[Stop], len: f32, again: bool) -> ([u32; 257], f32) {
    let mut out = [0; 257];
    if stops.is_empty() {
        return (out, 1.0);
    }
    let len = len.max(0.001);
    let n = stops.len();
    let mut at: Vec<Option<f32>> = stops.iter().map(|p| p.1.as_ref().map(|l| l.px(len) / len)).collect();
    if at[0].is_none() {
        at[0] = Some(0.0);
    }
    if at[n - 1].is_none() {
        at[n - 1] = Some(1.0);
    }
    let mut i = 0;
    while i < n {
        if at[i].is_none() {
            let j = (i..n).find(|j| at[*j].is_some()).unwrap_or(n - 1);
            let (a, b) = (at[i - 1].unwrap_or(0.0), at[j].unwrap_or(1.0));
            for k in i..j {
                at[k] = Some(a + (b - a) * (k + 1 - i) as f32 / (j + 1 - i) as f32);
            }
            i = j;
        }
        i += 1;
    }
    let mut low = f32::MIN;
    let at: Vec<f32> = at.into_iter().map(|v| { low = low.max(v.unwrap_or(0.0)); low }).collect();
    let end = if again { at[n - 1].max(0.0001) } else { at[n - 1].max(1.0) };
    let mut j = 0;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / 256.0 * end;
        while j + 1 < n && at[j + 1] <= t {
            j += 1;
        }
        let a = s.shade(stops[j].0);
        *o = if t <= at[j] || j + 1 == n {
            a
        } else {
            let b = s.shade(stops[j + 1].0);
            let k = ((t - at[j]) / (at[j + 1] - at[j]).max(0.00001)).clamp(0.0, 1.0);
            between(a, b, k)
        };
    }
    (out, end)
}

/// Between two colors, each counting as much as it covers.
fn between(a: u32, b: u32, k: f32) -> u32 {
    let (aa, ba) = ((a >> 24) as f32 * (1.0 - k), (b >> 24) as f32 * k);
    let sum = aa + ba;
    if sum <= 0.0 {
        return 0;
    }
    let part = |i: u32| (((a >> i & 255) as f32 * aa + (b >> i & 255) as f32 * ba) / sum + 0.5) as u32;
    ((sum + 0.5) as u32) << 24 | part(16) << 16 | part(8) << 8 | part(0)
}

/// Draws a sheet through a matrix about a point.
fn turned(c: &mut Canvas, sheet: &Canvas, at: Rect, m: [f32; 4], about: (f32, f32), alpha: u32) {
    let k = c.scale() as f32;
    let det = m[0] * m[3] - m[1] * m[2];
    let inv = [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det];
    let mut e = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (px, py) in [(at.x, at.y), (at.right(), at.y), (at.x, at.bottom()), (at.right(), at.bottom())] {
        let (ux, uy) = (px as f32 - about.0, py as f32 - about.1);
        let (vx, vy) = (about.0 + m[0] * ux + m[2] * uy, about.1 + m[1] * ux + m[3] * uy);
        e = [e[0].min(vx), e[1].min(vy), e[2].max(vx), e[3].max(vy)];
    }
    let big = |v: f32| (v * k).clamp(-30_000.0, 30_000.0) as i32;
    let area = Rect::new(big(e[0]) - 1, big(e[1]) - 1, big(e[2]) - big(e[0]) + 3, big(e[3]) - big(e[1]) + 3).intersect(&c.pixel_clip());
    let (w, h) = (sheet.pixel_width(), sheet.pixel_height());
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let (ux, uy) = ((x as f32 + 0.5) / k - about.0, (y as f32 + 0.5) / k - about.1);
            let sx = (about.0 + inv[0] * ux + inv[2] * uy - at.x as f32) * k - 0.5;
            let sy = (about.1 + inv[1] * ux + inv[3] * uy - at.y as f32) * k - 0.5;
            if sx < -1.0 || sy < -1.0 || sx > w as f32 || sy > h as f32 {
                continue;
            }
            // From the four nearest.
            let (x0, y0) = (value::floor(sx), value::floor(sy));
            let (fx, fy) = (sx - x0, sy - y0);
            let (x0, y0) = (x0 as i32, y0 as i32);
            let get = |dx: i32, dy: i32| {
                let (px, py) = (x0 + dx, y0 + dy);
                if px < 0 || py < 0 || px >= w || py >= h { 0 } else { sheet.pixel(px, py) }
            };
            let top = between(get(0, 0), get(1, 0), fx);
            let low = between(get(0, 1), get(1, 1), fx);
            let p = between(top, low, fy);
            let a = (p >> 24) * alpha / 255;
            if a > 0 {
                c.blend_pixel(x, y, (p & 0xFF_FFFF) | a << 24);
            }
        }
    }
}

impl Page {
    /// The boxes of the page, one a line: for whoever looks for a mistake.
    pub fn outline(&self) -> String {
        let mut out = String::new();
        let mut todo = alloc::vec![(0, 0)];
        while let Some((id, deep)) = todo.pop() {
            let Some(b) = self.boxes.all.get(id) else { continue };
            let tag = b.node.map_or(String::new(), |n| format!("{}.{} ", self.dom.tag(n), self.dom.get(n, "class").unwrap_or("")));
            let kind = match &b.kind {
                Kind::Lines(r) => format!("lines {:?}", r.text.chars().take(30).collect::<String>()),
                Kind::Picture(n, ..) => format!("picture {:?}", n.chars().take(30).collect::<String>()),
                Kind::Control(c) => format!("{c:?}"),
                Kind::Block => String::from("block"),
                Kind::Flex => String::from("flex"),
                Kind::Grid => String::from("grid"),
                Kind::Table => String::from("table"),
            };
            out.push_str(&format!("{:deep$}{tag}{kind} {} {} {} {} {:?}{}\n", "", b.x, b.y, b.w, b.h, b.style.pos, if b.layered { " layered" } else { "" }));
            for k in held(&self.boxes.all, id).into_iter().rev() {
                todo.push((k, deep + 1));
            }
        }
        out
    }
}
