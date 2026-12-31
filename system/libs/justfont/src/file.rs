//! The files fonts come in: bare tables (TTF, OTF), WOFF and WOFF2.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

pub type Tables = BTreeMap<[u8; 4], Vec<u8>>;

/// The most a font may unpack to.
const MOST: usize = 32 << 20;

pub fn u8_at(d: &[u8], at: usize) -> Option<u8> {
    d.get(at).copied()
}

pub fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

pub fn i16_at(d: &[u8], at: usize) -> Option<i16> {
    u16_at(d, at).map(|v| v as i16)
}

pub fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn tag_at(d: &[u8], at: usize) -> Option<[u8; 4]> {
    d.get(at..at + 4)?.try_into().ok()
}

pub fn tables(data: &[u8]) -> Option<Tables> {
    match data.get(..4)? {
        b"wOFF" => woff(data),
        b"wOF2" => woff2(data),
        b"ttcf" => bare(data, u32_at(data, 12)? as usize),
        _ => bare(data, 0),
    }
}

fn bare(data: &[u8], from: usize) -> Option<Tables> {
    if !matches!(tag_at(data, from)?, [0, 1, 0, 0] | [b'O', b'T', b'T', b'O'] | [b't', b'r', b'u', b'e']) {
        return None;
    }
    let mut out = Tables::new();
    for i in 0..u16_at(data, from + 4)? as usize {
        let e = from + 12 + i * 16;
        let (at, len) = (u32_at(data, e + 8)? as usize, u32_at(data, e + 12)? as usize);
        out.insert(tag_at(data, e)?, data.get(at..at.checked_add(len)?)?.to_vec());
    }
    Some(out)
}

fn woff(data: &[u8]) -> Option<Tables> {
    let mut out = Tables::new();
    let mut all = 0;
    for i in 0..u16_at(data, 12)? as usize {
        let e = 44 + i * 20;
        let (at, packed, len) = (u32_at(data, e + 4)? as usize, u32_at(data, e + 8)? as usize, u32_at(data, e + 12)? as usize);
        let d = data.get(at..at.checked_add(packed)?)?;
        all += len;
        if all > MOST {
            return None;
        }
        let t = if packed < len { justzip::zlib(d)? } else { d.to_vec() };
        out.insert(tag_at(data, e)?, t);
    }
    Some(out)
}

/// The tables WOFF2 has a number for.
const KNOWN: &[u8] = b"cmapheadhheahmtxmaxpnameOS/2postcvt fpgmglyflocaprepCFF VORGEBDTEBLCgasphdmxkernLTSHPCLTVDMXvheavmtxBASEGDEFGPOSGSUBEBSCJSTFMATHCBDTCBLCCOLRCPALSVG sbixacntavarbdatblocbslncvarfdscfeatfmtxfvargvarhstyjustlcarmortmorxopbdproptrakZapfSilfGlatGlocFeatSill";

/// Bytes read one after another.
struct Stream<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Stream<'a> {
    fn byte(&mut self) -> Option<u8> {
        self.at += 1;
        u8_at(self.d, self.at - 1)
    }

    fn word(&mut self) -> Option<u16> {
        self.at += 2;
        u16_at(self.d, self.at - 2)
    }

    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let d = self.d.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(d)
    }

    fn base128(&mut self) -> Option<usize> {
        let mut v = 0usize;
        for _ in 0..5 {
            let b = self.byte()?;
            v = v << 7 | (b & 127) as usize;
            if b < 128 {
                return Some(v);
            }
        }
        None
    }

    fn short(&mut self) -> Option<usize> {
        Some(match self.byte()? {
            253 => self.word()? as usize,
            255 => 253 + self.byte()? as usize,
            254 => 506 + self.byte()? as usize,
            b => b as usize,
        })
    }
}

fn woff2(data: &[u8]) -> Option<Tables> {
    if &tag_at(data, 4)? == b"ttcf" {
        return None;
    }
    let mut s = Stream { d: data, at: 48 };
    let mut list = Vec::new();
    for _ in 0..u16_at(data, 12)? {
        let flags = s.byte()?;
        let tag = match (flags & 63) as usize {
            63 => s.bytes(4)?.try_into().ok()?,
            n => tag_at(KNOWN, n * 4)?,
        };
        let len = s.base128()?;
        let outline = matches!(&tag, b"glyf" | b"loca");
        let changed = (flags >> 6 != 3) == outline && (outline || flags >> 6 != 0);
        list.push((tag, changed, if changed { s.base128()? } else { len }));
    }
    let all = crate::brotli::unpack(s.bytes(u32_at(data, 20)? as usize)?, MOST)?;
    let mut all = Stream { d: &all, at: 0 };
    let mut out = Tables::new();
    let (mut glyphs, mut widths) = (None, None);
    for (tag, changed, len) in list {
        let d = all.bytes(len)?;
        match &tag {
            b"glyf" if changed => glyphs = Some(d),
            b"loca" if changed => {}
            b"hmtx" if changed => widths = Some(d),
            _ => {
                out.insert(tag, d.to_vec());
            }
        }
    }
    if let Some(d) = glyphs {
        let (glyf, loca) = outlines(d)?;
        out.insert(*b"glyf", glyf);
        out.insert(*b"loca", loca);
        if let Some(b) = out.get_mut(b"head").and_then(|h| h.get_mut(50..52)) {
            b.copy_from_slice(&[0, 1]);
        }
    }
    if let Some(d) = widths {
        // Only the widths are wanted: where the outlines start they say
        // themselves.
        let n = u16_at(out.get(b"hhea")?, 34)? as usize;
        let mut t = Vec::with_capacity(n * 4);
        for w in d.get(1..1 + n * 2)?.chunks_exact(2) {
            t.extend_from_slice(&[w[0], w[1], 0, 0]);
        }
        out.insert(*b"hmtx", t);
    }
    Some(out)
}

/// Puts the `glyf` and `loca` tables together again.
fn outlines(d: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let count = u16_at(d, 4)? as usize;
    let mut at = 36usize;
    let mut streams = [const { Stream { d: &[], at: 0 } }; 5];
    for (i, s) in streams.iter_mut().enumerate() {
        let len = u32_at(d, 8 + i * 4)? as usize;
        s.d = d.get(at..at.checked_add(len)?)?;
        at += len;
    }
    let [contours, points, flags, glyph, parts] = &mut streams;
    let (mut glyf, mut loca): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
    for _ in 0..count {
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        let n = contours.word()?;
        if n == 0 {
            continue;
        }
        glyf.extend_from_slice(&n.to_be_bytes());
        glyf.extend_from_slice(&[0; 8]);
        if n == 0xFFFF {
            let from = parts.at;
            let mut told = false;
            loop {
                let f = parts.word()?;
                told |= f & 0x100 != 0;
                let more = match f {
                    f if f & 8 != 0 => 2,
                    f if f & 0x40 != 0 => 4,
                    f if f & 0x80 != 0 => 8,
                    _ => 0,
                };
                parts.bytes(if f & 1 != 0 { 6 } else { 4 } + more)?;
                if f & 0x20 == 0 {
                    break;
                }
            }
            glyf.extend_from_slice(parts.d.get(from..parts.at)?);
            if told {
                glyph.short()?;
                glyf.extend_from_slice(&[0, 0]);
            }
        } else {
            let mut all = 0;
            for _ in 0..n {
                all += points.short()?;
                glyf.extend_from_slice(&(all.checked_sub(1)? as u16).to_be_bytes());
            }
            glyf.extend_from_slice(&[0, 0]);
            let (mut on, mut xs, mut ys) = (Vec::with_capacity(all), Vec::with_capacity(all * 2), Vec::with_capacity(all * 2));
            for _ in 0..all {
                let f = flags.byte()?;
                on.push(u8::from(f < 128));
                let (x, y) = step(i32::from(f & 127), glyph)?;
                xs.extend_from_slice(&(x as i16).to_be_bytes());
                ys.extend_from_slice(&(y as i16).to_be_bytes());
            }
            glyph.short()?;
            glyf.append(&mut on);
            glyf.append(&mut xs);
            glyf.append(&mut ys);
        }
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
    }
    loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
    Some((glyf, loca))
}

/// How far the next point is.
fn step(f: i32, s: &mut Stream<'_>) -> Option<(i32, i32)> {
    let mut next = || s.byte().map(i32::from);
    let sign = |f: i32, v: i32| if f & 1 == 1 { v } else { -v };
    let a = next()?;
    Some(match f {
        0..=9 => (0, sign(f, ((f & 14) << 7) + a)),
        10..=19 => (sign(f, (((f - 10) & 14) << 7) + a), 0),
        20..=83 => (sign(f, 1 + ((f - 20) & 0x30) + (a >> 4)), sign(f >> 1, 1 + (((f - 20) & 12) << 2) + (a & 15))),
        84..=119 => {
            let k = f - 84;
            (sign(f, 1 + ((k / 12) << 8) + a), sign(f >> 1, 1 + (((k % 12) >> 2) << 8) + next()?))
        }
        120..=123 => {
            let b = next()?;
            (sign(f, (a << 4) + (b >> 4)), sign(f >> 1, ((b & 15) << 8) + next()?))
        }
        _ => {
            let x = (a << 8) + next()?;
            let y = next()? << 8;
            (sign(f, x), sign(f >> 1, y + next()?))
        }
    })
}

/// An empty list of `n` numbers, or none if there are too many to be true.
pub fn zeros(n: usize) -> Option<Vec<f32>> {
    (n <= 1 << 20).then(|| vec![0.0; n])
}
