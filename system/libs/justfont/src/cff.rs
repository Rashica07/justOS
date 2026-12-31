//! The outlines of OpenType fonts that have PostScript ones (`CFF `).

use crate::draw::Op;
use crate::file::{u16_at, u8_at};
use alloc::vec::Vec;
use core::ops::Range;

/// A list of pieces of the table.
#[derive(Default)]
struct List {
    at: Vec<Range<usize>>,
}

impl List {
    fn read(d: &[u8], at: usize) -> Option<(List, usize)> {
        let n = u16_at(d, at)? as usize;
        if n == 0 {
            return Some((List::default(), at + 2));
        }
        let size = u8_at(d, at + 2)? as usize;
        if !(1..=4).contains(&size) {
            return None;
        }
        let base = at + 2 + (n + 1) * size;
        let off = |i: usize| -> Option<usize> { Some(d.get(at + 3 + i * size..at + 3 + (i + 1) * size)?.iter().fold(0usize, |v, b| v << 8 | *b as usize)) };
        let mut out = List { at: Vec::with_capacity(n) };
        let mut from = off(0)?;
        for i in 1..=n {
            let to = off(i)?;
            if to < from || base + to > d.len() {
                return None;
            }
            out.at.push(base + from..base + to);
            from = to;
        }
        Some((out, base + from))
    }

    /// A routine: they are numbered from the middle.
    fn routine(&self, n: f32) -> Option<Range<usize>> {
        let c = self.at.len();
        let bias = if c < 1240 { 107 } else if c < 33900 { 1131 } else { 32768 };
        self.at.get(usize::try_from(n as i32 + bias).ok()?).cloned()
    }
}

pub struct Cff {
    glyphs: List,
    global: List,
    /// The routines of each part of the font, and which part a glyph is of.
    local: Vec<List>,
    select: Option<usize>,
}

/// The numbers a dictionary has for `key`.
fn find(d: &[u8], key: u16) -> Option<Vec<f64>> {
    let mut at = 0;
    let mut list = Vec::new();
    while at < d.len() {
        let b = d[at];
        at += 1;
        match b {
            0..=21 => {
                let mut k = u16::from(b);
                if b == 12 {
                    k = 0x0C00 | u16::from(u8_at(d, at)?);
                    at += 1;
                }
                if k == key {
                    return Some(list);
                }
                list.clear();
            }
            28 => {
                list.push(f64::from(u16_at(d, at)? as i16));
                at += 2;
            }
            29 => {
                list.push(f64::from(crate::file::u32_at(d, at)? as i32));
                at += 4;
            }
            30 => {
                // A decimal: none of those needed here is one.
                while u8_at(d, at)? & 15 != 15 {
                    at += 1;
                }
                at += 1;
                list.push(0.0);
            }
            32..=246 => list.push(f64::from(b) - 139.0),
            247..=254 => {
                let c = f64::from(u8_at(d, at)?);
                at += 1;
                list.push(if b < 251 { (f64::from(b) - 247.0) * 256.0 + c + 108.0 } else { -(f64::from(b) - 251.0) * 256.0 - c - 108.0 });
            }
            _ => {}
        }
    }
    None
}

fn routines(d: &[u8], dict: &[u8]) -> List {
    let read = || {
        let p = find(dict, 18)?;
        let (size, at) = (*p.first()? as usize, *p.get(1)? as usize);
        let sub = *find(d.get(at..at.checked_add(size)?)?, 19)?.first()? as usize;
        List::read(d, at + sub).map(|l| l.0)
    };
    read().unwrap_or_default()
}

impl Cff {
    pub fn open(d: &[u8]) -> Option<Cff> {
        let (_, at) = List::read(d, u8_at(d, 2)? as usize)?;
        let (tops, at) = List::read(d, at)?;
        let (_, at) = List::read(d, at)?;
        let (global, _) = List::read(d, at)?;
        let top = d.get(tops.at.first()?.clone())?;
        let (glyphs, _) = List::read(d, *find(top, 17)?.first()? as usize)?;
        let mut local = Vec::new();
        let mut select = None;
        if let Some(parts) = find(top, 0x0C24) {
            for p in List::read(d, *parts.first()? as usize)?.0.at {
                local.push(routines(d, d.get(p)?));
            }
            select = Some(*find(top, 0x0C25)?.first()? as usize);
        } else {
            local.push(routines(d, top));
        }
        Some(Cff { glyphs, global, local, select })
    }

    fn part(&self, d: &[u8], g: u16) -> Option<usize> {
        let Some(at) = self.select else { return Some(0) };
        if u8_at(d, at)? == 0 {
            return Some(u8_at(d, at + 1 + g as usize)? as usize);
        }
        let n = u16_at(d, at + 1)? as usize;
        (0..n).rev().find(|i| u16_at(d, at + 3 + i * 3).is_some_and(|f| f <= g)).and_then(|i| u8_at(d, at + 5 + i * 3)).map(usize::from)
    }

    pub fn outline(&self, d: &[u8], g: u16) -> Option<Vec<Op>> {
        let code = self.glyphs.at.get(g as usize)?.clone();
        let mut p = Pen { out: Vec::new(), x: 0.0, y: 0.0, stack: Vec::new(), hints: 0, wide: false, steps: 0 };
        p.run(self, d, self.local.get(self.part(d, g)?)?, code, 0)?;
        Some(p.out)
    }
}

struct Pen {
    out: Vec<Op>,
    x: f32,
    y: f32,
    stack: Vec<f32>,
    hints: usize,
    /// The width, which may come before the first numbers, was passed.
    wide: bool,
    steps: u32,
}

impl Pen {
    fn go(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        self.out.push(Op::Move(self.x, self.y));
    }

    fn line(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        self.out.push(Op::Line(self.x, self.y));
    }

    fn curve(&mut self, v: [f32; 6]) {
        let (a, b) = (self.x + v[0], self.y + v[1]);
        let (c, d) = (a + v[2], b + v[3]);
        (self.x, self.y) = (c + v[4], d + v[5]);
        self.out.push(Op::Cubic(a, b, c, d, self.x, self.y));
    }

    /// Drops the width if there is one more number than `n`.
    fn width(&mut self, more: bool) {
        if !self.wide && more && !self.stack.is_empty() {
            self.stack.remove(0);
        }
        self.wide = true;
    }

    fn stems(&mut self) {
        self.width(self.stack.len() % 2 == 1);
        self.hints += self.stack.len() / 2;
        self.stack.clear();
    }

    /// True when the letter is finished.
    fn run(&mut self, f: &Cff, d: &[u8], local: &List, code: Range<usize>, deep: u32) -> Option<bool> {
        let (mut at, end) = (code.start, code.end);
        while at < end {
            self.steps += 1;
            if self.steps > 200_000 || self.stack.len() > 512 {
                return None;
            }
            let b = u8_at(d, at)?;
            at += 1;
            match b {
                28 => {
                    self.stack.push(f32::from(u16_at(d, at)? as i16));
                    at += 2;
                    continue;
                }
                32..=246 => {
                    self.stack.push(f32::from(b) - 139.0);
                    continue;
                }
                247..=254 => {
                    let c = f32::from(u8_at(d, at)?);
                    at += 1;
                    self.stack.push(if b < 251 { (f32::from(b) - 247.0) * 256.0 + c + 108.0 } else { -(f32::from(b) - 251.0) * 256.0 - c - 108.0 });
                    continue;
                }
                255 => {
                    self.stack.push(crate::file::u32_at(d, at)? as i32 as f32 / 65536.0);
                    at += 4;
                    continue;
                }
                10 | 29 => {
                    let n = self.stack.pop()?;
                    let r = if b == 10 { local.routine(n) } else { f.global.routine(n) }?;
                    if deep > 10 {
                        return None;
                    }
                    if self.run(f, d, local, r, deep + 1)? {
                        return Some(true);
                    }
                    continue;
                }
                11 => return Some(false),
                _ => {}
            }
            match b {
                1 | 3 | 18 | 23 => self.stems(),
                19 | 20 => {
                    self.stems();
                    at += self.hints.div_ceil(8);
                }
                21 => {
                    self.width(self.stack.len() > 2);
                    let (dx, dy) = (*self.stack.first()?, *self.stack.get(1)?);
                    self.go(dx, dy);
                }
                22 | 4 => {
                    self.width(self.stack.len() > 1);
                    let v = *self.stack.first()?;
                    if b == 22 {
                        self.go(v, 0.0);
                    } else {
                        self.go(0.0, v);
                    }
                }
                14 => {
                    self.width(self.stack.len() % 4 == 1);
                    return Some(true);
                }
                _ => {
                    let s = core::mem::take(&mut self.stack);
                    self.draw(b, &s, u8_at(d, at).unwrap_or(0));
                    if b == 12 {
                        at += 1;
                    }
                }
            }
            self.stack.clear();
        }
        Some(false)
    }

    fn draw(&mut self, b: u8, s: &[f32], next: u8) {
        let six = |v: &[f32]| [v[0], v[1], v[2], v[3], v[4], v[5]];
        match b {
            5 => s.chunks_exact(2).for_each(|v| self.line(v[0], v[1])),
            6 | 7 => {
                for (i, v) in s.iter().enumerate() {
                    if (i % 2 == 0) == (b == 6) {
                        self.line(*v, 0.0);
                    } else {
                        self.line(0.0, *v);
                    }
                }
            }
            8 => s.chunks_exact(6).for_each(|v| self.curve(six(v))),
            24 if s.len() >= 2 => {
                let (a, l) = s.split_at(s.len() - 2);
                a.chunks_exact(6).for_each(|v| self.curve(six(v)));
                self.line(l[0], l[1]);
            }
            25 if s.len() >= 6 => {
                let (a, c) = s.split_at(s.len() - 6);
                a.chunks_exact(2).for_each(|v| self.line(v[0], v[1]));
                self.curve(six(c));
            }
            26 | 27 => {
                let (mut extra, rest) = if s.len() % 4 == 1 { (s[0], &s[1..]) } else { (0.0, s) };
                for v in rest.chunks_exact(4) {
                    self.curve(if b == 26 { [extra, v[0], v[1], v[2], 0.0, v[3]] } else { [v[0], extra, v[1], v[2], v[3], 0.0] });
                    extra = 0.0;
                }
            }
            30 | 31 => {
                let n = s.len() / 4;
                for (i, v) in s.chunks_exact(4).enumerate() {
                    let extra = if i + 1 == n && s.len() % 4 == 1 { s[s.len() - 1] } else { 0.0 };
                    self.curve(if (i % 2 == 0) == (b == 31) { [v[0], 0.0, v[1], v[2], extra, v[3]] } else { [0.0, v[0], v[1], v[2], v[3], extra] });
                }
            }
            12 => match (next, s.len()) {
                (35, 12..) => {
                    self.curve(six(s));
                    self.curve(six(&s[6..]));
                }
                (34, 7..) => {
                    self.curve([s[0], 0.0, s[1], s[2], s[3], 0.0]);
                    self.curve([s[4], 0.0, s[5], -s[2], s[6], 0.0]);
                }
                (36, 9..) => {
                    self.curve([s[0], s[1], s[2], s[3], s[4], 0.0]);
                    self.curve([s[5], 0.0, s[6], s[7], s[8], -(s[1] + s[3] + s[7])]);
                }
                (37, 11..) => {
                    let (dx, dy) = (s[0] + s[2] + s[4] + s[6] + s[8], s[1] + s[3] + s[5] + s[7] + s[9]);
                    self.curve(six(s));
                    let end = if dx.abs() > dy.abs() { [s[10], -dy] } else { [-dx, s[10]] };
                    self.curve([s[6], s[7], s[8], s[9], end[0], end[1]]);
                }
                _ => {}
            },
            _ => {}
        }
    }
}
