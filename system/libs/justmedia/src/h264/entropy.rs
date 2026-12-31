//! The two ways H.264 writes its numbers: CABAC, an arithmetic code, and
//! CAVLC, tables of codes.

use super::tables::*;
use crate::bits::Bits;
use alloc::vec;
use alloc::vec::Vec;

/// The arithmetic decoder.
pub struct Cabac<'a> {
    d: &'a [u8],
    at: usize,
    /// The offset, with `bits` bits after it already read.
    value: u64,
    bits: i32,
    range: u32,
    /// State << 1 | more probable value.
    ctx: [u8; 460],
}

const fn transitions() -> [[u8; 128]; 2] {
    let mut t = [[0u8; 128]; 2];
    let mut i = 0;
    while i < 128 {
        let (state, mps) = (i >> 1, (i & 1) as u8);
        // The less probable: in state 0 the two change places.
        t[0][i] = (NEXT_STATE[state][0] << 1) | if state == 0 { mps ^ 1 } else { mps };
        t[1][i] = (NEXT_STATE[state][1] << 1) | mps;
        i += 1;
    }
    t
}
static NEXT: [[u8; 128]; 2] = transitions();

impl<'a> Cabac<'a> {
    pub fn new(d: &'a [u8], qp: i32, table: Option<usize>) -> Cabac<'a> {
        let t = table.map_or(&CONTEXT_I, |i| &CONTEXT_PB[i.min(2)]);
        let mut ctx = [0u8; 460];
        for (c, [m, n]) in ctx.iter_mut().zip(t) {
            let s = (((*m as i32 * qp.clamp(0, 51)) >> 4) + *n as i32).clamp(1, 126);
            *c = if s <= 63 { ((63 - s) << 1) as u8 } else { (((s - 64) << 1) | 1) as u8 };
        }
        let mut c = Cabac { d, at: 0, value: 0, bits: 0, range: 510, ctx };
        c.start(d);
        c
    }

    fn start(&mut self, d: &'a [u8]) {
        self.d = d;
        self.at = 0;
        self.value = 0;
        self.bits = -9;
        self.range = 510;
        self.fill();
    }

    #[inline]
    fn fill(&mut self) {
        while self.bits <= 40 {
            self.value = (self.value << 8) | self.d.get(self.at).copied().unwrap_or(0) as u64;
            self.at += 1;
            self.bits += 8;
        }
    }

    /// It has read well past the end: damaged.
    pub fn over(&self) -> bool {
        self.at > self.d.len() + 16
    }

    #[inline]
    pub fn get(&mut self, ctx: usize) -> bool {
        let s = self.ctx[ctx] as usize & 127;
        let lps = RANGE_LPS[s >> 1][(self.range >> 6) as usize & 3] as u32;
        self.range -= lps;
        let edge = (self.range as u64) << self.bits;
        let less = self.value >= edge;
        if less {
            self.value -= edge;
            self.range = lps;
        }
        self.ctx[ctx] = NEXT[!less as usize][s];
        let shift = self.range.leading_zeros() - 23;
        self.range <<= shift;
        self.bits -= shift as i32;
        if self.bits < 8 {
            self.fill();
        }
        (s & 1 == 1) ^ less
    }

    #[inline]
    pub fn bypass(&mut self) -> bool {
        self.bits -= 1;
        let edge = (self.range as u64) << self.bits;
        let one = self.value >= edge;
        if one {
            self.value -= edge;
        }
        if self.bits < 8 {
            self.fill();
        }
        one
    }

    pub fn terminate(&mut self) -> bool {
        self.range -= 2;
        let edge = (self.range as u64) << self.bits;
        if self.value >= edge {
            return true;
        }
        let shift = self.range.leading_zeros() - 23;
        self.range <<= shift;
        self.bits -= shift as i32;
        if self.bits < 8 {
            self.fill();
        }
        false
    }

    /// `n` bytes as they are, after which the code starts again.
    pub fn raw(&mut self, n: usize) -> &'a [u8] {
        let from = (self.at * 8).saturating_sub(self.bits.max(0) as usize).div_ceil(8).min(self.d.len());
        let to = (from + n).min(self.d.len());
        let d = self.d;
        self.start(&d[to..]);
        &d[from..to]
    }
}

/// The tables of codes, made once.
pub struct Codes {
    /// By zeros before the first one, then the three bits after it:
    /// total << 2 | trailing, and the length.
    token: [Vec<(u8, u8)>; 3],
    token_long: Vec<(u8, u8)>,
    token_dc: Vec<(u8, u8)>,
    zeros: Vec<Vec<(u8, u8)>>,
    zeros_dc: Vec<Vec<(u8, u8)>>,
    run: Vec<Vec<(u8, u8)>>,
}

/// A table read with `width` bits: (value, length).
fn direct(width: u32, len: &[u8], bits: &[u8]) -> Vec<(u8, u8)> {
    let mut t = vec![(0, 0); 1 << width];
    for (i, (&l, &b)) in len.iter().zip(bits).enumerate().filter(|(_, (l, _))| **l != 0) {
        let from = (b as usize) << (width - l as u32);
        t[from..from + (1 << (width - l as u32))].fill((i as u8, l));
    }
    t
}

impl Codes {
    pub fn new() -> Codes {
        let token = [0, 1, 2].map(|k| {
            let mut t = vec![(0u8, 0u8); 17 * 8];
            for (i, (&l, &b)) in COEFF_TOKEN_LEN[k].iter().zip(&COEFF_TOKEN_BITS[k]).enumerate().filter(|(_, (l, _))| **l != 0) {
                let more = 7 - b.leading_zeros().min(7);
                let from = (l as usize - more as usize - 1) * 8 + (((b as usize) & ((1 << more) - 1)) << (3 - more));
                t[from..from + (1 << (3 - more))].fill((i as u8, l));
            }
            t
        });
        Codes {
            token,
            token_long: direct(6, &COEFF_TOKEN_LEN[3], &COEFF_TOKEN_BITS[3]),
            token_dc: direct(8, &CHROMA_DC_TOKEN_LEN, &CHROMA_DC_TOKEN_BITS),
            zeros: TOTAL_ZEROS_LEN.iter().zip(&TOTAL_ZEROS_BITS).map(|(l, b)| direct(9, l, b)).collect(),
            zeros_dc: CHROMA_DC_ZEROS_LEN.iter().zip(&CHROMA_DC_ZEROS_BITS).map(|(l, b)| direct(3, l, b)).collect(),
            run: RUN_LEN.iter().zip(&RUN_BITS).map(|(l, b)| direct(11, l, b)).collect(),
        }
    }

    /// Reads a block of up to `max` coefficients, `near` as the neighbours
    /// have (-1: chroma DC): their places in the scan and their levels into
    /// `out`, last first. How many.
    pub fn block(&self, r: &mut Bits<'_>, near: i32, max: usize, out: &mut [(u8, i32); 16]) -> usize {
        let v = r.peek32();
        let (tok, len) = match near {
            -1 => self.token_dc[(v >> 24) as usize],
            0..=7 => {
                let z = v.leading_zeros().min(16);
                let t = &self.token[if near < 2 { 0 } else if near < 4 { 1 } else { 2 }];
                t[z as usize * 8 + ((((v as u64) << (z + 1)) as u32) >> 29) as usize]
            }
            _ => self.token_long[(v >> 26) as usize],
        };
        r.skip(len as u32);
        let (total, ones) = ((tok >> 2) as usize, (tok & 3) as usize);
        if total == 0 || total > max {
            return 0;
        }
        let mut suffix = (total > 10 && ones < 3) as u32;
        for (i, o) in out.iter_mut().enumerate().take(total) {
            if i < ones {
                o.1 = if r.flag() { -1 } else { 1 };
                continue;
            }
            let prefix = r.peek32().leading_zeros().min(25);
            r.skip(prefix + 1);
            let mut code = (prefix.min(15) << suffix) as i32;
            let size = match prefix {
                14 if suffix == 0 => 4,
                15.. => prefix - 3,
                _ => suffix,
            };
            code += r.take(size) as i32;
            if prefix >= 15 && suffix == 0 {
                code += 15;
            }
            if prefix >= 16 {
                code += (1 << (prefix - 3)) - 4096;
            }
            if i == ones && ones < 3 {
                code += 2;
            }
            let level = if code & 1 == 0 { (code + 2) >> 1 } else { (-code - 1) >> 1 };
            suffix = suffix.max(1);
            if level.abs() > (3 << (suffix - 1)) && suffix < 6 {
                suffix += 1;
            }
            o.1 = level;
        }
        let mut zeros = 0;
        if total < max {
            let (z, len) = if near == -1 {
                self.zeros_dc[total - 1][r.peek(3) as usize]
            } else {
                self.zeros[total - 1][r.peek(9) as usize]
            };
            r.skip(len as u32);
            zeros = z as usize;
        }
        let mut place = (total + zeros - 1).min(max - 1);
        for (i, o) in out.iter_mut().enumerate().take(total) {
            o.0 = place as u8;
            let mut run = 0;
            if zeros > 0 && i + 1 < total {
                let (n, len) = self.run[zeros.min(7) - 1][r.peek(11) as usize];
                r.skip(len as u32);
                run = (n as usize).min(zeros);
                zeros -= run;
            }
            place = place.saturating_sub(run + 1);
        }
        total
    }
}

/// The kinds of blocks CABAC tells apart.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Dc16 = 0,
    Ac16 = 1,
    Luma4 = 2,
    ChromaDc = 3,
    ChromaAc = 4,
    Luma8 = 5,
}

impl Cabac<'_> {
    /// Reads the coefficients of a block known to have some: places in the
    /// scan and levels, last first. How many.
    pub fn block(&mut self, kind: Kind, max: usize, out: &mut [(u8, i32); 64]) -> usize {
        const SIG: [usize; 6] = [105, 120, 134, 149, 152, 402];
        const LAST: [usize; 6] = [166, 181, 195, 210, 213, 417];
        const ABS: [usize; 6] = [227, 237, 247, 257, 266, 426];
        /// Contexts of `last_significant_coeff_flag` in 8x8 blocks.
        const LAST8: [u8; 63] = [
            0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4,
            4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8,
        ];
        let k = kind as usize;
        let (sig, last, abs) = (SIG[k], LAST[k], ABS[k]);
        let mut found = [0u8; 64];
        let mut n = 0;
        let mut i = 0;
        loop {
            if i == max - 1 {
                found[n] = i as u8;
                n += 1;
                break;
            }
            let (s, l) = match kind {
                Kind::Luma8 => (SIG_8X8[i] as usize, LAST8[i] as usize),
                Kind::ChromaDc => (i.min(2), i.min(2)),
                _ => (i, i),
            };
            if self.get(sig + s) {
                found[n] = i as u8;
                n += 1;
                if self.get(last + l) {
                    break;
                }
            }
            i += 1;
        }
        let (mut ones, mut more) = (0usize, 0usize);
        let top = if kind == Kind::ChromaDc { 3 } else { 4 };
        for (o, &p) in out.iter_mut().zip(found[..n].iter().rev()) {
            let c = if more > 0 { 0 } else { (1 + ones).min(4) };
            let mut level = 1;
            if self.get(abs + c) {
                let c = abs + 5 + more.min(top);
                level = 2;
                while level < 15 && self.get(c) {
                    level += 1;
                }
                if level == 15 {
                    let mut k = 0;
                    while k < 20 && self.bypass() {
                        level += 1 << k;
                        k += 1;
                    }
                    while k > 0 {
                        k -= 1;
                        level += (self.bypass() as i32) << k;
                    }
                }
                more += 1;
            } else {
                ones += 1;
            }
            *o = (p, if self.bypass() { -level } else { level });
        }
        n
    }
}
