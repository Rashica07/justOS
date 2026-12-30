//! The macroblocks of a slice: read, guessed, put in the picture.

use super::entropy::{Cabac, Kind};
use super::pred::{self, Around, From, Part, Plane, Weight};
use super::tables::*;
use super::{Decoder, Slice, ZIGZAG4, ZIGZAG8};
use crate::bits::Bits;
use crate::{Error, Result};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Sort {
    #[default]
    Inter,
    I4,
    I8,
    I16,
    Pcm,
}

/// What is remembered of a macroblock.
#[derive(Clone, Copy, Default)]
pub struct Info {
    /// Its slice, from 1; 0: not there yet.
    pub slice: u16,
    pub sort: Sort,
    skip: bool,
    direct: bool,
    pub t8: bool,
    /// Coded blocks: luma, then chroma << 4.
    cbp: u8,
    pub qp: u8,
    pub qpc: [u8; 2],
    chroma_mode: u8,
    /// The DC blocks that have something: luma, blue, red.
    dc: u8,
    /// The 4x4 blocks that have something, by rows.
    pub coded: u16,
}

impl Info {
    pub fn intra(&self) -> bool {
        self.sort != Sort::Inter
    }
}

/// What is remembered of the picture under way.
pub struct State {
    pub info: Vec<Info>,
    /// Coefficients of each 4x4 block.
    nnz: Vec<u8>,
    nnzc: [Vec<u8>; 2],
    mode: Vec<u8>,
    mvd: [Vec<[u8; 2]>; 2],
    /// References that are not the first (and not of direct blocks).
    gt: [Vec<bool>; 2],
    coef: [i32; 256],
    coefc: [[i32; 64]; 2],
    qp: i32,
    last_dqp: bool,
}

impl Default for State {
    fn default() -> State {
        State {
            info: Vec::new(),
            nnz: Vec::new(),
            nnzc: Default::default(),
            mode: Vec::new(),
            mvd: Default::default(),
            gt: Default::default(),
            coef: [0; 256],
            coefc: [[0; 64]; 2],
            qp: 0,
            last_dqp: false,
        }
    }
}

impl State {
    pub fn begin(&mut self, w: usize, h: usize) {
        let n = w * h;
        self.info.clear();
        self.info.resize(n, Info::default());
        if self.nnz.len() != n * 16 {
            self.nnz = vec![0; n * 16];
            self.nnzc = [vec![0; n * 4], vec![0; n * 4]];
            self.mode = vec![2; n * 16];
            self.mvd = [vec![[0; 2]; n * 16], vec![[0; 2]; n * 16]];
            self.gt = [vec![false; n * 16], vec![false; n * 16]];
        }
    }
}

struct Read<'a> {
    bits: Bits<'a>,
    /// The arithmetic decoder, if the stream uses it.
    cabac: Option<Cabac<'a>>,
}

/// The macroblock being read, and which of its neighbours it can look at.
#[derive(Clone, Copy)]
struct Here {
    i: usize,
    x: usize,
    y: usize,
    /// Its first 4x4 block, and how far the row below is.
    b4: usize,
    s4: usize,
    b2: usize,
    s2: usize,
    a: bool,
    b: bool,
    c: bool,
    d: bool,
}

const BX: [usize; 16] = [0, 1, 0, 1, 2, 3, 2, 3, 0, 1, 0, 1, 2, 3, 2, 3];
const BY: [usize; 16] = [0, 0, 1, 1, 0, 0, 1, 1, 2, 2, 3, 3, 2, 2, 3, 3];
/// When a 4x4 block comes, by rows.
const TURN: [u8; 16] = [0, 1, 4, 5, 2, 3, 6, 7, 8, 9, 12, 13, 10, 11, 14, 15];

const CHROMA_QP: [u8; 52] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 29, 30, 31, 32, 32, 33, 34, 34, 35, 35,
    36, 36, 37, 37, 37, 38, 38, 38, 39, 39, 39, 39,
];

/// Lists used by the two halves of B macroblocks 4 to 21 (1: the first,
/// 2: the second, 3: both).
const HALVES: [[u8; 2]; 9] = [[1, 1], [2, 2], [1, 2], [2, 1], [1, 3], [2, 3], [3, 1], [3, 2], [3, 3]];
/// The quarters of B: lists, width and height of their pieces.
const QUARTERS: [(u8, usize, usize); 13] = [
    (0, 1, 1),
    (1, 2, 2),
    (2, 2, 2),
    (3, 2, 2),
    (1, 2, 1),
    (1, 1, 2),
    (2, 2, 1),
    (2, 1, 2),
    (3, 2, 1),
    (3, 1, 2),
    (1, 1, 1),
    (2, 1, 1),
    (3, 1, 1),
];

fn median(a: i16, b: i16, c: i16) -> i16 {
    a.max(b).min(a.min(b).max(c))
}

type Near = (i8, [i16; 2]);
/// Not there, which is not the same as there without a movement (-1).
const NONE: Near = (-2, [0; 2]);

impl Decoder {
    pub(super) fn macroblocks(&mut self, mut bits: Bits<'_>, mut at: usize, qp: i32, table: Option<usize>) -> Result<()> {
        let slice = self.smooth.len() as u16;
        let total = self.s.w * self.s.h;
        let cabac = self.p.cabac.then(|| {
            bits.align();
            Cabac::new(bits.rest(), qp, table)
        });
        let rest = bits.rest();
        let end = if cabac.is_some() {
            0
        } else {
            let zeros = rest.iter().rev().take_while(|b| **b == 0).count();
            let last = rest.len().checked_sub(zeros + 1);
            bits.at().next_multiple_of(8) + last.map_or(0, |l| l * 8 + 7 - rest[l].trailing_zeros() as usize)
        };
        let mut r = Read { bits, cabac };
        self.st.qp = qp;
        self.st.last_dqp = false;
        let mut run = None;
        while at < total {
            let m = self.here(at, slice);
            self.st.info[at] = Info { slice, ..Info::default() };
            let mut skip = false;
            if self.head.kind != Slice::I {
                if let Some(c) = &mut r.cabac {
                    let info = &self.st.info;
                    let n = (m.a && !info[at - 1].skip) as usize + (m.b && !info[at - self.s.w].skip) as usize;
                    skip = c.get(if self.head.kind == Slice::P { 11 } else { 24 } + n);
                } else {
                    let n = *run.get_or_insert_with(|| r.bits.ue());
                    skip = n > 0;
                    run = if skip { Some(n - 1) } else { None };
                }
            }
            if skip {
                self.skip(&m);
            } else {
                self.block(&mut r, &m)?;
            }
            at += 1;
            match &mut r.cabac {
                Some(c) => {
                    if c.terminate() {
                        break;
                    }
                    if c.over() {
                        return Err(Error::Damaged);
                    }
                }
                None => {
                    if run.is_none_or(|n| n == 0) && r.bits.at() >= end {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn here(&self, i: usize, slice: u16) -> Here {
        let w = self.s.w;
        let (x, y) = (i % w, i / w);
        let has = |j: usize| self.st.info[j].slice == slice;
        Here {
            i,
            x,
            y,
            b4: y * w * 16 + x * 4,
            s4: w * 4,
            b2: y * w * 4 + x * 2,
            s2: w * 2,
            a: x > 0 && has(i - 1),
            b: y > 0 && has(i - w),
            c: y > 0 && x + 1 < w && has(i - w + 1),
            d: y > 0 && x > 0 && has(i - w - 1),
        }
    }

    fn set_qp(&mut self, m: &Here, qp: i32) {
        let c = self.p.chroma_qp.map(|o| CHROMA_QP[(qp + o).clamp(0, 51) as usize]);
        let i = &mut self.st.info[m.i];
        (i.qp, i.qpc) = (qp as u8, c);
    }

    /// Nothing is coded for it.
    fn empty(&mut self, m: &Here) {
        for y in 0..4 {
            self.st.nnz[m.b4 + y * m.s4..][..4].fill(0);
        }
        for p in &mut self.st.nnzc {
            p[m.b2..][..2].fill(0);
            p[m.b2 + m.s2..][..2].fill(0);
        }
    }

    fn clear_mvd(&mut self, m: &Here) {
        if self.p.cabac {
            for l in 0..2 {
                for y in 0..4 {
                    self.st.mvd[l][m.b4 + y * m.s4..][..4].fill([0; 2]);
                    self.st.gt[l][m.b4 + y * m.s4..][..4].fill(false);
                }
            }
        }
    }

    fn skip(&mut self, m: &Here) {
        self.st.last_dqp = false;
        self.set_qp(m, self.st.qp);
        self.empty(m);
        self.clear_mvd(m);
        self.st.info[m.i].skip = true;
        if self.head.kind == Slice::B {
            self.st.info[m.i].direct = true;
            self.direct(m, 15);
        } else {
            let (a, b, c) = self.around(0, m, 0, 0, 4);
            let still = |n: Near| n == (0, [0, 0]);
            let mv = if !m.a || !m.b || still(a) || still(b) { [0; 2] } else { middle(0, a, b, c) };
            self.set_mv(0, m, (0, 0, 4, 4), 0, mv);
            self.set_mv(1, m, (0, 0, 4, 4), -1, [0; 2]);
        }
        self.guess(m);
    }

    // Movements

    fn set_mv(&mut self, l: usize, m: &Here, (x, y, w, h): (usize, usize, usize, usize), r: i8, mv: [i16; 2]) {
        let id = if r >= 0 { self.head.lists[l].get(r as usize).map_or(0, |p| p.id) } else { 0 };
        for j in y..y + h {
            let at = m.b4 + j * m.s4 + x;
            self.cur.mv[l][at..at + w].fill(mv);
            self.cur.refs[l][at..at + w].fill(r);
            self.cur.ref_id[l][at..at + w].fill(id);
        }
    }

    #[inline]
    fn near(&self, l: usize, at: usize) -> Near {
        (self.cur.refs[l][at], self.cur.mv[l][at])
    }

    /// The movements left, above and above right (or left, if there is none
    /// there) of a piece `w` blocks wide.
    fn around(&self, l: usize, m: &Here, x: usize, y: usize, w: usize) -> (Near, Near, Near) {
        let at = m.b4 + y * m.s4 + x;
        let a = if x > 0 || m.a { self.near(l, at - 1) } else { NONE };
        let b = if y > 0 || m.b { self.near(l, at - m.s4) } else { NONE };
        let right = match (x + w < 4, y > 0) {
            (true, true) => TURN[(y - 1) * 4 + x + w] < TURN[y * 4 + x],
            (true, false) => m.b,
            (false, true) => false,
            (false, false) => m.c,
        };
        let c = if right {
            self.near(l, at - m.s4 + w)
        } else {
            let left = match (x > 0, y > 0) {
                (true, true) => true,
                (true, false) => m.b,
                (false, true) => m.a,
                (false, false) => m.d,
            };
            if left { self.near(l, at - m.s4 - 1) } else { NONE }
        };
        (a, b, c)
    }

    /// Direct movement of the quarters in `which`: from the neighbours, or
    /// from the picture that comes next.
    fn direct(&mut self, m: &Here, which: u8) {
        let Some(col) = self.head.lists[1].first().cloned() else { return };
        let long = self.head.long[1][0];
        let eight = self.s.direct8;
        let step = if eight { 2 } else { 1 };
        // Where to look in the other picture for the block at (x, y).
        let place = |x: usize, y: usize| {
            let (x, y) = if eight { (x / 2 * 3, y / 2 * 3) } else { (x, y) };
            m.b4 + y * m.s4 + x
        };
        if self.head.direct_spatial {
            let mut guess = [(-1i8, [0i16; 2]); 2];
            for (l, g) in guess.iter_mut().enumerate() {
                let (a, b, c) = self.around(l, m, 0, 0, 4);
                let r = [a.0, b.0, c.0].into_iter().filter(|r| *r >= 0).min().unwrap_or(-1);
                *g = (r, if r >= 0 { middle(r, a, b, c) } else { [0; 2] });
            }
            if guess[0].0 < 0 && guess[1].0 < 0 {
                guess = [(0, [0; 2]); 2];
            }
            for y in (0..4).step_by(step) {
                for x in (0..4).step_by(step).filter(|x| which & (1 << (y / 2 * 2 + x / 2)) != 0) {
                    let at = place(x, y);
                    let l = (col.refs[0][at] < 0) as usize;
                    let v = col.mv[l][at];
                    let still = !long && col.refs[l][at] == 0 && v.iter().all(|v| (-1..=1).contains(v));
                    for (l, (r, mv)) in guess.into_iter().enumerate() {
                        self.set_mv(l, m, (x, y, step, step), r, if r == 0 && still { [0; 2] } else { mv });
                    }
                }
            }
            return;
        }
        for y in (0..4).step_by(step) {
            for x in (0..4).step_by(step).filter(|x| which & (1 << (y / 2 * 2 + x / 2)) != 0) {
                let at = place(x, y);
                let l = (col.refs[0][at] < 0) as usize;
                let (mut r, mut v) = (0, [0; 2]);
                if col.refs[l][at] >= 0 {
                    let id = col.ref_id[l][at];
                    r = self.head.lists[0].iter().position(|p| p.id == id).unwrap_or(0);
                    v = col.mv[l][at];
                }
                let first = &self.head.lists[0][r];
                let td = (col.poc - first.poc).clamp(-128, 127);
                let (mut v0, mut v1) = (v, [0; 2]);
                if td != 0 && !self.head.long[0][r] {
                    let tb = (self.cur.poc - first.poc).clamp(-128, 127);
                    let k = scale(tb, td);
                    v0 = v.map(|v| ((k * v as i32 + 128) >> 8) as i16);
                    v1 = [v0[0].wrapping_sub(v[0]), v0[1].wrapping_sub(v[1])];
                }
                self.set_mv(0, m, (x, y, step, step), r as i8, v0);
                self.set_mv(1, m, (x, y, step, step), 0, v1);
            }
        }
    }

    fn read_ref(&mut self, r: &mut Read<'_>, m: &Here, l: usize, (x, y, w, h): (usize, usize, usize, usize)) -> Result<i8> {
        let n = self.head.lists[l].len();
        if n < 2 {
            return Ok(0);
        }
        let at = m.b4 + y * m.s4 + x;
        let v = if let Some(c) = &mut r.cabac {
            let gt = &self.st.gt[l];
            let mut ctx = ((x > 0 || m.a) && gt[at - 1]) as usize + 2 * ((y > 0 || m.b) && gt[at - m.s4]) as usize;
            let mut v = 0;
            while v < 32 && c.get(54 + ctx) {
                v += 1;
                ctx = (ctx >> 2) + 4;
            }
            v
        } else if n == 2 {
            1 - r.bits.take(1)
        } else {
            r.bits.ue()
        };
        if v as usize >= n {
            return Err(Error::Damaged);
        }
        if self.p.cabac {
            for j in 0..h {
                self.st.gt[l][at + j * m.s4..][..w].fill(v > 0);
            }
        }
        Ok(v as i8)
    }

    /// Reads by how much the movement differs from the guess, and keeps it.
    fn read_mv(&mut self, r: &mut Read<'_>, m: &Here, l: usize, p: (usize, usize, usize, usize), rf: i8, guess: [i16; 2]) {
        let (x, y, w, h) = p;
        let d = if let Some(c) = &mut r.cabac {
            let at = m.b4 + y * m.s4 + x;
            let near = &self.st.mvd[l];
            let a = if x > 0 || m.a { near[at - 1] } else { [0; 2] };
            let b = if y > 0 || m.b { near[at - m.s4] } else { [0; 2] };
            let d = [0, 1].map(|k| mvd(c, 40 + 7 * k, a[k] as u32 + b[k] as u32));
            let kept = d.map(|v| v.unsigned_abs().min(127) as u8);
            for j in 0..h {
                self.st.mvd[l][at + j * m.s4..][..w].fill(kept);
            }
            d
        } else {
            [r.bits.se(), r.bits.se()]
        };
        let mv = [0, 1].map(|k| (guess[k] as i32).wrapping_add(d[k]) as i16);
        self.set_mv(l, m, p, rf, mv);
    }

    /// Reads where an inter macroblock comes from. Whether its pieces are
    /// large enough for the 8x8 transform.
    fn movements(&mut self, r: &mut Read<'_>, m: &Here, kind: u32) -> Result<bool> {
        let b = self.head.kind == Slice::B;
        self.clear_mvd(m);
        if b && kind == 0 {
            self.st.info[m.i].direct = true;
            self.direct(m, 15);
            return Ok(self.s.direct8);
        }
        if (b && kind == 22) || (!b && kind >= 3) {
            let mut q = [(1, 2, 2); 4];
            for q in &mut q {
                *q = if b { QUARTERS[self.quarter_b(r)?] } else { self.quarter_p(r)? };
            }
            let direct = (0..4).filter(|i| q[*i].0 == 0).fold(0, |n, i| n | 1 << i);
            if direct != 0 {
                self.direct(m, direct);
            }
            let mut refs = [[-1i8; 4]; 2];
            for l in 0..1 + b as usize {
                for i in (0..4).filter(|i| q[*i].0 & (1 << l) != 0) {
                    refs[l][i] = if !b && kind == 4 { 0 } else { self.read_ref(r, m, l, (i % 2 * 2, i / 2 * 2, 2, 2))? };
                }
            }
            for l in 0..2 {
                for i in (0..4).filter(|i| q[*i].0 != 0) {
                    let (x, y, rf) = (i % 2 * 2, i / 2 * 2, refs[l][i]);
                    if rf < 0 {
                        self.set_mv(l, m, (x, y, 2, 2), -1, [0; 2]);
                        continue;
                    }
                    let (_, w, h) = q[i];
                    // The whole quarter first: its later pieces are looked at
                    // only once they are read.
                    for sy in (0..2).step_by(h) {
                        for sx in (0..2).step_by(w) {
                            let (a, b, c) = self.around(l, m, x + sx, y + sy, w);
                            self.read_mv(r, m, l, (x + sx, y + sy, w, h), rf, middle(rf, a, b, c));
                        }
                    }
                }
            }
            return Ok(q.iter().all(|q| if q.0 == 0 { self.s.direct8 } else { q.1 == 2 && q.2 == 2 }));
        }
        // Whole, or in two halves.
        let (lists, wide) = match (b, kind) {
            (false, 0) => ([1, 0], true),
            (false, k) => ([1, 1], k == 1),
            (true, 1..=3) => ([kind as u8, 0], true),
            (true, k) => (HALVES[(k as usize - 4) / 2], k % 2 == 0),
        };
        let n = if lists[1] == 0 { 1 } else { 2 };
        let part = |i: usize| match (n, wide) {
            (1, _) => (0, 0, 4, 4),
            (_, true) => (0, i * 2, 4, 2),
            _ => (i * 2, 0, 2, 4),
        };
        let mut refs = [[-1i8; 2]; 2];
        for (l, refs) in refs.iter_mut().enumerate() {
            for i in (0..n).filter(|i| lists[*i] & (1 << l) != 0) {
                refs[i] = self.read_ref(r, m, l, part(i))?;
            }
        }
        for (l, refs) in refs.iter().enumerate() {
            for (i, &rf) in refs.iter().enumerate().take(n) {
                let p = part(i);
                if rf < 0 {
                    self.set_mv(l, m, p, -1, [0; 2]);
                    continue;
                }
                let (a, b, c) = self.around(l, m, p.0, p.1, p.2);
                let from = match (n, wide, i) {
                    (1, ..) => None,
                    (_, true, 0) => Some(b),
                    (_, true, _) => Some(a),
                    (_, false, 0) => Some(a),
                    _ => Some(c),
                };
                let guess = from.filter(|f| f.0 == rf).map_or_else(|| middle(rf, a, b, c), |f| f.1);
                self.read_mv(r, m, l, p, rf, guess);
            }
        }
        Ok(true)
    }

    fn quarter_p(&self, r: &mut Read<'_>) -> Result<(u8, usize, usize)> {
        let k = match &mut r.cabac {
            None => r.bits.ue(),
            Some(c) => {
                if c.get(21) {
                    0
                } else if !c.get(22) {
                    1
                } else if c.get(23) {
                    2
                } else {
                    3
                }
            }
        };
        [(1, 2, 2), (1, 2, 1), (1, 1, 2), (1, 1, 1)].get(k as usize).copied().ok_or(Error::Damaged)
    }

    fn quarter_b(&self, r: &mut Read<'_>) -> Result<usize> {
        let k = match &mut r.cabac {
            None => r.bits.ue() as usize,
            Some(c) => {
                if !c.get(36) {
                    0
                } else if !c.get(37) {
                    1 + c.get(39) as usize
                } else {
                    let mut k = 3;
                    if c.get(38) {
                        if c.get(39) {
                            return Ok(11 + c.get(39) as usize);
                        }
                        k += 4;
                    }
                    k += 2 * c.get(39) as usize;
                    k + c.get(39) as usize
                }
            }
        };
        if k > 12 { Err(Error::Damaged) } else { Ok(k) }
    }

    // The macroblock

    /// Its kind: the number of the inter ones, or 100 and the intra number.
    fn read_kind(&self, r: &mut Read<'_>, m: &Here) -> Result<u32> {
        let kind = self.head.kind;
        let inter = match kind {
            Slice::I => 0,
            Slice::P => 5,
            Slice::B => 23,
        };
        let k = match &mut r.cabac {
            None => r.bits.ue(),
            Some(c) => {
                let info = &self.st.info;
                let count = |f: &dyn Fn(&Info) -> bool| (m.a && f(&info[m.i - 1])) as usize + (m.b && f(&info[m.i - self.s.w])) as usize;
                match kind {
                    Slice::I => {
                        let ctx = 3 + count(&|i| !matches!(i.sort, Sort::I4 | Sort::I8));
                        intra_kind(c, ctx, 5, true)
                    }
                    Slice::P => {
                        if c.get(14) {
                            5 + intra_kind(c, 17, 17, false)
                        } else if !c.get(15) {
                            3 * c.get(16) as u32
                        } else {
                            2 - c.get(17) as u32
                        }
                    }
                    Slice::B => {
                        let ctx = 27 + count(&|i| !i.direct);
                        if !c.get(ctx) {
                            0
                        } else if !c.get(30) {
                            1 + c.get(32) as u32
                        } else {
                            let mut k = (c.get(31) as u32) << 3;
                            for s in [2, 1, 0] {
                                k |= (c.get(32) as u32) << s;
                            }
                            match k {
                                0..=7 => k + 3,
                                13 => 23 + intra_kind(c, 32, 32, false),
                                14 => 11,
                                15 => 22,
                                _ => ((k << 1) | c.get(32) as u32) - 4,
                            }
                        }
                    }
                }
            }
        };
        if k >= inter + 26 {
            return Err(Error::Damaged);
        }
        Ok(if k >= inter { 100 + k - inter } else { k })
    }

    fn block(&mut self, r: &mut Read<'_>, m: &Here) -> Result<()> {
        let kind = self.read_kind(r, m)?;
        if kind == 125 {
            return self.raw(r, m);
        }
        let mut modes = [0u8; 16];
        let mut cbp = 0;
        let mut eight = false;
        let sort = match kind {
            100 => Sort::I4,
            101.. => Sort::I16,
            _ => Sort::Inter,
        };
        self.st.info[m.i].sort = sort;
        if sort == Sort::Inter {
            eight = self.movements(r, m, kind)?;
        } else {
            self.still(m);
            if sort == Sort::I4 {
                if self.p.t8 && self.read_t8(r, m) {
                    self.st.info[m.i].sort = Sort::I8;
                    self.st.info[m.i].t8 = true;
                }
                self.read_modes(r, m, &mut modes);
            }
            let mode = self.read_chroma_mode(r, m)?;
            self.st.info[m.i].chroma_mode = mode;
            if sort == Sort::I16 {
                let k = kind - 101;
                cbp = ((k / 4 % 3) << 4) as u8 | if k >= 12 { 15 } else { 0 };
            }
        }
        if sort != Sort::I16 {
            cbp = self.read_cbp(r, m, sort != Sort::Inter)?;
            if eight && cbp & 15 != 0 && self.p.t8 {
                self.st.info[m.i].t8 = self.read_t8(r, m);
            }
        }
        self.st.info[m.i].cbp = cbp;
        self.empty(m);
        let mut has = (0u16, 0u8);
        if cbp != 0 || sort == Sort::I16 {
            self.read_dqp(r)?;
            self.set_qp(m, self.st.qp);
            has = self.residual(r, m, sort, cbp);
        } else {
            self.st.last_dqp = false;
            self.set_qp(m, self.st.qp);
        }
        if sort == Sort::Inter {
            self.guess(m);
        }
        self.build(m, &modes, (kind.max(101) - 101) as u8 % 4, has);
        Ok(())
    }

    /// An intra macroblock has no movement.
    fn still(&mut self, m: &Here) {
        self.set_mv(0, m, (0, 0, 4, 4), -1, [0; 2]);
        self.set_mv(1, m, (0, 0, 4, 4), -1, [0; 2]);
        if self.head.kind != Slice::I {
            self.clear_mvd(m);
        }
    }

    /// The samples as they are.
    fn raw(&mut self, r: &mut Read<'_>, m: &Here) -> Result<()> {
        self.still(m);
        let d = match &mut r.cabac {
            Some(c) => c.raw(384),
            None => {
                r.bits.align();
                let d = r.bits.rest();
                r.bits.skip(384 * 8);
                &d[..d.len().min(384)]
            }
        };
        if d.len() < 384 {
            return Err(Error::Damaged);
        }
        let st = self.cur.stride;
        for y in 0..16 {
            self.cur.y[(m.y * 16 + y) * st + m.x * 16..][..16].copy_from_slice(&d[y * 16..][..16]);
        }
        for y in 0..8 {
            let at = (m.y * 8 + y) * st / 2 + m.x * 8;
            self.cur.u[at..at + 8].copy_from_slice(&d[256 + y * 8..][..8]);
            self.cur.v[at..at + 8].copy_from_slice(&d[320 + y * 8..][..8]);
        }
        for y in 0..4 {
            self.st.nnz[m.b4 + y * m.s4..][..4].fill(16);
        }
        for p in &mut self.st.nnzc {
            p[m.b2..][..2].fill(16);
            p[m.b2 + m.s2..][..2].fill(16);
        }
        self.set_qp(m, 0);
        self.st.last_dqp = false;
        let i = &mut self.st.info[m.i];
        (i.sort, i.cbp, i.dc, i.coded) = (Sort::Pcm, 0x2F, 7, 0xFFFF);
        Ok(())
    }

    fn read_t8(&mut self, r: &mut Read<'_>, m: &Here) -> bool {
        match &mut r.cabac {
            None => r.bits.flag(),
            Some(c) => {
                let info = &self.st.info;
                c.get(399 + (m.a && info[m.i - 1].t8) as usize + (m.b && info[m.i - self.s.w].t8) as usize)
            }
        }
    }

    fn read_modes(&mut self, r: &mut Read<'_>, m: &Here, modes: &mut [u8; 16]) {
        let eight = self.st.info[m.i].t8;
        let (step, size) = if eight { (4, 2) } else { (1, 1) };
        let of = |st: &super::mb::State, there: bool, i: usize, at: usize| {
            let n = &st.info[i];
            match n.sort {
                _ if !there => None,
                Sort::I4 | Sort::I8 => Some(st.mode[at]),
                Sort::Inter if self.p.constrained => None,
                _ => Some(2),
            }
        };
        for i in (0..16).step_by(step) {
            let (x, y) = (BX[i], BY[i]);
            let at = m.b4 + y * m.s4 + x;
            let a = if x > 0 { Some(self.st.mode[at - 1]) } else { of(&self.st, m.a, m.i.wrapping_sub(1).min(m.i), at.wrapping_sub(1)) };
            let b = if y > 0 {
                Some(self.st.mode[at - m.s4])
            } else {
                of(&self.st, m.b, if m.b { m.i - self.s.w } else { m.i }, at.wrapping_sub(m.s4))
            };
            let guess = a.zip(b).map_or(2, |(a, b)| a.min(b));
            let (same, k) = match &mut r.cabac {
                None => {
                    if r.bits.flag() {
                        (true, 0)
                    } else {
                        (false, r.bits.take(3) as u8)
                    }
                }
                Some(c) => {
                    if c.get(68) {
                        (true, 0)
                    } else {
                        (false, c.get(69) as u8 | (c.get(69) as u8) << 1 | (c.get(69) as u8) << 2)
                    }
                }
            };
            let mode = if same { guess } else { k + (k >= guess) as u8 };
            modes[i] = mode;
            for j in 0..size {
                self.st.mode[at + j * m.s4..][..size].fill(mode);
            }
        }
    }

    fn read_chroma_mode(&mut self, r: &mut Read<'_>, m: &Here) -> Result<u8> {
        let v = match &mut r.cabac {
            None => r.bits.ue(),
            Some(c) => {
                let info = &self.st.info;
                let ctx = 64 + (m.a && info[m.i - 1].chroma_mode != 0) as usize + (m.b && info[m.i - self.s.w].chroma_mode != 0) as usize;
                if !c.get(ctx) {
                    0
                } else if !c.get(67) {
                    1
                } else {
                    2 + c.get(67) as u32
                }
            }
        };
        if v > 3 { Err(Error::Damaged) } else { Ok(v as u8) }
    }

    fn read_cbp(&mut self, r: &mut Read<'_>, m: &Here, intra: bool) -> Result<u8> {
        let Some(c) = &mut r.cabac else {
            let v = r.bits.ue() as usize;
            return if intra { &CBP_INTRA } else { &CBP_INTER }.get(v).copied().ok_or(Error::Damaged);
        };
        let info = &self.st.info;
        let a = if m.a { info[m.i - 1].cbp } else { 0x0F };
        let b = if m.b { info[m.i - self.s.w].cbp } else { 0x0F };
        let mut v = 0u8;
        for i in 0..4 {
            let left = if i & 1 == 1 { v >> (i - 1) } else { a >> (i + 1) } & 1;
            let up = if i & 2 == 2 { v >> (i - 2) } else { b >> (i + 2) } & 1;
            v |= (c.get(73 + (1 - left) as usize + 2 * (1 - up) as usize) as u8) << i;
        }
        let (a, b) = (a >> 4, b >> 4);
        if c.get(77 + (a != 0) as usize + 2 * (b != 0) as usize) {
            v |= 16 << c.get(81 + (a == 2) as usize + 2 * (b == 2) as usize) as u8;
        }
        Ok(v)
    }

    fn read_dqp(&mut self, r: &mut Read<'_>) -> Result<()> {
        let d = match &mut r.cabac {
            None => r.bits.se(),
            Some(c) => {
                let mut ctx = self.st.last_dqp as usize;
                let mut n = 0;
                while c.get(60 + ctx) {
                    ctx = 2 + (ctx >> 1);
                    n += 1;
                    if n > 104 {
                        return Err(Error::Damaged);
                    }
                }
                if n & 1 == 1 { (n + 1) / 2 } else { -n / 2 }
            }
        };
        self.st.last_dqp = d != 0;
        self.st.qp = (self.st.qp + d).rem_euclid(52);
        Ok(())
    }

    /// Reads the coefficients, scaled, each block's in its place. Which
    /// blocks have some: luma, chroma.
    fn residual(&mut self, r: &mut Read<'_>, m: &Here, sort: Sort, cbp: u8) -> (u16, u8) {
        let info = self.st.info[m.i];
        let intra = sort != Sort::Inter;
        let (qp, t8) = (info.qp as usize, info.t8);
        let (ia, ib) = (m.a.then(|| self.st.info[m.i - 1].dc), m.b.then(|| self.st.info[m.i - self.s.w].dc));
        let (mut has, mut hasc, mut coded, mut dcs) = (0u16, 0u8, 0u16, 0u8);
        let none = intra as u8;
        let st = &mut self.st;
        let mut few = [(0u8, 0i32); 16];
        let mut many = [(0u8, 0i32); 64];
        // Coefficients of the neighbours, for the codes to use.
        let near = |g: &[u8], at: usize, step: usize, a: bool, b: bool| match (a.then(|| g[at - 1]), b.then(|| g[at - step])) {
            (Some(a), Some(b)) => (a as i32 + b as i32 + 1) >> 1,
            (Some(a), _) | (_, Some(a)) => a as i32,
            _ => 0,
        };
        let flag = |a: Option<u8>, b: Option<u8>| (a.unwrap_or(none) != 0) as usize + 2 * (b.unwrap_or(none) != 0) as usize;
        let dc_flag = |k: u8| flag(ia.map(|d| d & k), ib.map(|d| d & k));
        if sort == Sort::I16 {
            let mut dc = [0i32; 16];
            let mut any = false;
            if let Some(c) = &mut r.cabac {
                if c.get(85 + dc_flag(1)) {
                    let n = c.block(Kind::Dc16, 16, &mut many);
                    many[..n].iter().for_each(|(p, v)| dc[ZIGZAG4[*p as usize] as usize] = *v);
                    any = true;
                }
            } else {
                let n = self.codes.block(&mut r.bits, near(&st.nnz, m.b4, m.s4, m.a, m.b), 16, &mut few);
                few[..n].iter().for_each(|(p, v)| dc[ZIGZAG4[*p as usize] as usize] = *v);
                any = n > 0;
            }
            if any {
                dcs |= 1;
                square(&mut dc);
                let k = self.scales.four[0][qp][0];
                for i in 0..16 {
                    let v = (dc[BY[i] * 4 + BX[i]] * k + 32) >> 6;
                    st.coef[i * 16] = v;
                    has |= ((v != 0) as u16) << i;
                }
            }
        }
        let four = &self.scales.four[if intra { 0 } else { 3 }][qp];
        let eight = &self.scales.eight[!intra as usize][qp];
        for q in (0..4).filter(|q| cbp & (1 << q) != 0) {
            let at = m.b4 + BY[q * 4] * m.s4 + BX[q * 4];
            if t8 {
                let out = &mut st.coef[q * 64..][..64];
                let mut any = false;
                if let Some(c) = &mut r.cabac {
                    let n = c.block(Kind::Luma8, 64, &mut many);
                    for (p, v) in &many[..n] {
                        let p = ZIGZAG8[*p as usize] as usize;
                        out[p] = (v * eight[p] + 32) >> 6;
                    }
                    any = true;
                    st.nnz[at..at + 2].fill(n.min(16) as u8);
                    st.nnz[at + m.s4..][..2].fill(n.min(16) as u8);
                } else {
                    for i in 0..4 {
                        let (x, y) = (BX[q * 4 + i], BY[q * 4 + i]);
                        let at = m.b4 + y * m.s4 + x;
                        let n = self.codes.block(&mut r.bits, near(&st.nnz, at, m.s4, x > 0 || m.a, y > 0 || m.b), 16, &mut few);
                        st.nnz[at] = n as u8;
                        for (p, v) in &few[..n] {
                            let p = ZIGZAG8[*p as usize * 4 + i] as usize;
                            out[p] = (v * eight[p] + 32) >> 6;
                        }
                        any |= n > 0;
                    }
                }
                if any {
                    has |= 1 << (q * 4);
                    coded |= 0x33 << (BY[q * 4] * 4 + BX[q * 4]);
                }
                continue;
            }
            for i in q * 4..q * 4 + 4 {
                let (x, y) = (BX[i], BY[i]);
                let at = m.b4 + y * m.s4 + x;
                let (a, b) = (x > 0 || m.a, y > 0 || m.b);
                let first = (sort == Sort::I16) as usize;
                let out = &mut st.coef[i * 16..][..16];
                let mut keep = |p: u8, v: i32| {
                    let p = ZIGZAG4[p as usize + first] as usize;
                    out[p] = (v * four[p] + 8) >> 4;
                };
                let n = if let Some(c) = &mut r.cabac {
                    let kind = if first == 1 { Kind::Ac16 } else { Kind::Luma4 };
                    if c.get(85 + kind as usize * 4 + flag(a.then(|| st.nnz[at - 1]), b.then(|| st.nnz[at - m.s4]))) {
                        let n = c.block(kind, 16 - first, &mut many);
                        many[..n].iter().for_each(|(p, v)| keep(*p, *v));
                        n
                    } else {
                        0
                    }
                } else {
                    let n = self.codes.block(&mut r.bits, near(&st.nnz, at, m.s4, a, b), 16 - first, &mut few);
                    few[..n].iter().for_each(|(p, v)| keep(*p, *v));
                    n
                };
                st.nnz[at] = n as u8;
                if n > 0 {
                    has |= 1 << i;
                    coded |= 1 << (y * 4 + x);
                }
            }
        }
        if cbp & 0x30 != 0 {
            for k in 0..2 {
                let mut dc = [0i32; 4];
                if let Some(c) = &mut r.cabac {
                    if c.get(97 + dc_flag(2 << k)) {
                        let n = c.block(Kind::ChromaDc, 4, &mut many);
                        many[..n].iter().for_each(|(p, v)| dc[*p as usize] = *v);
                        dcs |= 2 << k;
                    }
                } else {
                    let n = self.codes.block(&mut r.bits, -1, 4, &mut few);
                    few[..n].iter().for_each(|(p, v)| dc[*p as usize] = *v);
                }
                if dc != [0; 4] {
                    let scale = self.scales.four[k + if intra { 1 } else { 4 }][info.qpc[k] as usize][0];
                    let (a, b, c, d) = (dc[0], dc[1], dc[2], dc[3]);
                    for (i, v) in [a + b + c + d, a - b + c - d, a + b - c - d, a - b - c + d].into_iter().enumerate() {
                        st.coefc[k][i * 16] = (v * scale) >> 5;
                    }
                    hasc |= 15 << (k * 4);
                }
            }
        }
        if cbp & 0x20 != 0 {
            for k in 0..2 {
                let scale = &self.scales.four[k + if intra { 1 } else { 4 }][info.qpc[k] as usize];
                for i in 0..4 {
                    let (x, y) = (i % 2, i / 2);
                    let at = m.b2 + y * m.s2 + x;
                    let (a, b) = (x > 0 || m.a, y > 0 || m.b);
                    let out = &mut st.coefc[k][i * 16..][..16];
                    let mut keep = |p: u8, v: i32| {
                        let p = ZIGZAG4[p as usize + 1] as usize;
                        out[p] = (v * scale[p] + 8) >> 4;
                    };
                    let g = &st.nnzc[k];
                    let n = if let Some(c) = &mut r.cabac {
                        if c.get(101 + flag(a.then(|| g[at - 1]), b.then(|| g[at - m.s2]))) {
                            let n = c.block(Kind::ChromaAc, 15, &mut many);
                            many[..n].iter().for_each(|(p, v)| keep(*p, *v));
                            n
                        } else {
                            0
                        }
                    } else {
                        let n = self.codes.block(&mut r.bits, near(g, at, m.s2, a, b), 15, &mut few);
                        few[..n].iter().for_each(|(p, v)| keep(*p, *v));
                        n
                    };
                    st.nnzc[k][at] = n as u8;
                    if n > 0 {
                        hasc |= 1 << (k * 4 + i);
                    }
                }
            }
        }
        let i = &mut st.info[m.i];
        (i.dc, i.coded) = (dcs, coded);
        (has, hasc)
    }

    /// Puts the intra guesses and the differences in the picture.
    fn build(&mut self, m: &Here, modes: &[u8; 16], mode16: u8, (has, hasc): (u16, u8)) {
        let i = self.st.info[m.i];
        let w = self.s.w;
        let usable = |there: bool, j: usize| there && (!self.p.constrained || self.st.info[j].intra());
        let n = Around {
            a: usable(m.a, m.i.saturating_sub(1)),
            b: usable(m.b, m.i.saturating_sub(w)),
            c: usable(m.c, (m.i + 1).saturating_sub(w)),
            d: usable(m.d, m.i.saturating_sub(w + 1)),
        };
        let stride = self.cur.stride;
        let mut p = Plane { d: &mut self.cur.y, stride };
        let at = m.y * 16 * stride + m.x * 16;
        // The neighbours of a block inside the macroblock.
        let inside = |x: usize, y: usize, s: usize| Around {
            a: x > 0 || n.a,
            b: y > 0 || n.b,
            c: match (x + s < 4, y > 0) {
                (true, true) => TURN[(y - 1) * 4 + x + s] < TURN[y * 4 + x],
                (true, false) => n.b,
                (false, true) => false,
                (false, false) => n.c,
            },
            d: match (x > 0, y > 0) {
                (true, true) => true,
                (true, false) => n.b,
                (false, true) => n.a,
                (false, false) => n.d,
            },
        };
        if i.sort == Sort::I16 {
            pred::intra16(&mut p, at, mode16, n);
        }
        if i.t8 {
            for q in 0..4 {
                let (x, y) = (BX[q * 4], BY[q * 4]);
                let at = at + y * 4 * stride + x * 4;
                if i.sort == Sort::I8 {
                    pred::intra8(&mut p, at, modes[q * 4], inside(x, y, 2));
                }
                if has & (1 << (q * 4)) != 0 {
                    pred::add8(&mut p, at, &mut self.st.coef[q * 64..]);
                }
            }
        } else if has != 0 || i.sort == Sort::I4 {
            for b in 0..16 {
                let (x, y) = (BX[b], BY[b]);
                let at = at + y * 4 * stride + x * 4;
                if i.sort == Sort::I4 {
                    pred::intra4(&mut p, at, modes[b], inside(x, y, 1));
                }
                if has & (1 << b) != 0 {
                    pred::add4(&mut p, at, &mut self.st.coef[b * 16..]);
                }
            }
        }
        let at = m.y * 8 * (stride / 2) + m.x * 8;
        for (k, d) in [&mut self.cur.u, &mut self.cur.v].into_iter().enumerate() {
            let mut p = Plane { d, stride: stride / 2 };
            if i.intra() {
                pred::chroma(&mut p, at, i.chroma_mode, n);
            }
            for b in (0..4).filter(|b| hasc & (1 << (k * 4 + b)) != 0) {
                pred::add4(&mut p, at + b / 2 * 4 * (stride / 2) + b % 2 * 4, &mut self.st.coefc[k][b * 16..]);
            }
        }
    }

    /// Fills the macroblock from the pictures its movements say.
    fn guess(&mut self, m: &Here) {
        let at = |x: usize, y: usize| m.b4 + y * m.s4 + x;
        let c = &self.cur;
        let of = |i: usize| (c.refs[0][i], c.refs[1][i], if c.refs[0][i] >= 0 { c.mv[0][i] } else { [0; 2] }, if c.refs[1][i] >= 0 { c.mv[1][i] } else { [0; 2] });
        let same = |x: usize, y: usize, w: usize, h: usize| {
            let first = of(at(x, y));
            (y..y + h).all(|j| (x..x + w).all(|i| of(at(i, j)) == first))
        };
        let mut parts = [(0, 0, 0, 0); 16];
        let mut n = 0;
        let mut add = |p| {
            parts[n] = p;
            n += 1;
        };
        let halves: [[(usize, usize, usize, usize); 2]; 2] = [[(0, 0, 4, 2), (0, 2, 4, 2)], [(0, 0, 2, 4), (2, 0, 2, 4)]];
        if same(0, 0, 4, 4) {
            add((0, 0, 4, 4));
        } else if let Some(h) = halves.iter().find(|h| h.iter().all(|p| same(p.0, p.1, p.2, p.3))) {
            h.iter().for_each(|p| add(*p));
        } else {
            for q in 0..4 {
                let (x, y) = (q % 2 * 2, q / 2 * 2);
                if same(x, y, 2, 2) {
                    add((x, y, 2, 2));
                } else {
                    (0..4).for_each(|i| add((x + i % 2, y + i / 2, 1, 1)));
                }
            }
        }
        for p in &parts[..n] {
            self.piece(m, *p);
        }
    }

    fn piece(&mut self, m: &Here, (x, y, w, h): (usize, usize, usize, usize)) {
        let at = m.b4 + y * m.s4 + x;
        let refs = [self.cur.refs[0][at], self.cur.refs[1][at]];
        let mv = [self.cur.mv[0][at], self.cur.mv[1][at]];
        let get = |l: usize| (refs[l] >= 0).then(|| self.head.lists[l].get(refs[l] as usize)).flatten().map(|p| (l, p));
        let (from, n) = match (get(0), get(1)) {
            (Some(a), Some(b)) => ([a, b], 2),
            (Some(a), None) | (None, Some(a)) => ([a, a], 1),
            _ => return,
        };
        let stride = self.cur.stride;
        let size = (stride as i32, (self.s.h * 16) as i32);
        for plane in 0..3 {
            let half = (plane > 0) as usize;
            let part = Part { x: (m.x * 16 + x * 4) >> half, y: (m.y * 16 + y * 4) >> half, w: w * 4 >> half, h: h * 4 >> half };
            let mut buf = [[0u8; 256]; 2];
            for ((l, p), out) in from.iter().zip(&mut buf).take(n) {
                let f = |d| From { d, stride: stride >> half, size: (size.0 >> half, size.1 >> half) };
                match plane {
                    0 => pred::luma(f(&p.y), &part, mv[*l], out, 16),
                    1 => pred::colour(f(&p.u), &part, mv[*l], out, 16),
                    _ => pred::colour(f(&p.v), &part, mv[*l], out, 16),
                }
            }
            let shift = self.head.shift.map(|s| if plane == 0 { s.0 } else { s.1 });
            let weight = |l: usize| self.head.weights[l].get(refs[l].max(0) as usize).map_or((1 << shift.unwrap_or(0), 0), |w| w[plane]);
            let d = match plane {
                0 => &mut self.cur.y,
                1 => &mut self.cur.u,
                _ => &mut self.cur.v,
            };
            let mut to = Plane { d, stride: stride >> half };
            let at = part.y * to.stride + part.x;
            if n == 1 {
                let w = shift.map(|s| (weight(from[0].0), s)).filter(|((w, o), s)| (*w, *o) != (1 << s, 0)).map(|((w, o), s)| (w, o, s));
                pred::put(&mut to, at, part.w, part.h, &buf[0], w);
                continue;
            }
            let k = if let Some(shift) = shift {
                let (a, b) = (weight(0), weight(1));
                Some(Weight { w: [a.0, b.0], o: [a.1, b.1], shift }).filter(|k| k.w != [1 << shift; 2] || k.o != [0; 2])
            } else if self.head.implicit {
                let (a, b) = (from[0].1.poc, from[1].1.poc);
                let long = self.head.long[0][refs[0] as usize] || self.head.long[1][refs[1] as usize];
                let td = (b - a).clamp(-128, 127);
                let w1 = if td == 0 || long { 32 } else { scale((self.cur.poc - a).clamp(-128, 127), td) >> 2 };
                let w1 = if (-64..=128).contains(&w1) { w1 } else { 32 };
                (w1 != 32).then_some(Weight { w: [64 - w1, w1], o: [0; 2], shift: 5 })
            } else {
                None
            };
            pred::put2(&mut to, at, part.w, part.h, &buf[0], &buf[1], k);
        }
    }
}

/// How far between two pictures the one under way is, in 1/256.
fn scale(tb: i32, td: i32) -> i32 {
    let tx = (16384 + (td / 2).abs()) / td;
    ((tb * tx + 32) >> 6).clamp(-1024, 1023)
}

/// The guess of a movement from those around.
fn middle(r: i8, a: Near, b: Near, c: Near) -> [i16; 2] {
    if b.0 == -2 && c.0 == -2 && a.0 != -2 {
        return a.1;
    }
    let mut alike = [a, b, c].into_iter().filter(|n| n.0 == r);
    match (alike.next(), alike.next()) {
        (Some(n), None) => n.1,
        _ => [0, 1].map(|k| median(a.1[k], b.1[k], c.1[k])),
    }
}

fn mvd(c: &mut Cabac<'_>, base: usize, near: u32) -> i32 {
    if !c.get(base + (near > 2) as usize + (near > 32) as usize) {
        return 0;
    }
    let mut v = 1;
    let mut ctx = base + 3;
    while v < 9 && c.get(ctx) {
        if v < 4 {
            ctx += 1;
        }
        v += 1;
    }
    if v == 9 {
        let mut k = 3;
        while k < 20 && c.bypass() {
            v += 1 << k;
            k += 1;
        }
        while k > 0 {
            k -= 1;
            v += (c.bypass() as i32) << k;
        }
    }
    if c.bypass() { -v } else { v }
}

/// `mb_type` of an intra macroblock: `first` for the first bit, the others
/// from `base`.
fn intra_kind(c: &mut Cabac<'_>, first: usize, base: usize, alone: bool) -> u32 {
    if !c.get(first) {
        return 0;
    }
    if c.terminate() {
        return 25;
    }
    let a = alone as usize;
    let mut k = 1 + 12 * c.get(base + 1) as u32;
    if c.get(base + 2) {
        k += 4 + 4 * c.get(base + 2 + a) as u32;
    }
    k += 2 * c.get(base + 3 + a) as u32;
    k + c.get(base + 3 + 2 * a) as u32
}

/// The transform of the 16 DC of a macroblock.
fn square(c: &mut [i32; 16]) {
    let turn = |v: [i32; 4]| {
        let (a, b, c, d) = (v[0] + v[1], v[0] - v[1], v[2] + v[3], v[2] - v[3]);
        [a + c, a - c, b - d, b + d]
    };
    for r in c.chunks_exact_mut(4) {
        r.copy_from_slice(&turn([r[0], r[1], r[2], r[3]]));
    }
    for x in 0..4 {
        for (y, v) in turn([c[x], c[4 + x], c[8 + x], c[12 + x]]).into_iter().enumerate() {
            c[y * 4 + x] = v;
        }
    }
}

