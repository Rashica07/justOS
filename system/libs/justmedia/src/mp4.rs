//! MP4 (ISO/IEC 14496-12): where the samples of a film are, when they are
//! shown, and what is needed to decode them. Whole files and the pieces
//! (`moof`) streams are made of.

use crate::{Error, Result};
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Codec {
    H264,
    Aac,
    Mp3,
    Vp9,
    Opus,
    Flac,
    /// Its four letters.
    Other([u8; 4]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub at: u64,
    pub size: u32,
    /// When it is decoded, and how much later it is shown, in the track's
    /// units.
    pub time: i64,
    pub later: i32,
    /// It stands alone.
    pub key: bool,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub id: u32,
    pub sound: bool,
    pub codec: Codec,
    /// `avcC`, `AudioSpecificConfig`...
    pub config: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub rate: u32,
    pub channels: u32,
    /// Units per second.
    pub scale: u32,
    /// The time the track starts from.
    pub start: i64,
    pub samples: Vec<Sample>,
    /// Defaults of the pieces: length, size, flags.
    extends: [u32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Movie {
    pub tracks: Vec<Track>,
    /// Seconds, if it says.
    pub length: f64,
}

/// The boxes in `d`: kind, where the content starts, content. The last may
/// be cut short.
pub struct Boxes<'a> {
    d: &'a [u8],
    at: usize,
}

pub fn boxes(d: &[u8]) -> Boxes<'_> {
    Boxes { d, at: 0 }
}

fn u32_at(d: &[u8], at: usize) -> u32 {
    d.get(at..at + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn u64_at(d: &[u8], at: usize) -> u64 {
    (u32_at(d, at) as u64) << 32 | u32_at(d, at + 4) as u64
}

fn u16_at(d: &[u8], at: usize) -> u32 {
    d.get(at..at + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]) as u32)
}

/// Kind, length of the head, length of the whole box (0: to the end), as the
/// first bytes of a box say.
pub fn head(d: &[u8]) -> Option<([u8; 4], usize, u64)> {
    let kind = d.get(4..8)?.try_into().ok()?;
    match u32_at(d, 0) {
        1 => d.get(..16).map(|_| (kind, 16, u64_at(d, 8).max(16))),
        0 => Some((kind, 8, 0)),
        n => Some((kind, 8, (n as u64).max(8))),
    }
}

impl<'a> Iterator for Boxes<'a> {
    type Item = ([u8; 4], usize, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.d.get(self.at..)?;
        let (kind, from, len) = head(rest)?;
        let len = if len == 0 { rest.len() } else { usize::try_from(len).unwrap_or(usize::MAX).min(rest.len()) };
        let at = self.at + from;
        self.at += len;
        Some((kind, at, rest.get(from..len).unwrap_or(&[])))
    }
}

fn child<'a>(d: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(d).find(|b| b.0 == *kind).map(|b| b.2)
}

/// At most this many samples in a track: a day at 60 a second and more.
const MOST: usize = 8 << 20;

impl Movie {
    /// Reads the content of `moov`.
    pub fn read(d: &[u8]) -> Result<Movie> {
        let mut m = Movie::default();
        if let Some(h) = child(d, b"mvhd") {
            let (scale, len) = if h.first() == Some(&1) { (u32_at(h, 20), u64_at(h, 24)) } else { (u32_at(h, 12), u32_at(h, 16) as u64) };
            m.length = len as f64 / scale.max(1) as f64;
        }
        for (_, _, t) in boxes(d).filter(|b| b.0 == *b"trak") {
            if let Some(t) = track(t) {
                m.tracks.push(t);
            }
        }
        if let Some(x) = child(d, b"mvex") {
            if let Some(h) = child(x, b"mehd") {
                let scale = child(d, b"mvhd").map_or(1, |h| if h.first() == Some(&1) { u32_at(h, 20) } else { u32_at(h, 12) });
                let len = if h.first() == Some(&1) { u64_at(h, 4) } else { u32_at(h, 4) as u64 };
                m.length = len as f64 / scale.max(1) as f64;
            }
            for (_, _, t) in boxes(x).filter(|b| b.0 == *b"trex") {
                if let Some(k) = m.tracks.iter_mut().find(|k| k.id == u32_at(t, 4)) {
                    k.extends = [u32_at(t, 12), u32_at(t, 16), u32_at(t, 20)];
                }
            }
        }
        if m.tracks.is_empty() { Err(Error::Damaged) } else { Ok(m) }
    }

    /// Adds the samples a `moof` tells of; `at` is where the box starts in
    /// the file.
    pub fn piece(&mut self, d: &[u8], at: u64) {
        let mut end = at;
        for (_, _, t) in boxes(d).filter(|b| b.0 == *b"traf") {
            let Some(h) = child(t, b"tfhd") else { continue };
            let Some(k) = self.tracks.iter_mut().find(|k| k.id == u32_at(h, 4)) else { continue };
            let flags = u32_at(h, 0);
            let mut p = 8;
            let mut opt = |bit: u32, len: usize| {
                (flags & bit != 0).then(|| {
                    p += len;
                    if len == 8 { u64_at(h, p - 8) } else { u32_at(h, p - 4) as u64 }
                })
            };
            let base = opt(1, 8).unwrap_or(if flags & 0x20000 != 0 { at } else { end });
            opt(2, 4);
            let length = opt(8, 4).map_or(k.extends[0], |v| v as u32);
            let size = opt(16, 4).map_or(k.extends[1], |v| v as u32);
            let kind = opt(32, 4).map_or(k.extends[2], |v| v as u32);
            let mut time = match child(t, b"tfdt") {
                Some(b) if b.first() == Some(&1) => u64_at(b, 4) as i64,
                Some(b) => u32_at(b, 4) as i64,
                None => k.samples.last().map_or(0, |s| s.time + length as i64),
            };
            let mut from = base;
            for (_, _, r) in boxes(t).filter(|b| b.0 == *b"trun") {
                let flags = u32_at(r, 0);
                let n = u32_at(r, 4) as usize;
                let mut p = 8;
                if flags & 1 != 0 {
                    from = base.wrapping_add_signed(u32_at(r, p) as i32 as i64);
                    p += 4;
                }
                let first = (flags & 4 != 0).then(|| {
                    p += 4;
                    u32_at(r, p - 4)
                });
                let each = ((flags >> 8) & 15).count_ones() as usize * 4;
                if (each > 0 && n > r.len() / each) || k.samples.len() + n > MOST {
                    break;
                }
                for i in 0..n {
                    let mut opt = |bit: u32| {
                        (flags & bit != 0).then(|| {
                            p += 4;
                            u32_at(r, p - 4)
                        })
                    };
                    let long = opt(0x100).unwrap_or(length);
                    let size = opt(0x200).unwrap_or(size);
                    let kind = opt(0x400).or(first.filter(|_| i == 0)).unwrap_or(kind);
                    let later = opt(0x800).unwrap_or(0) as i32;
                    k.samples.push(Sample { at: from, size, time, later, key: k.sound || kind & 0x10000 == 0 });
                    from += size as u64;
                    time += long as i64;
                }
            }
            end = from;
        }
    }
}

fn track(t: &[u8]) -> Option<Track> {
    let mdia = child(t, b"mdia")?;
    let id = child(t, b"tkhd").map(|h| u32_at(h, if h.first() == Some(&1) { 20 } else { 12 }))?;
    let sound = match child(mdia, b"hdlr")?.get(8..12)? {
        b"vide" => false,
        b"soun" => true,
        _ => return None,
    };
    let scale = child(mdia, b"mdhd").map(|h| u32_at(h, if h.first() == Some(&1) { 20 } else { 12 }))?.max(1);
    let stbl = child(child(mdia, b"minf")?, b"stbl")?;
    let (kind, _, e) = boxes(child(stbl, b"stsd")?.get(8..)?).next()?;
    let mut k = Track {
        id,
        sound,
        codec: Codec::Other(kind),
        config: Vec::new(),
        width: 0,
        height: 0,
        rate: 0,
        channels: 0,
        scale,
        start: 0,
        samples: Vec::new(),
        extends: [0; 3],
    };
    if sound {
        k.channels = u16_at(e, 16);
        k.rate = u16_at(e, 24);
        // QuickTime's longer heads.
        let inner = e.get(28 + [0, 16, 36][(u16_at(e, 8) as usize).min(2)]..).unwrap_or(&[]);
        match &kind {
            b"mp4a" => {
                let esds = child(inner, b"esds").or_else(|| child(child(inner, b"wave")?, b"esds"))?;
                let (object, config) = descriptor(esds.get(4..)?)?;
                k.codec = match object {
                    0x40 | 0x66..=0x68 => Codec::Aac,
                    0x69 | 0x6B => Codec::Mp3,
                    _ => k.codec,
                };
                k.config = config;
            }
            b".mp3" => k.codec = Codec::Mp3,
            b"Opus" => {
                k.codec = Codec::Opus;
                k.config = child(inner, b"dOps").unwrap_or(&[]).to_vec();
            }
            b"fLaC" => {
                k.codec = Codec::Flac;
                k.config = child(inner, b"dfLa").unwrap_or(&[]).to_vec();
            }
            _ => {}
        }
    } else {
        (k.width, k.height) = (u16_at(e, 24) as usize, u16_at(e, 26) as usize);
        let inner = e.get(78..).unwrap_or(&[]);
        match &kind {
            b"avc1" | b"avc3" => {
                k.codec = Codec::H264;
                k.config = child(inner, b"avcC").unwrap_or(&[]).to_vec();
            }
            b"vp09" => {
                k.codec = Codec::Vp9;
                k.config = child(inner, b"vpcC").unwrap_or(&[]).to_vec();
            }
            _ => {}
        }
    }
    // A cut at the start: the film begins at this time of the track, or
    // after a wait.
    if let Some(l) = child(t, b"edts").and_then(|e| child(e, b"elst")) {
        let long = l.first() == Some(&1);
        for i in 0..u32_at(l, 4).min(8) as usize {
            let media = if long { u64_at(l, 16 + i * 20) as i64 } else { u32_at(l, 12 + i * 12) as i32 as i64 };
            if media >= 0 {
                k.start = media;
                break;
            }
        }
    }
    samples(stbl, &mut k);
    Some(k)
}

/// The kind and the configuration in an `esds`.
fn descriptor(mut d: &[u8]) -> Option<(u8, Vec<u8>)> {
    let mut object = 0;
    loop {
        let tag = *d.first()?;
        let mut len = 0usize;
        let mut at = 1;
        loop {
            let b = *d.get(at)?;
            at += 1;
            len = len << 7 | (b & 127) as usize;
            if b & 128 == 0 || at > 4 {
                break;
            }
        }
        d = d.get(at..)?;
        match tag {
            3 => {
                let f = *d.get(2)?;
                let mut n = 3 + if f & 128 != 0 { 2 } else { 0 };
                if f & 64 != 0 {
                    n += 1 + *d.get(n)? as usize;
                }
                d = d.get(n + if f & 32 != 0 { 2 } else { 0 }..)?;
            }
            4 => {
                object = *d.first()?;
                d = d.get(13..)?;
                if d.first() != Some(&5) {
                    return Some((object, Vec::new()));
                }
            }
            5 => return Some((object, d[..len.min(d.len())].to_vec())),
            _ => return None,
        }
    }
}

/// Puts the tables of a whole file together.
fn samples(stbl: &[u8], k: &mut Track) {
    let get = |n: &[u8; 4]| child(stbl, n).unwrap_or(&[]);
    let sizes = get(b"stsz");
    let (same, n) = (u32_at(sizes, 4), u32_at(sizes, 8) as usize);
    let n = n.min(if same == 0 { sizes.len().saturating_sub(12) / 4 } else { MOST });
    let short = get(b"stco");
    let long = get(b"co64");
    let chunks = if long.is_empty() { u32_at(short, 4) } else { u32_at(long, 4) } as usize;
    let chunk = |i: usize| if long.is_empty() { u32_at(short, 8 + i * 4) as u64 } else { u64_at(long, 8 + i * 8) };
    let runs = get(b"stsc");
    let count = u32_at(runs, 4) as usize;
    let (mut run, mut i) = (0, 0);
    k.samples.reserve(n);
    for c in 0..chunks {
        while run + 1 < count && u32_at(runs, 8 + (run + 1) * 12) as usize <= c + 1 {
            run += 1;
        }
        let mut at = chunk(c);
        for _ in 0..u32_at(runs, 12 + run * 12) {
            if i >= n {
                break;
            }
            let size = if same != 0 { same } else { u32_at(sizes, 12 + i * 4) };
            k.samples.push(Sample { at, size, time: 0, later: 0, key: true });
            at += size as u64;
            i += 1;
        }
    }
    let times = get(b"stts");
    let (mut i, mut time) = (0, 0i64);
    for e in 0..(u32_at(times, 4) as usize).min(times.len() / 8) {
        let (n, d) = (u32_at(times, 8 + e * 8), u32_at(times, 12 + e * 8));
        for s in k.samples.iter_mut().skip(i).take(n as usize) {
            s.time = time;
            time += d as i64;
        }
        i += n as usize;
    }
    let later = get(b"ctts");
    let mut i = 0;
    for e in 0..(u32_at(later, 4) as usize).min(later.len() / 8) {
        let (n, d) = (u32_at(later, 8 + e * 8), u32_at(later, 12 + e * 8) as i32);
        k.samples.iter_mut().skip(i).take(n as usize).for_each(|s| s.later = d);
        i += n as usize;
    }
    if let Some(keys) = child(stbl, b"stss") {
        k.samples.iter_mut().for_each(|s| s.key = false);
        for e in 0..(u32_at(keys, 4) as usize).min(keys.len() / 4) {
            if let Some(s) = (u32_at(keys, 8 + e * 4) as usize).checked_sub(1).and_then(|i| k.samples.get_mut(i)) {
                s.key = true;
            }
        }
    }
}
