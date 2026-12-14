//! Interface sizes between the whole ones (125%, 150%, 175%): the back
//! buffer is drawn at two pixels per unit, with as many units as fit the
//! screen at the size chosen, and shrunk onto the screen when a part of it
//! is shown, the way macOS does it. Text and icons keep the detail of the
//! double size; nothing is drawn blurred from a smaller picture.
//!
//! Each screen pixel is the average of the back buffer's pixels under it,
//! each counted by how much of it is covered (between one and three on an
//! axis, since a screen pixel covers 1.14 to 1.6 of them). The weights of
//! a row and of a column are worked out once per screen size ([`Taps`]).

use alloc::vec::Vec;

/// The pixels of the back buffer under one screen pixel, on one axis: the
/// first one and the weights (out of 256) of up to three.
#[derive(Clone, Copy, Default)]
pub struct Tap {
    pub first: u32,
    pub weights: [u16; 3],
}

/// Weights for shrinking `src` pixels onto `dst` (`src` >= `dst`).
pub fn taps(src: i32, dst: i32) -> Vec<Tap> {
    let (s, d) = (src.max(1) as i64, dst.max(1) as i64);
    (0..d)
        .map(|x| {
            // Screen pixel x covers [x * s, (x + 1) * s) in steps of 1/d of
            // a back buffer pixel; pixel i covers [i * d, (i + 1) * d).
            let (lo, hi) = (x * s, (x + 1) * s);
            let first = lo / d;
            let mut weights = [0u16; 3];
            let mut sum = 0;
            for (k, w) in weights.iter_mut().enumerate() {
                let i = first + k as i64;
                let cover = (hi.min((i + 1) * d) - lo.max(i * d)).max(0);
                *w = (cover * 256 / s) as u16;
                sum += *w;
            }
            // Rounding left a little out: to the heaviest.
            let top = (0..3).max_by_key(|&k| weights[k]).unwrap_or(0);
            weights[top] += 256 - sum.min(256);
            Tap { first: first.min(src as i64 - 1) as u32, weights }
        })
        .collect()
}

/// One screen row: back buffer rows `rows` (with their weights) shrunk
/// through `cols`, for screen columns `x0..x1`, into `out`.
pub fn row(src: &[u32], stride: usize, height: usize, ty: &Tap, cols: &[Tap], x0: usize, x1: usize, out: &mut Vec<u32>) {
    out.clear();
    for tx in &cols[x0..x1] {
        let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
        for (j, &wy) in ty.weights.iter().enumerate() {
            if wy == 0 {
                continue;
            }
            let y = (ty.first as usize + j).min(height - 1);
            let line = &src[y * stride..y * stride + stride];
            for (i, &wx) in tx.weights.iter().enumerate() {
                if wx == 0 {
                    continue;
                }
                let p = line[(tx.first as usize + i).min(stride - 1)];
                let w = wy as u32 * wx as u32;
                r += ((p >> 16) & 0xFF) * w;
                g += ((p >> 8) & 0xFF) * w;
                b += (p & 0xFF) * w;
            }
        }
        out.push(0xFF00_0000 | (r >> 16) << 16 | (g >> 16) << 8 | b >> 16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_add_up_and_cover_the_source() {
        for (s, d) in [(3072, 1920), (2560, 1920), (2194, 1920), (1920, 1920)] {
            let t = taps(s, d);
            assert_eq!(t.len(), d as usize);
            assert!(t.iter().all(|t| t.weights.iter().sum::<u16>() == 256));
            assert_eq!(t[0].first, 0);
            assert!(t.last().unwrap().first as i32 >= s - 3);
        }
    }

    #[test]
    fn a_flat_colour_stays_the_same() {
        let src = alloc::vec![0xFF40_8020u32; 8 * 8];
        let cols = taps(8, 5);
        let rows = taps(8, 5);
        let mut out = Vec::new();
        row(&src, 8, 8, &rows[2], &cols, 0, 5, &mut out);
        assert!(out.iter().all(|&p| p == 0xFF40_8020), "{out:x?}");
    }
}
