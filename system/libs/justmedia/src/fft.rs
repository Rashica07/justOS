//! The inverse MDCT the sound formats share.

use alloc::vec;
use alloc::vec::Vec;

type C = (f32, f32);

#[inline(always)]
fn mul(a: C, b: C) -> C {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

fn turn(part: f64) -> C {
    let a = -core::f64::consts::TAU * part;
    (justmath::cos(a) as f32, justmath::sin(a) as f32)
}

/// From `m` values to `2 * m` samples; `m` a power of two.
pub struct Imdct {
    m: usize,
    twist: Vec<C>,
    roots: Vec<C>,
    order: Vec<u16>,
    z: Vec<C>,
}

impl Imdct {
    pub fn new(m: usize) -> Imdct {
        let n = m / 2;
        let bits = n.trailing_zeros();
        Imdct {
            m,
            twist: (0..n).map(|i| turn((8 * i + 1) as f64 / (16 * m) as f64)).collect(),
            roots: (0..n / 2).map(|i| turn(i as f64 / n as f64)).collect(),
            order: (0..n).map(|i| (i.reverse_bits() >> (usize::BITS - bits)) as u16).collect(),
            z: vec![(0.0, 0.0); n],
        }
    }

    /// `x` becomes the sums of `x[k] cos(pi / m (n + 1/2)(k + 1/2))`.
    pub fn four(&mut self, x: &mut [f32]) {
        let (m, n) = (self.m, self.m / 2);
        let x = &mut x[..m];
        for i in 0..n {
            self.z[self.order[i] as usize] = mul((x[2 * i], x[m - 1 - 2 * i]), self.twist[i]);
        }
        let mut len = 1;
        while len < n {
            let step = n / (2 * len);
            for part in self.z.chunks_exact_mut(2 * len) {
                let (a, b) = part.split_at_mut(len);
                for (i, (a, b)) in a.iter_mut().zip(b).enumerate() {
                    let t = mul(*b, self.roots[i * step]);
                    *b = (a.0 - t.0, a.1 - t.1);
                    *a = (a.0 + t.0, a.1 + t.1);
                }
            }
            len *= 2;
        }
        for k in 0..n {
            let w = mul(self.z[k], self.twist[k]);
            x[2 * k] = w.0;
            x[m - 1 - 2 * k] = -w.1;
        }
    }

    /// The `2 * m` samples of `x`, not weighed.
    pub fn run(&mut self, x: &mut [f32], out: &mut [f32]) {
        self.four(x);
        let (m, h) = (self.m, self.m / 2);
        out[..h].copy_from_slice(&x[h..m]);
        for n in h..3 * h {
            out[n] = -x[3 * h - 1 - n];
        }
        for n in 3 * h..2 * m {
            out[n] = -x[n - 3 * h];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_the_definition() {
        let m = 16;
        let x: Vec<f32> = (0..m).map(|i| ((i * 7 + 3) % 11) as f32 - 5.0).collect();
        let mut out = vec![0.0; 2 * m];
        Imdct::new(m).run(&mut x.clone(), &mut out);
        for (n, o) in out.iter().enumerate() {
            let a = core::f64::consts::PI / m as f64 * (n as f64 + 0.5 + m as f64 / 2.0);
            let s: f64 = x.iter().enumerate().map(|(k, v)| *v as f64 * (a * (k as f64 + 0.5)).cos()).sum();
            assert!((s - *o as f64).abs() < 1e-3, "{n}: {s} {o}");
        }
    }
}
