//! AAC sound (ISO/IEC 14496-3), the "low complexity" kind that films and
//! music use. The high bands HE-AAC draws from the low ones (SBR) are left
//! out: such sound plays, without its highest part.

mod tables;

use crate::bits::Bits;
use crate::fft::Imdct;
use crate::{Error, Result};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use tables::*;

const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

fn long_bands(rate: usize) -> &'static [u16] {
    match rate {
        0 | 1 => &LONG_96,
        2 => &LONG_64,
        3 | 4 => &LONG_48,
        5 => &LONG_32,
        6 | 7 => &LONG_24,
        8..=10 => &LONG_16,
        _ => &LONG_8,
    }
}

fn short_bands(rate: usize) -> &'static [u16] {
    match rate {
        0..=2 => &SHORT_96,
        3..=5 => &SHORT_48,
        6 | 7 => &SHORT_24,
        8..=10 => &SHORT_16,
        _ => &SHORT_8,
    }
}

/// A code read 8 bits at a time: the value and its length, or (length 0)
/// where to go on.
struct Huffman {
    t: Vec<(u16, u8, u8)>,
}

impl Huffman {
    fn new<T: Copy + Into<u32>>(codes: &[T], bits: &[u8]) -> Huffman {
        let mut t = vec![(0, 0, 0); 256];
        // The longest code behind each first byte.
        let mut most = [0u8; 256];
        for (c, &b) in codes.iter().zip(bits).filter(|(_, b)| **b > 8) {
            let i = (Into::<u32>::into(*c) >> (b - 8)) as usize;
            most[i] = most[i].max(b - 8);
        }
        for (i, &m) in most.iter().enumerate().filter(|(_, m)| **m > 0) {
            t[i] = (t.len() as u16, 0, m);
            t.resize(t.len() + (1 << m), (0, 0, 0));
        }
        for (i, (c, &b)) in codes.iter().zip(bits).enumerate() {
            let c = Into::<u32>::into(*c) as usize;
            let (from, n) = if b <= 8 {
                (c << (8 - b), 1 << (8 - b))
            } else {
                let (at, _, m) = t[c >> (b - 8)];
                (at as usize + ((c & ((1 << (b - 8)) - 1)) << (m + 8 - b)), 1 << (m + 8 - b))
            };
            t[from..from + n].fill((i as u16, b, 0));
        }
        Huffman { t }
    }

    #[inline]
    fn read(&self, b: &mut Bits<'_>) -> usize {
        let w = b.peek32();
        let mut e = self.t[(w >> 24) as usize];
        if e.1 == 0 {
            e = self.t[e.0 as usize + ((w << 8) >> (32 - e.2.max(1) as u32)) as usize];
        }
        b.skip(e.1.max(1) as u32);
        e.0 as usize
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Shape {
    #[default]
    Long,
    Start,
    Short,
    Stop,
}

#[derive(Clone, Default)]
struct Windows {
    shape: Shape,
    kaiser: bool,
    /// Bands used, and how many windows each group has.
    bands: usize,
    groups: Vec<u8>,
}

#[derive(Clone, Default)]
struct Tns {
    /// Of each window: first band, last, order, backwards, coefficients.
    filters: Vec<(u8, u8, u8, u8, bool, [f32; 20])>,
}

struct Channel {
    w: Windows,
    /// Of each group and band: the code book, the scale.
    book: [u8; 128],
    scale: [i16; 128],
    tns: Tns,
    x: Vec<f32>,
    /// The second half of the frame before.
    rest: Vec<f32>,
    was_kaiser: bool,
}

impl Channel {
    fn new() -> Channel {
        Channel {
            w: Windows::default(),
            book: [0; 128],
            scale: [0; 128],
            tns: Tns::default(),
            x: vec![0.0; 1024],
            rest: vec![0.0; 1024],
            was_kaiser: false,
        }
    }
}

struct Tables {
    scale: Huffman,
    books: [Huffman; 11],
    /// `n^(4/3)`.
    power: Vec<f32>,
    /// `2^(n/4)`, from -200.
    quarter: Vec<f32>,
    long: [Vec<f32>; 2],
    short: [Vec<f32>; 2],
}

fn quarter(t: &Tables, n: i32) -> f32 {
    t.quarter[(n + 200).clamp(0, t.quarter.len() as i32 - 1) as usize]
}

/// The two windows' rising halves: sine, Kaiser-Bessel.
fn windows(n: usize, alpha: f64) -> [Vec<f32>; 2] {
    let sine = (0..n).map(|i| justmath::sin(core::f64::consts::PI / (2 * n) as f64 * (i as f64 + 0.5)) as f32).collect();
    let bessel = |i: usize| {
        let r = 4.0 * i as f64 / (2 * n) as f64 - 1.0;
        let x = core::f64::consts::PI * alpha * justmath::sqrt((1.0 - r * r).max(0.0)) / 2.0;
        let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
        while term > sum * 1e-14 {
            term *= x * x / (k * k);
            sum += term;
            k += 1.0;
        }
        sum
    };
    let total: f64 = (0..=n).map(bessel).sum();
    let mut so_far = 0.0;
    let kaiser = (0..n)
        .map(|i| {
            so_far += bessel(i);
            justmath::sqrt(so_far / total) as f32
        })
        .collect();
    [sine, kaiser]
}

pub struct Decoder {
    pub rate: u32,
    /// Channels in the stream; what comes out is always stereo.
    pub channels: usize,
    index: usize,
    ch: Vec<Channel>,
    t: Box<Tables>,
    long: Imdct,
    short: Imdct,
    seed: u32,
    samples: Vec<Vec<f32>>,
}

/// What a stream says of itself: rate index, channels (0: it says later).
fn config(b: &mut Bits<'_>) -> Result<(usize, usize)> {
    let kind = |b: &mut Bits<'_>| match b.take(5) {
        31 => 32 + b.take(6),
        k => k,
    };
    let index = |b: &mut Bits<'_>| match b.take(4) {
        15 => {
            let r = b.take(24);
            RATES.iter().position(|k| *k <= r + r / 20).unwrap_or(12)
        }
        i => i as usize,
    };
    let mut k = kind(b);
    let rate = index(b);
    let ch = b.take(4) as usize;
    if k == 5 || k == 29 {
        index(b);
        k = kind(b);
    }
    if !matches!(k, 1 | 2 | 4) || rate > 12 {
        return Err(Error::Unsupported);
    }
    if b.flag() {
        // Frames of 960.
        return Err(Error::Unsupported);
    }
    if b.flag() {
        b.skip(14);
    }
    b.skip(1);
    let ch = if ch == 0 { program(b) } else { ch };
    Ok((rate, if ch == 7 { 8 } else { ch }))
}

/// The channels a "program config" lists.
fn program(b: &mut Bits<'_>) -> usize {
    b.skip(4 + 2 + 4);
    let n = [4, 4, 4, 2, 3, 4].map(|k| b.take(k));
    for skip in [4, 4, 3] {
        if b.flag() {
            b.skip(skip);
        }
    }
    let mut ch = 0;
    for _ in 0..n[0] + n[1] + n[2] {
        ch += 1 + b.take(1);
        b.skip(4);
    }
    b.skip(4 * (n[3] + n[4]) + 5 * n[5]);
    b.align();
    let k = b.take(8);
    b.skip(k * 8);
    (ch + n[3]) as usize
}

impl Decoder {
    /// From the `AudioSpecificConfig` in an MP4 file.
    pub fn new(asc: &[u8]) -> Result<Decoder> {
        let (index, channels) = config(&mut Bits::new(asc))?;
        Decoder::with(index, channels)
    }

    /// For frames with ADTS heads: from the first.
    pub fn adts(d: &[u8]) -> Result<Decoder> {
        let (index, ch) = (d.get(2).ok_or(Error::Damaged)? >> 2 & 15, (d[2] & 1) << 2 | d.get(3).ok_or(Error::Damaged)? >> 6);
        Decoder::with(index as usize, ch as usize)
    }

    fn with(index: usize, channels: usize) -> Result<Decoder> {
        if index > 12 || channels > 8 {
            return Err(Error::Unsupported);
        }
        let t = Tables {
            scale: Huffman::new(&SCALE_CODES, &SCALE_BITS),
            books: [
                Huffman::new(&CODES1, &BITS1),
                Huffman::new(&CODES2, &BITS2),
                Huffman::new(&CODES3, &BITS3),
                Huffman::new(&CODES4, &BITS4),
                Huffman::new(&CODES5, &BITS5),
                Huffman::new(&CODES6, &BITS6),
                Huffman::new(&CODES7, &BITS7),
                Huffman::new(&CODES8, &BITS8),
                Huffman::new(&CODES9, &BITS9),
                Huffman::new(&CODES10, &BITS10),
                Huffman::new(&CODES11, &BITS11),
            ],
            power: (0..8192).map(|i| justmath::powf(i as f64, 4.0 / 3.0) as f32).collect(),
            quarter: (-200..260).map(|i| justmath::powf(2.0, i as f64 / 4.0) as f32).collect(),
            long: windows(1024, 4.0),
            short: windows(128, 6.0),
        };
        Ok(Decoder {
            rate: RATES[index],
            channels,
            index,
            ch: Vec::new(),
            t: Box::new(t),
            long: Imdct::new(1024),
            short: Imdct::new(128),
            seed: 1,
            samples: Vec::new(),
        })
    }

    /// Forgets the frame before, as after a jump.
    pub fn restart(&mut self) {
        self.ch.iter_mut().for_each(|c| c.rest.fill(0.0));
    }

    /// Decodes a frame, 1024 samples added to `out`.
    pub fn next(&mut self, d: &[u8], out: &mut Vec<[i16; 2]>) -> Result<()> {
        // An ADTS head may still be there.
        let d = match d {
            [0xFF, b, ..] if b & 0xF6 == 0xF0 => d.get(if b & 1 == 1 { 7 } else { 9 }..).unwrap_or(&[]),
            _ => d,
        };
        let mut b = Bits::new(d);
        let mut n = 0;
        // Which channels are alone, with their place.
        let mut plan = [(0u32, 0usize); 16];
        let mut parts = 0;
        while b.left() >= 3 && parts < 16 {
            let kind = b.take(3);
            match kind {
                0 | 1 | 3 => {
                    b.skip(4);
                    let k = 1 + (kind == 1) as usize;
                    if n + k > 8 {
                        return Err(Error::Damaged);
                    }
                    while self.ch.len() < n + k {
                        self.ch.push(Channel::new());
                        self.samples.push(vec![0.0; 1024]);
                    }
                    if kind == 1 {
                        self.pair(&mut b, n)?;
                    } else {
                        let mut c = self.take(n);
                        let r = self.one(&mut b, &mut c, None);
                        self.ch[n] = c;
                        r?;
                    }
                    plan[parts] = (kind, n);
                    parts += 1;
                    n += k;
                }
                4 => {
                    b.skip(4);
                    let align = b.flag();
                    let mut len = b.take(8);
                    if len == 255 {
                        len += b.take(8);
                    }
                    if align {
                        b.align();
                    }
                    b.skip(len * 8);
                }
                5 => {
                    program(&mut b);
                }
                6 => {
                    let mut len = b.take(4);
                    if len == 15 {
                        len += b.take(8);
                        len -= 1;
                    }
                    b.skip(len * 8);
                }
                7 => break,
                _ => return Err(Error::Unsupported),
            }
        }
        if n == 0 || b.left() < 0 {
            return Err(Error::Damaged);
        }
        self.channels = n;
        for i in 0..n {
            self.sound(i);
        }
        mix(&self.samples, &plan[..parts], out);
        Ok(())
    }

    fn take(&mut self, i: usize) -> Channel {
        core::mem::replace(
            &mut self.ch[i],
            Channel { w: Windows::default(), book: [0; 128], scale: [0; 128], tns: Tns::default(), x: Vec::new(), rest: Vec::new(), was_kaiser: false },
        )
    }

    fn info(&self, b: &mut Bits<'_>) -> Result<Windows> {
        b.skip(1);
        let shape = [Shape::Long, Shape::Start, Shape::Short, Shape::Stop][b.take(2) as usize];
        let kaiser = b.flag();
        let mut groups = vec![1u8];
        let bands;
        if shape == Shape::Short {
            bands = b.take(4) as usize;
            for _ in 0..7 {
                if b.flag() {
                    *groups.last_mut().unwrap() += 1;
                } else {
                    groups.push(1);
                }
            }
        } else {
            bands = b.take(6) as usize;
            if b.flag() {
                return Err(Error::Unsupported);
            }
        }
        if bands >= if shape == Shape::Short { short_bands(self.index) } else { long_bands(self.index) }.len() {
            return Err(Error::Damaged);
        }
        Ok(Windows { shape, kaiser, bands, groups })
    }

    fn pair(&mut self, b: &mut Bits<'_>, n: usize) -> Result<()> {
        let mut l = self.take(n);
        let mut r = self.take(n + 1);
        let e = self.pair_in(b, &mut l, &mut r);
        self.ch[n] = l;
        self.ch[n + 1] = r;
        e
    }

    fn pair_in(&mut self, b: &mut Bits<'_>, l: &mut Channel, r: &mut Channel) -> Result<()> {
        let mut mid = [false; 128];
        let common = b.flag();
        let mut shared = None;
        let mut some = false;
        if common {
            let w = self.info(b)?;
            let n = w.groups.len() * w.bands;
            match b.take(2) {
                0 => {}
                1 => {
                    some = true;
                    mid[..n].iter_mut().for_each(|m| *m = b.flag());
                }
                _ => mid[..n].fill(true),
            }
            shared = Some(w);
        }
        self.one(b, l, shared.clone())?;
        self.one(b, r, shared)?;
        if !common {
            return Ok(());
        }
        let table = if l.w.shape == Shape::Short { short_bands(self.index) } else { long_bands(self.index) };
        let mut start = 0;
        for (g, &len) in r.w.groups.iter().enumerate() {
            for s in 0..r.w.bands {
                let k = g * r.w.bands + s;
                let (from, to) = (table[s] as usize, table[s + 1] as usize);
                let (book, scale) = (r.book[k], r.scale[k]);
                for w in start..start + len as usize {
                    let (l, r) = (&mut l.x[w * 128 + from..w * 128 + to], &mut r.x[w * 128 + from..w * 128 + to]);
                    if book >= 14 {
                        let sign = if (book == 14) != (some && mid[k]) { -1.0 } else { 1.0 };
                        let f = sign * quarter(&self.t, -(scale as i32));
                        for (l, r) in l.iter().zip(r) {
                            *r = *l * f;
                        }
                        continue;
                    }
                    if mid[k] && book < 13 {
                        for (l, r) in l.iter_mut().zip(r) {
                            (*l, *r) = (*l + *r, *l - *r);
                        }
                    }
                }
            }
            start += len as usize;
        }
        Ok(())
    }

    /// The spectrum of a channel.
    fn one(&mut self, b: &mut Bits<'_>, c: &mut Channel, shared: Option<Windows>) -> Result<()> {
        let gain = b.take(8) as i32;
        c.w = match shared {
            Some(w) => w,
            None => self.info(b)?,
        };
        let short = c.w.shape == Shape::Short;
        let bands = c.w.bands;
        // Which book each band uses.
        let bits = if short { 3 } else { 5 };
        for g in 0..c.w.groups.len() {
            let mut k = 0;
            while k < bands {
                let book = b.take(4) as u8;
                let mut n = 0;
                loop {
                    let v = b.take(bits);
                    n += v as usize;
                    if v != (1 << bits) - 1 {
                        break;
                    }
                }
                if book == 12 || k + n > bands || b.left() < 0 {
                    return Err(Error::Damaged);
                }
                c.book[g * bands + k..][..n].fill(book);
                k += n;
            }
        }
        // And how loud it is.
        let (mut scale, mut noise, mut place) = (gain, gain - 90, 0);
        let mut first = true;
        for k in 0..c.w.groups.len() * bands {
            let step = |b: &mut Bits<'_>| self.t.scale.read(b) as i32 - 60;
            c.scale[k] = match c.book[k] {
                0 => 0,
                13 => {
                    noise += if first { b.take(9) as i32 - 256 } else { step(b) };
                    first = false;
                    noise
                }
                14.. => {
                    place += step(b);
                    place
                }
                _ => {
                    scale += step(b);
                    if !(0..256).contains(&scale) {
                        return Err(Error::Damaged);
                    }
                    scale
                }
            } as i16;
        }
        let mut pulses = [(0u16, 0u8); 4];
        let mut n = 0;
        if b.flag() {
            if short {
                return Err(Error::Damaged);
            }
            n = 1 + b.take(2) as usize;
            let mut at = *long_bands(self.index).get(b.take(6) as usize).ok_or(Error::Damaged)?;
            for p in &mut pulses[..n] {
                at += b.take(5) as u16;
                *p = (at, b.take(4) as u8);
                if at > 1023 {
                    return Err(Error::Damaged);
                }
            }
        }
        c.tns.filters.clear();
        if b.flag() {
            self.read_tns(b, c);
        }
        if b.flag() {
            return Err(Error::Unsupported);
        }
        self.spectrum(b, c, &pulses[..n])
    }

    fn read_tns(&self, b: &mut Bits<'_>, c: &mut Channel) {
        let short = c.w.shape == Shape::Short;
        let all = if short { short_bands(self.index) } else { long_bands(self.index) }.len() as u32 - 1;
        for w in 0..if short { 8 } else { 1 } {
            let n = b.take(if short { 1 } else { 2 });
            let fine = if n > 0 { 3 + b.take(1) } else { 0 };
            let mut top = all;
            for _ in 0..n {
                let bottom = top.saturating_sub(b.take(if short { 4 } else { 6 }));
                let order = b.take(if short { 3 } else { 5 }).min(20) as usize;
                let mut lpc = [0f32; 20];
                let mut back = false;
                if order > 0 {
                    back = b.flag();
                    let bits = fine - b.take(1);
                    for m in 0..order {
                        let v = b.take(bits) as i32;
                        let v = if v >= 1 << (bits - 1) { v - (1 << bits) } else { v };
                        let half = (1 << (fine - 1)) as f64;
                        let q = if v >= 0 { half - 0.5 } else { half + 0.5 };
                        let k = justmath::sin(v as f64 * core::f64::consts::FRAC_PI_2 / q) as f32;
                        let was = lpc;
                        for i in 0..m {
                            lpc[i] = was[i] + k * was[m - 1 - i];
                        }
                        lpc[m] = k;
                    }
                }
                c.tns.filters.push((w, bottom as u8, top as u8, order as u8, back, lpc));
                top = bottom;
            }
        }
    }

    fn spectrum(&mut self, b: &mut Bits<'_>, c: &mut Channel, pulses: &[(u16, u8)]) -> Result<()> {
        let short = c.w.shape == Shape::Short;
        let table = if short { short_bands(self.index) } else { long_bands(self.index) };
        c.x.fill(0.0);
        let t = &*self.t;
        let mut start = 0;
        for (g, &len) in c.w.groups.iter().enumerate() {
            for s in 0..c.w.bands {
                let k = g * c.w.bands + s;
                let (from, to) = (table[s] as usize, table[s + 1] as usize);
                let book = c.book[k];
                if book == 0 || book >= 14 {
                    continue;
                }
                for w in start..start + len as usize {
                    let x = &mut c.x[w * 128 + from..w * 128 + to];
                    if book == 13 {
                        let mut sum = 0.0;
                        for x in x.iter_mut() {
                            self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                            *x = (self.seed as i32 >> 16) as f32;
                            sum += *x * *x;
                        }
                        let f = quarter(t, c.scale[k] as i32) / justmath::sqrt(sum.max(1.0) as f64) as f32;
                        x.iter_mut().for_each(|x| *x *= f);
                        continue;
                    }
                    let f = quarter(t, c.scale[k] as i32 - 100);
                    let h = &t.books[book as usize - 1];
                    if book <= 4 {
                        for x in x.chunks_exact_mut(4) {
                            let mut i = h.read(b);
                            for x in x.iter_mut().rev() {
                                let v = (i % 3) as f32;
                                i /= 3;
                                *x = if book <= 2 { v - 1.0 } else { v };
                            }
                            for x in x.iter_mut().filter(|x| **x != 0.0) {
                                let v = if book > 2 && b.flag() { -*x } else { *x };
                                *x = v.signum() * t.power[v.abs() as usize] * f;
                            }
                        }
                    } else {
                        let wide = [9, 9, 8, 8, 13, 13, 17][book as usize - 5];
                        for x in x.chunks_exact_mut(2) {
                            let i = h.read(b);
                            let mut v = [(i / wide) as i32, (i % wide) as i32];
                            if book <= 6 {
                                v = v.map(|v| v - 4);
                            } else {
                                let minus = v.map(|v| v != 0 && b.flag());
                                for (v, m) in v.iter_mut().zip(minus) {
                                    if *v == 16 && book == 11 {
                                        let mut n = 4;
                                        while n < 13 && b.flag() {
                                            n += 1;
                                        }
                                        *v = (1 << n) + b.take(n) as i32;
                                    }
                                    if m {
                                        *v = -*v;
                                    }
                                }
                            }
                            for (x, v) in x.iter_mut().zip(v) {
                                let p = t.power[v.unsigned_abs().min(8191) as usize] * f;
                                *x = if v < 0 { -p } else { p };
                            }
                        }
                    }
                }
                if b.left() < 0 {
                    return Err(Error::Damaged);
                }
            }
            start += len as usize;
        }
        for &(at, plus) in pulses {
            let at = at as usize;
            let s = table.partition_point(|b| *b as usize <= at) - 1;
            if s >= c.w.bands || c.book[s] == 0 || c.book[s] >= 13 {
                continue;
            }
            let f = quarter(t, c.scale[s] as i32 - 100);
            let x = c.x[at];
            let q = justmath::round(justmath::powf((x.abs() / f) as f64, 0.75)) as usize + plus as usize;
            c.x[at] = t.power[q.min(8191)] * f * if x < 0.0 { -1.0 } else if x > 0.0 { 1.0 } else { -1.0 };
        }
        Ok(())
    }

    /// Shapes the noise in time.
    fn shape(&self, c: &mut Channel) {
        let short = c.w.shape == Shape::Short;
        let table = if short { short_bands(self.index) } else { long_bands(self.index) };
        let most = (if short { TNS_SHORT } else { TNS_LONG }[self.index] as usize).min(c.w.bands);
        for (w, bottom, top, order, back, lpc) in &c.tns.filters {
            let (from, to) = (table[most.min(*bottom as usize)] as usize, table[most.min(*top as usize)] as usize);
            let x = &mut c.x[*w as usize * 128 + from..*w as usize * 128 + to];
            let n = x.len();
            for i in 0..n {
                let mut v = x[if *back { n - 1 - i } else { i }];
                for (k, l) in lpc[..*order as usize].iter().enumerate().take(i) {
                    v -= l * x[if *back { n - i + k } else { i - 1 - k }];
                }
                x[if *back { n - 1 - i } else { i }] = v;
            }
        }
    }

    /// From the spectrum to the samples.
    fn sound(&mut self, i: usize) {
        let mut c = self.take(i);
        self.shape(&mut c);
        let out = &mut self.samples[i];
        let (long, short) = (&self.t.long, &self.t.short);
        let (was, now) = (c.was_kaiser as usize, c.w.kaiser as usize);
        let mut y = [0f32; 2048];
        if c.w.shape == Shape::Short {
            let mut one = [0f32; 256];
            for w in 0..8 {
                self.short.run(&mut c.x[w * 128..][..128], &mut one);
                let rise = &short[if w == 0 { was } else { now }];
                for k in 0..128 {
                    y[448 + w * 128 + k] += 8.0 * one[k] * rise[k];
                    y[576 + w * 128 + k] += 8.0 * one[128 + k] * short[now][127 - k];
                }
            }
        } else {
            self.long.run(&mut c.x, &mut y);
            if c.w.shape == Shape::Stop {
                y[..448].fill(0.0);
                y[448..576].iter_mut().zip(&short[was]).for_each(|(y, w)| *y *= w);
            } else {
                y[..1024].iter_mut().zip(&long[was]).for_each(|(y, w)| *y *= w);
            }
            if c.w.shape == Shape::Start {
                y[1472..1600].iter_mut().zip(short[now].iter().rev()).for_each(|(y, w)| *y *= w);
                y[1600..].fill(0.0);
            } else {
                y[1024..].iter_mut().zip(long[now].iter().rev()).for_each(|(y, w)| *y *= w);
            }
        }
        for ((o, y), r) in out.iter_mut().zip(&y[..1024]).zip(&c.rest) {
            *o = (y + r) * (1.0 / 1024.0);
        }
        c.rest.copy_from_slice(&y[1024..]);
        c.was_kaiser = c.w.kaiser;
        self.ch[i] = c;
    }
}

/// Every channel in two: the centre in both, those behind on their side.
fn mix(ch: &[Vec<f32>], plan: &[(u32, usize)], out: &mut Vec<[i16; 2]>) {
    let sample = |v: f32| (if v < 0.0 { v - 0.5 } else { v + 0.5 }).clamp(-32768.0, 32767.0) as i16;
    out.reserve(1024);
    match plan {
        [(1, n)] => out.extend(ch[*n].iter().zip(&ch[n + 1]).map(|(l, r)| [sample(*l), sample(*r)])),
        [(_, n)] => out.extend(ch[*n].iter().map(|v| [sample(*v); 2])),
        _ => {
            const K: f32 = core::f32::consts::FRAC_1_SQRT_2;
            let mut parts = [(0usize, 0f32, 0f32); 16];
            let mut n = 0;
            let mut fronts = 0;
            for (kind, c) in plan {
                match kind {
                    0 => parts[n] = (*c, K, K),
                    1 => {
                        let k = if fronts == 0 { 1.0 } else { K };
                        fronts += 1;
                        parts[n] = (*c, k, 0.0);
                        n += 1;
                        parts[n] = (*c + 1, 0.0, k);
                    }
                    _ => continue,
                }
                n += 1;
            }
            let sum: f32 = parts[..n].iter().map(|p| p.1).sum::<f32>().max(1.0);
            for i in 0..1024 {
                let (l, r) = parts[..n].iter().fold((0.0, 0.0), |a, p| (a.0 + ch[p.0][i] * p.1, a.1 + ch[p.0][i] * p.2));
                out.push([sample(l / sum), sample(r / sum)]);
            }
        }
    }
}
