//! Sun/NeXT `.au` / `.snd` streaming audio decoder (zero floating point):
//! supports μ-law, A-law, and 8/16/24/32-bit big-endian signed linear PCM.

use crate::{Error, Info, Result, Source, Window};
use alloc::vec::Vec;

const HEADER_LEN: u64 = 24;
const PIECE: u64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    MuLaw,
    Pcm8,
    Pcm16,
    Pcm24,
    Pcm32,
    ALaw,
}

impl Encoding {
    fn sample_bytes(self) -> usize {
        match self {
            Encoding::MuLaw | Encoding::ALaw | Encoding::Pcm8 => 1,
            Encoding::Pcm16 => 2,
            Encoding::Pcm24 => 3,
            Encoding::Pcm32 => 4,
        }
    }
}

pub struct Au {
    data: u64,
    frames: u64,
    channels: usize,
    enc: Encoding,
    at: u64,
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// Decodes one ITU-T G.711 μ-law byte to a signed 16-bit PCM sample.
fn mulaw_to_i16(u: u8) -> i16 {
    let u = !u;
    let sign = (u & 0x80) != 0;
    let exponent = ((u >> 4) & 0x07) as u32;
    let mantissa = (u & 0x0F) as i32;
    let sample = (((mantissa << 3) + 0x84) << exponent) - 0x84;
    if sign { -sample as i16 } else { sample as i16 }
}

/// Decodes one ITU-T G.711 A-law byte to a signed 16-bit PCM sample.
fn alaw_to_i16(a: u8) -> i16 {
    let a = a ^ 0x55;
    let sign = (a & 0x80) != 0;
    let exponent = (a >> 4) & 0x07;
    let mantissa = (a & 0x0F) as i32;
    let sample = match exponent {
        0 => (mantissa << 4) + 8,
        e => ((mantissa << 4) + 0x108) << (e - 1),
    };
    if sign { -sample as i16 } else { sample as i16 }
}

impl Au {
    pub fn open<S: Source>(src: &mut Window<S>, start: u64, info: &mut Info) -> Result<Au> {
        let mut hdr = [0u8; HEADER_LEN as usize];
        if src.read(start, &mut hdr) != HEADER_LEN as usize {
            return Err(Error::Damaged);
        }
        if &hdr[0..4] != b".snd" {
            return Err(Error::Unknown);
        }
        let data_offset = be32(&hdr[4..8]) as u64;
        let data_size = be32(&hdr[8..12]);
        let encoding = be32(&hdr[12..16]);
        let rate = be32(&hdr[16..20]);
        let channels = be32(&hdr[20..24]) as usize;

        if data_offset < HEADER_LEN || rate == 0 || channels == 0 {
            return Err(Error::Damaged);
        }
        let enc = match encoding {
            1 => Encoding::MuLaw,
            2 => Encoding::Pcm8,
            3 => Encoding::Pcm16,
            4 => Encoding::Pcm24,
            5 => Encoding::Pcm32,
            27 => Encoding::ALaw,
            _ => return Err(Error::Unsupported),
        };
        let data_pos = start.checked_add(data_offset).ok_or(Error::Damaged)?;
        let avail = src.size.saturating_sub(data_pos);
        let bytes = if data_size == u32::MAX { avail } else { (data_size as u64).min(avail) };
        let frame_bytes = (channels as u64).checked_mul(enc.sample_bytes() as u64).ok_or(Error::Damaged)?;
        let frames = bytes / frame_bytes;

        info.rate = rate;
        info.channels = channels as u32;
        info.frames = frames;
        Ok(Au { data: data_pos, frames, channels, enc, at: 0 })
    }

    pub fn seek(&mut self, frame: u64) {
        self.at = frame.min(self.frames);
    }

    fn decode_sample(&self, b: &[u8]) -> i16 {
        match self.enc {
            Encoding::MuLaw => mulaw_to_i16(b[0]),
            Encoding::ALaw => alaw_to_i16(b[0]),
            Encoding::Pcm8 => (b[0] as i8 as i16) << 8,
            Encoding::Pcm16 => i16::from_be_bytes([b[0], b[1]]),
            Encoding::Pcm24 => i16::from_be_bytes([b[0], b[1]]),
            Encoding::Pcm32 => i16::from_be_bytes([b[0], b[1]]),
        }
    }

    pub fn next<S: Source>(&mut self, src: &mut Window<S>, out: &mut Vec<[i16; 2]>) -> bool {
        if self.at >= self.frames {
            return false;
        }
        let width = self.enc.sample_bytes();
        let frame_bytes = self.channels * width;
        let max_frames = (PIECE as usize / frame_bytes).max(1) as u64;
        let take = (self.frames - self.at).min(max_frames) as usize;
        let nbytes = take * frame_bytes;
        let mut buf = alloc::vec![0u8; nbytes];
        let got = src.read(self.data + self.at * frame_bytes as u64, &mut buf);
        let got_frames = got / frame_bytes;
        if got_frames == 0 {
            self.at = self.frames;
            return false;
        }
        out.reserve(got_frames);
        for f in 0..got_frames {
            let base = f * frame_bytes;
            let l = self.decode_sample(&buf[base..base + width]);
            let r = if self.channels >= 2 { self.decode_sample(&buf[base + width..base + 2 * width]) } else { l };
            out.push([l, r]);
        }
        self.at += got_frames as u64;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Decoder;

    fn make_au(encoding: u32, rate: u32, channels: u32, payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(24 + payload.len());
        v.extend_from_slice(b".snd");
        v.extend_from_slice(&24u32.to_be_bytes());
        v.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        v.extend_from_slice(&encoding.to_be_bytes());
        v.extend_from_slice(&rate.to_be_bytes());
        v.extend_from_slice(&channels.to_be_bytes());
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn decode_16bit_stereo_and_seek() {
        let mut pcm = Vec::new();
        for (l, r) in [(100i16, -200i16), (3000, -4000), (12345, -12345)] {
            pcm.extend_from_slice(&l.to_be_bytes());
            pcm.extend_from_slice(&r.to_be_bytes());
        }
        let data = make_au(3, 44100, 2, &pcm);
        let mut d = Decoder::open(&data[..]).expect("opens");
        assert_eq!((d.info().rate, d.info().channels, d.info().frames), (44100, 2, 3));
        let mut out = Vec::new();
        while d.next(&mut out) {}
        assert_eq!(out, alloc::vec![[100, -200], [3000, -4000], [12345, -12345]]);

        d.seek(2);
        out.clear();
        while d.next(&mut out) {}
        assert_eq!(out, alloc::vec![[12345, -12345]]);
    }

    #[test]
    fn decode_mulaw_and_alaw_mono() {
        let mu = make_au(1, 8000, 1, &[0xFF, 0x7F]);
        let mut d = Decoder::open(&mu[..]).expect("opens mulaw");
        let mut out = Vec::new();
        while d.next(&mut out) {}
        assert_eq!(out.len(), 2);
        assert_eq!(out[0][0], out[0][1]);

        let al = make_au(27, 8000, 1, &[0xD5, 0x55]);
        let mut d2 = Decoder::open(&al[..]).expect("opens alaw");
        out.clear();
        while d2.next(&mut out) {}
        assert_eq!(out.len(), 2);
        assert_eq!(out[0][0], out[0][1]);
    }

    #[test]
    fn rejects_unsupported_encoding() {
        let bad = make_au(6, 48000, 2, &[0; 8]); // float32 unsupported
        assert_eq!(Decoder::open(&bad[..]).err(), Some(Error::Unsupported));
    }
}
