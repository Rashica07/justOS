//! What a script reads of a page as it is laid out: measures, the values of
//! `getComputedStyle()`, the text that is shown.

use crate::layout::{Id, Kind};
use crate::style::*;
use crate::value::{Len, CLEAR};
use crate::{NodeId, Page};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// A number as scripts write it.
fn n(v: f32) -> String {
    let mut s = format!("{v:.4}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" { String::from("0") } else { s }
}

fn px(v: f32) -> String {
    format!("{}px", n(v))
}

fn color(c: u32) -> String {
    let (r, g, b, a) = (c >> 16 & 255, c >> 8 & 255, c & 255, c >> 24);
    if a == 255 { format!("rgb({r}, {g}, {b})") } else { format!("rgba({r}, {g}, {b}, {})", n(justmath::floor(f64::from(a) / 255.0 * 1000.0 + 0.5) as f32 / 1000.0)) }
}

fn len(l: &Len) -> String {
    match l {
        Len::Auto => String::from("auto"),
        Len::Lin(a, 0.0) => px(*a),
        Len::Lin(0.0, p) => format!("{}%", n(*p)),
        Len::Lin(a, p) => format!("calc({}% + {})", n(*p), px(*a)),
        Len::Min => String::from("min-content"),
        Len::Max => String::from("max-content"),
        Len::Fit => String::from("fit-content"),
        Len::Calc(_) => px(l.px(0.0)),
    }
}

fn align(a: Align) -> &'static str {
    match a {
        Align::Auto => "auto",
        Align::Normal => "normal",
        Align::Start => "start",
        Align::End => "end",
        Align::Center => "center",
        Align::Stretch => "stretch",
        Align::Baseline => "baseline",
        Align::Between => "space-between",
        Align::Around => "space-around",
        Align::Evenly => "space-evenly",
        Align::Justify => "justify",
    }
}

fn side(s: Side) -> &'static str {
    match s {
        Side::None => "none",
        Side::Left => "left",
        Side::Right => "right",
        Side::Both => "both",
    }
}

fn flow(f: Flow) -> &'static str {
    match f {
        Flow::Visible => "visible",
        Flow::Hidden => "hidden",
        Flow::Scroll => "auto",
    }
}

fn shadow(s: &Shadow, box_: bool) -> String {
    let mut out = format!("{} {} {} {}", color(s.color), px(s.x), px(s.y), px(s.blur));
    if box_ {
        out.push_str(&format!(" {}{}", px(s.spread), if s.inset { " inset" } else { "" }));
    }
    out
}

/// One value when all are the same, else as few as say it all.
fn four(v: [String; 4]) -> String {
    if v[1] != v[3] {
        v.join(" ")
    } else if v[0] != v[2] {
        v[..3].join(" ")
    } else if v[0] != v[1] {
        v[..2].join(" ")
    } else {
        v[0].clone()
    }
}

fn tracks(all: &[Item]) -> String {
    if all.is_empty() {
        return String::from("none");
    }
    let one = |t: &Track| match t {
        Track::Size(l) => len(l),
        Track::Fr(f) => format!("{}fr", n(*f)),
        Track::Range(a, b, f) => format!("minmax({}, {})", len(a), if *f > 0.0 { format!("{}fr", n(*f)) } else { len(b) }),
        Track::FitTo(l) => format!("fit-content({})", len(l)),
    };
    let all: Vec<String> = all
        .iter()
        .map(|i| match i {
            Item::One(t) => one(t),
            Item::Name(s) => format!("[{s}]"),
            Item::Fill(fit, t) => format!("repeat(auto-{}, {})", if *fit { "fit" } else { "fill" }, t.iter().map(one).collect::<Vec<_>>().join(" ")),
        })
        .collect();
    all.join(" ")
}

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

impl Page {
    fn box_of(&self, node: NodeId) -> Option<Id> {
        self.boxes.all.iter().position(|b| b.node == Some(node))
    }

    /// Of an element: its borders, from the top; how large what it holds is;
    /// how much it scrolled.
    pub fn inside(&self, key: u32) -> Option<[f32; 8]> {
        let id = self.box_of(self.dom.by_key(key)?)?;
        let b = &self.boxes.all[id];
        let s = &b.style;
        let e = [0, 1, 2, 3].map(|i| s.edge(i));
        let (w, h) = (b.w - e[1] - e[3], b.h - e[0] - e[2]);
        // What it does not clip sticks out of it all the same.
        let (iw, ih) = if b.scrolls() { (b.inside.0 - e[1] - e[3], b.inside.1 - e[0] - e[2]) } else { (b.reach[2] - e[3], b.reach[3] - e[0]) };
        let (x, y) = self.scrolls.get(&key).copied().unwrap_or((0.0, 0.0));
        Some([e[0], e[1], e[2], e[3], iw.max(w), ih.max(h), x, y])
    }

    /// How much of an element `root`, or the window, shows: for each of
    /// `keys` where it is and the part that is seen, from the window's
    /// corner. The first is `root` itself, larger by `more` (pixels and
    /// hundredths, from the top).
    pub fn seen_of(&self, places: &[crate::paint::Place], scroll: (f32, f32), root: u32, more: [(f32, f32); 4], keys: &[u32]) -> Vec<Option<([f32; 4], Option<[f32; 4]>)>> {
        let at = |key: u32| {
            let i = places.binary_search_by_key(&key, |p| p.0).ok()?;
            let p = places[i];
            Some([p.1 - scroll.0, p.2 - scroll.1, p.1 + p.3 - scroll.0, p.2 + p.4 - scroll.1])
        };
        // What an element clips: up to its borders.
        let hole = |n: NodeId| {
            let r = at(self.dom.node(n).key)?;
            let s = &self.dom.node(n).looks.as_ref()?.own;
            s.clips().then(|| [r[0] + s.edge(3), r[1] + s.edge(0), r[2] - s.edge(1), r[3] - s.edge(2)])
        };
        let meet = |a: [f32; 4], b: [f32; 4]| [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
        let root = if root == 0 { None } else { self.dom.by_key(root) };
        let r = match root {
            Some(n) => hole(n).or_else(|| at(self.dom.node(n).key)),
            None => Some([0.0, 0.0, self.env.w, self.env.h]),
        };
        let grown = r.map(|r| {
            let (w, h) = (r[2] - r[0], r[3] - r[1]);
            let by = |i: usize| more[i].0 + more[i].1 / 100.0 * if i % 2 == 0 { h } else { w };
            [r[0] - by(3), r[1] - by(0), r[2] + by(1), r[3] + by(2)]
        });
        let mut out = alloc::vec![grown.map(|r| (r, None))];
        for key in keys {
            let one = || {
                let node = self.dom.by_key(*key)?;
                let own = at(*key)?;
                let mut part = own;
                let mut pos = self.dom.node(node).looks.as_ref()?.own.pos;
                let (mut n, mut found) = (node, root.is_none());
                while let Some(p) = self.dom.parent(n) {
                    if Some(p) == root {
                        found = true;
                        break;
                    }
                    if let Some(l) = &self.dom.node(p).looks {
                        // What is out of the flow is clipped by what holds it.
                        let holds = l.own.pos != Pos::Static || l.own.moved();
                        if pos != Pos::Fixed && (pos != Pos::Absolute || holds) {
                            if let Some(h) = hole(p).filter(|_| !matches!(self.dom.tag(p), "html" | "body")) {
                                part = meet(part, h);
                            }
                            pos = l.own.pos;
                        }
                    }
                    n = p;
                }
                let part = grown.filter(|_| found).map(|r| meet(part, r)).filter(|p| p[0] <= p[2] && p[1] <= p[3]);
                Some((own, part))
            };
            out.push(one());
        }
        out
    }

    /// The element that `offsetTop` of another is counted from.
    pub fn holder(&self, key: u32) -> Option<u32> {
        let node = self.dom.by_key(key)?;
        if self.dom.node(node).looks.as_ref()?.own.pos == Pos::Fixed {
            return None;
        }
        let mut at = self.dom.parent(node);
        while let Some(p) = at {
            let l = self.dom.node(p).looks.as_ref()?;
            if self.dom.tag(p) == "body" || l.own.pos != Pos::Static || l.own.moved() || matches!(self.dom.tag(p), "td" | "th" | "table") {
                return Some(self.dom.node(p).key);
            }
            at = self.dom.parent(p);
        }
        None
    }

    /// The value of a property as `getComputedStyle()` gives it; `part` 1 is
    /// `::before`, 2 `::after`. `None` when Point does not keep it.
    pub fn says(&self, key: u32, part: u8, name: &str) -> Option<String> {
        let node = self.dom.by_key(key)?;
        // What is in something hidden has no looks, but is not shown.
        let Some(looks) = self.dom.node(node).looks.as_ref() else {
            return (name == "display").then(|| String::from("none"));
        };
        let s = match part {
            0 => &looks.own,
            1 => looks.before.as_ref()?,
            _ => looks.after.as_ref()?,
        };
        if name.starts_with("--") {
            let v = resolve(&format!("var({name})"), s.vars.0.as_deref(), &self.sheets.initial, &self.dom.atoms, 0);
            return Some(String::from(v.unwrap_or_default().trim()));
        }
        let sized = !matches!(name, "display" | "position" | "opacity" | "visibility" | "color" | "font-size" | "white-space") && !name.starts_with("overflow");
        let id = if part == 0 && sized { self.box_of(node) } else { None };
        let b = id.map(|i| &self.boxes.all[i]);
        let str = String::from;
        let i = SIDES.iter().position(|x| name.split('-').any(|w| w == *x));
        let hold = b.map(|b| &self.boxes.all[b.parent]);
        // What a share is of, for paddings and margins.
        let across = hold.map_or(0.0, |p| p.w - p.edge[1] - p.edge[3]);
        let line_style = |i: usize| str(if !s.border_on[i] { "none" } else { LINES[s.lines_of[i] as usize] });
        Some(match name {
            "display" => str(match s.display {
                Display::None => "none",
                Display::Block => "block",
                Display::Inline => "inline",
                Display::InlineBlock => "inline-block",
                Display::Flex => "flex",
                Display::InlineFlex => "inline-flex",
                Display::Grid => "grid",
                Display::InlineGrid => "inline-grid",
                Display::Table => "table",
                Display::InlineTable => "inline-table",
                Display::RowGroup => "table-row-group",
                Display::HeadGroup => "table-header-group",
                Display::FootGroup => "table-footer-group",
                Display::Row => "table-row",
                Display::Cell => "table-cell",
                Display::Caption => "table-caption",
                Display::ListItem => "list-item",
                Display::Contents => "contents",
                Display::FlowRoot => "flow-root",
                #[allow(unreachable_patterns)]
                _ => "block",
            }),
            "position" => str(match s.pos {
                Pos::Static => "static",
                // Made so only to be painted apart.
                Pos::Relative if s.moved() && s.inset.iter().all(|l| *l == Len::Auto) => "static",
                Pos::Relative => "relative",
                Pos::Absolute => "absolute",
                Pos::Fixed => "fixed",
                Pos::Sticky => "sticky",
            }),
            "width" | "height" | "inline-size" | "block-size" => {
                let wide = matches!(name, "width" | "inline-size");
                match b.filter(|b| !matches!(b.style.display, Display::Inline) || !matches!(b.kind, Kind::Lines(_))) {
                    Some(b) => {
                        let v = if wide { b.w } else { b.h };
                        let e = if wide { b.edge[1] + b.edge[3] } else { b.edge[0] + b.edge[2] };
                        px(if s.border_box { v } else { (v - e).max(0.0) })
                    }
                    None => len(if wide { &s.w } else { &s.h }),
                }
            }
            "min-width" => len(&s.min_w),
            "min-height" => len(&s.min_h),
            "max-width" | "max-height" => {
                let l = if name == "max-width" { &s.max_w } else { &s.max_h };
                if *l == Len::Auto { str("none") } else { len(l) }
            }
            "margin" => four([0, 1, 2, 3].map(|i| px(s.margin[i].px(across)))),
            "padding" => four([0, 1, 2, 3].map(|i| px(s.padding[i].px(across)))),
            "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => b.map_or_else(|| len(&s.margin[i.unwrap_or(0)]), |b| px(if s.margin[i.unwrap_or(0)] == Len::Auto { b.side(i.unwrap_or(0)) } else { s.margin[i.unwrap_or(0)].px(across) })),
            "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => px(s.padding[i?].px(across)),
            "top" | "right" | "bottom" | "left" => {
                let i = i?;
                match (b, hold) {
                    (Some(b), Some(p)) if matches!(s.pos, Pos::Absolute | Pos::Fixed) => {
                        let e = [0, 1, 2, 3].map(|k| p.style.edge(k));
                        px(match i {
                            0 => b.y - e[0] - b.side(0),
                            1 => p.w - e[1] - b.x - b.w - b.side(1),
                            2 => p.h - e[2] - b.y - b.h - b.side(2),
                            _ => b.x - e[3] - b.side(3),
                        })
                    }
                    _ => match &s.inset[i] {
                        Len::Lin(a, 0.0) => px(*a),
                        l @ (Len::Lin(..) | Len::Calc(_)) => px(l.px(if i % 2 == 0 { hold.map_or(0.0, |p| p.h) } else { across })),
                        l => len(l),
                    },
                }
            }
            "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => px(s.edge(i?)),
            "border-width" => four([0, 1, 2, 3].map(|i| px(s.edge(i)))),
            "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => line_style(i?),
            "border-style" => four([0, 1, 2, 3].map(line_style)),
            "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => color(s.shade(s.border_color[i?])),
            "border-color" => four([0, 1, 2, 3].map(|i| color(s.shade(s.border_color[i])))),
            "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
                let i = i.unwrap_or(0);
                format!("{} {} {}", px(s.edge(i)), line_style(i), color(s.shade(s.border_color[i])))
            }
            "border-radius" => four([0, 1, 2, 3].map(|i| len(&s.radius[i]))),
            "border-top-left-radius" => len(&s.radius[0]),
            "border-top-right-radius" => len(&s.radius[1]),
            "border-bottom-right-radius" => len(&s.radius[2]),
            "border-bottom-left-radius" => len(&s.radius[3]),
            "outline-width" => px(if s.outline_on { s.outline } else { 0.0 }),
            "outline-style" => str(if s.outline_on { "solid" } else { "none" }),
            "outline-color" => color(s.shade(s.outline_color)),
            "outline-offset" => px(s.outline_offset),
            "box-sizing" => str(if s.border_box { "border-box" } else { "content-box" }),
            "float" | "css-float" => str(side(s.float)),
            "clear" => str(side(s.clear)),
            "color" => color(s.color),
            "background-color" => color(if s.bg == CLEAR { 0 } else { s.shade(s.bg) }),
            "background-image" => match s.bg_images.first() {
                Some(Img::Url(u)) => format!("url(\"{u}\")"),
                Some(Img::Linear(..)) => str("linear-gradient(rgba(0, 0, 0, 0), rgba(0, 0, 0, 0))"),
                Some(Img::Radial(..)) => str("radial-gradient(rgba(0, 0, 0, 0), rgba(0, 0, 0, 0))"),
                Some(Img::Conic(..)) => str("conic-gradient(rgba(0, 0, 0, 0), rgba(0, 0, 0, 0))"),
                _ => str("none"),
            },
            "background-position" => s.bg_pos.first().map_or_else(|| str("0% 0%"), |p| format!("{} {}", len(&p.0), len(&p.1))),
            "background-size" => match s.bg_size.first() {
                Some(Fit::Cover) => str("cover"),
                Some(Fit::Contain) => str("contain"),
                Some(Fit::Size(a, b)) => format!("{} {}", len(a), len(b)),
                None => str("auto"),
            },
            "opacity" => n(s.opacity),
            "visibility" => str(if s.visible { "visible" } else { "hidden" }),
            "overflow" if s.flow[0] == s.flow[1] => str(flow(s.flow[0])),
            "overflow" => format!("{} {}", flow(s.flow[0]), flow(s.flow[1])),
            "overflow-x" => str(flow(s.flow[0])),
            "overflow-y" => str(flow(s.flow[1])),
            "z-index" => s.z.map_or_else(|| str("auto"), |z| format!("{z}")),
            "cursor" => str(if s.pointer { "pointer" } else { "auto" }),
            "pointer-events" => str(if s.untouchable { "none" } else { "auto" }),
            "direction" => str(if s.rtl { "rtl" } else { "ltr" }),
            "font-size" => px(s.size),
            "font-weight" => format!("{}", s.weight),
            "font-style" => str(if s.italic { "italic" } else { "normal" }),
            "font-family" if !s.fonts.is_empty() => str(&s.fonts),
            "font-family" => str(match s.family {
                Family::Mono => "monospace",
                Family::Serif => "serif",
                _ => "sans-serif",
            }),
            "font" => format!("{} {}/{} {}", s.weight, px(s.size), self.says(key, part, "line-height")?, self.says(key, part, "font-family")?),
            "line-height" => match s.line {
                Line::Normal => str("normal"),
                Line::Px(v) => px(v),
                Line::By(k) => px(k * s.size),
            },
            "letter-spacing" => if s.letter == 0.0 { str("normal") } else { px(s.letter) },
            "word-spacing" => px(s.word),
            "text-align" => str(align(s.text_align)),
            "text-indent" => len(&s.indent),
            "text-transform" => str(["none", "uppercase", "lowercase", "capitalize"].get(usize::from(s.transform_text)).copied().unwrap_or("none")),
            "text-decoration-line" | "text-decoration" => {
                let all: Vec<&str> = [(1, "underline"), (2, "overline"), (4, "line-through")].iter().filter(|l| s.lines & l.0 != 0).map(|l| l.1).collect();
                if all.is_empty() { str("none") } else { all.join(" ") }
            }
            "text-overflow" => str(if s.ellipsis { "ellipsis" } else { "clip" }),
            "text-shadow" => s.text_shadow.as_ref().map_or_else(|| str("none"), |x| shadow(x, false)),
            "white-space" => str(match s.space {
                Space::Normal => "normal",
                Space::NoWrap => "nowrap",
                Space::Pre => "pre",
                Space::PreWrap => "pre-wrap",
                Space::PreLine => "pre-line",
            }),
            "word-break" => str(if s.break_any { "break-word" } else { "normal" }),
            "box-shadow" if s.shadows.is_empty() => str("none"),
            "box-shadow" => s.shadows.iter().map(|x| shadow(x, true)).collect::<Vec<_>>().join(", "),
            "transform" => {
                if s.moves.is_empty() {
                    return Some(str("none"));
                }
                let (w, h) = b.map_or((0.0, 0.0), |b| (b.w, b.h));
                let (m, x, y) = Style { moves: s.moves.clone(), ..Style::default() }.transform(w, h);
                format!("matrix({}, {}, {}, {}, {}, {})", n(m[0]), n(m[1]), n(m[2]), n(m[3]), n(x), n(y))
            }
            "translate" => s.translate.as_ref().map_or_else(|| str("none"), |t| format!("{} {}", len(&t.0), len(&t.1))),
            "scale" => s.scale.map_or_else(|| str("none"), |t| format!("{} {}", n(t.0), n(t.1))),
            "rotate" => if s.rotate == 0.0 { str("none") } else { format!("{}deg", n(s.rotate)) },
            "transform-origin" => {
                let (w, h) = b.map_or((0.0, 0.0), |b| (b.w, b.h));
                format!("{} {}", px(s.origin.0.px(w)), px(s.origin.1.px(h)))
            }
            "filter" if s.filter.is_empty() => str("none"),
            "backdrop-filter" => if s.behind > 0.0 { format!("blur({})", px(s.behind)) } else { str("none") },
            "flex-direction" => str(match (s.column, s.reverse) {
                (false, false) => "row",
                (false, true) => "row-reverse",
                (true, false) => "column",
                (true, true) => "column-reverse",
            }),
            "flex-wrap" => str(if s.wrap_reverse { "wrap-reverse" } else if s.wrap { "wrap" } else { "nowrap" }),
            "flex-grow" => n(s.grow),
            "flex-shrink" => n(s.shrink),
            "flex-basis" => len(&s.basis),
            "order" => format!("{}", s.order),
            "justify-content" => str(align(s.justify)),
            "align-items" => str(align(s.align_items)),
            "align-content" => str(align(s.align_content)),
            "align-self" => str(align(s.align_self)),
            "justify-items" => str(align(s.justify_items)),
            "justify-self" => str(align(s.justify_self)),
            "row-gap" | "column-gap" | "gap" => {
                let one = |l: &Len| if *l == Len::Auto { str("normal") } else { len(l) };
                match name {
                    "row-gap" => one(&s.row_gap),
                    "column-gap" => one(&s.col_gap),
                    _ if s.row_gap == s.col_gap => one(&s.row_gap),
                    _ => format!("{} {}", one(&s.row_gap), one(&s.col_gap)),
                }
            }
            "grid-template-columns" => s.grid.as_ref().map_or_else(|| str("none"), |g| tracks(&g.cols)),
            "grid-template-rows" => s.grid.as_ref().map_or_else(|| str("none"), |g| tracks(&g.rows)),
            "aspect-ratio" => s.aspect.map_or_else(|| str("auto"), |a| format!("{} / 1", n(a))),
            "content" => match &s.content {
                None => str(if part == 0 { "normal" } else { "none" }),
                Some(all) => {
                    let text: String = all.iter().map(|p| if let Piece::Text(t) = p { t.as_str() } else { "" }).collect();
                    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
                }
            },
            "border-collapse" => str(if s.collapse { "collapse" } else { "separate" }),
            "border-spacing" => format!("{} {}", px(s.spacing.0), px(s.spacing.1)),
            _ => return s.motion.as_deref().unwrap_or(&crate::motion::Motion::default()).says(name),
        })
    }

    /// The text of `n` as it is shown (`innerText`).
    pub fn shown_text(&self, key: u32) -> Option<String> {
        let node = self.dom.by_key(key)?;
        self.dom.node(node).looks.as_ref().filter(|l| l.own.display != Display::None)?;
        let mut t = Shown::default();
        self.tell(node, &mut t, true);
        Some(t.out)
    }

    fn tell(&self, node: NodeId, t: &mut Shown, top: bool) {
        let d = &self.dom;
        let Some(l) = d.node(node).looks.as_ref() else { return };
        let s = &l.own;
        if s.display == Display::None {
            return;
        }
        let tag = d.tag(node);
        if tag == "br" {
            t.newline();
            return;
        }
        if matches!(tag, "select" | "textarea" | "input" | "svg" | "video" | "audio" | "canvas" | "iframe") {
            return;
        }
        let block = !top && matches!(s.display, Display::Block | Display::Flex | Display::Grid | Display::Table | Display::ListItem | Display::FlowRoot | Display::Row | Display::Caption);
        let least = if tag == "p" { 2 } else { 1 };
        if block {
            t.apart(least);
        }
        let (mut i, own) = (0, d.node(node));
        while let Some(&k) = own.kids.get(i) {
            i += 1;
            let kid = d.node(k);
            if kid.tag != 0 {
                if t.cell && d.node(k).looks.as_ref().is_some_and(|l| l.own.display == Display::Cell) {
                    t.begin();
                    t.out.push('\t');
                    t.space = false;
                }
                t.cell = false;
                self.tell(k, t, false);
                t.cell = d.node(k).looks.as_ref().is_some_and(|l| l.own.display == Display::Cell);
                continue;
            }
            if !s.visible {
                continue;
            }
            let text = match s.transform_text {
                1 => kid.text.to_uppercase(),
                2 => kid.text.to_lowercase(),
                _ => kid.text.clone(),
            };
            for c in text.chars() {
                match (c, s.space) {
                    ('\n', Space::Pre | Space::PreWrap | Space::PreLine) => t.newline(),
                    (' ' | '\n' | '\t' | '\r', Space::Normal | Space::NoWrap | Space::PreLine) => t.space = !t.out.is_empty() && !t.out.ends_with(['\n', '\t', ' ']) && t.wait == 0,
                    _ => t.put(c),
                }
            }
        }
        if block {
            t.apart(least);
        }
    }
}

#[derive(Default)]
struct Shown {
    out: String,
    space: bool,
    /// How many lines are to begin before what comes next.
    wait: usize,
    /// A cell of a table was just told.
    cell: bool,
}

impl Shown {
    fn put(&mut self, c: char) {
        self.begin();
        if core::mem::take(&mut self.space) {
            self.out.push(' ');
        }
        self.out.push(c);
    }

    /// The lines it waited for.
    fn begin(&mut self) {
        let least = core::mem::take(&mut self.wait);
        if least > 0 && !self.out.is_empty() {
            let there = self.out.bytes().rev().take_while(|b| *b == b'\n').count();
            (there..least).for_each(|_| self.out.push('\n'));
        }
    }

    fn newline(&mut self) {
        self.begin();
        self.space = false;
        self.out.push('\n');
    }

    fn apart(&mut self, least: usize) {
        self.space = false;
        self.wait = self.wait.max(least);
    }
}
