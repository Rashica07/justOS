//! Fonts that hold many weights at once: how far each point moves.

use crate::file::{i16_at, u16_at, u32_at, u8_at, zeros};
use alloc::vec::Vec;

pub struct Axis {
    pub tag: [u8; 4],
    pub least: f32,
    pub usual: f32,
    pub most: f32,
}

/// Where on its axes a font is used, each from -1 to 1.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Place(pub Vec<f32>);

impl Place {
    /// The font as it is drawn, nothing changed.
    pub fn plain(&self) -> bool {
        self.0.iter().all(|v| *v == 0.0)
    }
}

fn fixed(d: &[u8], at: usize) -> Option<f32> {
    u32_at(d, at).map(|v| v as i32 as f32 / 65536.0)
}

fn small(d: &[u8], at: usize) -> Option<f32> {
    i16_at(d, at).map(|v| f32::from(v) / 16384.0)
}

pub fn axes(d: &[u8]) -> Vec<Axis> {
    let read = || {
        let (at, n, size) = (u16_at(d, 4)? as usize, u16_at(d, 8)? as usize, u16_at(d, 10)? as usize);
        (0..n)
            .map(|i| {
                let e = at + i * size;
                Some(Axis { tag: d.get(e..e + 4)?.try_into().ok()?, least: fixed(d, e + 4)?, usual: fixed(d, e + 8)?, most: fixed(d, e + 12)? })
            })
            .collect::<Option<Vec<_>>>()
    };
    read().unwrap_or_default()
}

pub fn place(axes: &[Axis], avar: &[u8], want: &[([u8; 4], f32)]) -> Place {
    let mut out: Vec<f32> = axes
        .iter()
        .map(|a| {
            let v = want.iter().rev().find(|w| w.0 == a.tag).map_or(a.usual, |w| w.1).max(a.least).min(a.most);
            let v = if v < a.usual { (v - a.usual) / (a.usual - a.least) } else if v > a.usual { (v - a.usual) / (a.most - a.usual) } else { 0.0 };
            if v.is_finite() { v } else { 0.0 }
        })
        .collect();
    // The font may bend its axes.
    let mut bend = || -> Option<()> {
        let mut at = 8;
        for v in out.iter_mut().take(u16_at(avar, 6)? as usize) {
            let n = u16_at(avar, at)? as usize;
            for i in 1..n {
                let e = at + 2 + i * 4;
                let (a, b) = (small(avar, e - 4)?, small(avar, e)?);
                if *v >= a && *v <= b {
                    let (x, y) = (small(avar, e - 2)?, small(avar, e + 2)?);
                    *v = if b > a { x + (y - x) * (*v - a) / (b - a) } else { x };
                    break;
                }
            }
            at += 2 + n * 4;
        }
        Some(())
    };
    bend();
    Place(out)
}

/// How much a change that is whole at `peak` counts at `v`.
fn part(v: f32, start: f32, peak: f32, end: f32) -> f32 {
    if peak == 0.0 || v == peak || start > peak || peak > end || start < 0.0 && end > 0.0 {
        return 1.0;
    }
    if v <= start || v >= end {
        return 0.0;
    }
    if v < peak { (v - start) / (peak - start) } else { (end - v) / (end - peak) }
}

/// How much wider a glyph is, from the `HVAR` table.
pub fn advance(d: &[u8], g: u16, p: &Place) -> Option<f32> {
    let store = u32_at(d, 4)? as usize;
    let map = u32_at(d, 8)? as usize;
    let (outer, inner) = if map == 0 {
        (0, g as usize)
    } else {
        let format = u16_at(d, map)?;
        let (n, list) = if format >> 8 == 0 { (u16_at(d, map + 2)? as usize, map + 4) } else { (u32_at(d, map + 2)? as usize, map + 6) };
        let size = (format as usize >> 4 & 3) + 1;
        let bits = (format as usize & 15) + 1;
        let i = (g as usize).min(n.checked_sub(1)?);
        let v = d.get(list + i * size..list + (i + 1) * size)?.iter().fold(0usize, |v, b| v << 8 | *b as usize);
        (v >> bits, v & ((1 << bits) - 1))
    };
    let regions = store + u32_at(d, store + 2)? as usize;
    let axes = u16_at(d, regions)? as usize;
    let data = store + u32_at(d, store + 8 + outer * 4)? as usize;
    if inner >= u16_at(d, data)? as usize {
        return None;
    }
    let words = u16_at(d, data + 2)? as usize;
    let (long, words) = (words & 0x8000 != 0, words & 0x7FFF);
    let n = u16_at(d, data + 4)? as usize;
    let (big, little) = if long { (4, 2) } else { (2, 1) };
    let row = data + 6 + n * 2 + inner * (words * big + (n - words.min(n)) * little);
    let mut sum = 0.0;
    for i in 0..n {
        let region = u16_at(d, data + 6 + i * 2)? as usize;
        let mut k = 1.0;
        for (a, v) in p.0.iter().take(axes).enumerate() {
            let e = regions + 4 + (region * axes + a) * 6;
            k *= part(*v, small(d, e)?, small(d, e + 2)?, small(d, e + 4)?);
        }
        if k == 0.0 {
            continue;
        }
        let v = if i < words {
            if long { u32_at(d, row + i * 4)? as i32 as f32 } else { f32::from(i16_at(d, row + i * 2)?) }
        } else {
            let at = row + words * big + (i - words) * little;
            if long { f32::from(i16_at(d, at)?) } else { f32::from(u8_at(d, at)? as i8) }
        };
        sum += v * k;
    }
    Some(sum)
}

/// How far the points of a glyph move, and how much wider it gets.
pub struct Moves {
    pub x: Vec<f32>,
    pub y: Vec<f32>,
    pub wider: f32,
}

/// Which points a change is about; none for all of them.
fn points(d: &[u8], at: &mut usize) -> Option<Option<Vec<u16>>> {
    let mut n = u8_at(d, *at)? as usize;
    *at += 1;
    if n == 0 {
        return Some(None);
    }
    if n & 128 != 0 {
        n = (n & 127) << 8 | u8_at(d, *at)? as usize;
        *at += 1;
    }
    let mut out = Vec::with_capacity(n);
    let mut last = 0u16;
    while out.len() < n {
        let c = u8_at(d, *at)?;
        *at += 1;
        for _ in 0..=c & 127 {
            let v = if c & 128 != 0 {
                *at += 2;
                u16_at(d, *at - 2)?
            } else {
                *at += 1;
                u16::from(u8_at(d, *at - 1)?)
            };
            last = last.wrapping_add(v);
            out.push(last);
        }
    }
    Some(Some(out))
}

fn deltas(d: &[u8], at: &mut usize, n: usize) -> Option<Vec<f32>> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let c = u8_at(d, *at)?;
        *at += 1;
        for _ in 0..=c & 63 {
            out.push(if c & 128 != 0 {
                0.0
            } else if c & 64 != 0 {
                *at += 2;
                f32::from(i16_at(d, *at - 2)?)
            } else {
                *at += 1;
                f32::from(u8_at(d, *at - 1)? as i8)
            });
        }
    }
    Some(out)
}

/// The points a glyph has: where its lines end, and the places.
type Shape<'a> = (&'a [usize], &'a [f32], &'a [f32]);

/// Reads the `gvar` table for glyph `g` of `n` points (the four that tell
/// its width not among them).
pub fn moves(d: &[u8], g: u16, n: usize, p: &Place, shape: Option<Shape<'_>>) -> Option<Moves> {
    let axes = u16_at(d, 4)? as usize;
    let (shared, data) = (u32_at(d, 8)? as usize, u32_at(d, 16)? as usize);
    let i = g as usize;
    if g >= u16_at(d, 12)? {
        return None;
    }
    let (a, b) = if u16_at(d, 14)? & 1 != 0 { (u32_at(d, 20 + i * 4)? as usize, u32_at(d, 24 + i * 4)? as usize) } else { (u16_at(d, 20 + i * 2)? as usize * 2, u16_at(d, 22 + i * 2)? as usize * 2) };
    let v = d.get(data + a..data + b).filter(|v| !v.is_empty())?;
    let all = n + 4;
    let mut out = Moves { x: zeros(all)?, y: zeros(all)?, wider: 0.0 };
    let count = u16_at(v, 0)?;
    let mut body = u16_at(v, 2)? as usize;
    let common = if count & 0x8000 != 0 { points(v, &mut body)? } else { None };
    let mut head = 4;
    for _ in 0..count & 0x0FFF {
        let (size, index) = (u16_at(v, head)? as usize, u16_at(v, head + 2)?);
        head += 4;
        let mut peak = (d, shared + (index & 0x0FFF) as usize * axes * 2);
        if index & 0x8000 != 0 {
            peak = (v, head);
            head += axes * 2;
        }
        let between = head;
        if index & 0x4000 != 0 {
            head += axes * 4;
        }
        let mut k = 1.0;
        for (a, at) in p.0.iter().take(axes).enumerate() {
            let top = small(peak.0, peak.1 + a * 2)?;
            k *= if index & 0x4000 != 0 {
                part(*at, small(v, between + a * 2)?, top, small(v, between + (axes + a) * 2)?)
            } else if top == 0.0 || *at == top {
                1.0
            } else {
                part(*at, top.min(0.0), top, top.max(0.0))
            };
        }
        let mut at = body;
        body += size;
        if k == 0.0 {
            continue;
        }
        let own = if index & 0x2000 != 0 { points(v, &mut at)? } else { None };
        let which = if index & 0x2000 != 0 { own.as_ref() } else { common.as_ref() };
        let len = which.map_or(all, Vec::len);
        let (dx, dy) = (deltas(v, &mut at, len)?, deltas(v, &mut at, len)?);
        let Some(which) = which else {
            for i in 0..all {
                out.x[i] += dx[i] * k;
                out.y[i] += dy[i] * k;
            }
            continue;
        };
        let (mut ox, mut oy, mut told) = (zeros(all)?, zeros(all)?, alloc::vec![false; all]);
        for (i, w) in which.iter().enumerate().filter(|(_, w)| (**w as usize) < all) {
            ox[*w as usize] = dx[i];
            oy[*w as usize] = dy[i];
            told[*w as usize] = true;
        }
        if let Some((ends, xs, ys)) = shape {
            let mut from = 0;
            for end in ends {
                guess(from, *end, &told, xs, &mut ox);
                guess(from, *end, &told, ys, &mut oy);
                from = end + 1;
            }
        }
        for i in 0..all {
            out.x[i] += ox[i] * k;
            out.y[i] += oy[i] * k;
        }
    }
    out.wider = out.x[n + 1] - out.x[n];
    Some(out)
}

/// The points of a line that nothing was said about move with those next
/// to them.
fn guess(from: usize, to: usize, told: &[bool], at: &[f32], by: &mut [f32]) {
    if to >= at.len() || from > to {
        return;
    }
    let Some(first) = (from..=to).find(|i| told[*i]) else { return };
    let mut a = first;
    loop {
        // The next one told about, around the line.
        let mut b = a;
        loop {
            b = if b == to { from } else { b + 1 };
            if told[b] {
                break;
            }
        }
        let mut i = if a == to { from } else { a + 1 };
        while i != b {
            let ((lo, l), (hi, h)) = if at[a] <= at[b] { ((at[a], by[a]), (at[b], by[b])) } else { ((at[b], by[b]), (at[a], by[a])) };
            by[i] = if a == b {
                by[a]
            } else if lo == hi {
                if l == h { l } else { 0.0 }
            } else if at[i] <= lo {
                l
            } else if at[i] >= hi {
                h
            } else {
                l + (h - l) * (at[i] - lo) / (hi - lo)
            };
            i = if i == to { from } else { i + 1 };
        }
        a = b;
        if a == first {
            return;
        }
    }
}
