//! Places in the text of a page: where a click falls, and where on the
//! screen a caret, or what is chosen, is to be painted.

use crate::inline::{Line, Run, What};
use crate::layout::{Id, Kind};
use crate::Pictures;
use crate::paint::Look;
use crate::style::Space;
use crate::{NodeId, Page};
use alloc::vec::Vec;
use justgfx::{Canvas, Rect};

/// A place in the text, as the page's scripts count: in the child `ix` of
/// the element with the number `parent`, `at` letters (of UTF-16) in. With
/// no child (-1), in an empty element; for a `br`, before it (0) or after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    pub parent: u32,
    pub ix: i32,
    pub at: u32,
}

/// One of the places in a run of text.
struct Stop {
    node: NodeId,
    at: u32,
    /// Where it is in the text as it is shown, and after how many ended lines.
    pos: u32,
    line: u32,
}

/// Every place a caret may be at in `run`.
fn stops(page: &Page, run: &Run) -> Vec<Stop> {
    let mut out = Vec::new();
    let mut line = 0;
    for &(from, node) in &run.marks {
        let n = page.dom.node(node);
        if n.tag != 0 {
            out.push(Stop { node, at: 0, pos: from, line });
            line += 1;
            out.push(Stop { node, at: 1, pos: from, line });
            continue;
        }
        let (mut pos, mut at) = (from as usize, 0);
        let style = page.dom.parent(node).and_then(|p| page.dom.node(p).looks.as_ref()).map(|l| l.own.space);
        let lines = matches!(style, Some(Space::Pre | Space::PreWrap | Space::PreLine));
        for c in n.text.chars() {
            out.push(Stop { node, at, pos: pos as u32, line });
            at += c.len_utf16() as u32;
            let next = run.text[pos.min(run.text.len())..].chars().next();
            match c {
                '\n' if lines => line += 1,
                ' ' | '\t' | '\n' | '\r' | '\u{c}' => pos += (next == Some(' ')) as usize,
                '\u{AD}' | '\u{200B}' => {}
                _ => pos += next.map_or(0, char::len_utf8),
            }
        }
        out.push(Stop { node, at, pos: pos as u32, line });
    }
    out
}

/// The text a line holds, from and to.
fn reach(l: &Line) -> Option<(u32, u32)> {
    let mut all = l.frags.iter().filter_map(|f| if let What::Text(a, b) = f.what { Some((a, b)) } else { None });
    let first = all.next()?;
    Some((first.0, all.last().unwrap_or(first).1))
}

impl Page {
    /// Where the texts in sight are.
    fn texts(&self, pics: &dyn Pictures, look: Look) -> (Vec<(Id, f32, f32)>, Vec<crate::Hit>) {
        let mut p = self.painter(pics, look);
        p.ghost = true;
        p.texts = Some(Vec::new());
        if !p.b.is_empty() {
            p.window(&mut Canvas::new(1, 1, 0));
        }
        (p.texts.unwrap_or_default(), p.hits)
    }

    /// The element around that can be written in.
    pub fn writable(&self, n: NodeId) -> Option<NodeId> {
        let mut at = Some(n);
        let mut host = None;
        while let Some(x) = at {
            match self.dom.get(x, "contenteditable") {
                Some(v) if v.eq_ignore_ascii_case("false") => return host,
                Some(_) => host = Some(x),
                None => {}
            }
            at = self.dom.parent(x);
        }
        host
    }

    fn within(&self, n: NodeId, host: NodeId) -> bool {
        let mut at = Some(n);
        while let Some(x) = at {
            if x == host {
                return true;
            }
            at = self.dom.parent(x);
        }
        false
    }

    /// The place in the text nearest to a point of the view.
    pub fn spot(&self, pics: &dyn Pictures, look: Look, host: Option<NodeId>, x: f32, y: f32) -> Option<Spot> {
        let (texts, hits) = self.texts(pics, look);
        let mut best: Option<((f32, f32), Id, Option<u32>, u32)> = None;
        for &(id, bx, by) in &texts {
            let Kind::Lines(run) = &self.boxes.all[id].kind else { continue };
            if run.marks.is_empty() || host.is_some_and(|h| !run.marks.iter().any(|m| self.within(m.1, h))) {
                continue;
            }
            let mut ended = 0;
            for l in &run.lines {
                let top = by + l.y;
                let dy = (top - y).max(y - top - l.h).max(0.0);
                let line = ended;
                ended += l.forced as u32;
                let mut at = None;
                let mut near = f32::INFINITY;
                let mut left = f32::INFINITY;
                for f in &l.frags {
                    let What::Text(from, to) = f.what else { continue };
                    let s = &run.spans[f.span as usize].style;
                    let face = self.meter.face(s);
                    let mut w = bx + f.x;
                    left = left.min(w);
                    let mut see = |pos: usize, w: f32| {
                        if (w - x).abs() < near {
                            (near, at) = ((w - x).abs(), Some(pos as u32));
                        }
                    };
                    for (i, ch) in run.text[from as usize..to as usize].char_indices() {
                        see(from as usize + i, w);
                        w += self.meter.letter(&face, ch) + s.letter;
                    }
                    see(to as usize, w);
                }
                let b = &self.boxes.all[id];
                let dx = (bx - x).max(x - bx - b.w).max(0.0);
                if best.as_ref().is_none_or(|b| (dy, dx) < b.0) {
                    best = Some(((dy, dx), id, at, line));
                }
            }
        }
        let far = best.as_ref().is_none_or(|b| b.0.0 > 0.0);
        if let Some(h) = host.filter(|_| far) {
            // An empty element there is nearer than any text.
            let hit = hits.iter().rev().find(|t| t.rect.contains(x as i32, y as i32)).map_or(h, |t| t.node);
            let hit = if self.within(hit, h) { hit } else { h };
            let empty = self.dom.node(hit).kids.is_empty() && !matches!(self.dom.tag(hit), "img" | "br" | "hr" | "video");
            if empty || best.is_none() {
                return Some(Spot { parent: self.dom.node(hit).key, ix: -1, at: 0 });
            }
        }
        let (_, id, pos, line) = best?;
        let Kind::Lines(run) = &self.boxes.all[id].kind else { return None };
        let all = stops(self, run);
        let on = |s: &&Stop| s.line == line && host.is_none_or(|h| self.within(s.node, h));
        let s = match pos {
            Some(p) => all.iter().filter(on).min_by_key(|s| s.pos.abs_diff(p)),
            None => all.iter().find(on),
        }?;
        let n = self.dom.node(s.node);
        Some(Spot { parent: self.dom.node(n.parent?).key, ix: n.at as i32, at: s.at })
    }

    /// The rectangles of what is between two places; a thin one for a caret,
    /// when they are the same.
    pub fn marked(&self, pics: &dyn Pictures, look: Look, a: Spot, b: Spot) -> Vec<Rect> {
        let mut out = Vec::new();
        let (texts, hits) = self.texts(pics, look);
        let node = |s: Spot| {
            let p = self.dom.by_key(s.parent)?;
            if s.ix < 0 { Some(p) } else { self.dom.node(p).kids.get(s.ix as usize).copied() }
        };
        let (Some(na), Some(nb)) = (node(a), node(b)) else { return out };
        if a.ix < 0 && a == b {
            let Some(h) = hits.iter().rev().find(|h| h.node == na) else { return out };
            let Some(k) = self.boxes.all.iter().find(|k| k.node == Some(na)) else { return out };
            let line = crate::text::line_height(&k.style, &self.meter.face(&k.style));
            out.push(Rect::new(h.rect.x + k.edge[3] as i32, h.rect.y + k.edge[0] as i32, 1, line as i32));
            return out;
        }
        let order = |n: NodeId| {
            let mut path = Vec::new();
            let mut at = Some(n);
            while let Some(x) = at {
                path.push(self.dom.node(x).at);
                at = self.dom.parent(x);
            }
            path.reverse();
            path
        };
        let (pa, pb) = ((order(na), a.at), (order(nb), b.at));
        // One may choose backwards.
        let (pa, pb) = if pa > pb { (pb, pa) } else { (pa, pb) };
        for &(id, bx, by) in &texts {
            let Kind::Lines(run) = &self.boxes.all[id].kind else { continue };
            if a == b && !run.marks.iter().any(|m| m.1 == na) {
                continue;
            }
            let all = stops(self, run);
            let (from, to) = if a == b {
                let Some(s) = all.iter().rev().find(|s| s.node == na && s.at <= a.at) else { continue };
                (s, s)
            } else {
                let mut last = None;
                let mut inside = all.iter().filter(|s| {
                    if last.as_ref().is_none_or(|l: &(NodeId, Vec<_>)| l.0 != s.node) {
                        last = Some((s.node, order(s.node)));
                    }
                    let p = last.as_ref().map(|l| (&l.1, s.at));
                    p >= Some((&pa.0, pa.1)) && p <= Some((&pb.0, pb.1))
                });
                let Some(first) = inside.next() else { continue };
                (first, inside.next_back().unwrap_or(first))
            };
            let mut ended = 0;
            let mut caret = None;
            for l in &run.lines {
                let line = ended;
                ended += l.forced as u32;
                let whole = reach(l);
                let y = by + l.y;
                if a == b {
                    let here = line == from.line && whole.is_none_or(|(p, q)| p <= from.pos && from.pos <= q);
                    if here || (line <= from.line && caret.is_none()) || line < from.line {
                        let x = if line == from.line { self.along(run, l, from.pos) } else { l.frags.first().map_or(0.0, |f| f.x) };
                        // After the last line that was ended there is one more.
                        let down = if line < from.line { l.h } else { 0.0 };
                        caret = Some(Rect::new((bx + x) as i32, (y + down) as i32, 1, l.h.max(4.0) as i32));
                    }
                    continue;
                }
                if line < from.line || line > to.line {
                    continue;
                }
                let Some((p, q)) = whole else { continue };
                let p = if line == from.line { p.max(from.pos) } else { p };
                let q = if line == to.line { q.min(to.pos) } else { q };
                if p < q {
                    let (x0, x1) = (self.along(run, l, p), self.along(run, l, q));
                    out.push(Rect::new((bx + x0) as i32, y as i32, (x1 - x0).max(2.0) as i32, l.h as i32));
                }
            }
            out.extend(caret);
        }
        out
    }

    /// What of the view a place in the text is seen through: the elements
    /// around it that scroll.
    pub fn seen_through(&self, hits: &[crate::Hit], area: Rect, s: Spot) -> Rect {
        let mut r = area;
        let mut at = self.dom.by_key(s.parent);
        while let Some(n) = at {
            if let Some(h) = hits.iter().rev().find(|h| h.node == n && h.scroll.is_some()) {
                r = r.intersect(&h.rect);
            }
            at = self.dom.parent(n);
        }
        r
    }

    /// Scrolls the elements around a place so that `caret`, where it is now,
    /// can be seen. How far it moved up.
    pub fn reveal(&mut self, hits: &[crate::Hit], s: Spot, caret: Rect) -> i32 {
        let mut at = self.dom.by_key(s.parent);
        let mut y = caret.y;
        while let Some(n) = at {
            if let Some((h, most)) = hits.iter().rev().find(|h| h.node == n && h.scroll.is_some()).and_then(|h| Some((h.rect, h.scroll?.1))) {
                let by = (y + caret.h + 4 - h.bottom()).max(0) - (h.y + 4 - y).max(0);
                if by != 0 && h.h > caret.h {
                    let e = self.scrolls.entry(self.dom.node(n).key).or_default();
                    let was = e.1;
                    e.1 = (was + by as f32).clamp(0.0, most);
                    y -= (e.1 - was) as i32;
                }
            }
            at = self.dom.parent(n);
        }
        caret.y - y
    }

    /// How far along its line a place in the text is.
    fn along(&self, run: &Run, l: &Line, pos: u32) -> f32 {
        let mut x = 0.0;
        for f in &l.frags {
            match f.what {
                What::Text(from, to) if from <= pos => {
                    let s = &run.spans[f.span as usize].style;
                    let end = pos.min(to) as usize;
                    x = f.x + self.meter.width(&self.meter.face(s), s, &run.text[from as usize..end]);
                }
                What::Text(..) => break,
                What::Atom(_) if x == 0.0 || x >= f.x - 1.0 => x = f.x + f.w,
                What::Atom(_) => {}
            }
        }
        x
    }
}

impl Page {
    /// The color text has in an element.
    pub fn ink_of(&self, key: u32) -> u32 {
        self.dom.by_key(key).and_then(|n| self.dom.node(n).looks.as_ref()).map_or(0xFF00_0000, |l| l.own.color)
    }
}
