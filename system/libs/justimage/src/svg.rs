//! SVG, the part icons and logos are drawn with: paths and the basic shapes,
//! groups, transforms, `use`, fills and strokes, linear and radial gradients
//! and simple style sheets. Text, filters and embedded pictures are not
//! drawn.

use alloc::string::String;
use alloc::vec::Vec;
use justgfx::Canvas;
use justmath::{atan2, ceil, cos, floor, hypot, sin, sqrt, tan};

const PI: f64 = core::f64::consts::PI;
/// The limits that keep a hostile file from taking the machine.
const MAX_NODES: usize = 20_000;
const MAX_POINTS: usize = 400_000;
const MAX_SHAPES: usize = 4_000;
/// Rows of samples in a pixel.
const SAMPLES: usize = 4;

/// Whether `data` looks like an SVG file.
pub fn sniff(data: &[u8]) -> bool {
    let head = &data[..data.len().min(1024)];
    let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let start = head.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(head.len());
    let head = &head[start..];
    head.starts_with(b"<svg") || (head.starts_with(b"<?xml") || head.starts_with(b"<!")) && head.windows(4).any(|w| w == b"<svg")
}

// ---- XML ----

#[derive(Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<usize>,
    text: String,
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.0 == name).map(|a| a.1.as_str())
    }
}

fn entities(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let c = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e => {
                let n = match e.strip_prefix("#x") {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => e.strip_prefix('#').and_then(|d| d.parse().ok()),
                };
                n.and_then(char::from_u32)
            }
        });
        match (c, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The elements of the file; node 0 holds the outermost ones.
fn parse(s: &str) -> Vec<Node> {
    let mut nodes = Vec::new();
    nodes.push(Node::default());
    let mut open: Vec<usize> = alloc::vec![0];
    let mut rest = s;
    while nodes.len() < MAX_NODES {
        let Some(lt) = rest.find('<') else { break };
        let top = *open.last().unwrap_or(&0);
        if nodes[top].name == "style" {
            nodes[top].text.push_str(&entities(&rest[..lt]));
        }
        rest = &rest[lt..];
        let skip = |rest: &str, end: &str| rest.find(end).map_or(rest.len(), |i| i + end.len());
        if rest.starts_with("<!--") {
            rest = &rest[skip(rest, "-->")..];
        } else if let Some(data) = rest.strip_prefix("<![CDATA[") {
            let n = data.find("]]>").unwrap_or(data.len());
            if nodes[top].name == "style" {
                nodes[top].text.push_str(&data[..n]);
            }
            rest = &rest[skip(rest, "]]>")..];
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = &rest[skip(rest, ">")..];
        } else if rest.starts_with("</") {
            rest = &rest[skip(rest, ">")..];
            if open.len() > 1 {
                open.pop();
            }
        } else {
            // A tag: its name, then attributes until `>` or `/>`.
            rest = &rest[1..];
            let n = rest.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(rest.len());
            let name = rest[..n].strip_prefix("svg:").unwrap_or(&rest[..n]);
            let mut node = Node { name: name.into(), ..Node::default() };
            rest = &rest[n..];
            let empty;
            loop {
                rest = rest.trim_start();
                if let Some(r) = rest.strip_prefix("/>") {
                    rest = r;
                    empty = true;
                    break;
                }
                if let Some(r) = rest.strip_prefix('>') {
                    rest = r;
                    empty = false;
                    break;
                }
                let n = rest.find(|c: char| c.is_whitespace() || c == '=' || c == '/' || c == '>').unwrap_or(rest.len());
                if n == 0 {
                    let mut chars = rest.chars();
                    if chars.next().is_none() {
                        empty = true;
                        break;
                    }
                    rest = chars.as_str();
                    continue;
                }
                let key = &rest[..n];
                rest = rest[n..].trim_start();
                let Some(r) = rest.strip_prefix('=') else { continue };
                let r = r.trim_start();
                let Some(quote) = r.chars().next().filter(|&c| c == '"' || c == '\'') else {
                    rest = r;
                    continue;
                };
                let end = r[1..].find(quote).map_or(r.len(), |i| i + 1);
                node.attrs.push((key.into(), entities(&r[1..end])));
                rest = r.get(end + 1..).unwrap_or("");
            }
            let id = nodes.len();
            nodes.push(node);
            nodes[top].children.push(id);
            if !empty && open.len() < 100 {
                open.push(id);
            }
        }
    }
    nodes
}

// ---- Numbers, lengths, colours ----

struct Scan<'a> {
    s: &'a [u8],
    at: usize,
}

impl<'a> Scan<'a> {
    fn new(s: &'a str) -> Scan<'a> {
        Scan { s: s.as_bytes(), at: 0 }
    }

    fn peek(&mut self) -> Option<u8> {
        while self.s.get(self.at).is_some_and(|&b| b.is_ascii_whitespace() || b == b',') {
            self.at += 1;
        }
        self.s.get(self.at).copied()
    }

    fn number(&mut self) -> Option<f64> {
        self.peek()?;
        let from = self.at;
        let digit = |at: usize| self.s.get(at).is_some_and(u8::is_ascii_digit);
        let mut at = self.at;
        if matches!(self.s.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        while digit(at) {
            at += 1;
        }
        if self.s.get(at) == Some(&b'.') {
            at += 1;
            while digit(at) {
                at += 1;
            }
        }
        if matches!(self.s.get(at), Some(b'e' | b'E')) && (digit(at + 1) || matches!(self.s.get(at + 1), Some(b'+' | b'-')) && digit(at + 2)) {
            at += 2;
            while digit(at) {
                at += 1;
            }
        }
        let v: f64 = core::str::from_utf8(&self.s[from..at]).ok()?.parse().ok()?;
        self.at = at;
        v.is_finite().then(|| v.clamp(-1e7, 1e7))
    }

    /// An arc's flag, which may be written without a separator.
    fn flag(&mut self) -> Option<bool> {
        let b = self.peek()?;
        (b == b'0' || b == b'1').then(|| {
            self.at += 1;
            b == b'1'
        })
    }
}

fn numbers(s: &str) -> Vec<f64> {
    let mut scan = Scan::new(s);
    let mut out = Vec::new();
    while out.len() < MAX_POINTS {
        let Some(v) = scan.number() else { break };
        out.push(v);
    }
    out
}

/// A length in pixels; a percentage is of `whole`.
fn length(s: &str, whole: f64) -> Option<f64> {
    let s = s.trim();
    let mut scan = Scan::new(s);
    let v = scan.number()?;
    let unit = match s[scan.at..].trim() {
        "%" => whole / 100.0,
        "pt" => 4.0 / 3.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "em" | "rem" => 16.0,
        _ => 1.0,
    };
    Some(v * unit)
}

#[derive(Clone, Copy, PartialEq)]
struct Color {
    rgb: u32,
    a: f64,
}

const BLACK: Color = Color { rgb: 0, a: 1.0 };

const NAMES: &[(&str, u32)] = &[
    ("aqua", 0x00FFFF), ("beige", 0xF5F5DC), ("black", 0x000000), ("blue", 0x0000FF), ("brown", 0xA52A2A),
    ("coral", 0xFF7F50), ("crimson", 0xDC143C), ("cyan", 0x00FFFF), ("darkblue", 0x00008B), ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400), ("darkgrey", 0xA9A9A9), ("darkorange", 0xFF8C00), ("darkred", 0x8B0000), ("dimgray", 0x696969),
    ("firebrick", 0xB22222), ("fuchsia", 0xFF00FF), ("gold", 0xFFD700), ("gray", 0x808080), ("green", 0x008000),
    ("grey", 0x808080), ("indigo", 0x4B0082), ("ivory", 0xFFFFF0), ("khaki", 0xF0E68C), ("lightblue", 0xADD8E6),
    ("lightgray", 0xD3D3D3), ("lightgreen", 0x90EE90), ("lightgrey", 0xD3D3D3), ("lime", 0x00FF00), ("magenta", 0xFF00FF),
    ("maroon", 0x800000), ("navy", 0x000080), ("olive", 0x808000), ("orange", 0xFFA500), ("orchid", 0xDA70D6),
    ("pink", 0xFFC0CB), ("plum", 0xDDA0DD), ("purple", 0x800080), ("red", 0xFF0000), ("royalblue", 0x4169E1),
    ("salmon", 0xFA8072), ("silver", 0xC0C0C0), ("skyblue", 0x87CEEB), ("slategray", 0x708090), ("steelblue", 0x4682B4),
    ("tan", 0xD2B48C), ("teal", 0x008080), ("tomato", 0xFF6347), ("turquoise", 0x40E0D0), ("violet", 0xEE82EE),
    ("wheat", 0xF5DEB3), ("white", 0xFFFFFF), ("yellow", 0xFFFF00), ("yellowgreen", 0x9ACD32),
];

fn color(s: &str) -> Option<Color> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let v = u32::from_str_radix(hex, 16).ok()?;
        let nibble = |i: u32| ((v >> (4 * i)) & 0xF) * 0x11;
        return Some(match hex.len() {
            3 => Color { rgb: nibble(2) << 16 | nibble(1) << 8 | nibble(0), a: 1.0 },
            4 => Color { rgb: nibble(3) << 16 | nibble(2) << 8 | nibble(1), a: nibble(0) as f64 / 255.0 },
            6 => Color { rgb: v, a: 1.0 },
            8 => Color { rgb: v >> 8, a: (v & 0xFF) as f64 / 255.0 },
            _ => return None,
        });
    }
    if let Some(args) = s.strip_prefix("rgba(").or_else(|| s.strip_prefix("rgb(")) {
        let mut parts = args.trim_end_matches(')').split([',', ' ', '/']).filter(|p| !p.is_empty());
        let mut channel = || parts.next().and_then(|p| length(p, 255.0)).map(|v| v.clamp(0.0, 255.0) as u32);
        let rgb = channel()? << 16 | channel()? << 8 | channel()?;
        let a = parts.next().and_then(|p| length(p, 1.0)).unwrap_or(1.0);
        return Some(Color { rgb, a: a.clamp(0.0, 1.0) });
    }
    if let Some(args) = s.strip_prefix("hsla(").or_else(|| s.strip_prefix("hsl(")) {
        let mut parts = args.trim_end_matches(')').split([',', ' ', '/']).filter(|p| !p.is_empty());
        let hue = length(parts.next()?.trim_end_matches("deg"), 360.0)? / 30.0;
        let mut part = || parts.next().and_then(|p| length(p.trim_end_matches('%'), 1.0)).map(|v| (v / 100.0).clamp(0.0, 1.0));
        let (sat, light) = (part()?, part()?);
        let a = parts.next().and_then(|p| length(p, 1.0)).unwrap_or(1.0);
        let channel = |n: f64| {
            let k = n + hue;
            let k = k - justmath::floor(k / 12.0) * 12.0;
            ((light - sat * light.min(1.0 - light) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0 + 0.5) as u32
        };
        return Some(Color { rgb: channel(0.0) << 16 | channel(8.0) << 8 | channel(4.0), a: a.clamp(0.0, 1.0) });
    }
    if s.eq_ignore_ascii_case("transparent") {
        return Some(Color { rgb: 0, a: 0.0 });
    }
    NAMES.iter().find(|n| s.eq_ignore_ascii_case(n.0)).map(|n| Color { rgb: n.1, a: 1.0 })
}

// ---- Transforms ----

/// x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy)]
pub struct Matrix {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

pub const IDENTITY: Matrix = Matrix { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

impl Matrix {
    /// `self` after `m`.
    pub fn then(self, m: Matrix) -> Matrix {
        Matrix {
            a: self.a * m.a + self.c * m.b,
            b: self.b * m.a + self.d * m.b,
            c: self.a * m.c + self.c * m.d,
            d: self.b * m.c + self.d * m.d,
            e: self.a * m.e + self.c * m.f + self.e,
            f: self.b * m.e + self.d * m.f + self.f,
        }
    }

    pub fn apply(&self, p: Point) -> Point {
        (self.a * p.0 + self.c * p.1 + self.e, self.b * p.0 + self.d * p.1 + self.f)
    }

    pub fn invert(&self) -> Option<Matrix> {
        let det = self.a * self.d - self.b * self.c;
        (det.abs() > 1e-12).then_some(Matrix {
            a: self.d / det,
            b: -self.b / det,
            c: -self.c / det,
            d: self.a / det,
            e: (self.c * self.f - self.d * self.e) / det,
            f: (self.b * self.e - self.a * self.f) / det,
        })
    }

    /// How much it stretches lengths, at most.
    pub fn stretch(&self) -> f64 {
        hypot(self.a, self.b).max(hypot(self.c, self.d))
    }
}

fn translate(x: f64, y: f64) -> Matrix {
    Matrix { e: x, f: y, ..IDENTITY }
}

fn transform(s: &str) -> Matrix {
    let mut m = IDENTITY;
    for part in s.split(')') {
        let Some((name, args)) = part.split_once('(') else { continue };
        let v = numbers(args);
        let get = |i: usize, or: f64| v.get(i).copied().unwrap_or(or);
        let next = match name.trim_matches(|c: char| c.is_whitespace() || c == ',') {
            "matrix" if v.len() == 6 => Matrix { a: v[0], b: v[1], c: v[2], d: v[3], e: v[4], f: v[5] },
            "translate" => translate(get(0, 0.0), get(1, 0.0)),
            "scale" => Matrix { a: get(0, 1.0), d: get(1, get(0, 1.0)), ..IDENTITY },
            "rotate" => {
                let t = get(0, 0.0) * PI / 180.0;
                let turn = Matrix { a: cos(t), b: sin(t), c: -sin(t), d: cos(t), e: 0.0, f: 0.0 };
                translate(get(1, 0.0), get(2, 0.0)).then(turn).then(translate(-get(1, 0.0), -get(2, 0.0)))
            }
            "skewX" => Matrix { c: tan(get(0, 0.0) * PI / 180.0), ..IDENTITY },
            "skewY" => Matrix { b: tan(get(0, 0.0) * PI / 180.0), ..IDENTITY },
            _ => continue,
        };
        m = m.then(next);
    }
    m
}

// ---- Outlines ----

pub type Point = (f64, f64);

pub struct Sub {
    pub points: Vec<Point>,
    pub closed: bool,
}

/// An outline being drawn, its curves turned into short lines.
pub struct Path {
    pub subs: Vec<Sub>,
    at: Point,
    start: Point,
    total: usize,
    /// How far a line may stray from its curve, in the outline's own units.
    pub near: f64,
}

impl Path {
    pub fn new(near: f64) -> Path {
        Path { subs: Vec::new(), at: (0.0, 0.0), start: (0.0, 0.0), total: 0, near }
    }

    pub fn move_to(&mut self, p: Point) {
        self.subs.push(Sub { points: alloc::vec![p], closed: false });
        self.at = p;
        self.start = p;
    }

    pub fn line_to(&mut self, p: Point) {
        if self.total >= MAX_POINTS {
            return;
        }
        if self.subs.last().is_none_or(|s| s.closed) {
            self.move_to(self.at);
        }
        if let Some(s) = self.subs.last_mut() {
            s.points.push(p);
            self.total += 1;
        }
        self.at = p;
    }

    pub fn cubic_to(&mut self, a: Point, b: Point, p: Point) {
        let o = self.at;
        let bend = |u: Point, v: Point, w: Point| hypot(u.0 - 2.0 * v.0 + w.0, u.1 - 2.0 * v.1 + w.1);
        let most = bend(o, a, b).max(bend(a, b, p));
        let n = ceil(sqrt(0.75 * most / self.near)).clamp(1.0, 100.0) as usize;
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.line_to((k0 * o.0 + k1 * a.0 + k2 * b.0 + k3 * p.0, k0 * o.1 + k1 * a.1 + k2 * b.1 + k3 * p.1));
        }
    }

    pub fn quad_to(&mut self, q: Point, p: Point) {
        let o = self.at;
        let third = |from: Point| (from.0 + 2.0 / 3.0 * (q.0 - from.0), from.1 + 2.0 / 3.0 * (q.1 - from.1));
        self.cubic_to(third(o), third(p), p);
    }

    /// An arc of an ellipse centred at `c`, from angle `from` over `sweep`,
    /// the ellipse turned by `phi`.
    fn sweep(&mut self, c: Point, r: Point, phi: f64, from: f64, sweep: f64) {
        let size = r.0.max(r.1);
        let step = 2.0 * sqrt((2.0 * self.near / size.max(self.near)).min(1.0));
        let n = ceil(sweep.abs() / step).clamp(1.0, 180.0) as usize;
        for i in 1..=n {
            let t = from + sweep * i as f64 / n as f64;
            let (x, y) = (r.0 * cos(t), r.1 * sin(t));
            self.line_to((c.0 + x * cos(phi) - y * sin(phi), c.1 + x * sin(phi) + y * cos(phi)));
        }
    }

    /// The `A` command, from the current point to `p` (SVG 1.1, F.6.5).
    fn arc_to(&mut self, r: Point, degrees: f64, large: bool, positive: bool, p: Point) {
        let o = self.at;
        let (mut rx, mut ry) = (r.0.abs(), r.1.abs());
        if rx < 1e-9 || ry < 1e-9 || o == p {
            return self.line_to(p);
        }
        let phi = degrees * PI / 180.0;
        let (dx, dy) = ((o.0 - p.0) / 2.0, (o.1 - p.1) / 2.0);
        let x = cos(phi) * dx + sin(phi) * dy;
        let y = -sin(phi) * dx + cos(phi) * dy;
        let over = x * x / (rx * rx) + y * y / (ry * ry);
        if over > 1.0 {
            rx *= sqrt(over);
            ry *= sqrt(over);
        }
        let below = rx * rx * y * y + ry * ry * x * x;
        let mut k = sqrt(((rx * rx * ry * ry - below) / below).max(0.0));
        if large == positive {
            k = -k;
        }
        let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
        let centre = (cos(phi) * cx - sin(phi) * cy + (o.0 + p.0) / 2.0, sin(phi) * cx + cos(phi) * cy + (o.1 + p.1) / 2.0);
        let from = atan2((y - cy) / ry, (x - cx) / rx);
        let mut turn = atan2((-y - cy) / ry, (-x - cx) / rx) - from;
        if positive && turn < 0.0 {
            turn += 2.0 * PI;
        } else if !positive && turn > 0.0 {
            turn -= 2.0 * PI;
        }
        self.sweep(centre, (rx, ry), phi, from, turn);
        if let Some(last) = self.subs.last_mut().and_then(|s| s.points.last_mut()) {
            *last = p;
        }
        self.at = p;
    }

    pub fn close(&mut self) {
        if let Some(s) = self.subs.last_mut() {
            s.closed = true;
        }
        self.at = self.start;
    }

    /// The `d` attribute of a path; drawing stops at the first mistake.
    pub fn data(&mut self, d: &str) {
        let mut scan = Scan::new(d);
        let mut command = 0u8;
        // The second control point of the last curve, for `S` and `T`.
        let mut cubic: Option<Point> = None;
        let mut quad: Option<Point> = None;
        while self.total < MAX_POINTS {
            let Some(b) = scan.peek() else { break };
            if b.is_ascii_alphabetic() {
                command = b;
                scan.at += 1;
            } else if command == 0 || command.eq_ignore_ascii_case(&b'z') {
                break;
            }
            let base = if command.is_ascii_lowercase() { self.at } else { (0.0, 0.0) };
            let point = |s: &mut Scan<'_>| Some((s.number()? + base.0, s.number()? + base.1));
            let mirror = |c: Option<Point>, at: Point| c.map_or(at, |c| (2.0 * at.0 - c.0, 2.0 * at.1 - c.1));
            let (mut new_cubic, mut new_quad) = (None, None);
            let done = (|| {
                match command.to_ascii_uppercase() {
                    b'M' => {
                        let p = point(&mut scan)?;
                        self.move_to(p);
                        // Further pairs are lines.
                        command = if command == b'm' { b'l' } else { b'L' };
                    }
                    b'L' => self.line_to(point(&mut scan)?),
                    b'H' => self.line_to((scan.number()? + base.0, self.at.1)),
                    b'V' => self.line_to((self.at.0, scan.number()? + base.1)),
                    b'C' => {
                        let (a, b, p) = (point(&mut scan)?, point(&mut scan)?, point(&mut scan)?);
                        new_cubic = Some(b);
                        self.cubic_to(a, b, p);
                    }
                    b'S' => {
                        let (b, p) = (point(&mut scan)?, point(&mut scan)?);
                        new_cubic = Some(b);
                        self.cubic_to(mirror(cubic, self.at), b, p);
                    }
                    b'Q' => {
                        let (q, p) = (point(&mut scan)?, point(&mut scan)?);
                        new_quad = Some(q);
                        self.quad_to(q, p);
                    }
                    b'T' => {
                        let p = point(&mut scan)?;
                        let q = mirror(quad, self.at);
                        new_quad = Some(q);
                        self.quad_to(q, p);
                    }
                    b'A' => {
                        let r = (scan.number()?, scan.number()?);
                        let turn = scan.number()?;
                        let (large, positive) = (scan.flag()?, scan.flag()?);
                        self.arc_to(r, turn, large, positive, point(&mut scan)?);
                    }
                    b'Z' => self.close(),
                    _ => return None,
                }
                Some(())
            })();
            if done.is_none() {
                break;
            }
            cubic = new_cubic;
            quad = new_quad;
        }
    }

    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) {
        let (rx, ry) = (rx.clamp(0.0, w / 2.0), ry.clamp(0.0, h / 2.0));
        self.move_to((x + rx, y));
        let corners = [
            ((x + w - rx, y), (x + w - rx, y + ry), -0.5),
            ((x + w, y + h - ry), (x + w - rx, y + h - ry), 0.0),
            ((x + rx, y + h), (x + rx, y + h - ry), 0.5),
            ((x, y + ry), (x + rx, y + ry), 1.0),
        ];
        for (to, centre, from) in corners {
            self.line_to(to);
            if rx > 0.0 && ry > 0.0 {
                self.sweep(centre, (rx, ry), 0.0, from * PI, PI / 2.0);
            }
        }
        self.close();
    }

    fn ellipse(&mut self, c: Point, r: Point) {
        self.move_to((c.0 + r.0, c.1));
        self.sweep(c, r, 0.0, 0.0, 2.0 * PI);
        self.close();
    }
}

// ---- Strokes ----

#[derive(Clone, Copy, PartialEq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Join {
    /// A tip, no longer than this many times the pen's width.
    Miter(f64),
    Round,
    Bevel,
}

/// The dashes of an outline: `lens` are the lengths drawn and left out in
/// turn, the first `from` of them gone already.
pub fn dashes(path: &Path, lens: &[f64], from: f64) -> Path {
    let mut out = Path::new(path.near);
    let whole: f64 = lens.iter().sum::<f64>() * if lens.len() % 2 == 1 { 2.0 } else { 1.0 };
    let bad = !whole.is_finite() || whole < 1e-3 || lens.iter().any(|l| *l < 0.0);
    for sub in &path.subs {
        let mut points = sub.points.clone();
        if bad {
            out.subs.push(Sub { points, closed: sub.closed });
            continue;
        }
        if sub.closed {
            points.push(points[0]);
        }
        let mut left = from - floor(from / whole) * whole;
        let mut i = 0;
        while left >= lens[i % lens.len()] {
            left -= lens[i % lens.len()];
            i += 1;
        }
        left = lens[i % lens.len()] - left;
        if i % 2 == 0 {
            out.move_to(points[0]);
        }
        for w in points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let len = hypot(b.0 - a.0, b.1 - a.1);
            let mut done = 0.0;
            while len - done > left {
                done += left;
                let p = (a.0 + (b.0 - a.0) * done / len, a.1 + (b.1 - a.1) * done / len);
                if i % 2 == 0 {
                    out.line_to(p);
                } else {
                    out.move_to(p);
                }
                i += 1;
                left = lens[i % lens.len()];
                out.total += 1;
                if out.total >= MAX_POINTS {
                    return out;
                }
            }
            left -= len - done;
            if i % 2 == 0 {
                out.line_to(b);
            }
        }
    }
    out
}

/// The area a pen of width `w` covers along the outline, as pieces that all
/// turn the same way, so that filling them by winding number gives their
/// union.
pub fn stroke(path: &Path, w: f64, cap: Cap, join: Join) -> Vec<Vec<Point>> {
    let half = w / 2.0;
    let mut out = Vec::new();
    let mut total = 0;
    let mut disc = Path::new(path.near);
    disc.ellipse((0.0, 0.0), (half, half));
    let disc = disc.subs.pop().map(|s| s.points).unwrap_or_default();
    let round = |p: Point| -> Vec<Point> { disc.iter().map(|d| (d.0 + p.0, d.1 + p.1)).collect() };
    for sub in &path.subs {
        let mut points = sub.points.clone();
        if sub.closed {
            points.push(points[0]);
        }
        points.dedup_by(|a, b| hypot(a.0 - b.0, a.1 - b.1) < 1e-9);
        let last = points.len().saturating_sub(1);
        if last == 0 {
            // A dot, of a line that goes nowhere.
            if let Some(p) = points.first().filter(|_| sub.points.len() > 1 || sub.closed) {
                match cap {
                    Cap::Round => out.push(round(*p)),
                    Cap::Square => out.push(alloc::vec![(p.0 - half, p.1 - half), (p.0 + half, p.1 - half), (p.0 + half, p.1 + half), (p.0 - half, p.1 + half)]),
                    Cap::Butt => {}
                }
            }
            continue;
        }
        let along = |i: usize| {
            let (a, b) = (points[i], points[i + 1]);
            let len = hypot(b.0 - a.0, b.1 - a.1);
            ((b.0 - a.0) / len, (b.1 - a.1) / len)
        };
        for i in 0..last {
            let (mut a, mut b) = (points[i], points[i + 1]);
            let (ux, uy) = along(i);
            if cap == Cap::Square && !sub.closed {
                if i == 0 {
                    a = (a.0 - ux * half, a.1 - uy * half);
                }
                if i + 1 == last {
                    b = (b.0 + ux * half, b.1 + uy * half);
                }
            }
            let (nx, ny) = (-uy * half, ux * half);
            out.push(alloc::vec![(a.0 - nx, a.1 - ny), (b.0 - nx, b.1 - ny), (b.0 + nx, b.1 + ny), (a.0 + nx, a.1 + ny)]);
            total += 4;
            // What joins it to the next one.
            let next = if i + 1 < last { i + 1 } else if sub.closed { 0 } else { continue };
            let p = points[i + 1];
            let (vx, vy) = along(next);
            let (cross, dot) = (ux * vy - uy * vx, ux * vx + uy * vy);
            if cross.abs() < 1e-9 && dot > 0.0 {
                continue;
            }
            // The parts of a curve are too little apart to be told.
            if join == Join::Round && dot < 0.97 {
                out.push(round(p));
                total += disc.len();
                continue;
            }
            let side = if cross > 0.0 { -half } else { half };
            let (n1, n2) = ((p.0 - uy * side, p.1 + ux * side), (p.0 - vy * side, p.1 + vx * side));
            let mut piece = alloc::vec![p, n1];
            if matches!(join, Join::Miter(most) if dot > -0.9999 && 2.0 / (1.0 + dot) <= most * most) {
                let k = side / (1.0 + dot);
                piece.push((p.0 - (uy + vy) * k, p.1 + (ux + vx) * k));
            }
            piece.push(n2);
            if cross <= 0.0 {
                piece.reverse();
            }
            total += 4;
            out.push(piece);
        }
        if cap == Cap::Round && !sub.closed {
            out.push(round(points[0]));
            out.push(round(points[last]));
            total += disc.len() * 2;
        }
        if total >= MAX_POINTS {
            break;
        }
    }
    out
}

// ---- Painting ----

struct Gradient {
    radial: bool,
    /// From pixels back to the gradient's own space.
    back: Matrix,
    at: [f64; 4],
    stops: Vec<(f64, Color)>,
    spread_repeat: bool,
    spread_reflect: bool,
}

impl Gradient {
    fn color_at(&self, p: Point) -> Color {
        let (x, y) = self.back.apply(p);
        let [a, b, c, d] = self.at;
        let mut t = if self.radial {
            hypot(x - a, y - b) / c.max(1e-9)
        } else {
            let (dx, dy) = (c - a, d - b);
            ((x - a) * dx + (y - b) * dy) / (dx * dx + dy * dy).max(1e-12)
        };
        if self.spread_repeat {
            t -= floor(t);
        } else if self.spread_reflect {
            let u = t - 2.0 * floor(t / 2.0);
            t = if u > 1.0 { 2.0 - u } else { u };
        }
        let after = self.stops.iter().position(|s| s.0 >= t);
        match after {
            Some(0) => self.stops[0].1,
            None => self.stops[self.stops.len() - 1].1,
            Some(i) => {
                let ((t0, c0), (t1, c1)) = (self.stops[i - 1], self.stops[i]);
                let k = ((t - t0) / (t1 - t0).max(1e-9)).clamp(0.0, 1.0);
                let mix = |shift: u32| {
                    let (u, v) = ((c0.rgb >> shift & 0xFF) as f64, (c1.rgb >> shift & 0xFF) as f64);
                    ((u + (v - u) * k) as u32) << shift
                };
                Color { rgb: mix(16) | mix(8) | mix(0), a: c0.a + (c1.a - c0.a) * k }
            }
        }
    }
}

enum Paint {
    Solid(Color),
    Gradient(Gradient),
}

/// `p` over `to`, neither multiplied by its alpha.
fn lay_over(to: u32, p: u32) -> u32 {
    let (a, b) = (p >> 24, to >> 24);
    if a == 0 {
        return to;
    }
    let under = b * (255 - a) / 255;
    let all = a + under;
    let part = |i: u32| ((p >> i & 255) * a + (to >> i & 255) * under) / all;
    all << 24 | part(16) << 16 | part(8) << 8 | part(0)
}

/// How much of each pixel of a `w` by `h` picture the polygons (in pixels)
/// cover, a row at a time: `row(y, x, cover)`, where any.
pub fn scan(w: usize, h: usize, polygons: &[Vec<Point>], even_odd: bool, row: &mut dyn FnMut(usize, usize, &[f32])) {
    // Every edge, going down: its top, bottom, x at the top, slope, direction.
    let mut edges = Vec::new();
    for poly in polygons {
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[if i + 1 == poly.len() { 0 } else { i + 1 }]);
            if a.1 == b.1 || !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) {
                continue;
            }
            let (top, low, dir) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
            if low.1 > 0.0 && top.1 < h as f64 {
                edges.push((top.1, low.1, top.0, (low.0 - top.0) / (low.1 - top.1), dir));
            }
        }
    }
    if edges.is_empty() || w == 0 {
        return;
    }
    edges.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let samples = if edges.len() < 3000 { SAMPLES * 2 } else { SAMPLES };
    let part = 1.0 / samples as f32;
    let wide = w as f64;
    let first = floor(edges[0].0).max(0.0) as usize;
    // How much each pixel differs from the one before it.
    let mut steps = alloc::vec![0f32; w + 2];
    let mut cover = alloc::vec![0f32; w];
    let mut live: Vec<usize> = Vec::new();
    let mut next = 0;
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for y in first..h {
        while next < edges.len() && edges[next].0 < (y + 1) as f64 {
            live.push(next);
            next += 1;
        }
        live.retain(|&i| edges[i].1 > y as f64);
        if live.is_empty() {
            if next == edges.len() {
                break;
            }
            continue;
        }
        let (mut low, mut high) = (w, 0);
        for s in 0..samples {
            let at = y as f64 + (s as f64 + 0.5) / samples as f64;
            crossings.clear();
            for &i in &live {
                let (top, bottom, x, slope, dir) = edges[i];
                if at >= top && at < bottom {
                    crossings.push((x + (at - top) * slope, dir));
                }
            }
            if crossings.len() > 1 {
                crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            }
            let mut winding = 0;
            let mut from = 0.0;
            for &(x, dir) in &crossings {
                let inside = |n: i32| if even_odd { n & 1 != 0 } else { n != 0 };
                let was = inside(winding);
                winding += dir;
                if !was && inside(winding) {
                    from = x;
                } else if was && !inside(winding) {
                    let (a, b) = (from.clamp(0.0, wide), x.clamp(0.0, wide));
                    if b > a {
                        let (i, j) = (a as usize, b as usize);
                        let (p, q) = ((a - i as f64) as f32 * part, (b - j as f64) as f32 * part);
                        steps[i] += part - p;
                        steps[i + 1] += p;
                        steps[j] -= part - q;
                        steps[j + 1] -= q;
                        low = low.min(i);
                        high = high.max((j + 1).min(w));
                    }
                }
            }
        }
        if low < high {
            let mut sum = 0.0;
            for (c, d) in cover[low..high].iter_mut().zip(&mut steps[low..high]) {
                sum += core::mem::take(d);
                *c = sum.clamp(0.0, 1.0);
            }
            steps[high] = 0.0;
            steps[high + 1] = 0.0;
            row(y, low, &cover[low..high]);
        }
    }
}

/// Fills the polygons (already in pixels) with `paint` at `opacity`.
fn fill(px: &mut [u32], w: usize, h: usize, polygons: &[Vec<Point>], even_odd: bool, paint: &Paint, opacity: f64) {
    scan(w, h, polygons, even_odd, &mut |y, from, cover| {
        for (i, cov) in cover.iter().enumerate() {
            // Not what rounding left.
            if *cov < 0.002 {
                continue;
            }
            let x = from + i;
            let c = match paint {
                Paint::Solid(c) => *c,
                Paint::Gradient(g) => g.color_at((x as f64 + 0.5, y as f64 + 0.5)),
            };
            let a = (c.a * opacity * f64::from(*cov)).clamp(0.0, 1.0);
            over(&mut px[y * w + x], c.rgb, (a * 255.0 + 0.5) as u32);
        }
    });
}

/// `rgb` at alpha `a` over the pixel, neither premultiplied.
fn over(to: &mut u32, rgb: u32, a: u32) {
    if a == 0 {
        return;
    }
    let under = (*to >> 24) * (255 - a) / 255;
    let out = a + under;
    let mix = |shift: u32| (((rgb >> shift & 0xFF) * a + (*to >> shift & 0xFF) * under + out / 2) / out) << shift;
    *to = out << 24 | mix(16) | mix(8) | mix(0);
}

/// What base64 says, whatever else is between.
fn unbase(s: &str) -> Vec<u8> {
    let (mut out, mut held, mut bits) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0);
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        held = held << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    out
}

// ---- The document ----

/// What a shape inherits from the elements around it.
#[derive(Clone)]
struct Style {
    fill: String,
    stroke: String,
    stroke_width: f64,
    cap: Cap,
    join: Join,
    dash: Vec<f64>,
    dash_from: f64,
    even_odd: bool,
    fill_opacity: f64,
    stroke_opacity: f64,
    opacity: f64,
    color: Color,
    hidden: bool,
}

struct Rule {
    selector: String,
    declarations: Vec<(String, String)>,
}

fn declarations(s: &str) -> Vec<(String, String)> {
    s.split(';')
        .filter_map(|d| d.split_once(':'))
        .map(|(k, v)| (k.trim().into(), v.trim_end_matches("!important").trim().into()))
        .collect()
}

struct Doc {
    nodes: Vec<Node>,
    rules: Vec<Rule>,
    px: Vec<u32>,
    w: usize,
    h: usize,
    /// The viewport's size in user units, for percentages.
    view: Point,
    drawn: usize,
    visited: usize,
    masks: usize,
}

impl Doc {
    fn by_id(&self, reference: &str) -> Option<usize> {
        let id = reference.trim().strip_prefix('#')?;
        self.nodes.iter().position(|n| n.attr("id") == Some(id))
    }

    /// A property of an element: `style`, then the style sheet, then the
    /// attribute.
    fn property(&self, node: usize, name: &str) -> Option<String> {
        let n = &self.nodes[node];
        if let Some(style) = n.attr("style") {
            if let Some(d) = declarations(style).into_iter().rev().find(|d| d.0 == name) {
                return Some(d.1);
            }
        }
        let matches = |selector: &str| {
            if let Some(class) = selector.strip_prefix('.') {
                n.attr("class").is_some_and(|c| c.split_whitespace().any(|c| c == class))
            } else if let Some(id) = selector.strip_prefix('#') {
                n.attr("id") == Some(id)
            } else {
                selector == n.name
            }
        };
        // Ids beat classes, classes beat names; later rules beat earlier.
        let rank = |s: &str| match s.as_bytes().first() {
            Some(b'#') => 2,
            Some(b'.') => 1,
            _ => 0,
        };
        let mut best: Option<(u8, &str)> = None;
        for rule in &self.rules {
            if matches(&rule.selector) && best.is_none_or(|b| rank(&rule.selector) >= b.0) {
                if let Some(d) = rule.declarations.iter().rev().find(|d| d.0 == name) {
                    best = Some((rank(&rule.selector), &d.1));
                }
            }
        }
        best.map(|b| b.1.into()).or_else(|| n.attr(name).map(String::from))
    }

    fn style(&self, node: usize, above: &Style) -> Style {
        let mut s = above.clone();
        let own = |name: &str| self.property(node, name).filter(|v| v != "inherit");
        let share = |v: String| length(&v, 1.0).map(|v| v.clamp(0.0, 1.0));
        if let Some(c) = own("color").and_then(|v| color(&v)) {
            s.color = c;
        }
        if let Some(v) = own("fill") {
            s.fill = v;
        }
        if let Some(v) = own("stroke") {
            s.stroke = v;
        }
        if let Some(v) = own("stroke-width").and_then(|v| length(&v, hypot(self.view.0, self.view.1) / 1.414)) {
            s.stroke_width = v;
        }
        if let Some(v) = own("stroke-linecap") {
            s.cap = match v.as_str() {
                "round" => Cap::Round,
                "square" => Cap::Square,
                _ => Cap::Butt,
            };
        }
        if let Some(v) = own("stroke-linejoin") {
            s.join = match v.as_str() {
                "round" => Join::Round,
                "bevel" => Join::Bevel,
                _ => Join::Miter(4.0),
            };
        }
        if let (Join::Miter(m), Some(v)) = (&mut s.join, own("stroke-miterlimit").and_then(|v| length(&v, 1.0))) {
            *m = v;
        }
        if let Some(v) = own("stroke-dasharray") {
            s.dash = if v == "none" { Vec::new() } else { numbers(&v) };
        }
        if let Some(v) = own("stroke-dashoffset").and_then(|v| length(&v, 1.0)) {
            s.dash_from = v;
        }
        if let Some(v) = own("fill-rule") {
            s.even_odd = v == "evenodd";
        }
        if let Some(v) = own("fill-opacity").and_then(share) {
            s.fill_opacity = v;
        }
        if let Some(v) = own("stroke-opacity").and_then(share) {
            s.stroke_opacity = v;
        }
        // Group opacity is applied to each shape, not to the group as one.
        if let Some(v) = own("opacity").and_then(share) {
            s.opacity *= v;
        }
        if own("display").as_deref() == Some("none") {
            s.opacity = 0.0;
        }
        if let Some(v) = own("visibility") {
            s.hidden = v != "visible";
        }
        s
    }

    fn number(&self, node: usize, name: &str, whole: f64) -> Option<f64> {
        self.property(node, name).and_then(|v| length(&v, whole))
    }

    /// The paint `value` names, for a shape with bounding box `bounds` drawn
    /// through `m`.
    fn paint(&self, value: &str, style: &Style, m: Matrix, bounds: [f64; 4]) -> Option<Paint> {
        let value = value.trim();
        if value == "none" {
            return None;
        }
        if value.eq_ignore_ascii_case("currentColor") {
            return Some(Paint::Solid(style.color));
        }
        if let Some(rest) = value.strip_prefix("url(") {
            let (url, fallback) = rest.split_once(')')?;
            return self
                .gradient(url.trim_matches(['"', '\'']), m, bounds)
                .or_else(|| self.paint(fallback, style, m, bounds));
        }
        color(value).map(Paint::Solid)
    }

    fn gradient(&self, url: &str, m: Matrix, bounds: [f64; 4]) -> Option<Paint> {
        // A gradient may take what it lacks from the ones it refers to.
        let mut chain = Vec::new();
        let mut next = self.by_id(url);
        while let Some(i) = next.filter(|i| chain.len() < 8 && !chain.contains(i)) {
            chain.push(i);
            let n = &self.nodes[i];
            next = n.attr("href").or_else(|| n.attr("xlink:href")).and_then(|r| self.by_id(r));
        }
        let kind = self.nodes[*chain.first()?].name.as_str();
        if kind != "linearGradient" && kind != "radialGradient" {
            return None;
        }
        let radial = kind == "radialGradient";
        let attr = |name: &str| chain.iter().find_map(|&i| self.nodes[i].attr(name));
        let user = attr("gradientUnits") == Some("userSpaceOnUse");
        let whole = |of: f64| if user { of } else { 1.0 };
        let get = |name: &str, or: &str, of: f64| length(attr(name).unwrap_or(or), whole(of)).unwrap_or(0.0);
        let (vw, vh) = self.view;
        let at = if radial {
            [get("cx", "50%", vw), get("cy", "50%", vh), get("r", "50%", hypot(vw, vh) / 1.414), 0.0]
        } else {
            [get("x1", "0", vw), get("y1", "0", vh), get("x2", "100%", vw), get("y2", "0", vh)]
        };
        let mut stops: Vec<(f64, Color)> = Vec::new();
        let holder = chain.iter().find(|&&i| self.nodes[i].children.iter().any(|&c| self.nodes[c].name == "stop"))?;
        for &c in &self.nodes[*holder].children {
            if self.nodes[c].name != "stop" || stops.len() >= 64 {
                continue;
            }
            let offset = self.number(c, "offset", 1.0).unwrap_or(0.0).clamp(0.0, 1.0);
            let offset = offset.max(stops.last().map_or(0.0, |s| s.0));
            let mut shade = self.property(c, "stop-color").and_then(|v| color(&v)).unwrap_or(BLACK);
            shade.a *= self.number(c, "stop-opacity", 1.0).unwrap_or(1.0).clamp(0.0, 1.0);
            stops.push((offset, shade));
        }
        if stops.is_empty() {
            return None;
        }
        let mut to = m;
        if !user {
            let [x0, y0, x1, y1] = bounds;
            to = to.then(Matrix { a: (x1 - x0).max(1e-9), b: 0.0, c: 0.0, d: (y1 - y0).max(1e-9), e: x0, f: y0 });
        }
        if let Some(t) = attr("gradientTransform") {
            to = to.then(transform(t));
        }
        let spread = attr("spreadMethod");
        Some(Paint::Gradient(Gradient {
            radial,
            back: to.invert()?,
            at,
            stops,
            spread_repeat: spread == Some("repeat"),
            spread_reflect: spread == Some("reflect"),
        }))
    }

    fn shape(&mut self, path: &Path, style: &Style, m: Matrix) {
        if style.hidden || style.opacity <= 0.0 || self.drawn >= MAX_SHAPES {
            return;
        }
        self.drawn += 1;
        let mut bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for p in path.subs.iter().flat_map(|s| &s.points) {
            bounds = [bounds[0].min(p.0), bounds[1].min(p.1), bounds[2].max(p.0), bounds[3].max(p.1)];
        }
        if bounds[0] > bounds[2] {
            return;
        }
        let device = |polygons: Vec<Vec<Point>>| -> Vec<Vec<Point>> { polygons.into_iter().map(|p| p.into_iter().map(|p| m.apply(p)).collect()).collect() };
        if let Some(id) = self.pattern(&style.fill) {
            let polygons = device(path.subs.iter().map(|s| s.points.clone()).collect());
            self.tiles(id, style, m, bounds, &polygons);
        } else if let Some(paint) = self.paint(&style.fill, style, m, bounds) {
            let polygons = device(path.subs.iter().map(|s| s.points.clone()).collect());
            fill(&mut self.px, self.w, self.h, &polygons, style.even_odd, &paint, style.opacity * style.fill_opacity);
        }
        if style.stroke_width > 0.0 {
            if let Some(paint) = self.paint(&style.stroke, style, m, bounds) {
                let cut = (!style.dash.is_empty()).then(|| dashes(path, &style.dash, style.dash_from));
                let polygons = device(stroke(cut.as_ref().unwrap_or(path), style.stroke_width, style.cap, style.join));
                fill(&mut self.px, self.w, self.h, &polygons, false, &paint, style.opacity * style.stroke_opacity);
            }
        }
    }

    /// The pattern `value` names.
    fn pattern(&self, value: &str) -> Option<usize> {
        let id = self.by_id(value.trim().strip_prefix("url(")?.split(')').next()?.trim_matches(['"', '\'']))?;
        (self.nodes[id].name == "pattern" && self.masks < 40).then_some(id)
    }

    /// Fills `polygons` with the tiles of the pattern `id`.
    fn tiles(&mut self, id: usize, style: &Style, m: Matrix, b: [f64; 4], polygons: &[Vec<Point>]) {
        self.masks += 1;
        let (bw, bh) = (b[2] - b[0], b[3] - b[1]);
        let boxed = |doc: &Doc, name: &str, other: bool| doc.nodes[id].attr(name).map_or(other, |v| v == "objectBoundingBox");
        let (vw, vh) = self.view;
        let (x, y, w, h);
        if boxed(self, "patternUnits", true) {
            let v = |name: &str| self.number(id, name, 1.0).unwrap_or(0.0);
            (x, y, w, h) = (b[0] + v("x") * bw, b[1] + v("y") * bh, v("width") * bw, v("height") * bh);
        } else {
            let v = |name: &str, whole: f64| self.number(id, name, whole).unwrap_or(0.0);
            (x, y, w, h) = (v("x", vw), v("y", vh), v("width", vw), v("height", vh));
        }
        if !(w > 0.0 && h > 0.0) {
            return;
        }
        let m = self.nodes[id].attr("patternTransform").map_or(m, |t| m.then(transform(t)));
        let scaled = boxed(self, "patternContentUnits", false);
        let first = ((b[0] - x) / w, (b[1] - y) / h);
        let last = ((b[2] - x) / w, (b[3] - y) / h);
        let down = |v: f64| justmath::floor(v + 1e-6) as i64;
        let plain = Style { fill: "black".into(), stroke: "none".into(), stroke_width: 1.0, cap: Cap::Butt, join: Join::Miter(4.0), dash: Vec::new(), dash_from: 0.0, even_odd: false, fill_opacity: 1.0, stroke_opacity: 1.0, opacity: 1.0, color: style.color, hidden: false };
        let inside = self.style(id, &plain);
        let blank = alloc::vec![0; self.px.len()];
        let under = core::mem::replace(&mut self.px, blank);
        let old = self.view;
        let mut left = 400;
        for j in down(first.1)..=down(last.1 - 2e-6) {
            for i in down(first.0)..=down(last.0 - 2e-6) {
                left -= 1;
                if left < 0 {
                    break;
                }
                let at = m.then(translate(x + i as f64 * w, y + j as f64 * h));
                let at = if self.nodes[id].attr("viewBox").is_some() {
                    at.then(self.fit(id, (w, h)))
                } else if scaled {
                    at.then(Matrix { a: bw, d: bh, ..IDENTITY })
                } else {
                    at.then(translate(-x, -y))
                };
                for k in self.nodes[id].children.clone() {
                    self.draw(k, &inside, at, 20);
                }
                self.view = old;
            }
        }
        let tile = core::mem::replace(&mut self.px, under);
        let (px, w, share) = (&mut self.px, self.w, style.opacity * style.fill_opacity);
        scan(w, self.h, polygons, style.even_odd, &mut |y, from, cover| {
            for (i, cov) in cover.iter().enumerate().filter(|(_, c)| **c >= 0.002) {
                let p = tile[y * w + from + i];
                let a = f64::from(p >> 24) * share * f64::from(*cov);
                over(&mut px[y * w + from + i], p & 0xFF_FFFF, (a + 0.5) as u32);
            }
        });
    }

    /// Draws a picture that the file holds, in the box `to`.
    fn image(&mut self, node: usize, m: Matrix, to: [f64; 4], opacity: f64) {
        let n = &self.nodes[node];
        let Some(data) = n.attr("href").or_else(|| n.attr("xlink:href")).and_then(|v| v.trim().strip_prefix("data:")?.split_once("base64,")).map(|v| unbase(v.1)) else { return };
        if sniff(&data) || self.masks >= 40 {
            return;
        }
        self.masks += 1;
        let Some(c) = crate::decode(&data) else { return };
        let (mut w, mut h) = (c.pixel_width().max(1) as usize, c.pixel_height().max(1) as usize);
        let mut src: Vec<u32> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| c.pixel(x as i32, y as i32)).collect();
        let [x, y, mut bw, mut bh] = to;
        (bw, bh) = (if bw > 0.0 { bw } else { w as f64 }, if bh > 0.0 { bh } else { h as f64 });
        let (sx, sy) = (bw / w as f64, bh / h as f64);
        let (kx, ky) = if n.attr("preserveAspectRatio").is_some_and(|v| v.trim() == "none") { (sx, sy) } else { (sx.min(sy), sx.min(sy)) };
        let (ox, oy) = (x + (bw - kx * w as f64) / 2.0, y + (bh - ky * h as f64) / 2.0);
        let mut m = m.then(translate(ox, oy)).then(Matrix { a: kx, d: ky, ..IDENTITY });
        // Halved while much larger than it shows.
        while m.stretch() < 0.5 && w > 1 && h > 1 {
            let (nw, nh) = (w / 2, h / 2);
            let mut half = Vec::with_capacity(nw * nh);
            for y in 0..nh {
                for x in 0..nw {
                    let four = [src[2 * y * w + 2 * x], src[2 * y * w + 2 * x + 1], src[(2 * y + 1) * w + 2 * x], src[(2 * y + 1) * w + 2 * x + 1]];
                    let a: u32 = four.iter().map(|p| p >> 24).sum();
                    let mix = |s: u32| (four.iter().map(|p| (p >> s & 255) * (p >> 24)).sum::<u32>() / a.max(1)) << s;
                    half.push((a / 4) << 24 | mix(16) | mix(8) | mix(0));
                }
            }
            m = m.then(Matrix { a: w as f64 / nw as f64, d: h as f64 / nh as f64, ..IDENTITY });
            (src, w, h) = (half, nw, nh);
        }
        let Some(back) = m.invert() else { return };
        let corners = [(0.0, 0.0), (w as f64, 0.0), (w as f64, h as f64), (0.0, h as f64)].map(|p| m.apply(p)).to_vec();
        let (px, pw) = (&mut self.px, self.w);
        scan(pw, self.h, &[corners], false, &mut |y, from, cover| {
            for (i, cov) in cover.iter().enumerate().filter(|(_, c)| **c >= 0.002) {
                let p = back.apply(((from + i) as f64 + 0.5, y as f64 + 0.5));
                let p = src[(p.1.max(0.0) as usize).min(h - 1) * w + (p.0.max(0.0) as usize).min(w - 1)];
                over(&mut px[y * pw + from + i], p & 0xFF_FFFF, (f64::from(p >> 24) * opacity * f64::from(*cov) + 0.5) as u32);
            }
        });
    }

    /// Draws a node through its mask and its clip path, if it has them.
    fn draw(&mut self, node: usize, above: &Style, m: Matrix, depth: usize) {
        let cut = |name: &str| {
            let v = self.property(node, name)?;
            self.by_id(v.trim().strip_prefix("url(")?.trim_end_matches(')').trim_matches(['"', '\'']))
        };
        let cuts = [cut("clip-path"), cut("mask")];
        if cuts == [None, None] || depth > 32 || self.masks >= 40 {
            return self.draw_whole(node, above, m, depth);
        }
        self.masks += 1;
        let m2 = self.nodes[node].attr("transform").map_or(m, |t| m.then(transform(t)));
        let blank = || alloc::vec![0; self.px.len()];
        let (mut under, blank2) = (blank(), blank());
        core::mem::swap(&mut self.px, &mut under);
        self.draw_whole(node, above, m, depth);
        let mut above_px = core::mem::replace(&mut self.px, blank2);
        for (i, id) in cuts.into_iter().enumerate() {
            let Some(id) = id else { continue };
            let plain = Style { fill: "black".into(), stroke: "none".into(), stroke_width: 1.0, cap: Cap::Butt, join: Join::Miter(4.0), dash: Vec::new(), dash_from: 0.0, even_odd: false, fill_opacity: 1.0, stroke_opacity: 1.0, opacity: 1.0, color: BLACK, hidden: false };
            let style = self.style(id, &plain);
            let whole = self.property(id, if i == 0 { "clipPathUnits" } else { "maskContentUnits" }).as_deref() != Some("objectBoundingBox");
            let light = i == 1 && self.property(id, "mask-type").as_deref() != Some("alpha");
            if whole {
                let kids = self.nodes[id].children.clone();
                for k in kids {
                    if i == 0 {
                        // Only the shape counts.
                        let solid = Style { even_odd: self.property(k, "clip-rule").as_deref() == Some("evenodd"), ..style.clone() };
                        self.draw(k, &solid, m2, depth + 1);
                    } else {
                        self.draw(k, &style, m2, depth + 1);
                    }
                }
                for (p, c) in above_px.iter_mut().zip(&mut self.px) {
                    let mut a = *c >> 24;
                    if light {
                        a = a * ((*c >> 16 & 255) * 54 + (*c >> 8 & 255) * 183 + (*c & 255) * 19) / (255 * 256);
                    }
                    *p = *p & 0xFF_FFFF | ((*p >> 24) * a / 255) << 24;
                    *c = 0;
                }
            }
        }
        self.px = under;
        for (to, p) in self.px.iter_mut().zip(above_px) {
            *to = lay_over(*to, p);
        }
    }

    /// Makes what `node` shows fill `size`, through its view box.
    fn fit(&mut self, node: usize, size: Point) -> Matrix {
        let (m, view) = fitted(&self.nodes[node], size);
        self.view = view;
        m
    }

    fn draw_whole(&mut self, node: usize, above: &Style, m: Matrix, depth: usize) {
        self.visited += 1;
        if depth > 32 || self.visited > MAX_NODES {
            return;
        }
        let style = self.style(node, above);
        if style.opacity <= 0.0 {
            return;
        }
        let m = match self.nodes[node].attr("transform") {
            Some(t) => m.then(transform(t)),
            None => m,
        };
        let (vw, vh) = self.view;
        let v = |doc: &Doc, name: &str, whole: f64| doc.number(node, name, whole).unwrap_or(0.0);
        let mut path = Path::new(0.2 / m.stretch().max(1e-6));
        match self.nodes[node].name.as_str() {
            "g" | "a" | "svg" | "switch" | "symbol" => {
                let inner = depth > 0 && self.nodes[node].name == "svg";
                let old = self.view;
                let m = if inner {
                    let at = translate(v(self, "x", vw), v(self, "y", vh));
                    let size = (self.number(node, "width", vw).unwrap_or(vw), self.number(node, "height", vh).unwrap_or(vh));
                    m.then(at).then(self.fit(node, size))
                } else {
                    m
                };
                for child in self.nodes[node].children.clone() {
                    if self.nodes[child].name != "symbol" {
                        self.draw(child, &style, m, depth + 1);
                    }
                }
                self.view = old;
                return;
            }
            "use" => {
                let n = &self.nodes[node];
                let to = n.attr("href").or_else(|| n.attr("xlink:href")).and_then(|r| self.by_id(r));
                if let Some(to) = to {
                    let m = m.then(translate(v(self, "x", vw), v(self, "y", vh)));
                    let (w, h) = (self.number(node, "width", vw), self.number(node, "height", vh));
                    match self.nodes[to].name.as_str() {
                        "symbol" => {
                            let old = self.view;
                            let size = (w.or(self.number(to, "width", vw)).unwrap_or(vw), h.or(self.number(to, "height", vh)).unwrap_or(vh));
                            let m = m.then(self.fit(to, size));
                            self.draw(to, &style, m, depth + 8);
                            self.view = old;
                        }
                        _ => self.draw(to, &style, m, depth + 8),
                    }
                }
                return;
            }
            "image" => {
                let to = [v(self, "x", vw), v(self, "y", vh), v(self, "width", vw), v(self, "height", vh)];
                if !style.hidden {
                    self.image(node, m, to, style.opacity);
                }
                return;
            }
            "path" => path.data(self.nodes[node].attr("d").unwrap_or("")),
            "rect" => {
                let (w, h) = (v(self, "width", vw), v(self, "height", vh));
                let (rx, ry) = (self.number(node, "rx", vw), self.number(node, "ry", vh));
                if w > 0.0 && h > 0.0 {
                    let (x, y) = (v(self, "x", vw), v(self, "y", vh));
                    path.rect(x, y, w, h, rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                }
            }
            "circle" => {
                let r = v(self, "r", hypot(vw, vh) / 1.414);
                if r > 0.0 {
                    path.ellipse((v(self, "cx", vw), v(self, "cy", vh)), (r, r));
                }
            }
            "ellipse" => {
                let r = (v(self, "rx", vw), v(self, "ry", vh));
                if r.0 > 0.0 && r.1 > 0.0 {
                    path.ellipse((v(self, "cx", vw), v(self, "cy", vh)), r);
                }
            }
            "line" => {
                path.move_to((v(self, "x1", vw), v(self, "y1", vh)));
                path.line_to((v(self, "x2", vw), v(self, "y2", vh)));
            }
            name @ ("polyline" | "polygon") => {
                let closed = name == "polygon";
                let points = numbers(self.nodes[node].attr("points").unwrap_or(""));
                for (i, p) in points.as_chunks::<2>().0.iter().enumerate() {
                    match i {
                        0 => path.move_to((p[0], p[1])),
                        _ => path.line_to((p[0], p[1])),
                    }
                }
                if closed {
                    path.close();
                }
            }
            // Definitions, and what this does not draw.
            _ => return,
        }
        self.shape(&path, &style, m);
    }
}

/// Draws an SVG file at twice its own size (its longer side kept between 64
/// and 1024 pixels), so that it stays sharp when a page enlarges it.
pub fn decode(data: &[u8]) -> Option<Canvas> {
    let nodes = parse(core::str::from_utf8(data).ok()?);
    let (w, h) = natural(&nodes)?;
    let long = w.max(h);
    let scale = (long * 2.0).clamp(64.0, 1024.0) / long;
    render(nodes, w, h, scale)
}

/// Draws an SVG file to fill `w` by `h` pixels.
pub fn decode_at(data: &[u8], w: i32, h: i32) -> Option<Canvas> {
    let nodes = parse(core::str::from_utf8(data).ok()?);
    natural(&nodes)?;
    render(nodes, w.clamp(1, 4096) as f64, h.clamp(1, 4096) as f64, 1.0)
}

/// The size an SVG file asks for.
pub fn size(data: &[u8]) -> Option<(f64, f64)> {
    natural(&parse(core::str::from_utf8(data).ok()?))
}

fn natural(nodes: &[Node]) -> Option<(f64, f64)> {
    let root = *nodes[0].children.iter().find(|&&c| nodes[c].name == "svg")?;
    let side = |name: &str| nodes[root].attr(name).filter(|v| !v.trim().ends_with('%')).and_then(|v| length(v, 0.0)).filter(|&v| v > 0.0);
    let (vb_w, vb_h) = view_of(&nodes[root]).map_or((300.0, 150.0), |v| (v[2], v[3]));
    Some(match (side("width"), side("height")) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * vb_h / vb_w),
        (None, Some(h)) => (h * vb_w / vb_h, h),
        (None, None) => (vb_w, vb_h),
    })
}

fn view_of(root: &Node) -> Option<Vec<f64>> {
    root.attr("viewBox").map(numbers).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0)
}

/// The view box of `node`, fitted into `w` by `h` and placed there, and its
/// size.
fn fitted(node: &Node, (w, h): Point) -> (Matrix, Point) {
    let Some(v) = view_of(node) else { return (IDENTITY, (w, h)) };
    let (sx, sy) = (w / v[2], h / v[3]);
    let how = node.attr("preserveAspectRatio").map_or("", str::trim);
    let (sx, sy) = match how {
        p if p.starts_with("none") => (sx, sy),
        p if p.ends_with("slice") => (sx.max(sy), sx.max(sy)),
        _ => (sx.min(sy), sx.min(sy)),
    };
    let share = |least: &str, most: &str| if how.contains(least) { 0.0 } else if how.contains(most) { 1.0 } else { 0.5 };
    let at = translate((w - v[2] * sx) * share("xMin", "xMax"), (h - v[3] * sy) * share("YMin", "YMax"));
    (at.then(Matrix { a: sx, d: sy, ..IDENTITY }).then(translate(-v[0], -v[1])), (v[2], v[3]))
}

fn render(nodes: Vec<Node>, w: f64, h: f64, scale: f64) -> Option<Canvas> {
    let root = *nodes[0].children.iter().find(|&&c| nodes[c].name == "svg")?;
    let (pw, ph) = ((ceil(w * scale - 1e-6) as usize).clamp(1, 4096), (ceil(h * scale - 1e-6) as usize).clamp(1, 4096));

    let (m, view) = fitted(&nodes[root], (w, h));
    let m = Matrix { a: scale, d: scale, ..IDENTITY }.then(m);

    let mut rules = Vec::new();
    for n in nodes.iter().filter(|n| n.name == "style") {
        // Comments out, then `selectors { declarations }`.
        let mut css = String::new();
        for (i, part) in n.text.split("/*").enumerate() {
            css.push_str(if i == 0 { part } else { part.split_once("*/").map_or("", |p| p.1) });
        }
        for block in css.split('}') {
            let Some((selectors, body)) = block.split_once('{') else { continue };
            for selector in selectors.split(',') {
                if rules.len() < 500 {
                    rules.push(Rule { selector: selector.trim().into(), declarations: declarations(body) });
                }
            }
        }
    }

    let mut doc = Doc { nodes, rules, px: alloc::vec![0; pw * ph], w: pw, h: ph, view, drawn: 0, visited: 0, masks: 0 };
    let style = Style {
        fill: "black".into(),
        stroke: "none".into(),
        stroke_width: 1.0,
        cap: Cap::Butt,
        join: Join::Miter(4.0),
        dash: Vec::new(),
        dash_from: 0.0,
        even_odd: false,
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
        opacity: 1.0,
        color: BLACK,
        hidden: false,
    };
    doc.draw(root, &style, m, 0);
    Some(Canvas::from_pixels(pw as i32, ph as i32, doc.px))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(body: &str) -> Canvas {
        let file = alloc::format!("<svg xmlns='http://www.w3.org/2000/svg' width='32' height='32'>{body}</svg>");
        assert!(sniff(file.as_bytes()));
        decode(file.as_bytes()).expect("decodes")
    }

    /// The pixel under the point (x, y) of the 32 by 32 drawing.
    fn at(c: &Canvas, x: usize, y: usize) -> u32 {
        c.px[(y * 2) * c.w as usize + x * 2]
    }

    #[test]
    fn a_symbol_fills_its_place() {
        let c = draw("<defs><symbol id='s' viewBox='0 -960 960 960'><rect y='-960' width='960' height='960'/></symbol></defs><use href='#s' width='16' height='16'/>");
        assert!(c.pixel(8, 8) >> 24 > 200);
        assert_eq!(c.pixel(c.w - 2, c.h - 2) >> 24, 0);
    }

    #[test]
    fn patterns_repeat_what_they_hold() {
        let c = draw("<pattern id='p' width='4' height='4' patternUnits='userSpaceOnUse'><rect width='2' height='4' fill='#f00'/></pattern><rect width='32' height='32' fill='url(#p)'/>");
        assert_eq!((at(&c, 1, 1), at(&c, 3, 1) >> 24, at(&c, 9, 20)), (0xFFFF_0000, 0, 0xFFFF_0000));
    }

    #[test]
    fn shapes_and_transforms() {
        let c = draw("<rect x='2' y='2' width='10' height='10' fill='#f00'/><g transform='translate(16 16)'><circle cx='8' cy='8' r='6' style='fill: blue'/></g>");
        assert_eq!((c.w, c.h), (64, 64));
        assert_eq!(at(&c, 5, 5), 0xFFFF_0000);
        assert_eq!(at(&c, 24, 24), 0xFF00_00FF);
        assert_eq!(at(&c, 20, 5), 0);
    }

    #[test]
    fn paths_holes_and_strokes() {
        let c = draw("<path fill-rule='evenodd' d='M2 2h28v28h-28z M10 10h12v12H10z'/><path d='M0 16a1 1 0 0132 0' fill='none' stroke='lime' stroke-width='4'/>");
        assert_eq!(at(&c, 5, 25), 0xFF00_0000);
        assert_eq!(at(&c, 16, 16), 0);
        assert_eq!(at(&c, 16, 1), 0xFF00_FF00);
    }

    #[test]
    fn gradients_classes_and_use() {
        let c = draw("<style>.a{fill:url(#g)}</style><defs><linearGradient id='g'><stop offset='0' stop-color='white'/><stop offset='1' stop-color='black'/></linearGradient><rect id='r' width='32' height='8'/></defs><use href='#r' class='a'/>");
        assert!(at(&c, 1, 4) & 0xFF > 0xE0);
        assert!(at(&c, 30, 4) & 0xFF < 0x20);
        assert_eq!(at(&c, 16, 20), 0);
    }

    #[test]
    fn hostile_files_end() {
        draw("<g id='a'><use href='#a'/><use href='#a'/></g>");
        draw("<path d='M0 0 C 1e99 1 1 1 2 2 A -1 0 9 9 9 9'/><rect width='1e9' height='1e9' rx='1e9'/>");
        assert!(decode(b"<svg").is_some_and(|c| c.w > 0));
        assert!(decode(b"not a picture").is_none());
    }
}
