//! H.264 (ITU-T H.264): Baseline, Main and High, progressive, 8 bits, 4:2:0,
//! which is what films on the web are in. Not interlaced ones.
//!
//! A picture at a time: the caller gives a sample of the MP4 and gets its
//! picture, in the order they are written; the times in the file say in which
//! order they are shown.

mod deblock;
mod entropy;
mod mb;
mod pred;
mod tables;

use crate::bits::Bits;
use crate::{Error, Result};
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use entropy::Codes;
use tables::*;

/// A picture: a plane of light and two of colour, half as large each way.
/// The rows are as long as [`stride`](Picture::stride), the picture is the
/// part of them that `crop` says.
#[derive(Default)]
pub struct Picture {
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub stride: usize,
    /// Left, top, width and height of what is shown.
    pub crop: (usize, usize, usize, usize),
    /// Colours as wide as the samples go (0 to 255), not 16 to 235.
    pub full: bool,
    /// BT.709 (HD), not BT.601.
    pub hd: bool,
    /// Which it is, never 0.
    id: i32,
    poc: i32,
    frame_num: i32,
    /// Its movements by 4x4 blocks, for the pictures that go by them.
    mv: [Vec<[i16; 2]>; 2],
    refs: [Vec<i8>; 2],
    ref_id: [Vec<i32>; 2],
}

struct Kept {
    pic: Rc<Picture>,
    /// Its number among the long-lived ones.
    long: Option<i32>,
}

#[derive(Clone, Default)]
struct Sps {
    profile: u32,
    frame_num_bits: u32,
    poc_type: u32,
    poc_bits: u32,
    delta_always_zero: bool,
    offset_non_ref: i32,
    offset_cycle: Vec<i32>,
    refs: usize,
    gaps: bool,
    w: usize,
    h: usize,
    direct8: bool,
    crop: [usize; 4],
    scaling4: Option<[[u8; 16]; 6]>,
    scaling8: Option<[[u8; 64]; 2]>,
    full: bool,
    hd: bool,
}

#[derive(Clone, Default)]
struct Pps {
    sps: usize,
    cabac: bool,
    pic_order: bool,
    refs: [usize; 2],
    weighted: bool,
    bi_weight: u32,
    qp: i32,
    chroma_qp: [i32; 2],
    deblocking: bool,
    constrained: bool,
    redundant: bool,
    t8: bool,
    scaling4: Option<[[u8; 16]; 6]>,
    scaling8: Option<[[u8; 64]; 2]>,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Slice {
    P,
    B,
    #[default]
    I,
}

/// What a slice says that the macroblocks go by.
#[derive(Default)]
struct Head {
    kind: Slice,
    direct_spatial: bool,
    lists: [Vec<Rc<Picture>>; 2],
    /// Weights by list, reference and plane: weight, offset.
    weights: [Vec<[(i32, i32); 3]>; 2],
    /// Shift of luma and chroma; none: no weights.
    shift: Option<(u32, u32)>,
    implicit: bool,
    /// For temporal direct and the implicit weights: by reference of list 0.
    long: [Vec<bool>; 2],
}

/// How the edges of a slice's blocks are smoothed.
#[derive(Clone, Copy, Default)]
struct Smooth {
    off: bool,
    inside: bool,
    alpha: i32,
    beta: i32,
}

/// Scales of the coefficients, for each matrix and QP.
struct Scales {
    four: Vec<[[i32; 16]; 52]>,
    eight: Vec<[[i32; 64]; 52]>,
}

const ZIGZAG4: [u8; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];

const fn zigzag8() -> [u8; 64] {
    let mut t = [0u8; 64];
    let (mut x, mut y, mut i) = (0usize, 0usize, 0);
    while i < 64 {
        t[i] = (y * 8 + x) as u8;
        if (x + y) % 2 == 0 {
            if x == 7 {
                y += 1;
            } else if y == 0 {
                x += 1;
            } else {
                x += 1;
                y -= 1;
            }
        } else if y == 7 {
            x += 1;
        } else if x == 0 {
            y += 1;
        } else {
            x -= 1;
            y += 1;
        }
        i += 1;
    }
    t
}
const ZIGZAG8: [u8; 64] = zigzag8();

pub struct Decoder {
    /// Bytes of the length before each NAL unit (0: start codes instead).
    prefix: usize,
    sps: Vec<Option<Sps>>,
    pps: Vec<Option<Pps>>,
    codes: Codes,
    kept: Vec<Kept>,
    next_id: i32,
    spare: Vec<Picture>,
    // The picture under way.
    s: Sps,
    p: Pps,
    pps_id: usize,
    scales: Scales,
    scales_of: usize,
    cur: Picture,
    open: bool,
    first: First,
    prev_poc: (i32, i32),
    prev_frame_num: i32,
    prev_offset: i32,
    prev_reset: bool,
    marks: Option<Vec<Mark>>,
    head: Head,
    smooth: Vec<Smooth>,
    st: mb::State,
}

/// What tells the slices of a picture from those of the next.
#[derive(Clone, Copy, PartialEq, Default)]
struct First {
    frame_num: i32,
    pps: usize,
    reference: bool,
    idr: bool,
    idr_id: u32,
    poc_lsb: i32,
    delta: [i32; 2],
}

#[derive(Clone, Copy)]
enum Mark {
    Short(i32),
    Long(i32),
    ToLong(i32, i32),
    MaxLong(i32),
    Reset,
    CurLong(i32),
    /// An IDR that is kept for long.
    IdrLong,
}

impl Decoder {
    /// `config` is the `avcC` box of the file; empty for a stream with start
    /// codes.
    pub fn new(config: &[u8]) -> Result<Decoder> {
        let mut d = Decoder {
            prefix: 0,
            sps: vec![None; 32],
            pps: vec![None; 256],
            codes: Codes::new(),
            kept: Vec::new(),
            next_id: 1,
            spare: Vec::new(),
            s: Sps::default(),
            p: Pps::default(),
            pps_id: 0,
            scales: Scales { four: Vec::new(), eight: Vec::new() },
            scales_of: usize::MAX,
            cur: Picture::default(),
            open: false,
            first: First::default(),
            prev_poc: (0, 0),
            prev_frame_num: 0,
            prev_offset: 0,
            prev_reset: false,
            marks: None,
            head: Head::default(),
            smooth: Vec::new(),
            st: mb::State::default(),
        };
        if config.len() > 6 {
            d.prefix = (config[4] & 3) as usize + 1;
            let mut at = 5;
            for mask in [31, 255] {
                let n = config.get(at).ok_or(Error::Damaged)? & mask;
                at += 1;
                for _ in 0..n {
                    let len = config.get(at..at + 2).map(|l| u16::from_be_bytes([l[0], l[1]]) as usize).ok_or(Error::Damaged)?;
                    d.nal(config.get(at + 2..at + 2 + len).ok_or(Error::Damaged)?)?;
                    at += 2 + len;
                }
            }
        }
        Ok(d)
    }

    /// Width and height, once known.
    pub fn size(&self) -> Option<(usize, usize)> {
        self.sps.iter().flatten().next().map(|s| (s.w * 16 - s.crop[0] - s.crop[1], s.h * 16 - s.crop[2] - s.crop[3]))
    }

    /// Decodes a sample: its picture, if it has one.
    pub fn next(&mut self, sample: &[u8]) -> Result<Option<Rc<Picture>>> {
        let mut at = 0;
        let mut r = Ok(());
        if self.prefix > 0 {
            while let Some(l) = sample.get(at..at + self.prefix) {
                let len = l.iter().fold(0usize, |n, b| n << 8 | *b as usize);
                at += self.prefix;
                let end = (at + len).min(sample.len());
                r = r.and(self.nal(&sample[at..end]));
                at = end;
            }
        } else {
            let start = |from: usize| sample[from.min(sample.len())..].windows(3).position(|w| w == [0, 0, 1]).map(|i| from + i);
            let mut next = start(0);
            while let Some(i) = next {
                next = start(i + 3);
                r = r.and(self.nal(&sample[i + 3..next.unwrap_or(sample.len())]));
            }
        }
        if !self.open {
            return r.map(|_| None);
        }
        Ok(Some(self.finish()))
    }

    /// Whether no other picture needs that of this sample.
    pub fn alone(&self, sample: &[u8]) -> bool {
        let (mut at, mut any) = (0, false);
        while let Some(l) = sample.get(at..at + self.prefix.max(1)).filter(|_| self.prefix > 0) {
            let len = l.iter().fold(0usize, |n, b| n << 8 | *b as usize);
            at += self.prefix;
            match sample.get(at) {
                Some(h) if h & 0x60 != 0 && matches!(h & 31, 1 | 5) => return false,
                Some(h) => any |= h & 31 == 1,
                None => break,
            }
            at += len;
        }
        any
    }

    /// Forgets the pictures kept: the next sample is one that stands alone.
    pub fn restart(&mut self) {
        self.kept.clear();
        self.open = false;
    }

    /// Gives back a picture that is no longer shown, to write another in it.
    pub fn done(&mut self, p: Rc<Picture>) {
        if let Ok(p) = Rc::try_unwrap(p) {
            self.recycle(p);
        }
    }

    fn recycle(&mut self, p: Picture) {
        if self.spare.len() < 3 && p.y.len() == self.s.w * self.s.h * 256 {
            self.spare.push(p);
        }
    }

    fn nal(&mut self, nal: &[u8]) -> Result<()> {
        let Some(&h) = nal.first() else { return Ok(()) };
        let kind = h & 31;
        if !matches!(kind, 1 | 5 | 7 | 8) {
            return Ok(());
        }
        // Without the bytes that keep start codes out.
        let mut d = Vec::with_capacity(nal.len());
        let mut rest = &nal[1..];
        while let Some(i) = rest.windows(3).position(|w| w == [0, 0, 3]) {
            d.extend_from_slice(&rest[..i + 2]);
            rest = &rest[i + 3..];
        }
        d.extend_from_slice(rest);
        match kind {
            7 => self.read_sps(&d),
            8 => self.read_pps(&d),
            _ => self.slice(&d, kind == 5, h >> 5 != 0),
        }
    }

    fn read_sps(&mut self, d: &[u8]) -> Result<()> {
        let mut b = Bits::new(d);
        let mut s = Sps { profile: b.take(8), ..Sps::default() };
        b.skip(16);
        let id = b.ue() as usize;
        if matches!(s.profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134) {
            let (format, luma, chroma) = (b.ue(), b.ue(), b.ue());
            if format != 1 || luma != 0 || chroma != 0 {
                return Err(Error::Unsupported);
            }
            b.skip(1);
            if b.flag() {
                let (four, eight) = scaling(&mut b, true, None);
                s.scaling4 = Some(four);
                s.scaling8 = Some(eight);
            }
        }
        s.frame_num_bits = b.ue().min(12) + 4;
        s.poc_type = b.ue();
        if s.poc_type == 0 {
            s.poc_bits = b.ue().min(12) + 4;
        } else if s.poc_type == 1 {
            s.delta_always_zero = b.flag();
            s.offset_non_ref = b.se();
            b.se();
            let n = b.ue().min(255);
            s.offset_cycle = (0..n).map(|_| b.se()).collect();
        }
        s.refs = b.ue().min(16) as usize;
        s.gaps = b.flag();
        s.w = b.ue() as usize + 1;
        s.h = b.ue() as usize + 1;
        if !b.flag() {
            return Err(Error::Unsupported);
        }
        s.direct8 = b.flag();
        if s.w > 512 || s.h > 512 || s.w * s.h > 36864 || id > 31 {
            return Err(Error::Damaged);
        }
        if b.flag() {
            s.crop = [0; 4].map(|_: usize| b.ue().min(4096) as usize * 2);
            if s.crop[0] + s.crop[1] >= s.w * 16 || s.crop[2] + s.crop[3] >= s.h * 16 {
                s.crop = [0; 4];
            }
        }
        s.hd = s.h * 16 > 576;
        if b.flag() {
            if b.flag() && b.take(8) == 255 {
                b.skip(32);
            }
            if b.flag() {
                b.skip(1);
            }
            if b.flag() {
                b.skip(3);
                s.full = b.flag();
                if b.flag() {
                    b.skip(16);
                    match b.take(8) {
                        1 => s.hd = true,
                        4..=7 => s.hd = false,
                        _ => {}
                    }
                }
            }
        }
        if b.left() < -64 {
            return Err(Error::Damaged);
        }
        self.sps[id] = Some(s);
        self.scales_of = usize::MAX;
        Ok(())
    }

    fn read_pps(&mut self, d: &[u8]) -> Result<()> {
        let mut b = Bits::new(d);
        let (id, sps) = (b.ue() as usize, b.ue() as usize);
        if id > 255 || sps > 31 {
            return Err(Error::Damaged);
        }
        let mut p = Pps { sps, cabac: b.flag(), pic_order: b.flag(), ..Pps::default() };
        if b.ue() > 0 {
            return Err(Error::Unsupported);
        }
        p.refs = [b.ue().min(31) as usize + 1, b.ue().min(31) as usize + 1];
        p.weighted = b.flag();
        p.bi_weight = b.take(2);
        p.qp = 26 + b.se();
        b.se();
        let c = b.se();
        p.chroma_qp = [c, c];
        p.deblocking = b.flag();
        p.constrained = b.flag();
        p.redundant = b.flag();
        // More, if anything is left before the last bit that is set.
        let last = d.iter().rposition(|v| *v != 0).map_or(0, |i| i * 8 + 7 - d[i].trailing_zeros() as usize);
        if b.at() < last {
            p.t8 = b.flag();
            if b.flag() {
                let seq = self.sps[sps].as_ref().and_then(|s| Some((s.scaling4?, s.scaling8?)));
                let (four, eight) = scaling(&mut b, p.t8, Some(seq));
                p.scaling4 = Some(four);
                p.scaling8 = Some(eight);
            }
            p.chroma_qp[1] = b.se();
        }
        self.pps[id] = Some(p);
        self.scales_of = usize::MAX;
        Ok(())
    }

    fn make_scales(&mut self) {
        let four = self.p.scaling4.or(self.s.scaling4).unwrap_or([[16; 16]; 6]);
        let eight = self.p.scaling8.or(self.s.scaling8).unwrap_or([[16; 64]; 2]);
        self.scales.four = four
            .iter()
            .map(|m| {
                core::array::from_fn(|qp| {
                    core::array::from_fn(|i| {
                        let k = match (i % 4 % 2, i / 4 % 2) {
                            (0, 0) => 0,
                            (1, 1) => 2,
                            _ => 1,
                        };
                        (m[i] as i32 * NORM4[qp % 6][k] as i32) << (qp / 6)
                    })
                })
            })
            .collect();
        self.scales.eight = eight
            .iter()
            .map(|m| {
                core::array::from_fn(|qp| {
                    core::array::from_fn(|i| {
                        let k = match (i % 8 % 4, i / 8 % 4) {
                            (0, 0) => 0,
                            (1 | 3, 1 | 3) => 1,
                            (2, 2) => 2,
                            (0, 1 | 3) | (1 | 3, 0) => 3,
                            (0, 2) | (2, 0) => 4,
                            _ => 5,
                        };
                        (m[i] as i32 * NORM8[qp % 6][k] as i32) << (qp / 6)
                    })
                })
            })
            .collect();
    }

    fn slice(&mut self, d: &[u8], idr: bool, reference: bool) -> Result<()> {
        let mut b = Bits::new(d);
        let at = b.ue() as usize;
        let kind = match b.ue() % 5 {
            0 => Slice::P,
            1 => Slice::B,
            2 => Slice::I,
            _ => return Err(Error::Unsupported),
        };
        let pps_id = b.ue() as usize;
        let p = self.pps.get(pps_id).and_then(|p| p.as_ref()).ok_or(Error::Damaged)?.clone();
        let s = self.sps[p.sps].as_ref().ok_or(Error::Damaged)?.clone();
        let mut f = First { frame_num: b.take(s.frame_num_bits) as i32, pps: pps_id, reference, idr, ..First::default() };
        if idr {
            f.idr_id = b.ue();
        }
        if s.poc_type == 0 {
            f.poc_lsb = b.take(s.poc_bits) as i32;
            if p.pic_order {
                f.delta[0] = b.se();
            }
        } else if s.poc_type == 1 && !s.delta_always_zero {
            f.delta[0] = b.se();
            if p.pic_order {
                f.delta[1] = b.se();
            }
        }
        if p.redundant && b.ue() > 0 {
            return Ok(());
        }
        if self.open && (f != self.first || at == 0) {
            // The next picture without the end of this one: two in a sample.
            self.finish();
        }
        if !self.open {
            if self.s.w != s.w || self.s.h != s.h {
                self.kept.clear();
                self.spare.clear();
            }
            self.s = s;
            self.p = p;
            self.begin(f)?;
        } else {
            self.p = p;
        }
        if self.scales_of != pps_id {
            self.make_scales();
            self.scales_of = pps_id;
        }
        self.pps_id = pps_id;
        if at >= self.s.w * self.s.h {
            return Err(Error::Damaged);
        }
        let mut h = Head { kind, ..Head::default() };
        if kind == Slice::B {
            h.direct_spatial = b.flag();
        }
        let mut counts = self.p.refs;
        if kind != Slice::I {
            if b.flag() {
                counts[0] = b.ue().min(31) as usize + 1;
                if kind == Slice::B {
                    counts[1] = b.ue().min(31) as usize + 1;
                }
            }
            self.lists(&mut b, &mut h, counts)?;
            if (self.p.weighted && kind == Slice::P) || (self.p.bi_weight == 1 && kind == Slice::B) {
                let (luma, chroma) = (b.ue().min(7), b.ue().min(7));
                h.shift = Some((luma, chroma));
                for l in 0..if kind == Slice::B { 2 } else { 1 } {
                    for _ in 0..h.lists[l].len() {
                        let mut w = [(1 << luma, 0), (1 << chroma, 0), (1 << chroma, 0)];
                        if b.flag() {
                            w[0] = (b.se(), b.se());
                        }
                        if b.flag() {
                            w[1] = (b.se(), b.se());
                            w[2] = (b.se(), b.se());
                        }
                        h.weights[l].push(w);
                    }
                }
            }
            h.implicit = self.p.bi_weight == 2 && kind == Slice::B;
        }
        if reference {
            self.read_marks(&mut b, idr);
        }
        let table = (self.p.cabac && kind != Slice::I).then(|| b.ue().min(2) as usize);
        let qp = self.p.qp + b.se();
        let mut e = Smooth::default();
        if self.p.deblocking {
            let v = b.ue();
            e.off = v == 1;
            e.inside = v == 2;
            if v != 1 {
                e.alpha = b.se() * 2;
                e.beta = b.se() * 2;
            }
        }
        if !(0..=51).contains(&qp) || b.left() <= 0 {
            return Err(Error::Damaged);
        }
        self.smooth.push(e);
        self.head = h;
        self.macroblocks(b, at, qp, table)
    }

    fn begin(&mut self, f: First) -> Result<()> {
        let (max, refs, gaps) = (1 << self.s.frame_num_bits, self.s.refs as i32, self.s.gaps);
        if f.idr {
            self.kept.clear();
            self.prev_frame_num = 0;
        } else if f.frame_num != self.prev_frame_num && f.frame_num != (self.prev_frame_num + 1) % max && gaps {
            // Pictures left out on purpose: they count for the window.
            let mut n = (self.prev_frame_num + 1) % max;
            let mut left = refs + 1;
            while n != f.frame_num && left > 0 {
                if (f.frame_num - n).rem_euclid(max) <= refs {
                    if let Some(last) = self.kept.last().map(|k| k.pic.clone()) {
                        let copy = Picture {
                            y: last.y.clone(),
                            u: last.u.clone(),
                            v: last.v.clone(),
                            stride: last.stride,
                            id: last.id,
                            poc: last.poc,
                            frame_num: n,
                            mv: last.mv.clone(),
                            refs: last.refs.clone(),
                            ref_id: last.ref_id.clone(),
                            ..Picture::default()
                        };
                        self.slide(n);
                        self.kept.push(Kept { pic: Rc::new(copy), long: None });
                    }
                    left -= 1;
                }
                n = (n + 1) % max;
            }
        }
        let s = &self.s;
        let (w, h) = (s.w * 16, s.h * 16);
        let mut c = self.spare.pop().unwrap_or_default();
        if c.y.len() != w * h {
            c.y = vec![0; w * h];
            c.u = vec![128; w * h / 4];
            c.v = vec![128; w * h / 4];
            let n = w * h / 16;
            c.mv = [vec![[0; 2]; n], vec![[0; 2]; n]];
            c.refs = [vec![-1; n], vec![-1; n]];
            c.ref_id = [vec![0; n], vec![0; n]];
        }
        c.stride = w;
        c.crop = (s.crop[0], s.crop[2], w - s.crop[0] - s.crop[1], h - s.crop[2] - s.crop[3]);
        (c.full, c.hd) = (s.full, s.hd);
        c.id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        c.frame_num = f.frame_num;
        c.poc = self.order(&f);
        self.cur = c;
        self.first = f;
        self.open = true;
        self.marks = None;
        self.smooth.clear();
        self.st.begin(self.s.w, self.s.h);
        Ok(())
    }

    /// The picture's place in the order they are shown.
    fn order(&mut self, f: &First) -> i32 {
        let s = &self.s;
        let max_num = 1 << s.frame_num_bits;
        if s.poc_type == 0 {
            let max = 1 << s.poc_bits;
            let (prev_msb, prev_lsb) = if f.idr { (0, 0) } else { self.prev_poc };
            let msb = if f.poc_lsb < prev_lsb && prev_lsb - f.poc_lsb >= max / 2 {
                prev_msb + max
            } else if f.poc_lsb > prev_lsb && f.poc_lsb - prev_lsb > max / 2 {
                prev_msb - max
            } else {
                prev_msb
            };
            if f.reference {
                self.prev_poc = (msb, f.poc_lsb);
            }
            return (msb + f.poc_lsb).min(msb + f.poc_lsb + f.delta[0]);
        }
        let prev = if self.prev_reset { 0 } else { self.prev_offset };
        let offset = if f.idr { 0 } else if self.prev_frame_num > f.frame_num { prev + max_num } else { prev };
        self.prev_offset = offset;
        let n = offset + f.frame_num;
        if s.poc_type == 2 {
            return if f.idr { 0 } else if f.reference { 2 * n } else { 2 * n - 1 };
        }
        let cycle = s.offset_cycle.len() as i32;
        let mut n = if cycle > 0 { n } else { 0 };
        if !f.reference && n > 0 {
            n -= 1;
        }
        let mut poc = 0;
        if n > 0 {
            let all: i32 = s.offset_cycle.iter().sum();
            poc = (n - 1) / cycle * all + s.offset_cycle[..=((n - 1) % cycle) as usize].iter().sum::<i32>();
        }
        if !f.reference {
            poc += s.offset_non_ref;
        }
        poc + f.delta[0].min(0)
    }

    /// The pictures a slice may take from, in its order.
    fn lists(&mut self, b: &mut Bits<'_>, h: &mut Head, counts: [usize; 2]) -> Result<()> {
        let max = 1 << self.s.frame_num_bits;
        let (now, poc) = (self.cur.frame_num, self.cur.poc);
        let num = |k: &Kept| if k.pic.frame_num > now { k.pic.frame_num - max } else { k.pic.frame_num };
        let two = h.kind == Slice::B;
        let mut short: Vec<&Kept> = self.kept.iter().filter(|k| k.long.is_none()).collect();
        let mut long: Vec<&Kept> = self.kept.iter().filter(|k| k.long.is_some()).collect();
        long.sort_by_key(|k| k.long);
        let mut lists = [Vec::new(), Vec::new()];
        if two {
            short.sort_by_key(|k| k.pic.poc);
            let split = short.iter().position(|k| k.pic.poc > poc).unwrap_or(short.len());
            let (before, after) = short.split_at(split);
            lists[0] = before.iter().rev().chain(after).chain(&long).copied().collect::<Vec<_>>();
            lists[1] = after.iter().chain(before.iter().rev()).chain(&long).copied().collect::<Vec<_>>();
            let same = lists[0].iter().zip(&lists[1]).all(|(a, b)| core::ptr::eq(*a, *b));
            if lists[1].len() > 1 && same {
                lists[1].swap(0, 1);
            }
        } else {
            short.sort_by_key(|k| -num(k));
            lists[0] = short.into_iter().chain(long).collect();
        }
        for (l, list) in lists.iter_mut().enumerate().take(1 + two as usize) {
            let n = counts[l];
            list.truncate(n);
            if b.flag() {
                let mut pred = now;
                let mut at = 0;
                loop {
                    let what = b.ue();
                    let v = match what {
                        0..=2 => b.ue() as i32,
                        _ => break,
                    };
                    let found = if what < 2 {
                        let d = (v & 0xFFFF) + 1;
                        pred = if what == 0 { pred - d } else { pred + d }.rem_euclid(max);
                        self.kept.iter().find(|k| k.long.is_none() && k.pic.frame_num == pred)
                    } else {
                        self.kept.iter().find(|k| k.long == Some(v))
                    };
                    if at >= n || b.left() < 0 {
                        return Err(Error::Damaged);
                    }
                    if let Some(k) = found {
                        let at = at.min(list.len());
                        let rest = list.split_off(at);
                        list.push(k);
                        list.extend(rest.into_iter().filter(|o| !core::ptr::eq(*o, k)));
                        list.truncate(n);
                    }
                    at += 1;
                }
            }
            // Missing ones: the nearest there is, so that a damaged film goes on.
            let Some(any) = list.first().copied().or(self.kept.last()) else { return Err(Error::Damaged) };
            while list.len() < n {
                list.push(any);
            }
            h.lists[l] = list.iter().map(|k| k.pic.clone()).collect();
            h.long[l] = list.iter().map(|k| k.long.is_some()).collect();
        }
        Ok(())
    }

    fn read_marks(&mut self, b: &mut Bits<'_>, idr: bool) {
        let mut m = Vec::new();
        if idr {
            b.skip(1);
            if b.flag() {
                m.push(Mark::IdrLong);
            }
        } else if b.flag() {
            while b.left() > 0 {
                m.push(match b.ue() {
                    1 => Mark::Short(b.ue() as i32),
                    2 => Mark::Long(b.ue() as i32),
                    3 => Mark::ToLong(b.ue() as i32, b.ue() as i32),
                    4 => Mark::MaxLong(b.ue() as i32),
                    5 => Mark::Reset,
                    6 => Mark::CurLong(b.ue() as i32),
                    _ => break,
                });
            }
        } else {
            self.marks = None;
            return;
        }
        self.marks = Some(m);
    }

    fn drop_kept(&mut self, which: impl Fn(&Kept) -> bool) {
        let (gone, stay): (Vec<_>, Vec<_>) = core::mem::take(&mut self.kept).into_iter().partition(|k| which(k));
        self.kept = stay;
        gone.into_iter().for_each(|k| self.done(k.pic));
    }

    /// Room for one more: the oldest goes.
    fn slide(&mut self, now: i32) {
        let max = 1 << self.s.frame_num_bits;
        while self.kept.len() >= self.s.refs.max(1) {
            let num = |k: &Kept| if k.pic.frame_num > now { k.pic.frame_num - max } else { k.pic.frame_num };
            let oldest = self.kept.iter().filter(|k| k.long.is_none()).min_by_key(|k| num(k)).map(|k| k.pic.clone());
            match oldest {
                Some(o) => self.drop_kept(|k| Rc::ptr_eq(&k.pic, &o)),
                None => self.kept.truncate(self.s.refs.max(1) - 1),
            }
        }
    }

    /// The picture is whole: smoothed, and kept if others go by it.
    fn finish(&mut self) -> Rc<Picture> {
        self.open = false;
        self.head = Head::default();
        self.deblock();
        let mut cur = core::mem::take(&mut self.cur);
        let f = self.first;
        self.prev_frame_num = f.frame_num;
        self.prev_reset = false;
        if !f.reference {
            return Rc::new(cur);
        }
        let mut long = None;
        let max = 1 << self.s.frame_num_bits;
        match self.marks.take() {
            None => self.slide(f.frame_num),
            Some(marks) => {
                for m in marks {
                    let of = |v: i32| (f.frame_num - v - 1).rem_euclid(max);
                    match m {
                        Mark::Short(v) => self.drop_kept(|k| k.long.is_none() && k.pic.frame_num == of(v)),
                        Mark::Long(v) => self.drop_kept(|k| k.long == Some(v)),
                        Mark::ToLong(v, to) => {
                            self.drop_kept(|k| k.long == Some(to));
                            if let Some(k) = self.kept.iter_mut().find(|k| k.long.is_none() && k.pic.frame_num == of(v)) {
                                k.long = Some(to);
                            }
                        }
                        Mark::MaxLong(n) => self.drop_kept(|k| k.long.is_some_and(|l| l >= n)),
                        Mark::Reset => {
                            self.drop_kept(|_| true);
                            self.prev_frame_num = 0;
                            self.prev_offset = 0;
                            self.prev_reset = true;
                            cur.frame_num = 0;
                            cur.poc = 0;
                            self.prev_poc = (0, 0);
                        }
                        Mark::CurLong(to) => {
                            self.drop_kept(|k| k.long == Some(to));
                            long = Some(to);
                        }
                        Mark::IdrLong => long = Some(0),
                    }
                }
                if self.kept.len() >= self.s.refs.max(1) {
                    self.slide(f.frame_num);
                }
            }
        }
        let pic = Rc::new(cur);
        self.kept.push(Kept { pic: pic.clone(), long });
        pic
    }
}

type Lists = ([[u8; 16]; 6], [[u8; 64]; 2]);

/// Scaling lists. In a picture's set (`seq` given) those left out at the
/// start come from the sequence's, if it has them, else they are the default.
fn scaling(b: &mut Bits<'_>, eight: bool, seq: Option<Option<Lists>>) -> Lists {
    let mut four = [SCALING4[0]; 6];
    let mut big = SCALING8;
    let first = seq.flatten();
    for i in 0..6 {
        four[i] = match i {
            0 | 3 => first.map_or(SCALING4[i / 3], |s| s.0[i]),
            _ => four[i - 1],
        };
        if b.flag() && !list(b, &mut four[i], &ZIGZAG4) {
            four[i] = SCALING4[i / 3];
        }
    }
    for i in 0..2 {
        big[i] = first.map_or(SCALING8[i], |s| s.1[i]);
        if eight && b.flag() && !list(b, &mut big[i], &ZIGZAG8) {
            big[i] = SCALING8[i];
        }
    }
    (four, big)
}

/// One list; false if it says to use the default.
fn list<const N: usize>(b: &mut Bits<'_>, out: &mut [u8; N], scan: &[u8; N]) -> bool {
    let (mut last, mut next) = (8, 8);
    for (i, &p) in scan.iter().enumerate() {
        if next != 0 {
            next = (last + b.se()) & 255;
            if i == 0 && next == 0 {
                return false;
            }
        }
        if next != 0 {
            last = next;
        }
        out[p as usize] = last as u8;
    }
    true
}
