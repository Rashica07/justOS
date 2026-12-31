//! AIFF and AIFF-C: 8, 16, 24 and 32-bit PCM (big-endian `NONE` and
//! little-endian `sowt`), decoded without floating point.

use crate::{Error, Info, Result, Source, Window};
use alloc::string::String;
use alloc::vec::Vec;

const PIECE: u64 = 4096;

pub struct Aiff {
    data: u64,
    frames: u64,
    channels: usize,
    width: usize,
    little_endian: bool,
    at: u64,
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// Decodes an 80-bit IEEE 754 extended precision positive integer sample rate
/// (used by AIFF `COMM` chunks) using pure integer math (no FPU).
fn decode_f80_rate(b: &[u8]) -> u32 {
    if b.len() < 10 {
        return 0;
    }
    let sign = b[0] & 0x80 != 0;
    let exp = (((b[0] & 0x7F) as i32) << 8) | (b[1] as i32);
    let mant = u64::from_be_bytes([b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9]]);
    if sign || exp == 0 || exp == 0x7FFF || mant == 0 {
        return 0;
    }
    let shift = 63 - (exp - 16383);
    if !(0..64).contains(&shift) {
        return 0;
    }
    let val = mant >> shift;
    u32::try_from(val).unwrap_or(0)
}

impl Aiff {
    pub fn open<S: Source>(src: &mut Window<S>, start: u64, aifc: bool, info: &mut Info) -> Result<Aiff> {
        let mut at = start + 12;
        let mut comm: Option<(usize, u32, usize, u32, bool)> = None;
        let mut ssnd: Option<(u64, u64)> = None;
        let mut head = [0u8; 8];

        while src.read(at, &mut head) == 8 {
            let len = be32(&head[4..]) as u64;
            let body = at + 8;
            match &head[..4] {
                b"COMM" => {
                    let want = if aifc { 22 } else { 18 };
                    let mut c = [0u8; 22];
                    if src.read(body, &mut c[..(len as usize).min(22)]) < want {
                        return Err(Error::Damaged);
                    }
                    let channels = be16(&c[0..2]) as usize;
                    let sample_frames = be32(&c[2..6]);
                    let bits = be16(&c[6..8]) as usize;
                    let rate = decode_f80_rate(&c[8..18]);
                    let little_endian = if aifc {
                        match &c[18..22] {
                            b"NONE" | b"twos" => false,
                            b"sowt" => true,
                            _ => return Err(Error::Unsupported),
                        }
                    } else {
                        false
                    };
                    comm = Some((channels, sample_frames, bits, rate, little_endian));
                }
                b"SSND" if len >= 8 => {
                    let mut sh = [0u8; 8];
                    if src.read(body, &mut sh) < 8 {
                        return Err(Error::Damaged);
                    }
                    let offset = be32(&sh[0..4]) as u64;
                    let pcm_start = body.saturating_add(8).saturating_add(offset);
                    let pcm_len = len.saturating_sub(8).saturating_sub(offset).min(src.size().saturating_sub(pcm_start));
                    ssnd = ssnd.or(Some((pcm_start, pcm_len)));
                }
                b"NAME" if info.tags.title.is_none() && len > 0 && len < 512 => {
                    if let Some(raw) = src.take(body, len as usize) {
                        let s = String::from_utf8_lossy(&raw).trim_matches(['\0', ' ']).into();
                        info.tags.title = Some(s);
                    }
                }
                b"AUTH" if info.tags.artist.is_none() && len > 0 && len < 512 => {
                    if let Some(raw) = src.take(body, len as usize) {
                        let s = String::from_utf8_lossy(&raw).trim_matches(['\0', ' ']).into();
                        info.tags.artist = Some(s);
                    }
                }
                _ => {}
            }
            let next = body.checked_add(len).and_then(|v| v.checked_add(len & 1));
            let Some(next) = next else { break };
            if next <= at {
                break;
            }
            at = next;
        }

        let (Some((channels, declared_frames, bits, rate, little_endian)), Some((data, len))) = (comm, ssnd) else {
            return Err(Error::Damaged);
        };
        if !matches!(bits, 8 | 16 | 24 | 32) || channels == 0 || channels > 32 || !(1000..=384_000).contains(&rate) {
            return Err(Error::Unsupported);
        }
        let width = bits / 8;
        let max_frames = len / (channels * width) as u64;
        let frames = if declared_frames > 0 { u64::from(declared_frames).min(max_frames) } else { max_frames };
        (info.rate, info.channels, info.frames) = (rate, channels as u32, frames);
        Ok(Aiff { data, frames, channels, width, little_endian, at: 0 })
    }

    pub fn next<S: Source>(&mut self, src: &mut Window<S>, out: &mut Vec<[i16; 2]>) -> bool {
        let n = PIECE.min(self.frames - self.at);
        if n == 0 {
            return false;
        }
        let frame = self.channels * self.width;
        let Some(b) = src.take(self.data + self.at * frame as u64, n as usize * frame) else {
            self.at = self.frames;
            return false;
        };
        for f in b.chunks_exact(frame) {
            let mut s = f.chunks_exact(self.width).map(|s| match (self.width, self.little_endian) {
                // AIFF 8-bit PCM is signed two's complement.
                (1, _) => (s[0] as i8 as i16) << 8,
                (2, false) => i16::from_be_bytes([s[0], s[1]]),
                (2, true) => i16::from_le_bytes([s[0], s[1]]),
                (3, false) => i16::from_be_bytes([s[0], s[1]]),
                (3, true) => i16::from_le_bytes([s[1], s[2]]),
                (_, false) => i16::from_be_bytes([s[0], s[1]]),
                (_, true) => i16::from_le_bytes([s[2], s[3]]),
            });
            let l = s.next().unwrap_or(0);
            out.push([l, s.next().unwrap_or(l)]);
        }
        self.at += n;
        true
    }

    pub fn seek(&mut self, frame: u64) {
        self.at = frame.min(self.frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Decoder;
    use alloc::vec;

    /// Encodes a common integer sample rate into 80-bit IEEE 754 extended format.
    fn encode_f80(rate: u32) -> [u8; 10] {
        let lead = rate.leading_zeros();
        let exp = (16383 + (31 - lead)) as u16;
        let mant = (u64::from(rate)) << (lead + 32);
        let mut out = [0u8; 10];
        out[0..2].copy_from_slice(&exp.to_be_bytes());
        out[2..10].copy_from_slice(&mant.to_be_bytes());
        out
    }

    fn make_aiff(aifc: bool, comp: &[u8; 4], channels: u16, bits: u16, rate: u32, pcm: &[u8]) -> Vec<u8> {
        let frames = (pcm.len() / (channels as usize * (bits as usize / 8))) as u32;
        let mut b = Vec::new();
        b.extend_from_slice(b"FORM\0\0\0\0");
        b.extend_from_slice(if aifc { b"AIFC" } else { b"AIFF" });

        let comm_len: u32 = if aifc { 22 } else { 18 };
        b.extend_from_slice(b"COMM");
        b.extend_from_slice(&comm_len.to_be_bytes());
        b.extend_from_slice(&channels.to_be_bytes());
        b.extend_from_slice(&frames.to_be_bytes());
        b.extend_from_slice(&bits.to_be_bytes());
        b.extend_from_slice(&encode_f80(rate));
        if aifc {
            b.extend_from_slice(comp);
        }

        b.extend_from_slice(b"NAME");
        b.extend_from_slice(&4u32.to_be_bytes());
        b.extend_from_slice(b"Test");

        b.extend_from_slice(b"SSND");
        b.extend_from_slice(&((8 + pcm.len()) as u32).to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(pcm);
        if pcm.len() % 2 == 1 {
            b.push(0);
        }
        let total = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&total.to_be_bytes());
        b
    }

    #[test]
    fn f80_sample_rates() {
        for r in [8000u32, 22050, 44100, 48000, 96000, 192000] {
            assert_eq!(decode_f80_rate(&encode_f80(r)), r);
        }
    }

    #[test]
    fn decodes_aiff_and_aifc_sowt_and_seeks() {
        // 16-bit stereo big-endian AIFF at 44100 Hz
        let pcm: Vec<u8> = [100i16, -200, 300, -400].iter().flat_map(|s| s.to_be_bytes()).collect();
        let file = make_aiff(false, b"NONE", 2, 16, 44100, &pcm);
        let mut d = Decoder::open(&file[..]).expect("opens AIFF");
        assert_eq!((d.info().rate, d.info().channels, d.info().frames), (44100, 2, 2));
        assert_eq!(d.info().tags.title.as_deref(), Some("Test"));
        let mut out = vec![];
        while d.next(&mut out) {}
        assert_eq!(out, [[100, -200], [300, -400]]);

        d.seek(1);
        out.clear();
        assert!(d.next(&mut out));
        assert_eq!(out, [[300, -400]]);

        // Little-endian AIFF-C (`sowt`) 16-bit mono at 48000 Hz
        let le_pcm: Vec<u8> = [1234i16, -5678].iter().flat_map(|s| s.to_le_bytes()).collect();
        let file_c = make_aiff(true, b"sowt", 1, 16, 48000, &le_pcm);
        let mut dc = Decoder::open(&file_c[..]).expect("opens AIFC sowt");
        assert_eq!(dc.info().rate, 48000);
        out.clear();
        while dc.next(&mut out) {}
        assert_eq!(out, [[1234, 1234], [-5678, -5678]]);
    }
}
