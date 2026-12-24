//! mSBC, the wideband speech of headsets (HFP 1.6 and later): SBC with fixed
//! parameters (16 kHz, mono, 15 blocks, 8 subbands, loudness, bitpool 26),
//! the sync word 0xAD and two zero bytes where SBC describes itself. A frame
//! has 57 bytes and 120 samples (7.5 ms). On the air each one follows an H2
//! header of two bytes, with a sequence number, and one byte of padding
//! follows: 60 bytes.
//!
//! The parameters and the sync word are those of FFmpeg's `sbc.h` and
//! `sbcenc.c` (LGPL-2.1-or-later), the H2 header that of BlueALSA's `h2.h`
//! (MIT); the decoder follows section 12.6 of A2DP's appendix B. The
//! concealment of lost frames is our own, simple one.

use crate::{allocate, crc8, Config, Encoder, Mode, COS, PROTO, SUBBANDS};
use alloc::vec::Vec;

pub const SYNCWORD: u8 = 0xAD;
pub const RATE: u32 = 16_000;
pub const CONFIG: Config = Config { rate: RATE, mode: Mode::Mono, blocks: 15, snr: false, bitpool: 26 };
/// Samples in a frame.
pub const SAMPLES: usize = 120;
/// Bytes of a frame.
pub const FRAME: usize = 57;
/// Bytes of a frame with its H2 header and padding.
pub const PACKET: usize = 60;

/// The H2 header of sequence number `seq` (its two lowest bits): 0x801 in the
/// low 12 bits, then each bit of the number twice.
pub fn h2_header(seq: u8) -> [u8; 2] {
    let twice = |bit: u8| (seq >> bit & 1) * 3;
    (0x801u16 | (twice(0) as u16) << 12 | (twice(1) as u16) << 14).to_le_bytes()
}

/// The sequence number of an H2 header, if it is one.
pub fn h2_sequence(h: [u8; 2]) -> Option<u8> {
    let v = u16::from_le_bytes(h);
    let (a, b) = (v >> 12 & 3, v >> 14);
    let whole = |x| x == 0 || x == 3;
    (v & 0xFFF == 0x801 && whole(a) && whole(b)).then_some((a & 1 | (b & 1) << 1) as u8)
}

/// What goes to the headset: samples in, 60-byte packets out.
pub struct Sender {
    encoder: Encoder,
    seq: u8,
}

impl Default for Sender {
    fn default() -> Sender {
        Sender { encoder: Encoder::msbc(), seq: 0 }
    }
}

impl Sender {
    /// Appends the packet of [`SAMPLES`] samples (fewer are followed by
    /// silence).
    pub fn packet(&mut self, pcm: &[i16], out: &mut Vec<u8>) {
        out.extend_from_slice(&h2_header(self.seq));
        self.seq = (self.seq + 1) % 4;
        self.encoder.encode(&pcm[..pcm.len().min(SAMPLES)], out);
        out.push(0);
    }
}

/// The decoder of one channel, in fixed point.
pub struct Decoder {
    /// The matrixing's last ten outputs, newest first, 10 fraction bits.
    v: [i32; 160],
}

impl Default for Decoder {
    fn default() -> Decoder {
        Decoder { v: [0; 160] }
    }
}

impl Decoder {
    /// Decodes a frame; `None` if its header or CRC is wrong.
    pub fn frame(&mut self, f: &[u8]) -> Option<[i16; SAMPLES]> {
        if f.len() < FRAME || f[0] != SYNCWORD || f[1] != 0 || f[2] != 0 {
            return None;
        }
        // The CRC covers the two bytes after the sync word and the scale
        // factors.
        if crc8(&[f[1], f[2], f[4], f[5], f[6], f[7]], 48) != f[3] {
            return None;
        }
        let mut sf = [[0u8; SUBBANDS]; 2];
        for (sb, v) in sf[0].iter_mut().enumerate() {
            *v = f[4 + sb / 2] >> (4 - 4 * (sb % 2)) & 15;
        }
        let mut bits = [[0u8; SUBBANDS]; 2];
        allocate(&CONFIG, &sf, &mut bits);
        let mut pos = 64usize;
        let mut out = [0i16; SAMPLES];
        for block in out.as_chunks_mut::<SUBBANDS>().0 {
            // Subband samples with 15 fraction bits.
            let mut s = [0i64; SUBBANDS];
            for (sb, s) in s.iter_mut().enumerate() {
                let n = bits[0][sb] as usize;
                if n == 0 {
                    continue;
                }
                let mut q = 0i64;
                for _ in 0..n {
                    q = q << 1 | (f[pos / 8] >> (7 - pos % 8) & 1) as i64;
                    pos += 1;
                }
                let one = 1i64 << (sf[0][sb] as u32 + 16);
                *s = (q * 2 + 1) * one / ((1i64 << n) - 1) - one;
            }
            self.synthesise(&s, block);
        }
        Some(out)
    }

    /// The synthesis filter (section 12.6.4) on eight subband samples.
    fn synthesise(&mut self, s: &[i64; SUBBANDS], out: &mut [i16]) {
        self.v.copy_within(0..144, 16);
        for (k, v) in self.v.iter_mut().enumerate().take(16) {
            // cos((i + 0.5)(k + 4)π/8), from the analysis matrix, whose
            // columns repeat every 16 with the sign turned.
            let acc: i64 = (0..SUBBANDS).map(|i| s[i] * if k < 8 { COS[i][k + 8] as i64 } else { -COS[i][k - 8] as i64 }).sum();
            // 15 and 15 fraction bits to 10.
            *v = (acc >> 20) as i32;
        }
        for (j, x) in out.iter_mut().enumerate() {
            let mut acc = 0i64;
            for i in 0..10 {
                let v = self.v[(i / 2) * 32 + (i % 2) * 24 + j];
                acc += v as i64 * PROTO[j + 8 * i] as i64;
            }
            // The window is -8 times the prototype; 10 and 31 fraction bits.
            let y = (-acc + (1 << 37)) >> 38;
            *x = y.clamp(i16::MIN as i64, i16::MAX as i64) as i16;
        }
    }
}

/// Frames after which a concealment has faded to silence.
const FADE: u32 = 4;
/// Samples over which the sound comes back after a loss.
const JOIN: usize = 16;

/// Conceals lost frames: the last good one again, ever quieter, then
/// silence; what follows is faded in from there.
struct Concealment {
    last: [i16; SAMPLES],
    lost: u32,
}

impl Concealment {
    /// The level (out of 1024) at sample `i` of the `n`th lost frame.
    fn level(n: u32, i: usize) -> i32 {
        let at = (n as usize * SAMPLES + i).min(FADE as usize * SAMPLES);
        1024 - (at * 1024 / (FADE as usize * SAMPLES)) as i32
    }

    fn missing(&mut self, out: &mut Vec<i16>) {
        let n = self.lost;
        out.extend(self.last.iter().enumerate().map(|(i, &x)| (x as i32 * Self::level(n, i) / 1024) as i16));
        self.lost = (n + 1).min(FADE);
    }

    fn good(&mut self, mut frame: [i16; SAMPLES], out: &mut Vec<i16>) {
        self.last = frame;
        if self.lost > 0 {
            let level = Self::level(self.lost, 0);
            for (i, x) in frame.iter_mut().enumerate().take(JOIN) {
                let old = self.last[i] as i32 * level / 1024;
                *x = ((old * (JOIN - i) as i32 + *x as i32 * i as i32) / JOIN as i32) as i16;
            }
            self.lost = 0;
        }
        out.extend_from_slice(&frame);
    }
}

/// What comes from the headset: bytes as the controller cuts them in, samples
/// out, the lost frames concealed.
pub struct Receiver {
    buf: Vec<u8>,
    decoder: Decoder,
    /// The sequence number the next packet should have.
    next: Option<u8>,
    plc: Concealment,
    /// Frames that were lost or broken.
    pub lost: u32,
}

impl Default for Receiver {
    fn default() -> Receiver {
        Receiver {
            buf: Vec::new(),
            decoder: Decoder::default(),
            next: None,
            plc: Concealment { last: [0; SAMPLES], lost: 0 },
            lost: 0,
        }
    }
}

impl Receiver {
    pub fn push(&mut self, data: &[u8], out: &mut Vec<i16>) {
        self.buf.extend_from_slice(data);
        let mut at = 0;
        while self.buf.len() - at >= 2 + FRAME {
            let p = &self.buf[at..at + 2 + FRAME];
            let seq = h2_sequence([p[0], p[1]]).filter(|_| p[2..5] == [SYNCWORD, 0, 0]);
            let Some(seq) = seq else {
                at += 1;
                continue;
            };
            // Up to three missing frames show in the number.
            let gap = self.next.map_or(0, |n| (seq + 4 - n) % 4);
            for _ in 0..gap {
                self.plc.missing(out);
            }
            self.lost += gap as u32;
            self.next = Some((seq + 1) % 4);
            match self.decoder.frame(&p[2..]) {
                Some(frame) => self.plc.good(frame, out),
                None => {
                    self.plc.missing(out);
                    self.lost += 1;
                }
            }
            at += 2 + FRAME;
        }
        self.buf.drain(..at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    fn tone(f: f64, amp: f64, n: usize) -> Vec<i16> {
        (0..n).map(|i| (amp * (2.0 * core::f64::consts::PI * f * i as f64 / RATE as f64).sin()).round() as i16).collect()
    }

    fn packets(pcm: &[i16]) -> Vec<u8> {
        let mut s = Sender::default();
        let mut out = Vec::new();
        for c in pcm.chunks(SAMPLES) {
            s.packet(c, &mut out);
        }
        out
    }

    /// Signal to noise ratio at the best delay.
    fn snr(want: &[i16], got: &[i16]) -> (f64, usize) {
        let mut best = (f64::MIN, 0);
        for delay in 0..100 {
            let (mut sig, mut err) = (0.0, 0.0);
            for i in 500..want.len().min(got.len()) - 300 {
                let (w, g) = (want[i] as f64, got[i + delay] as f64);
                sig += w * w;
                err += (w - g) * (w - g);
            }
            let db = 10.0 * (sig / err.max(1e-9)).log10();
            if db > best.0 {
                best = (db, delay);
            }
        }
        best
    }

    #[test]
    fn the_parameters_of_the_specification() {
        assert_eq!((CONFIG.frame_len(), CONFIG.samples(), PACKET), (FRAME, SAMPLES, 2 + FRAME + 1));
        // 57 bytes each 7.5 ms.
        assert_eq!(CONFIG.bitrate(), 60_800);
        // H2: 0x801, then the sequence number with its bits doubled.
        assert_eq!([0, 1, 2, 3].map(h2_header), [[0x01, 0x08], [0x01, 0x38], [0x01, 0xC8], [0x01, 0xF8]]);
        assert_eq!([0, 1, 2, 3].map(|n| h2_sequence(h2_header(n))), [Some(0), Some(1), Some(2), Some(3)]);
        assert_eq!(h2_sequence([0x01, 0x18]), None);
        assert_eq!(h2_sequence([0x02, 0x08]), None);
    }

    #[test]
    fn silence() {
        let p = packets(&[0; SAMPLES * 2]);
        assert_eq!(p.len(), 2 * PACKET);
        assert_eq!(&p[..5], &[0x01, 0x08, 0xAD, 0x00, 0x00]);
        assert_eq!(&p[60..62], &[0x01, 0x38]);
        assert!(p[6..10].iter().all(|&b| b == 0) && p[59] == 0);
        assert_eq!(Decoder::default().frame(&p[2..59]).unwrap(), [0; SAMPLES]);
    }

    #[test]
    fn speech_comes_back() {
        for f in [300.0, 1000.0, 3400.0, 6000.0] {
            let pcm = tone(f, 12000.0, SAMPLES * 100);
            let mut got = Vec::new();
            Receiver::default().push(&packets(&pcm), &mut got);
            assert_eq!(got.len(), pcm.len());
            let (db, delay) = snr(&pcm, &got);
            std::println!("{f} Hz: {db:.1} dB at delay {delay}");
            assert!(db > 20.0, "{f} Hz: {db} dB");
        }
    }

    #[test]
    fn cut_as_it_likes_and_resynchronised() {
        let pcm = tone(440.0, 8000.0, SAMPLES * 20);
        let mut bytes = vec![0x55, 0x01, 0x08, 0xAD];
        bytes.extend(packets(&pcm));
        let mut r = Receiver::default();
        let mut got = Vec::new();
        for c in bytes.chunks(24) {
            r.push(c, &mut got);
        }
        assert_eq!((got.len(), r.lost), (pcm.len(), 0));
        assert!(snr(&pcm, &got).0 > 20.0);
    }

    #[test]
    fn lost_and_broken_frames_are_concealed() {
        let pcm = tone(440.0, 8000.0, SAMPLES * 20);
        let mut p = packets(&pcm);
        // A broken CRC in the ninth, the fifth and sixth gone.
        p[8 * PACKET + 5] ^= 0xFF;
        p.drain(4 * PACKET..6 * PACKET);
        let mut r = Receiver::default();
        let mut got = Vec::new();
        r.push(&p, &mut got);
        assert_eq!((got.len(), r.lost), (pcm.len(), 3));
        // Concealed, not silent, and fading.
        let peak = |a: usize| got[a * SAMPLES..(a + 1) * SAMPLES].iter().map(|x| x.unsigned_abs()).max().unwrap();
        assert!(peak(4) > 3000 && peak(5) < peak(4), "{} {}", peak(4), peak(5));
    }

    #[test]
    fn a_long_loss_goes_silent() {
        let mut c = Concealment { last: [1000; SAMPLES], lost: 0 };
        let mut out = Vec::new();
        for _ in 0..6 {
            c.missing(&mut out);
        }
        assert_eq!((out[0], out[2 * SAMPLES], out[4 * SAMPLES], out[6 * SAMPLES - 1]), (1000, 500, 0, 0));
    }

    /// With SBC_DUMP=dir, writes a tone as mSBC frames (for another decoder)
    /// and decodes `dir/other.msbc` (another encoder's frames), if there.
    #[test]
    fn dump() {
        let Ok(dir) = std::env::var("SBC_DUMP") else { return };
        let pcm = tone(1000.0, 12000.0, SAMPLES * 200);
        let frames: Vec<u8> = packets(&pcm).chunks(PACKET).flat_map(|p| p[2..2 + FRAME].to_vec()).collect();
        std::fs::write(std::format!("{dir}/ours.msbc"), frames).unwrap();
        std::fs::write(std::format!("{dir}/tone16.raw"), pcm.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        if let Ok(other) = std::fs::read(std::format!("{dir}/other.msbc")) {
            let mut d = Decoder::default();
            let out: Vec<u8> = other.chunks(FRAME).flat_map(|f| d.frame(f).expect("frame")).flat_map(|s| s.to_le_bytes()).collect();
            std::fs::write(std::format!("{dir}/other.raw"), out).unwrap();
        }
    }
}
