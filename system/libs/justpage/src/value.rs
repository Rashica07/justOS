//! CSS values: lengths with their arithmetic, colors, and the splitting of
//! text that everything else in the crate leans on.

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// What relative lengths are measured in.
#[derive(Clone, Copy, Debug)]
pub struct Units {
    pub em: f32,
    pub rem: f32,
    pub vw: f32,
    pub vh: f32,
    /// Hundredths of the nearest container.
    pub cw: f32,
    pub ch: f32,
    /// How large a pixel of CSS is: the page's zoom.
    pub px: f32,
}

/// A length, perhaps relative to a size known only during layout.
#[derive(Clone, Debug, PartialEq)]
pub enum Len {
    Auto,
    /// `px + percent / 100 * base`.
    Lin(f32, f32),
    Min,
    Max,
    Fit,
    Calc(Rc<Calc>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Calc {
    /// A plain number: only a factor.
    Num(f32),
    Lin(f32, f32),
    Sum(Box<Calc>, Box<Calc>, f32),
    Mul(Box<Calc>, f32),
    Least(Vec<Calc>),
    Most(Vec<Calc>),
}

impl Calc {
    fn at(&self, base: f32) -> f32 {
        match self {
            Calc::Num(n) => *n,
            Calc::Lin(px, pct) => px + pct * base / 100.0,
            Calc::Sum(a, b, k) => a.at(base) + b.at(base) * k,
            Calc::Mul(a, k) => a.at(base) * k,
            Calc::Least(all) => all.iter().map(|c| c.at(base)).fold(f32::INFINITY, f32::min),
            Calc::Most(all) => all.iter().map(|c| c.at(base)).fold(f32::NEG_INFINITY, f32::max),
        }
    }

    fn relative(&self) -> bool {
        match self {
            Calc::Num(_) => false,
            Calc::Lin(_, pct) => *pct != 0.0,
            Calc::Sum(a, b, _) => a.relative() || b.relative(),
            Calc::Mul(a, _) => a.relative(),
            Calc::Least(all) | Calc::Most(all) => all.iter().any(Calc::relative),
        }
    }

    fn number(&self) -> bool {
        match self {
            Calc::Num(_) => true,
            Calc::Lin(..) => false,
            Calc::Sum(a, b, _) => a.number() && b.number(),
            Calc::Mul(a, _) => a.number(),
            Calc::Least(all) | Calc::Most(all) => all.iter().all(Calc::number),
        }
    }
}

pub const ZERO: Len = Len::Lin(0.0, 0.0);

impl Len {
    /// The length, with percentages of `base`; `None` for a keyword.
    pub fn at(&self, base: f32) -> Option<f32> {
        match self {
            Len::Lin(px, pct) => Some(px + pct * base / 100.0),
            Len::Calc(c) => Some(c.at(base)),
            _ => None,
        }
    }

    /// The same, when percentages have nothing to refer to.
    pub fn at_opt(&self, base: Option<f32>) -> Option<f32> {
        match base {
            Some(b) => self.at(b),
            None if self.relative() => None,
            None => self.at(0.0),
        }
    }

    pub fn px(&self, base: f32) -> f32 {
        self.at(base).unwrap_or(0.0)
    }

    pub fn relative(&self) -> bool {
        match self {
            Len::Lin(_, pct) => *pct != 0.0,
            Len::Calc(c) => c.relative(),
            _ => false,
        }
    }

    pub fn auto(&self) -> bool {
        matches!(self, Len::Auto)
    }
}

fn fold(c: Calc) -> Len {
    if let Calc::Lin(px, pct) = c {
        return Len::Lin(px, pct);
    }
    if c.relative() { Len::Calc(Rc::new(c)) } else { Len::Lin(c.at(0.0), 0.0) }
}

/// The number `s` starts with, and what follows it.
pub fn number(s: &str) -> Option<(f32, &str)> {
    let b = s.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let from = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - from;
    if i < b.len() && b[i] == b'.' {
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        digits += j - i - 1;
        if j > i + 1 {
            i = j;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] | 32) == b'e' {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if b.get(j).is_some_and(u8::is_ascii_digit) {
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    let n = s[..i].parse::<f32>().ok()?;
    Some((n.clamp(-1e7, 1e7), &s[i..]))
}

/// `n` with the unit `unit`, in pixels (and percent).
fn dimension(n: f32, unit: &str, u: &Units) -> Option<(f32, f32)> {
    let small = u.vw.min(u.vh);
    let px = match unit {
        "" if n == 0.0 => 0.0,
        "px" => n * u.px,
        "%" => return Some((0.0, n)),
        "em" => n * u.em,
        "rem" | "rlh" => n * u.rem,
        "vw" | "dvw" | "svw" | "lvw" | "vi" => n * u.vw,
        "cqw" | "cqi" => n * u.cw,
        "vh" | "dvh" | "svh" | "lvh" | "vb" => n * u.vh,
        "cqh" | "cqb" => n * u.ch,
        "vmin" => n * small,
        "cqmin" => n * u.cw.min(u.ch),
        "cqmax" => n * u.cw.max(u.ch),
        "vmax" => n * u.vw.max(u.vh),
        "ch" => n * u.em * 0.55,
        "ex" => n * u.em * 0.5,
        "lh" => n * u.em * 1.3,
        "cap" => n * u.em * 0.7,
        "ic" => n * u.em,
        "pt" => n * 4.0 / 3.0 * u.px,
        "pc" => n * 16.0 * u.px,
        "in" => n * 96.0 * u.px,
        "cm" => n * 96.0 / 2.54 * u.px,
        "mm" => n * 96.0 / 25.4 * u.px,
        "q" => n * 96.0 / 101.6 * u.px,
        _ => return None,
    };
    Some((px, 0.0))
}

pub fn len(s: &str, u: &Units) -> Option<Len> {
    let s = s.trim();
    if let Some((n, unit)) = number(s) {
        let short = if unit.len() > 5 { return None } else { unit };
        let mut low = [0u8; 5];
        for (to, from) in low.iter_mut().zip(short.bytes()) {
            *to = from.to_ascii_lowercase();
        }
        let unit = core::str::from_utf8(&low[..short.len()]).ok()?;
        return dimension(n, unit, u).map(|(px, pct)| Len::Lin(px, pct));
    }
    match s {
        "auto" => return Some(Len::Auto),
        "min-content" | "-webkit-min-content" => return Some(Len::Min),
        "max-content" | "-webkit-max-content" | "intrinsic" | "-moz-max-content" => return Some(Len::Max),
        "fit-content" | "-webkit-fit-content" | "-moz-fit-content" => return Some(Len::Fit),
        "stretch" | "-webkit-fill-available" | "-moz-available" => return Some(Len::Lin(0.0, 100.0)),
        _ => {}
    }
    if s.starts_with("fit-content(") {
        return Some(Len::Fit);
    }
    s.contains('(').then(|| calc(s, u)).flatten().filter(|c| !c.number()).map(fold)
}

/// A number, or arithmetic that gives one.
pub fn num(s: &str) -> Option<f32> {
    let s = s.trim();
    if let Some((n, rest)) = number(s) {
        return match rest {
            "" => Some(n),
            "%" => Some(n / 100.0),
            _ => None,
        };
    }
    let u = Units { em: 16.0, rem: 16.0, vw: 10.0, vh: 7.0, px: 1.0, cw: 10.0, ch: 7.0 };
    s.contains('(').then(|| calc(s, &u)).flatten().filter(Calc::number).map(|c| c.at(0.0))
}

/// The function `s` is a call of, and its arguments.
pub fn call(s: &str) -> Option<(&str, &str)> {
    let open = s.find('(')?;
    let inner = s[open + 1..].strip_suffix(')')?;
    Some((&s[..open], inner))
}

fn calc(s: &str, u: &Units) -> Option<Calc> {
    let mut p = Parser { s, at: 0, u, deep: 0 };
    let c = p.sum()?;
    p.space();
    (p.at == s.len()).then_some(c)
}

struct Parser<'a> {
    s: &'a str,
    at: usize,
    u: &'a Units,
    deep: u32,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.s.as_bytes().get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let yes = self.s.as_bytes().get(self.at) == Some(&c);
        if yes {
            self.at += 1;
        }
        yes
    }

    fn sum(&mut self) -> Option<Calc> {
        let mut a = self.product()?;
        loop {
            let k = if self.eat(b'+') {
                1.0
            } else if self.eat(b'-') {
                -1.0
            } else {
                return Some(a);
            };
            let b = self.product()?;
            a = match (&a, &b) {
                (Calc::Lin(x, p), Calc::Lin(y, q)) => Calc::Lin(x + k * y, p + k * q),
                (Calc::Num(x), Calc::Num(y)) => Calc::Num(x + k * y),
                _ => Calc::Sum(Box::new(a), Box::new(b), k),
            };
        }
    }

    fn product(&mut self) -> Option<Calc> {
        let mut a = self.atom()?;
        loop {
            let by = if self.eat(b'*') {
                let b = self.atom()?;
                if !b.number() {
                    if !a.number() {
                        return None;
                    }
                    let k = a.at(0.0);
                    a = b;
                    k
                } else {
                    b.at(0.0)
                }
            } else if self.eat(b'/') {
                let b = self.atom()?;
                // A length by a length is a number: enough for ratios.
                if !b.number() && !a.number() {
                    a = Calc::Num(a.at(0.0));
                }
                1.0 / b.at(0.0)
            } else {
                return Some(a);
            };
            let by = if by.is_finite() { by } else { 0.0 };
            a = match a {
                Calc::Num(x) => Calc::Num(x * by),
                Calc::Lin(x, p) => Calc::Lin(x * by, p * by),
                a => Calc::Mul(Box::new(a), by),
            };
        }
    }

    fn list(&mut self) -> Option<Vec<Calc>> {
        let mut out = Vec::new();
        loop {
            out.push(self.sum()?);
            if self.eat(b')') {
                return Some(out);
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    fn atom(&mut self) -> Option<Calc> {
        self.space();
        self.deep += 1;
        if self.deep > 200 {
            return None;
        }
        let rest = &self.s[self.at..];
        if let Some((n, after)) = number(rest) {
            let unit = after.find(|c: char| !(c.is_ascii_alphabetic() || c == '%')).unwrap_or(after.len());
            self.at = self.s.len() - after.len() + unit;
            if unit == 0 {
                return Some(Calc::Num(n));
            }
            let unit = after[..unit].to_ascii_lowercase();
            if let Some(k) = match unit.as_str() {
                "deg" => Some(1.0),
                "turn" => Some(360.0),
                "rad" => Some(180.0 / core::f32::consts::PI),
                "s" => Some(1000.0),
                "ms" => Some(1.0),
                _ => None,
            } {
                return Some(Calc::Num(n * k));
            }
            return dimension(n, &unit, self.u).map(|(px, pct)| Calc::Lin(px, pct));
        }
        let word = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(rest.len());
        let name = &rest[..word];
        self.at += word;
        if !rest[word..].starts_with('(') {
            return match name {
                "pi" => Some(Calc::Num(core::f32::consts::PI)),
                "e" => Some(Calc::Num(core::f32::consts::E)),
                "infinity" => Some(Calc::Num(1e7)),
                "-infinity" => Some(Calc::Num(-1e7)),
                "none" => Some(Calc::Num(0.0)),
                _ => None,
            };
        }
        self.at += 1;
        let mut args = self.list()?;
        let first = args.first()?.at(0.0);
        let second = args.get(1).map_or(1.0, |a| a.at(0.0));
        let unit = |v: f32| if args[0].number() { Calc::Num(v) } else { Calc::Lin(v, 0.0) };
        Some(match name {
            "" | "calc" | "-webkit-calc" | "-moz-calc" => args.swap_remove(0),
            "min" => Calc::Least(args),
            "max" => Calc::Most(args),
            "clamp" if args.len() == 3 => {
                let top = args.pop()?;
                let mid = args.pop()?;
                Calc::Most(Vec::from([args.pop()?, Calc::Least(Vec::from([mid, top]))]))
            }
            "abs" => unit(first.abs()),
            "sign" => Calc::Num(if first > 0.0 { 1.0 } else if first < 0.0 { -1.0 } else { 0.0 }),
            "mod" | "rem" => unit(if second != 0.0 { first % second } else { 0.0 }),
            "round" => unit(if second != 0.0 { floor(first / second + 0.5) * second } else { first }),
            "sqrt" => Calc::Num(justmath::sqrt(first.max(0.0) as f64) as f32),
            "sin" => Calc::Num(justmath::sin(first.to_radians() as f64) as f32),
            "cos" => Calc::Num(justmath::cos(first.to_radians() as f64) as f32),
            _ => return None,
        })
    }
}

pub fn floor(v: f32) -> f32 {
    let t = v as i64 as f32;
    if t > v { t - 1.0 } else { t }
}

pub fn round(v: f32) -> i32 {
    floor(v + 0.5) as i32
}

/// Splits at `sep` outside parentheses, brackets and quotes.
pub fn split(s: &str, sep: u8) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quote, mut from) = (0, 0u8, 0);
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if quote != 0 {
            if c == b'\\' {
                i += 1;
            } else if c == quote {
                quote = 0;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = c,
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
            if depth == 0 && (c == sep || (sep == b' ' && c.is_ascii_whitespace())) {
                let part = s[from..i].trim();
                if sep != b' ' || !part.is_empty() {
                    out.push(part);
                }
                from = i + 1;
            }
        }
        i += 1;
    }
    let part = s.get(from..).unwrap_or("").trim();
    if !part.is_empty() || (sep != b' ' && !out.is_empty()) {
        out.push(part);
    }
    out
}

pub fn words(s: &str) -> Vec<&str> {
    split(s, b' ')
}

/// Text without its quotes and with its escapes resolved.
pub fn unquote(s: &str) -> String {
    let s = s.trim();
    let b = s.as_bytes();
    let inner = if b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && b[b.len() - 1] == b[0] { &s[1..s.len() - 1] } else { s };
    unescape(inner)
}

pub fn unescape(s: &str) -> String {
    if !s.contains('\\') {
        return String::from(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut code = 0u32;
        let mut n = 0;
        while let Some(d) = it.peek().and_then(|c| c.to_digit(16)).filter(|_| n < 6) {
            code = code * 16 + d;
            n += 1;
            it.next();
        }
        if n == 0 {
            match it.next() {
                Some('\n') | None => {}
                Some(c) => out.push(c),
            }
        } else {
            if it.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                it.next();
            }
            out.push(char::from_u32(code).filter(|c| *c != '\0').unwrap_or('\u{FFFD}'));
        }
    }
    out
}

// ------------------------------------------------------------------ colors

/// `currentColor`: no real color has this value.
pub const CURRENT: u32 = 1;

/// `currentColor` with only `share` of its opacity. Kept as a clear color
/// too: the share that is lost is where red would be.
fn current(share: f32) -> u32 {
    CURRENT | (255 - round(share.clamp(0.0, 1.0) * 255.0) as u32) << 16
}

pub fn is_current(c: u32) -> bool {
    c >> 24 == 0 && c & 0xFFFF == CURRENT
}

/// `c`, where `currentColor` is `now`.
pub fn settle(c: u32, now: u32) -> u32 {
    match c {
        CURRENT => now,
        c if is_current(c) => fade(now, (255 - (c >> 16)) as f32 / 255.0),
        c => c,
    }
}
pub const CLEAR: u32 = 0;

pub fn argb(r: f32, g: f32, b: f32, a: f32) -> u32 {
    let ch = |v: f32| round(v.clamp(0.0, 255.0)) as u32;
    let a = ch(a * 255.0);
    if a == 0 { CLEAR } else { a << 24 | ch(r) << 16 | ch(g) << 8 | ch(b) }
}

pub fn color(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let mut v = [0u32; 8];
        let n = hex.len();
        if !matches!(n, 3 | 4 | 6 | 8) {
            return None;
        }
        for (to, c) in v.iter_mut().zip(hex.chars()) {
            *to = c.to_digit(16)?;
        }
        let two = |i: usize| if n < 6 { v[i] * 17 } else { v[i * 2] * 16 + v[i * 2 + 1] };
        let a = if n == 4 || n == 8 { two(3) } else { 255 };
        return Some(if a == 0 { CLEAR } else { a << 24 | two(0) << 16 | two(1) << 8 | two(2) });
    }
    if let Some((name, args)) = call(s) {
        return color_call(&name.to_ascii_lowercase(), args);
    }
    let low;
    let s = if s.bytes().any(|b| b.is_ascii_uppercase()) {
        low = s.to_ascii_lowercase();
        low.as_str()
    } else {
        s
    };
    match s {
        "transparent" => return Some(CLEAR),
        "currentcolor" => return Some(CURRENT),
        "canvas" | "field" | "window" => return Some(0xFFFF_FFFF),
        "canvastext" | "fieldtext" | "buttontext" | "windowtext" => return Some(0xFF00_0000),
        "buttonface" => return Some(0xFFEF_EFEF),
        "graytext" => return Some(0xFF80_8080),
        "highlight" => return Some(0xFF33_7AF6),
        "highlighttext" => return Some(0xFFFF_FFFF),
        "linktext" => return Some(0xFF00_00EE),
        _ => {}
    }
    NAMES.binary_search_by(|(n, _)| (*n).cmp(s)).ok().map(|i| 0xFF00_0000 | NAMES[i].1)
}

fn color_call(name: &str, args: &str) -> Option<u32> {
    if name == "light-dark" {
        return color(split(args, b',').first()?);
    }
    if name == "color-mix" {
        let parts = split(args, b',');
        let one = |s: &str| -> Option<(u32, Option<f32>)> {
            let mut share = None;
            let mut c = None;
            for w in words(s) {
                if let Some(p) = w.strip_suffix('%').and_then(num) {
                    share = Some(p / 100.0);
                } else {
                    c = color(w);
                }
            }
            c.map(|c| (c, share))
        };
        let (a, p) = one(parts.get(1)?)?;
        let (b, q) = one(parts.get(2)?)?;
        let (p, q) = match (p, q) {
            (Some(p), Some(q)) => (p, q),
            (Some(p), None) => (p, 1.0 - p),
            (None, Some(q)) => (1.0 - q, q),
            _ => (0.5, 0.5),
        };
        // The current color fading out: its place is kept, the share is lost.
        match (is_current(a), is_current(b)) {
            (true, true) => return Some(CURRENT),
            (true, _) => return Some(if b == CLEAR { current(p) } else { CURRENT }),
            (_, true) => return Some(if a == CLEAR { current(q) } else { CURRENT }),
            _ => {}
        }
        let part = |c: u32, sh: u32| ((c >> sh) & 255) as f32;
        let (wa, wb) = (part(a, 24) * p, part(b, 24) * q);
        let alpha = wa + wb;
        if alpha <= 0.0 {
            return Some(CLEAR);
        }
        let mix = |sh| (part(a, sh) * wa + part(b, sh) * wb) / alpha;
        return Some(argb(mix(16), mix(8), mix(0), alpha / 255.0 / (p + q).max(1.0)));
    }
    let args = if let Some(from) = args.strip_prefix("from ") {
        // Relative colors: only a new alpha for the same color.
        let mut w = words(from).into_iter();
        let c = color(w.next()?)?;
        let alpha = from.rsplit_once('/').and_then(|(_, a)| num(a)).unwrap_or(1.0);
        return Some(if is_current(c) { current(alpha) } else { fade(c, alpha) });
    } else {
        args
    };
    let (body, alpha) = match args.rsplit_once('/') {
        Some((b, a)) => (b, Some(a)),
        None => (args, None),
    };
    let mut v: Vec<&str> = if body.contains(',') { split(body, b',') } else { words(body) };
    let alpha = alpha.or_else(|| (v.len() == 4 && name != "color").then(|| v.pop()).flatten());
    let alpha = match alpha {
        Some(a) if a.trim() == "none" => 0.0,
        Some(a) => num(a)?,
        None => 1.0,
    };
    // A channel, with `full` for 100%.
    let ch = |i: usize, full: f32| -> Option<f32> {
        let s = v.get(i)?.trim();
        if s == "none" {
            return Some(0.0);
        }
        match s.strip_suffix('%') {
            Some(p) => num(p).map(|p| p / 100.0 * full),
            None => num(s),
        }
    };
    let angle = |i: usize| -> Option<f32> { v.get(i).and_then(|s| degrees(s)) };
    match name {
        "rgb" | "rgba" => Some(argb(ch(0, 255.0)?, ch(1, 255.0)?, ch(2, 255.0)?, alpha)),
        "hsl" | "hsla" => {
            let (s, l) = (ch(1, 100.0)? / 100.0, ch(2, 100.0)? / 100.0);
            let (r, g, b) = hsl(angle(0)?, s, l);
            Some(argb(r, g, b, alpha))
        }
        "hwb" => {
            let (r, g, b) = hsl(angle(0)?, 1.0, 0.5);
            let (w, k) = (ch(1, 100.0)? / 100.0, ch(2, 100.0)? / 100.0);
            let f = |c: f32| c * (1.0 - w - k).max(0.0) + w * 255.0;
            Some(argb(f(r), f(g), f(b), alpha))
        }
        "oklab" => Some(oklab(ch(0, 1.0)?, ch(1, 0.4)?, ch(2, 0.4)?, alpha)),
        "oklch" => {
            let (c, h) = (ch(1, 0.4)?, angle(2)?.to_radians() as f64);
            Some(oklab(ch(0, 1.0)?, c * justmath::cos(h) as f32, c * justmath::sin(h) as f32, alpha))
        }
        "lab" => Some(lab(ch(0, 100.0)?, ch(1, 125.0)?, ch(2, 125.0)?, alpha)),
        "lch" => {
            let (c, h) = (ch(1, 150.0)?, angle(2)?.to_radians() as f64);
            Some(lab(ch(0, 100.0)?, c * justmath::cos(h) as f32, c * justmath::sin(h) as f32, alpha))
        }
        "color" => {
            let linear = v.first()?.ends_with("-linear");
            let f = |x: f32| if linear { gamma(x) } else { x * 255.0 };
            Some(argb(f(ch(1, 1.0)?), f(ch(2, 1.0)?), f(ch(3, 1.0)?), alpha))
        }
        _ => None,
    }
}

/// `c` with its alpha multiplied by `k`.
pub fn fade(c: u32, k: f32) -> u32 {
    let a = round((c >> 24) as f32 * k.clamp(0.0, 1.0)) as u32;
    if a == 0 { CLEAR } else { a << 24 | c & 0x00FF_FFFF }
}

pub fn degrees(s: &str) -> Option<f32> {
    let s = s.trim();
    let (n, unit) = match number(s) {
        Some(x) => x,
        None => return num(s),
    };
    Some(match unit {
        "" | "deg" => n,
        "turn" => n * 360.0,
        "rad" => n * 180.0 / core::f32::consts::PI,
        "grad" => n * 0.9,
        _ => return None,
    })
}

fn hsl(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let a = s.clamp(0.0, 1.0) * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        let k = if k < 0.0 { k + 12.0 } else { k };
        (l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0
    };
    (f(0.0), f(8.0), f(4.0))
}

fn gamma(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    255.0 * if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * justmath::powf(v as f64, 1.0 / 2.4) as f32 - 0.055 }
}

fn oklab(l: f32, a: f32, b: f32, alpha: f32) -> u32 {
    let cube = |v: f32| v * v * v;
    let x = cube(l + 0.396_337_78 * a + 0.215_803_76 * b);
    let y = cube(l - 0.105_561_346 * a - 0.063_854_17 * b);
    let z = cube(l - 0.089_484_18 * a - 1.291_485_5 * b);
    argb(
        gamma(4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z),
        gamma(-1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z),
        gamma(-0.004_196_086 * x - 0.703_418_6 * y + 1.707_614_7 * z),
        alpha,
    )
}

fn lab(l: f32, a: f32, b: f32, alpha: f32) -> u32 {
    let fy = (l + 16.0) / 116.0;
    let f = |t: f32| if t > 6.0 / 29.0 { t * t * t } else { 3.0 * (6.0f32 / 29.0) * (6.0 / 29.0) * (t - 4.0 / 29.0) };
    let (x, y, z) = (0.9643 * f(fy + a / 500.0), f(fy), 0.8251 * f(fy - b / 200.0));
    argb(
        gamma(3.134_051 * x - 1.617_027 * y - 0.490_652 * z),
        gamma(-0.978_762 * x + 1.916_142 * y + 0.033_449 * z),
        gamma(0.071_942 * x - 0.228_97 * y + 1.405_218 * z),
        alpha,
    )
}

#[rustfmt::skip]
static NAMES: &[(&str, u32)] = &[
    ("aliceblue", 0xF0F8FF), ("antiquewhite", 0xFAEBD7), ("aqua", 0x00FFFF), ("aquamarine", 0x7FFFD4), ("azure", 0xF0FFFF),
    ("beige", 0xF5F5DC), ("bisque", 0xFFE4C4), ("black", 0x000000), ("blanchedalmond", 0xFFEBCD), ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2), ("brown", 0xA52A2A), ("burlywood", 0xDEB887), ("cadetblue", 0x5F9EA0), ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E), ("coral", 0xFF7F50), ("cornflowerblue", 0x6495ED), ("cornsilk", 0xFFF8DC), ("crimson", 0xDC143C),
    ("cyan", 0x00FFFF), ("darkblue", 0x00008B), ("darkcyan", 0x008B8B), ("darkgoldenrod", 0xB8860B), ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400), ("darkgrey", 0xA9A9A9), ("darkkhaki", 0xBDB76B), ("darkmagenta", 0x8B008B), ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00), ("darkorchid", 0x9932CC), ("darkred", 0x8B0000), ("darksalmon", 0xE9967A), ("darkseagreen", 0x8FBC8F),
    ("darkslateblue", 0x483D8B), ("darkslategray", 0x2F4F4F), ("darkslategrey", 0x2F4F4F), ("darkturquoise", 0x00CED1), ("darkviolet", 0x9400D3),
    ("deeppink", 0xFF1493), ("deepskyblue", 0x00BFFF), ("dimgray", 0x696969), ("dimgrey", 0x696969), ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222), ("floralwhite", 0xFFFAF0), ("forestgreen", 0x228B22), ("fuchsia", 0xFF00FF), ("gainsboro", 0xDCDCDC),
    ("ghostwhite", 0xF8F8FF), ("gold", 0xFFD700), ("goldenrod", 0xDAA520), ("gray", 0x808080), ("green", 0x008000),
    ("greenyellow", 0xADFF2F), ("grey", 0x808080), ("honeydew", 0xF0FFF0), ("hotpink", 0xFF69B4), ("indianred", 0xCD5C5C),
    ("indigo", 0x4B0082), ("ivory", 0xFFFFF0), ("khaki", 0xF0E68C), ("lavender", 0xE6E6FA), ("lavenderblush", 0xFFF0F5),
    ("lawngreen", 0x7CFC00), ("lemonchiffon", 0xFFFACD), ("lightblue", 0xADD8E6), ("lightcoral", 0xF08080), ("lightcyan", 0xE0FFFF),
    ("lightgoldenrodyellow", 0xFAFAD2), ("lightgray", 0xD3D3D3), ("lightgreen", 0x90EE90), ("lightgrey", 0xD3D3D3), ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A), ("lightseagreen", 0x20B2AA), ("lightskyblue", 0x87CEFA), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xB0C4DE), ("lightyellow", 0xFFFFE0), ("lime", 0x00FF00), ("limegreen", 0x32CD32), ("linen", 0xFAF0E6),
    ("magenta", 0xFF00FF), ("maroon", 0x800000), ("mediumaquamarine", 0x66CDAA), ("mediumblue", 0x0000CD), ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB), ("mediumseagreen", 0x3CB371), ("mediumslateblue", 0x7B68EE), ("mediumspringgreen", 0x00FA9A), ("mediumturquoise", 0x48D1CC),
    ("mediumvioletred", 0xC71585), ("midnightblue", 0x191970), ("mintcream", 0xF5FFFA), ("mistyrose", 0xFFE4E1), ("moccasin", 0xFFE4B5),
    ("navajowhite", 0xFFDEAD), ("navy", 0x000080), ("oldlace", 0xFDF5E6), ("olive", 0x808000), ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500), ("orangered", 0xFF4500), ("orchid", 0xDA70D6), ("palegoldenrod", 0xEEE8AA), ("palegreen", 0x98FB98),
    ("paleturquoise", 0xAFEEEE), ("palevioletred", 0xDB7093), ("papayawhip", 0xFFEFD5), ("peachpuff", 0xFFDAB9), ("peru", 0xCD853F),
    ("pink", 0xFFC0CB), ("plum", 0xDDA0DD), ("powderblue", 0xB0E0E6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xFF0000), ("rosybrown", 0xBC8F8F), ("royalblue", 0x4169E1), ("saddlebrown", 0x8B4513), ("salmon", 0xFA8072),
    ("sandybrown", 0xF4A460), ("seagreen", 0x2E8B57), ("seashell", 0xFFF5EE), ("sienna", 0xA0522D), ("silver", 0xC0C0C0),
    ("skyblue", 0x87CEEB), ("slateblue", 0x6A5ACD), ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xFFFAFA),
    ("springgreen", 0x00FF7F), ("steelblue", 0x4682B4), ("tan", 0xD2B48C), ("teal", 0x008080), ("thistle", 0xD8BFD8),
    ("tomato", 0xFF6347), ("turquoise", 0x40E0D0), ("violet", 0xEE82EE), ("wheat", 0xF5DEB3), ("white", 0xFFFFFF),
    ("whitesmoke", 0xF5F5F5), ("yellow", 0xFFFF00), ("yellowgreen", 0x9ACD32),
];
