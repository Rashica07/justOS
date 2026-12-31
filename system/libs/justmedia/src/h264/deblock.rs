//! Smooths the edges of the blocks, once the picture is whole.

use super::mb::{Info, Sort};
use super::Decoder;

const ALPHA: [u8; 52] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 5, 6, 7, 8, 9, 10, 12, 13, 15, 17, 20, 22, 25, 28, 32, 36, 40, 45, 50, 56, 63, 71, 80, 90, 101,
    113, 127, 144, 162, 182, 203, 226, 255, 255,
];
const BETA: [u8; 52] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14, 15, 15,
    16, 16, 17, 17, 18, 18,
];
const TC0: [[u8; 3]; 52] = [
    [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0],
    [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 1], [0, 0, 1], [0, 0, 1], [0, 0, 1], [0, 1, 1], [0, 1, 1], [1, 1, 1], [1, 1, 1], [1, 1, 1],
    [1, 1, 1], [1, 1, 2], [1, 1, 2], [1, 1, 2], [1, 1, 2], [1, 2, 3], [1, 2, 3], [2, 2, 3], [2, 2, 4], [2, 3, 4], [2, 3, 4], [3, 3, 5], [3, 4, 6],
    [3, 4, 6], [4, 5, 7], [4, 5, 8], [4, 6, 9], [5, 7, 10], [6, 8, 11], [6, 8, 13], [7, 10, 14], [8, 11, 16], [9, 12, 18], [10, 13, 20], [11, 15, 23],
    [13, 17, 25],
];

/// An edge: four strengths, along `step`; `across` goes over it. `N` samples
/// for each strength (4 of luma, 2 of chroma).
struct Edge {
    alpha: i32,
    beta: i32,
    index: usize,
}

impl Edge {
    fn new(qp: i32, a: i32, b: i32) -> Option<Edge> {
        let index = (qp + a).clamp(0, 51) as usize;
        let e = Edge { alpha: ALPHA[index] as i32, beta: BETA[(qp + b).clamp(0, 51) as usize] as i32, index };
        (e.alpha > 0 && e.beta > 0).then_some(e)
    }

    fn luma(&self, d: &mut [u8], at: usize, across: usize, step: usize, strength: &[u8; 4]) {
        // Everything it can touch, so the checks are made once.
        let Some(d) = d.get_mut(at - 4 * across..=at + 3 * across + 15 * step) else { return };
        let at = 4 * across;
        if strength[0] < 4 {
            return self.soft(d, at, across, step, strength);
        }
        for i in 0..16 {
            let s = strength[i / 4];
            if s == 0 {
                continue;
            }
            let q = at + i * step;
            let g = |k: usize| d[k] as i32;
            let (p1, p0, q0, q1) = (g(q - 2 * across), g(q - across), g(q), g(q + across));
            if (p0 - q0).abs() >= self.alpha || (p1 - p0).abs() >= self.beta || (q1 - q0).abs() >= self.beta {
                continue;
            }
            let (p2, q2) = (g(q - 3 * across), g(q + 2 * across));
            let (ap, aq) = ((p2 - p0).abs() < self.beta, (q2 - q0).abs() < self.beta);
            let strong = (p0 - q0).abs() < (self.alpha >> 2) + 2;
            if ap && strong {
                let p3 = g(q - 4 * across);
                d[q - across] = ((p2 + 2 * (p1 + p0 + q0) + q1 + 4) >> 3) as u8;
                d[q - 2 * across] = ((p2 + p1 + p0 + q0 + 2) >> 2) as u8;
                d[q - 3 * across] = ((2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3) as u8;
            } else {
                d[q - across] = ((2 * p1 + p0 + q1 + 2) >> 2) as u8;
            }
            if aq && strong {
                let q3 = d[q + 3 * across] as i32;
                d[q] = ((p1 + 2 * (p0 + q0 + q1) + q2 + 4) >> 3) as u8;
                d[q + across] = ((p0 + q0 + q1 + q2 + 2) >> 2) as u8;
                d[q + 2 * across] = ((2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3) as u8;
            } else {
                d[q] = ((2 * q1 + q0 + p1 + 2) >> 2) as u8;
            }
        }
    }

    /// The common case, 16 samples at once.
    fn soft(&self, d: &mut [u8], at: usize, across: usize, step: usize, strength: &[u8; 4]) {
        let mut v = [[0i16; 16]; 6];
        if step == 1 {
            for (k, v) in v.iter_mut().enumerate() {
                let r: &[u8; 16] = d[at + k * across - 3 * across..][..16].try_into().unwrap();
                *v = r.map(|b| b as i16);
            }
        } else {
            for i in 0..16 {
                let r: &[u8; 6] = d[at - 3 + i * step..][..6].try_into().unwrap();
                for k in 0..6 {
                    v[k][i] = r[k] as i16;
                }
            }
        }
        let (alpha, beta) = (self.alpha as i16, self.beta as i16);
        let t = strength.map(|s| if s == 0 { -1 } else { TC0[self.index][s as usize - 1] as i16 });
        let [p2, p1, p0, q0, q1, q2] = v;
        let mut on = [0i16; 16];
        let mut any = 0;
        for i in 0..16 {
            let far = |a: i16, b: i16, l: i16| -(((a - b).abs() < l) as i16);
            on[i] = far(p0[i], q0[i], alpha) & far(p1[i], p0[i], beta) & far(q1[i], q0[i], beta) & -((t[i / 4] >= 0) as i16);
            any |= on[i];
        }
        if any == 0 {
            return;
        }
        let mut o = [p1, p0, q0, q1];
        for i in 0..16 {
            let t0 = t[i / 4];
            let ap = -(((p2[i] - p0[i]).abs() < beta) as i16) & on[i];
            let aq = -(((q2[i] - q0[i]).abs() < beta) as i16) & on[i];
            let t = t0 - ap - aq;
            let k = (((q0[i] - p0[i]) * 4 + p1[i] - q1[i] + 4) >> 3).min(t).max(-t) & on[i];
            o[1][i] = (p0[i] + k).clamp(0, 255);
            o[2][i] = (q0[i] - k).clamp(0, 255);
            let mid = (p0[i] + q0[i] + 1) >> 1;
            o[0][i] = p1[i] + (((p2[i] + mid - 2 * p1[i]) >> 1).min(t0).max(-t0) & ap);
            o[3][i] = q1[i] + (((q2[i] + mid - 2 * q1[i]) >> 1).min(t0).max(-t0) & aq);
        }
        if step == 1 {
            for (k, o) in o.iter().enumerate() {
                d[at + k * across - 2 * across..][..16].copy_from_slice(&o.map(|v| v as u8));
            }
        } else {
            for i in 0..16 {
                d[at - 2 + i * step..][..4].copy_from_slice(&[o[0][i] as u8, o[1][i] as u8, o[2][i] as u8, o[3][i] as u8]);
            }
        }
    }

    fn chroma(&self, d: &mut [u8], at: usize, across: usize, step: usize, strength: &[u8; 4]) {
        let Some(d) = d.get_mut(at - 2 * across..=at + across + 7 * step) else { return };
        let at = 2 * across;
        for i in 0..8 {
            let s = strength[i / 2];
            if s == 0 {
                continue;
            }
            let q = at + i * step;
            let g = |k: usize| d[k] as i32;
            let (p1, p0, q0, q1) = (g(q - 2 * across), g(q - across), g(q), g(q + across));
            if (p0 - q0).abs() >= self.alpha || (p1 - p0).abs() >= self.beta || (q1 - q0).abs() >= self.beta {
                continue;
            }
            if s < 4 {
                let t = TC0[self.index][s as usize - 1] as i32 + 1;
                let v = (((q0 - p0) * 4 + p1 - q1 + 4) >> 3).clamp(-t, t);
                d[q - across] = (p0 + v).clamp(0, 255) as u8;
                d[q] = (q0 - v).clamp(0, 255) as u8;
            } else {
                d[q - across] = ((2 * p1 + p0 + q1 + 2) >> 2) as u8;
                d[q] = ((2 * q1 + q0 + p1 + 2) >> 2) as u8;
            }
        }
    }
}

impl Decoder {
    pub(super) fn deblock(&mut self) {
        for y in 0..self.s.h {
            for x in 0..self.s.w {
                let i = self.st.info[y * self.s.w + x];
                if i.slice == 0 || self.smooth[i.slice as usize - 1].off {
                    continue;
                }
                self.edges(&i, x, y);
            }
        }
    }

    /// The movements of two blocks are not alike.
    #[inline]
    fn differ(&self, p: usize, q: usize) -> bool {
        let (id, mv) = (&self.cur.ref_id, &self.cur.mv);
        let far = |a: [i16; 2], b: [i16; 2]| (a[0] as i32 - b[0] as i32).abs() >= 4 || (a[1] as i32 - b[1] as i32).abs() >= 4;
        let (p0, p1, q0, q1) = (id[0][p], id[1][p], id[0][q], id[1][q]);
        if !((p0 == q0 && p1 == q1) || (p0 == q1 && p1 == q0)) {
            return true;
        }
        // Without a reference (0) the movement is 0 on both sides.
        let straight = || far(mv[0][p], mv[0][q]) || far(mv[1][p], mv[1][q]);
        let crossed = || far(mv[0][p], mv[1][q]) || far(mv[1][p], mv[0][q]);
        if p0 == p1 {
            straight() && crossed()
        } else if p0 == q0 {
            straight()
        } else {
            crossed()
        }
    }

    fn edges(&mut self, me: &Info, x: usize, y: usize) {
        let k = self.smooth[me.slice as usize - 1];
        let w = self.s.w;
        let (b4, s4, st) = (y * w * 16 + x * 4, w * 4, self.cur.stride);
        let (ly, lc) = (y * 16 * st + x * 16, y * 8 * (st / 2) + x * 8);
        for down in [false, true] {
            let (out, step4, across4) = if down { (y == 0, 1, s4) } else { (x == 0, s4, 1) };
            let (across, step) = if down { (st, 1) } else { (1, st) };
            let (acrossc, stepc) = if down { (st / 2, 1) } else { (1, st / 2) };
            for e in 0..4 {
                if me.t8 && e & 1 == 1 {
                    continue;
                }
                let mut other = *me;
                if e == 0 {
                    if out {
                        continue;
                    }
                    other = self.st.info[y * w + x - if down { w } else { 1 }];
                    if other.slice == 0 || (k.inside && other.slice != me.slice) {
                        continue;
                    }
                }
                let mut strength = [0u8; 4];
                if me.intra() || other.intra() {
                    strength = [if e == 0 { 4 } else { 3 }; 4];
                } else if e > 0 && me.coded == 0 && me.sort == Sort::Inter && self.whole(b4, s4) {
                    continue;
                } else {
                    for (i, s) in strength.iter_mut().enumerate() {
                        // The bits of the two blocks in their macroblocks.
                        let bit = |e: usize| if down { e * 4 + i } else { i * 4 + e };
                        let q = b4 + e * across4 + i * step4;
                        let coded = me.coded >> bit(e) & 1 != 0 || other.coded >> bit((e + 3) % 4) & 1 != 0;
                        *s = if coded { 2 } else { self.differ(q - across4, q) as u8 };
                    }
                }
                if strength == [0; 4] {
                    continue;
                }
                let mean = |a: u8, b: u8| (a as i32 + b as i32 + 1) >> 1;
                if let Some(f) = Edge::new(mean(me.qp, other.qp), k.alpha, k.beta) {
                    f.luma(&mut self.cur.y, ly + e * 4 * across, across, step, &strength);
                }
                if e & 1 == 0 {
                    for (c, d) in [&mut self.cur.u, &mut self.cur.v].into_iter().enumerate() {
                        if let Some(f) = Edge::new(mean(me.qpc[c], other.qpc[c]), k.alpha, k.beta) {
                            f.chroma(d, lc + e * 2 * acrossc, acrossc, stepc, &strength);
                        }
                    }
                }
            }
        }
    }

    /// The whole macroblock moves as one: no edges inside.
    fn whole(&self, b4: usize, s4: usize) -> bool {
        (0..2).all(|l| {
            let (mv, id) = (self.cur.mv[l][b4], self.cur.ref_id[l][b4]);
            (0..4).all(|y| {
                let at = b4 + y * s4;
                self.cur.mv[l][at..at + 4].iter().all(|v| *v == mv) && self.cur.ref_id[l][at..at + 4].iter().all(|v| *v == id)
            })
        })
    }
}
