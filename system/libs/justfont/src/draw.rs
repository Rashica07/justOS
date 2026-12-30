//! From outlines to pictures of letters.

use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
}

/// A letter drawn: how much of each pixel it covers.
#[derive(Default)]
pub struct Mask {
    pub w: i32,
    pub h: i32,
    /// Of its top-left corner, from the origin of the letter.
    pub x: i32,
    pub y: i32,
    pub cover: Vec<u8>,
}

fn floor(v: f32) -> i32 {
    let i = v as i32;
    i - i32::from(v < i as f32)
}

struct Paper {
    w: usize,
    h: usize,
    /// How much the cover changes at each pixel, along its row.
    a: Vec<f32>,
}

impl Paper {
    fn line(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) {
        if y0 == y1 {
            return;
        }
        let (dir, x0, y0, x1, y1) = if y0 < y1 { (1.0, x0, y0, x1, y1) } else { (-1.0, x1, y1, x0, y0) };
        let slope = (x1 - x0) / (y1 - y0);
        let mut x = x0;
        for row in y0 as usize..self.h.min(y1 as usize + 1) {
            let (top, bottom) = (y0.max(row as f32), y1.min((row + 1) as f32));
            let dy = bottom - top;
            if dy <= 0.0 {
                continue;
            }
            let next = x + slope * dy;
            let (l, r) = if x < next { (x, next) } else { (next, x) };
            x = next;
            let d = dy * dir;
            let from = row * self.w;
            let li = (l as usize).min(self.w - 2);
            let ri = (r as usize).min(self.w - 2);
            if li == ri {
                let mid = (l + r) * 0.5 - li as f32;
                self.a[from + li] += d * (1.0 - mid);
                self.a[from + li + 1] += d * mid;
                continue;
            }
            // Crosses pixels: each gets the part of the line over it.
            let k = 1.0 / (r - l);
            let mut done = 0.0;
            for i in li..=ri {
                let (a, b) = (l.max(i as f32), r.min((i + 1) as f32));
                let part = (b - a) * k * d;
                let mid = (a + b) * 0.5 - i as f32;
                self.a[from + i] += part * (1.0 - mid);
                self.a[from + i + 1] += part * mid;
                done += part;
            }
            let _ = done;
        }
    }
}

/// Draws an outline `k` times as large, `dx` to the right, leaning by
/// `lean`, and thicker by `bold` pixels.
pub fn mask(ops: &[Op], k: f32, dx: f32, lean: f32, bold: f32) -> Mask {
    // Thicker to every side.
    let half = bold / 2.0;
    let at = |x: f32, y: f32| ((x + y * lean) * k + dx - half, -y * k - half);
    let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    let mut see = |x: f32, y: f32| {
        let p = at(x, y);
        lo = (lo.0.min(p.0), lo.1.min(p.1));
        hi = (hi.0.max(p.0), hi.1.max(p.1));
    };
    for o in ops {
        match *o {
            Op::Move(x, y) | Op::Line(x, y) => see(x, y),
            Op::Quad(a, b, x, y) => {
                see(a, b);
                see(x, y);
            }
            Op::Cubic(a, b, c, d, x, y) => {
                see(a, b);
                see(c, d);
                see(x, y);
            }
        }
    }
    if lo.0 >= hi.0 || lo.1 >= hi.1 {
        return Mask::default();
    }
    let (x, y) = (floor(lo.0), floor(lo.1));
    let (w, h) = (floor(hi.0) - x + 1, floor(hi.1) - y + 1);
    if w > 2000 || h > 2000 {
        return Mask::default();
    }
    let wide = w as usize + 2;
    let mut p = Paper { w: wide, h: h as usize, a: vec![0.0; wide * h as usize] };
    let at = |x0: f32, y0: f32| {
        let (a, b) = at(x0, y0);
        (a - x as f32, b - y as f32)
    };
    let (mut start, mut now) = ((0.0, 0.0), (0.0, 0.0));
    for o in ops {
        match *o {
            Op::Move(a, b) => {
                p.line(now, start);
                start = at(a, b);
                now = start;
            }
            Op::Line(a, b) => {
                let to = at(a, b);
                p.line(now, to);
                now = to;
            }
            Op::Quad(a, b, c, d) => {
                let (m, to) = (at(a, b), at(c, d));
                let off = (now.0 - 2.0 * m.0 + to.0).abs() + (now.1 - 2.0 * m.1 + to.1).abs();
                let n = parts(off);
                let from = now;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let s = 1.0 - t;
                    let q = |a: f32, b: f32, c: f32| s * s * a + 2.0 * s * t * b + t * t * c;
                    let next = if i == n { to } else { (q(from.0, m.0, to.0), q(from.1, m.1, to.1)) };
                    p.line(now, next);
                    now = next;
                }
            }
            Op::Cubic(a, b, c, d, e, f) => {
                let (m, l, to) = (at(a, b), at(c, d), at(e, f));
                let off = (now.0 - 2.0 * m.0 + l.0).abs() + (now.1 - 2.0 * m.1 + l.1).abs() + (m.0 - 2.0 * l.0 + to.0).abs() + (m.1 - 2.0 * l.1 + to.1).abs();
                let n = parts(off * 2.0);
                let from = now;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let s = 1.0 - t;
                    let q = |a: f32, b: f32, c: f32, d: f32| s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d;
                    let next = if i == n { to } else { (q(from.0, m.0, l.0, to.0), q(from.1, m.1, l.1, to.1)) };
                    p.line(now, next);
                    now = next;
                }
            }
        }
    }
    p.line(now, start);
    let more = if bold > 0.0 { bold as i32 + 1 } else { 0 };
    let out_w = w + more;
    let out_h = h + more;
    let mut cover = vec![0u8; (out_w * out_h) as usize];
    for row in 0..h as usize {
        let mut sum = 0.0f32;
        let line = &mut cover[row * out_w as usize..][..out_w as usize];
        for (c, a) in line.iter_mut().zip(&p.a[row * wide..][..w as usize]) {
            sum += a;
            *c = (sum.abs().min(1.0) * 255.0 + 0.5) as u8;
        }
    }
    if more > 0 {
        thicken(&mut cover, 1, bold);
        thicken(&mut cover, out_w as usize, bold);
    }
    Mask { w: out_w, h: out_h, x, y, cover }
}

/// How many straight parts a curve that bends by `off` pixels needs.
fn parts(off: f32) -> i32 {
    match off {
        o if o < 0.3 => 1,
        o if o < 1.2 => 2,
        o if o < 5.0 => 4,
        o if o < 20.0 => 8,
        o if o < 80.0 => 16,
        _ => 32,
    }
}

/// Smears a picture by `by` pixels towards where numbers grow: to the
/// right, or down when a step is a whole row.
fn thicken(all: &mut [u8], step: usize, by: f32) {
    let whole = by as usize;
    let part = by - whole as f32;
    for i in (step..all.len()).rev() {
        let mut v = all[i];
        for d in 1..=whole {
            v = v.max(i.checked_sub(d * step).map_or(0, |j| all[j]));
        }
        if let Some(j) = i.checked_sub((whole + 1) * step) {
            v += (f32::from(all[j].saturating_sub(v)) * part) as u8;
        }
        all[i] = v;
    }
}
