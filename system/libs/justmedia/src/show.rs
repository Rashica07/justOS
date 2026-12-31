//! A picture as it is shown: scaled, in red, green and blue.

use crate::h264::Picture;
use alloc::vec;
use alloc::vec::Vec;

/// Where the pixels of a row come from: the left one of two, and how much
/// of the right one there is (of 256).
fn places(from: usize, to: usize) -> Vec<(u32, u16)> {
    let step = ((from as u64) << 16) / to.max(1) as u64;
    (0..to as u64)
        .map(|i| {
            let at = (i * step + step / 2).saturating_sub(1 << 15).min((from.max(1) as u64 - 1) << 16);
            ((at >> 16) as u32, (at >> 8 & 255) as u16)
        })
        .collect()
}

/// A row between two others.
fn between(a: &[u8], b: &[u8], part: u16, out: &mut [u8]) {
    if part == 0 {
        return out.copy_from_slice(&a[..out.len()]);
    }
    let keep = 256 - part;
    for ((o, &a), &b) in out.iter_mut().zip(a).zip(b) {
        *o = ((a as u16 * keep + b as u16 * part) >> 8) as u8;
    }
}

/// Spreads a row over another width. `row` has one more at the end.
fn spread(row: &[u8], at: &[(u32, u16)], out: &mut [i16]) {
    for (o, &(i, part)) in out.iter_mut().zip(at) {
        let i = i as usize;
        let (a, b) = match row.get(i..i + 2) {
            Some(p) => (p[0] as u16, p[1] as u16),
            None => (0, 0),
        };
        *o = ((a * (256 - part) + b * part) >> 8) as i16;
    }
}

fn high(a: i16, b: i16) -> i16 {
    ((a as i32 * b as i32) >> 16) as i16
}

/// Red, green and blue of a row, from its light and its two colours.
fn colours(y: &[i16], u: &[i16], v: &[i16], full: bool, hd: bool, out: &mut [u32]) {
    // What the light, and the two colours, are multiplied by (of 16384):
    // red and blue less one, that would not fit.
    let k: [f32; 4] = if hd { [0.5748, 0.1873, 0.4681, 0.8556] } else { [0.402, 0.3441, 0.7141, 0.772] };
    let grow = if full { 1.0 } else { 255.0 / 224.0 };
    let of = |f: f32| (f * 16384.0) as i16;
    let (r, gu, gv, b) = (of((1.0 + k[0]) * grow - 1.0), of(k[1] * grow), of(k[2] * grow), of((1.0 + k[3]) * grow - 1.0));
    let (dark, light) = if full { (0, 16384) } else { (16, of(255.0 / 219.0)) };
    for (((o, &y), &u), &v) in out.iter_mut().zip(y).zip(u).zip(v) {
        let y = high((y - dark).max(0) * 128, light) + 16;
        let (u, v) = (u - 128, v - 128);
        let (u7, v7) = (u * 128, v * 128);
        let red = (y + v * 32 + high(v7, r)) >> 5;
        let green = (y - high(u7, gu) - high(v7, gv)) >> 5;
        let blue = (y + u * 32 + high(u7, b)) >> 5;
        *o = 0xFF00_0000 | (red.clamp(0, 255) as u32) << 16 | (green.clamp(0, 255) as u32) << 8 | blue.clamp(0, 255) as u32;
    }
}

impl Picture {
    /// Paints it on `out`, `w` wide and `h` high.
    pub fn paint(&self, w: usize, h: usize, out: &mut [u32]) {
        let (left, top, sw, sh) = self.crop;
        if w == 0 || h == 0 || sw < 2 || sh < 2 || out.len() < w * h {
            return;
        }
        let (cw, ch, half) = (sw.div_ceil(2), sh.div_ceil(2), self.stride / 2);
        let (across, down) = (places(sw, w), places(sh, h));
        let c_across = places(cw, w);
        let mut row = vec![0u8; sw + 1];
        let mut light = vec![0i16; w];
        let mut tint = [vec![0i16; w], vec![0i16; w]];
        let mut last = usize::MAX;
        for (o, (y, part)) in out.chunks_exact_mut(w).zip(down) {
            let y = y as usize;
            let line = |y: usize| self.y.get((top + y.min(sh - 1)) * self.stride + left..).and_then(|r| r.get(..sw));
            let (Some(a), Some(b)) = (line(y), line(y + 1)) else { return };
            if w == sw {
                between(a, b, part, &mut row[..sw]);
                for (o, &v) in light.iter_mut().zip(&row) {
                    *o = v as i16;
                }
            } else {
                between(a, b, part, &mut row[..sw]);
                row[sw] = row[sw - 1];
                spread(&row, &across, &mut light);
            }
            let cy = ((y + (part as usize >> 7)) / 2).min(ch - 1);
            if cy != last {
                last = cy;
                for (plane, out) in [&self.u, &self.v].into_iter().zip(&mut tint) {
                    let Some(r) = plane.get((top / 2 + cy) * half + left / 2..).and_then(|r| r.get(..cw)) else { return };
                    row[..cw].copy_from_slice(r);
                    row[cw] = r[cw - 1];
                    spread(&row, &c_across, out);
                }
            }
            colours(&light, &tint[0], &tint[1], self.full, self.hd, o);
        }
    }
}
