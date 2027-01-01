//! Text and what flows with it: cut into words, set in lines.

use crate::layout::{Floats, Id, Lay};
use crate::style::{Align, Family, Flow, Side, Space, Style, VAlign};
use crate::text::{line_height, Face, Meter};
use crate::NodeId;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// An inline element, or the block its text is in (the first of a run).
#[derive(Debug)]
pub struct Span {
    pub node: Option<NodeId>,
    pub style: Rc<Style>,
    pub up: usize,
}

#[derive(Clone, Copy, Debug)]
pub enum Item {
    /// A piece of the run's text no line ends in. `brk`: one may end before.
    Text { span: u32, from: u32, to: u32, w: f32, space: bool, brk: bool },
    Break,
    Open(u32),
    Close(u32),
    Atom { id: Id, span: u32, brk: bool },
    Float(Id),
    Abs(Id),
}

#[derive(Debug, Default)]
pub struct Run {
    pub text: String,
    pub items: Vec<Item>,
    pub spans: Vec<Span>,
    pub lines: Vec<Line>,
    /// Where in the text each piece of the page's own starts, and each `br`.
    pub marks: Vec<(u32, NodeId)>,
    /// The last thing was a space that swallows the next one.
    spaced: bool,
    can_break: bool,
}

#[derive(Debug, Default)]
pub struct Line {
    pub y: f32,
    pub h: f32,
    /// From the top of the line.
    pub base: f32,
    pub frags: Vec<Frag>,
    pub boxes: Vec<SpanBox>,
    /// Something ends it, not its width.
    pub forced: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum What {
    Text(u32, u32),
    Atom(Id),
}

#[derive(Clone, Copy, Debug)]
pub struct Frag {
    pub what: What,
    pub span: u32,
    pub x: f32,
    pub w: f32,
    /// The baseline, from the top of the line.
    pub base: f32,
    /// An ellipsis after it.
    pub dots: bool,
    space: bool,
}

/// The part of an inline element that is on a line.
#[derive(Clone, Copy, Debug)]
pub struct SpanBox {
    pub span: u32,
    pub x: f32,
    pub w: f32,
    pub y: f32,
    pub h: f32,
    pub first: bool,
    pub last: bool,
}

fn wraps(s: &Style) -> bool {
    !matches!(s.space, Space::NoWrap | Space::Pre)
}

fn keeps(s: &Style) -> bool {
    matches!(s.space, Space::Pre | Space::PreWrap)
}

/// Letters a line may end between.
fn wide(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Marks that never start a line.
fn closing(c: char) -> bool {
    matches!(c, '、' | '。' | '，' | '．' | '：' | '；' | '？' | '！' | '」' | '』' | '）' | '】' | '》' | 'ー')
}

impl Run {
    pub fn new(node: Option<NodeId>, style: Rc<Style>) -> Run {
        let spans = alloc::vec![Span { node, style, up: 0 }];
        Run { spans, spaced: true, ..Run::default() }
    }

    /// Whether nothing in it would show.
    pub fn blank(&self) -> bool {
        self.items.iter().all(|i| match i {
            Item::Text { space, span, .. } => *space && !keeps(&self.spans[*span as usize].style),
            Item::Abs(_) => true,
            Item::Open(s) | Item::Close(s) => {
                let s = &self.spans[*s as usize].style;
                s.padding[1] == crate::value::ZERO && s.padding[3] == crate::value::ZERO && !s.border_on[1] && !s.border_on[3]
            }
            _ => false,
        })
    }

    pub fn open(&mut self, node: Option<NodeId>, style: Rc<Style>, up: usize) -> usize {
        self.spans.push(Span { node, style, up });
        self.items.push(Item::Open(self.spans.len() as u32 - 1));
        self.spans.len() - 1
    }

    pub fn close(&mut self, span: usize) {
        self.items.push(Item::Close(span as u32));
    }

    pub fn atom(&mut self, id: Id, span: usize) {
        let brk = wraps(&self.spans[span].style);
        self.items.push(Item::Atom { id, span: span as u32, brk });
        self.spaced = false;
        self.can_break = brk;
    }

    pub fn new_line(&mut self) {
        self.items.push(Item::Break);
        self.spaced = true;
        self.can_break = false;
    }

    /// Adds text to `span`, cut into words.
    pub fn push(&mut self, span: usize, text: &str, meter: &Meter) {
        let style = self.spans[span].style.clone();
        let face = meter.face(&style);
        if style.family == Family::Icons && !face.brought && text.chars().any(|c| c.is_alphabetic() || ('\u{E000}'..='\u{F8FF}').contains(&c)) {
            return;
        }
        let (wrap, keep) = (wraps(&style), keeps(&style));
        let lines = keep || style.space == Space::PreLine;
        let mut from = self.text.len();
        let mut brk = wrap && self.can_break;
        let mut start = true;
        let mut before = ' ';
        let mut column = 0;
        for c in text.chars() {
            let blank = matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}');
            if !blank {
                if c == '\u{AD}' {
                    continue;
                }
                if c == '\u{200B}' {
                    self.word(span, from, brk, &style, &face, meter);
                    from = self.text.len();
                    brk = wrap;
                    continue;
                }
                // A line may end before or after one of these letters.
                let cut = (wide(c) || wide(before)) && !closing(c) || before == '-' && c.is_alphabetic() && self.text.len() > from + 1;
                if cut && self.text.len() > from {
                    self.word(span, from, brk, &style, &face, meter);
                    from = self.text.len();
                    brk = wrap;
                }
                match style.transform_text {
                    1 => self.text.extend(c.to_uppercase()),
                    2 => self.text.extend(c.to_lowercase()),
                    3 if start => self.text.extend(c.to_uppercase()),
                    _ => self.text.push(c),
                }
                start = false;
                before = c;
                self.spaced = false;
                column += 1;
                continue;
            }
            self.word(span, from, brk, &style, &face, meter);
            from = self.text.len();
            start = true;
            before = ' ';
            if c == '\n' && lines {
                self.new_line();
                brk = false;
                column = 0;
                continue;
            }
            if keep {
                if c == '\r' {
                    continue;
                }
                let n = if c == '\t' { 8 - column % 8 } else { 1 };
                column += n;
                for _ in 0..n {
                    self.text.push(' ');
                }
                let w = (meter.letter(&face, ' ') + style.letter + style.word) * n as f32;
                self.items.push(Item::Text { span: span as u32, from: from as u32, to: self.text.len() as u32, w, space: true, brk: false });
            } else if !self.spaced {
                self.text.push(' ');
                let w = meter.letter(&face, ' ') + style.letter + style.word;
                self.items.push(Item::Text { span: span as u32, from: from as u32, to: self.text.len() as u32, w, space: true, brk: false });
                self.spaced = true;
            }
            from = self.text.len();
            brk = wrap;
            self.can_break = wrap;
        }
        if self.text.len() > from {
            let last = before;
            self.word(span, from, brk, &style, &face, meter);
            self.can_break = wrap && wide(last);
        }
    }

    fn word(&mut self, span: usize, from: usize, brk: bool, s: &Style, f: &Face, m: &Meter) {
        if self.text.len() > from {
            let w = m.width(f, s, &self.text[from..]);
            self.items.push(Item::Text { span: span as u32, from: from as u32, to: self.text.len() as u32, w, space: false, brk });
        }
    }

    /// How far a span's edge pushes what is in it.
    fn edge(&self, span: u32, left: bool) -> f32 {
        let s = &self.spans[span as usize].style;
        let i = if left { 3 } else { 1 };
        s.margin[i].px(0.0) + s.padding[i].px(0.0) + s.edge(i)
    }
}

/// The least and the most width a run needs.
pub fn widths(l: &mut Lay<'_>, run: &Run) -> (f32, f32) {
    let (mut least, mut most) = (0.0f32, 0.0f32);
    let (mut chunk, mut line, mut trail) = (0.0f32, run.spans[0].style.indent.px(0.0), 0.0f32);
    for i in &run.items {
        match *i {
            Item::Text { w, space, brk, span, from, to } => {
                if space && !keeps(&run.spans[span as usize].style) {
                    if line > 0.0 {
                        trail = w;
                    }
                    if wraps(&run.spans[span as usize].style) {
                        least = least.max(chunk);
                        chunk = 0.0;
                    } else {
                        chunk += w;
                    }
                    continue;
                }
                if brk {
                    least = least.max(chunk);
                    chunk = 0.0;
                }
                line += trail + w;
                trail = 0.0;
                chunk += if run.spans[span as usize].style.break_any { w / run.text[from as usize..to as usize].chars().count().max(1) as f32 } else { w };
            }
            Item::Break => {
                (least, most) = (least.max(chunk), most.max(line));
                (chunk, line, trail) = (0.0, 0.0, 0.0);
            }
            Item::Open(s) | Item::Close(s) => {
                let e = run.edge(s, matches!(i, Item::Open(_)));
                line += e;
                chunk += e;
            }
            Item::Atom { id, brk, .. } => {
                let (a, b) = l.outer(id);
                if brk {
                    least = least.max(chunk);
                    chunk = 0.0;
                }
                chunk += a;
                line += trail + b;
                trail = 0.0;
            }
            Item::Float(id) => {
                let (a, b) = l.outer(id);
                least = least.max(a);
                line += b;
            }
            Item::Abs(_) => {}
        }
    }
    (least.max(chunk), most.max(line))
}

/// How narrow the lines may be for the text to take no more of them than it
/// has to: they come out about as long as each other.
fn balanced(run: &Run, width: f32) -> f32 {
    // What stays together, and the space before it.
    let mut words: Vec<(f32, f32)> = Vec::new();
    let mut space = 0.0;
    for i in &run.items {
        match *i {
            Item::Text { w, space: true, .. } => space += w,
            Item::Text { w, brk, .. } => match words.last_mut() {
                Some(l) if !brk && space == 0.0 => l.1 += w,
                _ => words.push((core::mem::take(&mut space), w)),
            },
            Item::Open(_) | Item::Close(_) | Item::Abs(_) => {}
            _ => return width,
        }
    }
    let rows = |room: f32| {
        let (mut n, mut x) = (1, 0.0);
        for (s, w) in &words {
            if x > 0.0 && x + s + w > room {
                n += 1;
                x = *w;
            } else {
                x += s + w;
            }
        }
        n
    };
    let n = rows(width);
    if !(2..=6).contains(&n) {
        return width;
    }
    let (mut lo, mut hi) = (width / n as f32 * 0.8, width);
    while hi - lo > 1.0 {
        let m = (lo + hi) / 2.0;
        if rows(m) == n {
            hi = m;
        } else {
            lo = m;
        }
    }
    hi
}

/// Sets `run` in lines `width` wide; returns how tall they are. `ox`, `oy`
/// is where the run is among the floats.
#[allow(clippy::too_many_arguments)]
pub fn lines(l: &mut Lay<'_>, me: Id, run: &mut Run, width: f32, base_h: Option<f32>, floats: &mut Floats, ox: f32, oy: f32) -> f32 {
    run.lines.clear();
    let root = run.spans[0].style.clone();
    // The ellipsis and the clamp may come from the element around.
    let owner = l.b[me].style.clone();
    let clamp = owner.clamp as usize;
    let narrow = if owner.balance || root.balance { balanced(run, width) } else { width };
    let mut y = 0.0;
    let mut i = 0;
    // The spans open at the start of the line.
    let mut open: Vec<u32> = Vec::new();
    let mut first = true;
    let mut split: Option<(Item, usize)> = None;
    while i < run.items.len() || split.is_some() {
        let least = line_height(&root, &l.meter.face(&root)).max(1.0);
        let (mut left, mut right) = floats.room(oy + y, least, ox, ox + width);
        let indent = if first { root.indent.px(width) } else { 0.0 };
        let mut x = indent;
        let mut frags: Vec<Frag> = Vec::new();
        let mut boxes: Vec<(u32, f32, f32, bool, bool)> = open.iter().map(|s| (*s, x, x, false, false)).collect();
        let mut forced = false;
        let mut full = false;
        let mut later: Vec<Id> = Vec::new();
        let justify = root.text_align == Align::Justify;
        while !full {
            let item = match split.take() {
                Some((it, _)) => it,
                None if i < run.items.len() => run.items[i],
                None => break,
            };
            // What has to stay together from here on.
            if let Item::Text { brk: true, space: false, .. } | Item::Atom { brk: true, .. } = item {
                let mut need = 0.0;
                for (k, it) in run.items[i..].iter().enumerate() {
                    match *it {
                        Item::Text { space: true, .. } | Item::Break => break,
                        Item::Text { brk, w, .. } => {
                            if brk && k > 0 {
                                break;
                            }
                            need += w;
                        }
                        Item::Atom { id, brk, .. } => {
                            if brk && k > 0 {
                                break;
                            }
                            need += l.atom_width(id, width, base_h);
                        }
                        Item::Open(s) => need += run.edge(s, true),
                        Item::Close(s) => need += run.edge(s, false),
                        _ => {}
                    }
                }
                let some = frags.iter().any(|f| !f.space);
                if x + need > (right - left).min(narrow) + 0.01 {
                    if some {
                        break;
                    }
                    // Nothing on the line yet: below the floats there is room.
                    if right - left < width - 0.5 {
                        if let Some(down) = floats.next_edge(oy + y) {
                            y = down - oy;
                            (left, right) = floats.room(oy + y, least, ox, ox + width);
                            continue;
                        }
                    }
                }
            }
            match item {
                Item::Text { span, from, to, w, space, brk } => {
                    let st = &run.spans[span as usize].style;
                    if space && !keeps(st) && !frags.iter().any(|f| !f.space) {
                        i += 1;
                        continue;
                    }
                    if !space && st.break_any && x + w > right - left + 0.01 && wraps(st) {
                        // As many letters as fit.
                        let st = st.clone();
                        let face = l.meter.face(&st);
                        let room = right - left - x;
                        let (mut used, mut at) = (0.0, from);
                        for c in run.text[from as usize..to as usize].chars() {
                            let cw = l.meter.letter(&face, c) + st.letter;
                            if used + cw > room && (at > from || x > indent) {
                                break;
                            }
                            used += cw;
                            at += c.len_utf8() as u32;
                        }
                        if at > from {
                            frags.push(Frag { what: What::Text(from, at), span, x, w: used, base: 0.0, dots: false, space: false });
                            x += used;
                        }
                        if at < to {
                            let _ = brk;
                            split = Some((Item::Text { span, from: at, to, w: w - used, space: false, brk: false }, i));
                            full = true;
                            continue;
                        }
                        i += 1;
                        continue;
                    }
                    match frags.last_mut() {
                        Some(Frag { what: What::Text(_, end), span: s, w: fw, space: sp, .. }) if *s == span && *end == from && (!justify || *sp == space) => {
                            *end = to;
                            *fw += w;
                            *sp &= space;
                        }
                        _ => frags.push(Frag { what: What::Text(from, to), span, x, w, base: 0.0, dots: false, space }),
                    }
                    x += w;
                }
                Item::Break => {
                    i += 1;
                    forced = true;
                    break;
                }
                Item::Open(s) => {
                    let m = run.spans[s as usize].style.margin[3].px(0.0);
                    boxes.push((s, x + m, x + m, true, false));
                    open.push(s);
                    x += run.edge(s, true);
                }
                Item::Close(s) => {
                    x += run.edge(s, false);
                    let m = run.spans[s as usize].style.margin[1].px(0.0);
                    if let Some(b) = boxes.iter_mut().rev().find(|b| b.0 == s) {
                        b.2 = x - m;
                        b.4 = true;
                    }
                    open.retain(|o| *o != s);
                }
                Item::Atom { id, span, .. } => {
                    l.atom(id, width, base_h);
                    let w = l.b[id].w + l.b[id].side(3) + l.b[id].side(1);
                    frags.push(Frag { what: What::Atom(id), span, x, w, base: 0.0, dots: false, space: false });
                    x += w;
                }
                Item::Float(id) => {
                    l.float(id, width, base_h);
                    let w = l.b[id].w + l.b[id].side(3) + l.b[id].side(1);
                    if x + w <= right - left || !frags.iter().any(|f| !f.space) {
                        floats.place(l, id, ox, ox + width, oy + y, ox, oy);
                        (left, right) = floats.room(oy + y, least, ox, ox + width);
                    } else {
                        later.push(id);
                    }
                }
                Item::Abs(id) => {
                    l.b[id].x = left - ox + x;
                    l.b[id].y = y;
                }
            }
            i += 1;
        }
        // Spaces at the end of a line are not there.
        let ended = i >= run.items.len() && split.is_none();
        while let Some(f) = frags.last_mut() {
            let What::Text(from, to) = f.what else { break };
            if keeps(&run.spans[f.span as usize].style) {
                break;
            }
            if f.space {
                x -= f.w;
                frags.pop();
                continue;
            }
            if run.text[..to as usize].ends_with(' ') && to > from {
                let st = &run.spans[f.span as usize].style;
                let w = l.meter.letter(&l.meter.face(st), ' ') + st.letter + st.word;
                f.w -= w;
                x -= w;
                f.what = What::Text(from, to - 1);
            }
            break;
        }
        let nothing = frags.is_empty() && !forced && boxes.iter().all(|b| !b.3 || (b.2 - b.1).abs() < 0.01);
        if nothing {
            for id in core::mem::take(&mut later) {
                floats.place(l, id, ox, ox + width, oy + y, ox, oy);
            }
            if ended {
                break;
            }
            if split.is_none() {
                continue;
            }
        }
        for b in &mut boxes {
            if !b.4 {
                b.2 = x;
            }
        }
        let room = right - left;
        // Too long for its box, which wants dots.
        let last_shown = clamp > 0 && run.lines.len() + 1 == clamp && !ended;
        if (owner.ellipsis && owner.flow[0] != Flow::Visible && x > room + 0.5) || last_shown {
            cut(l, run, &mut frags, room, &mut x);
        }
        let mut line = Line { y, forced, ..Line::default() };
        stack(l, run, &root, &mut frags, &mut line);
        for (span, a, b, start, end) in boxes {
            let sp = &run.spans[span as usize];
            let face = l.meter.face(&sp.style);
            let base = line.base + shift_of(l, run, span as usize);
            let (pt, pb) = (sp.style.padding[0].px(width) + sp.style.edge(0), sp.style.padding[2].px(width) + sp.style.edge(2));
            line.boxes.push(SpanBox { span, x: a, w: b - a, y: base - face.ascent - pt, h: face.ascent + face.descent + pt + pb, first: start, last: end });
        }
        let gap = room - x;
        let end = |a: Align| match a {
            Align::Center => (gap / 2.0).max(0.0),
            Align::End => gap.max(0.0),
            Align::Start | Align::Justify | Align::Auto | Align::Normal if root.rtl => gap.max(0.0),
            _ => 0.0,
        };
        let dx = left - ox + end(root.text_align);
        let mut extra = 0.0;
        let spaces = frags.iter().filter(|f| f.space).count();
        let spread = if justify && !forced && !ended && gap > 0.0 && spaces > 0 { gap / spaces as f32 } else { 0.0 };
        for f in &mut frags {
            f.x += dx + extra;
            if f.space {
                extra += spread;
            }
        }
        for b in &mut line.boxes {
            b.x += dx;
        }
        for f in &frags {
            if let What::Atom(id) = f.what {
                let (ml, mt) = (l.b[id].side(3), l.b[id].side(0));
                l.b[id].x = f.x + ml;
                l.b[id].y = y + f.base + mt;
            }
        }
        line.frags = frags;
        y += line.h;
        run.lines.push(line);
        first = false;
        for id in core::mem::take(&mut later) {
            floats.place(l, id, ox, ox + width, oy + y, ox, oy);
        }
        if last_shown {
            break;
        }
    }
    y
}

/// Shortens a line to `room`, with an ellipsis.
fn cut(l: &Lay<'_>, run: &Run, frags: &mut Vec<Frag>, room: f32, x: &mut f32) {
    while let Some(f) = frags.last_mut() {
        if let What::Text(from, to) = f.what {
            let st = &run.spans[f.span as usize].style;
            let face = l.meter.face(st);
            let dots = l.meter.letter(&face, '…');
            if f.x + dots <= room || f.x <= 0.0 {
                let mut w = 0.0;
                let mut at = from;
                for c in run.text[from as usize..to as usize].chars() {
                    let cw = l.meter.letter(&face, c) + st.letter;
                    if f.x + w + cw + dots > room {
                        break;
                    }
                    w += cw;
                    at += c.len_utf8() as u32;
                }
                f.what = What::Text(from, at);
                f.w = w;
                f.dots = true;
                *x = f.x + w + dots;
                return;
            }
        } else if f.x + f.w <= room {
            return;
        }
        frags.pop();
    }
}

/// How far below the line's baseline a span's own is.
fn shift_of(l: &Lay<'_>, run: &Run, span: usize) -> f32 {
    let mut out = 0.0;
    let mut at = span;
    while at != 0 {
        let (s, up) = (&run.spans[at].style, &run.spans[run.spans[at].up].style);
        out += match s.valign {
            VAlign::Sub => up.size * 0.2,
            VAlign::Super => -up.size * 0.33,
            VAlign::Up(v) => -v,
            VAlign::Middle => {
                let (a, b) = (l.meter.face(s), up.size * 0.25);
                (a.ascent - a.descent) / 2.0 - b
            }
            _ => 0.0,
        };
        at = run.spans[at].up;
    }
    out
}

/// Works out how tall a line is and where its baseline goes. An atom's
/// `base` becomes the top of its margins.
fn stack(l: &mut Lay<'_>, run: &Run, root: &Style, frags: &mut [Frag], line: &mut Line) {
    let face = l.meter.face(root);
    let around = |s: &Style, f: &Face| {
        let h = line_height(s, f);
        let up = f.ascent + (h - f.ascent - f.descent) / 2.0;
        (up, h - up)
    };
    let (mut up, mut down) = around(root, &face);
    let mut tall: f32 = 0.0;
    for f in frags.iter_mut() {
        let shift = shift_of(l, run, f.span as usize);
        match f.what {
            What::Text(..) => {
                let s = &run.spans[f.span as usize].style;
                let (a, d) = around(s, &l.meter.face(s));
                f.base = shift;
                if matches!(s.valign, VAlign::Top | VAlign::Bottom) {
                    tall = tall.max(a + d);
                } else {
                    up = up.max(a - shift);
                    down = down.max(d + shift);
                }
            }
            What::Atom(id) => {
                let (mt, mb) = (l.b[id].side(0), l.b[id].side(2));
                let h = l.b[id].h + mt + mb;
                let own = l.last_base(id).map_or(h, |b| b + mt);
                let s = l.b[id].style.clone();
                let top = match s.valign {
                    VAlign::Middle => -h / 2.0 - root.size * 0.25,
                    VAlign::Sub => root.size * 0.2 - own,
                    VAlign::Super => -root.size * 0.33 - own,
                    VAlign::Up(v) => -v - own,
                    VAlign::TextTop => -face.ascent,
                    VAlign::TextBottom => face.descent - h,
                    VAlign::Top | VAlign::Bottom => {
                        tall = tall.max(h);
                        0.0
                    }
                    VAlign::Base => -own,
                } + shift;
                f.base = top;
                if !matches!(s.valign, VAlign::Top | VAlign::Bottom) {
                    up = up.max(-top);
                    down = down.max(h + top);
                }
            }
        }
    }
    line.h = (up + down).max(tall);
    line.base = up;
    for f in frags.iter_mut() {
        let (v, h) = match f.what {
            What::Text(..) => (run.spans[f.span as usize].style.valign.clone(), None),
            What::Atom(id) => (l.b[id].style.valign.clone(), Some(l.b[id].h + l.b[id].side(0) + l.b[id].side(2))),
        };
        f.base = match (v, h) {
            (VAlign::Top, Some(_)) => 0.0,
            (VAlign::Bottom, Some(h)) => line.h - h,
            _ => up + f.base,
        };
    }
}

/// Which side a float goes to.
pub fn is_right(s: &Style) -> bool {
    s.float == Side::Right
}
