//! The fonts web pages bring with them: which glyph a letter is, how wide,
//! and its outline, at any weight of a variable font.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod brotli;
mod cff;
mod draw;
mod file;
mod vary;

pub use draw::{mask, Mask, Op};
pub use vary::Place;

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use file::{i16_at, tables, u16_at, u32_at, u8_at, Tables};

/// Where the kerning is in the `GPOS` table.
#[derive(Default)]
struct Kern {
    /// The subtables for pairs.
    pairs: Vec<usize>,
    /// Pairs of the old `kern` table.
    old: Option<usize>,
}

/// What a glyph and those after it join into.
type Joined = Vec<(Vec<u16>, u16)>;

pub struct Font {
    t: Tables,
    /// How many units its em is.
    pub units: f32,
    /// How far it goes over and under the line, and the space it wants
    /// between lines, in units.
    pub ascent: f32,
    pub descent: f32,
    pub gap: f32,
    pub glyphs: u16,
    wide: u16,
    long: bool,
    /// The table from letters to glyphs, and its format.
    map: (usize, u16),
    /// It numbers its pictures from F000 on.
    symbols: bool,
    cff: Option<cff::Cff>,
    joins: BTreeMap<u16, Joined>,
    kern: Kern,
    axes: Vec<vary::Axis>,
}

const NONE: &[u8] = &[];

impl Font {
    /// Reads a font from its file, of any kind.
    pub fn open(data: &[u8]) -> Option<Font> {
        let t = tables(data)?;
        let get = |k: &[u8; 4]| t.get(k).map_or(NONE, |v| v.as_slice());
        let (head, hhea, os2, cmap) = (get(b"head"), get(b"hhea"), get(b"OS/2"), get(b"cmap"));
        let units = f32::from(u16_at(head, 18)?).max(16.0);
        let glyphs = u16_at(get(b"maxp"), 4)?;
        let int = |d: &[u8], at: usize| i16_at(d, at).map(f32::from);
        let mut high = [int(hhea, 4)?, -int(hhea, 6)?, int(hhea, 8)?];
        // The font says that the other numbers are the ones to go by.
        if u16_at(os2, 62).is_some_and(|f| f & 0x80 != 0) || high[0] == 0.0 && high[1] == 0.0 {
            if let (Some(a), Some(d), Some(g)) = (int(os2, 68), int(os2, 70), int(os2, 72)) {
                high = [a, -d, g];
            }
        }
        let mut best = (0, (0, 0), false);
        for i in 0..u16_at(cmap, 2)? as usize {
            let e = 4 + i * 8;
            let at = u32_at(cmap, e + 4)? as usize;
            let format = u16_at(cmap, at).unwrap_or(99);
            if !matches!(format, 0 | 4 | 6 | 12) {
                continue;
            }
            let score = match (u16_at(cmap, e)?, u16_at(cmap, e + 2)?) {
                (3, 10) | (0, 4 | 6) => 5,
                (3, 1) => 4,
                (0, _) => 3,
                (3, 0) => 2,
                _ => 1,
            };
            if score > best.0 {
                best = (score, (at, format), score == 2);
            }
        }
        let cff = t.get(b"CFF ").and_then(|d| cff::Cff::open(d));
        if cff.is_none() && !t.contains_key(b"glyf") {
            return None;
        }
        let mut f = Font {
            units,
            ascent: high[0],
            descent: high[1],
            gap: high[2].max(0.0),
            glyphs,
            wide: u16_at(hhea, 34)?.max(1),
            long: u16_at(head, 50)? != 0,
            map: best.1,
            symbols: best.2,
            cff,
            joins: BTreeMap::new(),
            kern: Kern::default(),
            axes: vary::axes(get(b"fvar")),
            t,
        };
        for at in f.lookups(b"GSUB", &[*b"ccmp", *b"rlig", *b"liga", *b"clig"], 4) {
            f.read_joins(at);
        }
        f.kern.pairs = f.lookups(b"GPOS", &[*b"kern"], 2);
        if f.kern.pairs.is_empty() {
            let k = f.table(b"kern");
            f.kern.old = (u16_at(k, 0) == Some(0) && u16_at(k, 2) >= Some(1) && u16_at(k, 8).is_some_and(|c| c >> 8 == 0 && c & 1 == 1)).then_some(10);
        }
        Some(f)
    }

    fn table(&self, k: &[u8; 4]) -> &[u8] {
        self.t.get(k).map_or(NONE, |v| v.as_slice())
    }

    /// The glyph of `c`; 0 when there is none.
    pub fn glyph(&self, c: char) -> u16 {
        let c = c as u32;
        let g = self.look(c).unwrap_or(0);
        if g == 0 && self.symbols && c < 256 {
            return self.look(0xF000 + c).unwrap_or(0);
        }
        g
    }

    fn look(&self, c: u32) -> Option<u16> {
        let (at, format) = self.map;
        let d = self.table(b"cmap").get(at..)?;
        match format {
            0 => u8_at(d, 6 + c as usize).map(u16::from),
            4 => {
                let c = u16::try_from(c).ok()?;
                let n = u16_at(d, 6)? as usize / 2;
                let (mut lo, mut hi) = (0, n);
                while lo < hi {
                    let m = (lo + hi) / 2;
                    if u16_at(d, 14 + m * 2)? < c {
                        lo = m + 1;
                    } else {
                        hi = m;
                    }
                }
                let start = u16_at(d, 16 + (n + lo) * 2)?;
                if lo == n || start > c {
                    return None;
                }
                let delta = u16_at(d, 16 + (n * 2 + lo) * 2)?;
                let by = 16 + (n * 3 + lo) * 2;
                let off = u16_at(d, by)? as usize;
                if off == 0 {
                    return Some(c.wrapping_add(delta));
                }
                match u16_at(d, by + off + (c - start) as usize * 2)? {
                    0 => None,
                    g => Some(g.wrapping_add(delta)),
                }
            }
            6 => {
                let i = c.checked_sub(u32::from(u16_at(d, 6)?))?;
                (i < u32::from(u16_at(d, 8)?)).then(|| u16_at(d, 10 + i as usize * 2))?
            }
            12 => {
                let (mut lo, mut hi) = (0, u32_at(d, 12)? as usize);
                while lo < hi {
                    let m = (lo + hi) / 2;
                    if u32_at(d, 16 + m * 12 + 4)? < c {
                        lo = m + 1;
                    } else {
                        hi = m;
                    }
                }
                let start = u32_at(d, 16 + lo * 12)?;
                (start <= c).then(|| u32_at(d, 16 + lo * 12 + 8).map(|g| (g + c - start) as u16))?
            }
            _ => None,
        }
    }

    /// How wide a glyph is, in units.
    pub fn advance(&self, g: u16, p: &Place) -> f32 {
        let at = g.min(self.wide - 1) as usize * 4;
        let w = u16_at(self.table(b"hmtx"), at).map_or(0.0, f32::from);
        if p.plain() {
            return w;
        }
        let h = self.table(b"HVAR");
        if !h.is_empty() {
            return w + vary::advance(h, g, p).unwrap_or(0.0);
        }
        w + self.moves(g, 0, p).map_or(0.0, |m| m.wider)
    }

    /// The outline of a glyph, in units.
    pub fn outline(&self, g: u16, p: &Place) -> Vec<Op> {
        if let Some(c) = &self.cff {
            return c.outline(self.table(b"CFF "), g).unwrap_or_default();
        }
        let mut out = Vec::new();
        self.trace(g, p, 0, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &mut out);
        out
    }

    fn data(&self, g: u16) -> Option<&[u8]> {
        let l = self.table(b"loca");
        let g = g as usize;
        let (a, b) = if self.long { (u32_at(l, g * 4)? as usize, u32_at(l, g * 4 + 4)? as usize) } else { (u16_at(l, g * 2)? as usize * 2, u16_at(l, g * 2 + 2)? as usize * 2) };
        self.table(b"glyf").get(a..b).filter(|d| !d.is_empty())
    }

    fn moves(&self, g: u16, points: usize, p: &Place) -> Option<vary::Moves> {
        let mut n = points;
        if n == 0 {
            let d = self.data(g)?;
            let c = i16_at(d, 0)?;
            n = if c >= 0 { u16_at(d, 10 + (c.max(1) as usize - 1) * 2)? as usize + 1 } else { parts(d)?.len() };
        }
        vary::moves(self.table(b"gvar"), g, n, p, None)
    }

    fn trace(&self, g: u16, p: &Place, deep: u32, m: [f32; 6], out: &mut Vec<Op>) -> Option<()> {
        if out.len() > 100_000 {
            return None;
        }
        let d = self.data(g)?;
        let n = i16_at(d, 0)?;
        let varied = !p.plain() && self.t.contains_key(b"gvar");
        if n < 0 {
            if deep > 6 {
                return None;
            }
            let list = parts(d)?;
            let moved = if varied { vary::moves(self.table(b"gvar"), g, list.len(), p, None) } else { None };
            for (i, (glyph, mut k)) in list.into_iter().enumerate() {
                if let Some(mv) = &moved {
                    k[4] += mv.x[i];
                    k[5] += mv.y[i];
                }
                // First the part's own change, then ours.
                let of = |x: f32, y: f32| (m[0] * x + m[2] * y, m[1] * x + m[3] * y);
                let (a, b, c) = (of(k[0], k[1]), of(k[2], k[3]), of(k[4], k[5]));
                self.trace(glyph, p, deep + 1, [a.0, a.1, b.0, b.1, c.0 + m[4], c.1 + m[5]], out);
            }
            return Some(());
        }
        let n = n as usize;
        let ends: Vec<usize> = (0..n).map(|i| u16_at(d, 10 + i * 2).map(usize::from)).collect::<Option<_>>()?;
        let count = ends.last()? + 1;
        let mut at = 10 + n * 2;
        at += 2 + u16_at(d, at)? as usize;
        let mut flags = Vec::with_capacity(count);
        while flags.len() < count {
            let f = u8_at(d, at)?;
            at += 1;
            flags.push(f);
            if f & 8 != 0 {
                for _ in 0..u8_at(d, at)? {
                    flags.push(f);
                }
                at += 1;
            }
        }
        let mut read = |short: u8, same: u8| -> Option<Vec<f32>> {
            let (mut v, mut out) = (0i32, Vec::with_capacity(count));
            for f in &flags[..count] {
                if f & short != 0 {
                    let b = i32::from(u8_at(d, at)?);
                    at += 1;
                    v += if f & same != 0 { b } else { -b };
                } else if f & same == 0 {
                    v += i32::from(i16_at(d, at)?);
                    at += 2;
                }
                out.push(v as f32);
            }
            Some(out)
        };
        let (mut xs, mut ys) = (read(2, 16)?, read(4, 32)?);
        if varied {
            if let Some(mv) = vary::moves(self.table(b"gvar"), g, count, p, Some((&ends, &xs, &ys))) {
                for i in 0..count {
                    xs[i] += mv.x[i];
                    ys[i] += mv.y[i];
                }
            }
        }
        let mut from = 0;
        for end in ends {
            if end < from || end >= count {
                return None;
            }
            let len = end + 1 - from;
            let point = |i: usize| {
                let i = from + i % len;
                (m[0] * xs[i] + m[2] * ys[i] + m[4], m[1] * xs[i] + m[3] * ys[i] + m[5], flags[i] & 1 == 1)
            };
            let mid = |a: (f32, f32, bool), b: (f32, f32, bool)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            // Starts at a point on the line, or half way between two that
            // are not.
            let first = (0..len).find(|i| point(*i).2);
            let base = first.unwrap_or(0);
            let start = first.map_or_else(|| mid(point(len - 1), point(0)), |i| (point(i).0, point(i).1));
            out.push(Op::Move(start.0, start.1));
            let mut i = usize::from(first.is_some());
            let stop = if first.is_some() { len } else { len - 1 };
            while i <= stop {
                let a = point(base + i);
                if a.2 {
                    out.push(Op::Line(a.0, a.1));
                } else {
                    let b = point(base + i + 1);
                    let to = if i == stop {
                        start
                    } else if b.2 {
                        i += 1;
                        (b.0, b.1)
                    } else {
                        mid(a, b)
                    };
                    out.push(Op::Quad(a.0, a.1, to.0, to.1));
                }
                i += 1;
            }
            from = end + 1;
        }
        Some(())
    }

    /// The subtables of one kind that the features `want` use.
    fn lookups(&self, table: &[u8; 4], want: &[[u8; 4]], kind: u16) -> Vec<usize> {
        let d = self.table(table);
        let mut out = Vec::new();
        let mut read = || -> Option<()> {
            let (features, lookups) = (u16_at(d, 6)? as usize, u16_at(d, 8)? as usize);
            let mut list = Vec::new();
            for i in 0..u16_at(d, features)? as usize {
                let e = features + 2 + i * 6;
                if !want.iter().any(|w| d.get(e..e + 4) == Some(w)) {
                    continue;
                }
                let f = features + u16_at(d, e + 4)? as usize;
                for k in 0..u16_at(d, f + 2)? as usize {
                    list.push(u16_at(d, f + 4 + k * 2)?);
                }
            }
            list.sort_unstable();
            list.dedup();
            let far = if table == b"GSUB" { 7 } else { 9 };
            for l in list {
                let at = lookups + u16_at(d, lookups + 2 + l as usize * 2)? as usize;
                for k in 0..u16_at(d, at + 4)? as usize {
                    let mut sub = at + u16_at(d, at + 6 + k * 2)? as usize;
                    let mut is = u16_at(d, at)?;
                    if is == far {
                        is = u16_at(d, sub + 2)?;
                        sub += u32_at(d, sub + 4)? as usize;
                    }
                    if is == kind {
                        out.push(sub);
                    }
                }
            }
            Some(())
        };
        read();
        out
    }

    fn read_joins(&mut self, at: usize) -> Option<()> {
        let d = self.t.get(b"GSUB")?;
        for (i, first) in covered(d, at + u16_at(d, at + 2)? as usize)?.into_iter().enumerate() {
            let set = at + u16_at(d, at + 6 + i * 2)? as usize;
            let list = self.joins.entry(first).or_default();
            for k in 0..u16_at(d, set)? as usize {
                let l = set + u16_at(d, set + 2 + k * 2)? as usize;
                let n = u16_at(d, l + 2)? as usize;
                let rest: Vec<u16> = (1..n).map(|j| u16_at(d, l + 2 + j * 2)).collect::<Option<_>>()?;
                list.push((rest, u16_at(d, l)?));
            }
        }
        Some(())
    }

    pub fn joins(&self) -> bool {
        !self.joins.is_empty()
    }

    /// What the glyphs at the start of `list` join into, and how many.
    pub fn join(&self, list: &[u16]) -> Option<(u16, usize)> {
        let all = self.joins.get(list.first()?)?;
        all.iter().filter(|(r, _)| list[1..].starts_with(r)).map(|(r, g)| (*g, r.len() + 1)).max_by_key(|(_, n)| *n)
    }

    pub fn kerns(&self) -> bool {
        !self.kern.pairs.is_empty() || self.kern.old.is_some()
    }

    /// How much nearer (or farther) `b` goes after `a`, in units.
    pub fn kern(&self, a: u16, b: u16) -> f32 {
        if let Some(at) = self.kern.old {
            let d = self.table(b"kern");
            let (mut lo, mut hi) = (0, u16_at(d, at).unwrap_or(0) as usize);
            let want = u32::from(a) << 16 | u32::from(b);
            while lo < hi {
                let m = (lo + hi) / 2;
                match u32_at(d, at + 8 + m * 6) {
                    Some(v) if v == want => return i16_at(d, at + 12 + m * 6).map_or(0.0, f32::from),
                    Some(v) if v < want => lo = m + 1,
                    _ => hi = m,
                }
            }
            return 0.0;
        }
        self.kern.pairs.iter().find_map(|s| self.pair(*s, a, b)).unwrap_or(0.0)
    }

    fn pair(&self, s: usize, a: u16, b: u16) -> Option<f32> {
        let d = self.table(b"GPOS");
        let i = covers(d, s + u16_at(d, s + 2)? as usize, a)?;
        let (one, two) = (u16_at(d, s + 4)?, u16_at(d, s + 6)?);
        let size = |f: u16| f.count_ones() as usize * 2;
        // The width comes after the places.
        let skip = size(one & 3);
        let value = |at: usize| if one & 4 != 0 { i16_at(d, at + skip).map(f32::from) } else { Some(0.0) };
        if u16_at(d, s)? == 1 {
            let set = s + u16_at(d, s + 10 + i * 2)? as usize;
            let each = 2 + size(one) + size(two);
            let (mut lo, mut hi) = (0, u16_at(d, set)? as usize);
            while lo < hi {
                let m = (lo + hi) / 2;
                let g = u16_at(d, set + 2 + m * each)?;
                if g == b {
                    return value(set + 4 + m * each);
                }
                if g < b {
                    lo = m + 1;
                } else {
                    hi = m;
                }
            }
            return None;
        }
        let (ca, cb) = (class(d, s + u16_at(d, s + 8)? as usize, a) as usize, class(d, s + u16_at(d, s + 10)? as usize, b) as usize);
        let n = u16_at(d, s + 14)? as usize;
        value(s + 16 + (ca * n + cb) * (size(one) + size(two)))
    }

    /// The place on its axes for `want`: (tag, value) pairs.
    pub fn place(&self, want: &[([u8; 4], f32)]) -> Place {
        vary::place(&self.axes, self.table(b"avar"), want)
    }

    /// What values an axis has.
    pub fn axis(&self, tag: &[u8; 4]) -> Option<(f32, f32)> {
        self.axes.iter().find(|a| &a.tag == tag).map(|a| (a.least, a.most))
    }
}

/// The parts of a glyph made of others: which, and how they are changed.
fn parts(d: &[u8]) -> Option<Vec<(u16, [f32; 6])>> {
    let mut at = 10;
    let mut out = Vec::new();
    loop {
        let f = u16_at(d, at)?;
        let g = u16_at(d, at + 2)?;
        at += 4;
        let mut k = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        if f & 1 != 0 {
            if f & 2 != 0 {
                (k[4], k[5]) = (f32::from(i16_at(d, at)?), f32::from(i16_at(d, at + 2)?));
            }
            at += 4;
        } else {
            if f & 2 != 0 {
                (k[4], k[5]) = (f32::from(u8_at(d, at)? as i8), f32::from(u8_at(d, at + 1)? as i8));
            }
            at += 2;
        }
        let mut part = || {
            at += 2;
            i16_at(d, at - 2).map(|v| f32::from(v) / 16384.0)
        };
        if f & 8 != 0 {
            k[0] = part()?;
            k[3] = k[0];
        } else if f & 0x40 != 0 {
            k[0] = part()?;
            k[3] = part()?;
        } else if f & 0x80 != 0 {
            for v in &mut k[..4] {
                *v = part()?;
            }
        }
        out.push((g, k));
        if f & 0x20 == 0 || out.len() > 200 {
            return Some(out);
        }
    }
}

/// Every glyph a coverage table is about, in order.
fn covered(d: &[u8], at: usize) -> Option<Vec<u16>> {
    let n = u16_at(d, at + 2)? as usize;
    let mut out = Vec::new();
    for i in 0..n {
        if u16_at(d, at)? == 1 {
            out.push(u16_at(d, at + 4 + i * 2)?);
        } else {
            out.extend(u16_at(d, at + 4 + i * 6)?..=u16_at(d, at + 6 + i * 6)?);
        }
        if out.len() > 65536 {
            return None;
        }
    }
    Some(out)
}

/// Which one `g` is among those of a coverage table.
fn covers(d: &[u8], at: usize, g: u16) -> Option<usize> {
    let ranges = u16_at(d, at)? == 2;
    let (mut lo, mut hi) = (0, u16_at(d, at + 2)? as usize);
    while lo < hi {
        let m = (lo + hi) / 2;
        let e = at + 4 + m * if ranges { 6 } else { 2 };
        let a = u16_at(d, e)?;
        let b = if ranges { u16_at(d, e + 2)? } else { a };
        if g < a {
            hi = m;
        } else if g > b {
            lo = m + 1;
        } else {
            return Some(if ranges { u16_at(d, e + 4)? as usize + (g - a) as usize } else { m });
        }
    }
    None
}

fn class(d: &[u8], at: usize, g: u16) -> u16 {
    let read = || {
        if u16_at(d, at)? == 1 {
            let i = g.checked_sub(u16_at(d, at + 2)?)?;
            return if i < u16_at(d, at + 4)? { u16_at(d, at + 6 + i as usize * 2) } else { None };
        }
        let (mut lo, mut hi) = (0, u16_at(d, at + 2)? as usize);
        while lo < hi {
            let m = (lo + hi) / 2;
            let e = at + 4 + m * 6;
            if g < u16_at(d, e)? {
                hi = m;
            } else if g > u16_at(d, e + 2)? {
                lo = m + 1;
            } else {
                return u16_at(d, e + 4);
            }
        }
        None
    };
    read().unwrap_or(0)
}

#[cfg(test)]
mod tests;
