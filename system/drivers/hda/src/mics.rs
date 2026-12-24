//! The digital microphones behind Intel's audio processor: the messages
//! that make its firmware ([`crate::sof`]) carry their sound to memory, and
//! that sound made fit for listening.
//!
//! The chain is the shortest there is: microphones, a buffer, memory, all
//! in 32 bits. The volume and the filter that SOF's own chains put in the
//! middle are [`Voice`] here. The messages follow the headers of the SOF
//! project (`GPL-2.0-only OR BSD-3-Clause`, used under the latter), the
//! microphones' timings its files for PCs with HD Audio.

use alloc::vec;
use alloc::vec::Vec;

pub const RATE: u32 = 48_000;
/// Two channels of 32 bits.
pub const FRAME: usize = 8;
/// The same as an HD Audio stream's format: 48 kHz, 32 bits, two channels.
pub const STREAM_FORMAT: u16 = 0x0041;

const COMP_NEW: u32 = 0x3001_0000;
const COMP_CONNECT: u32 = 0x3003_0000;
const PIPE_NEW: u32 = 0x3010_0000;
const PIPE_COMPLETE: u32 = 0x3013_0000;
const BUFFER_NEW: u32 = 0x3020_0000;
const PCM_PARAMS: u32 = 0x6001_0000;
const PCM_FREE: u32 = 0x6003_0000;
const TRIGGER_START: u32 = 0x6004_0000;
const TRIGGER_STOP: u32 = 0x6005_0000;
const DAI_CONFIG: u32 = 0x8001_0000;

const TYPE_HOST: u32 = 1;
const TYPE_DAI: u32 = 2;
const TYPE_BUFFER: u32 = 12;
const CAPTURE: u32 = 1;
const S32: u32 = 2;
const DAI_DMIC: u32 = 2;
const FORMAT_PDM: u32 = 6;
/// The sound is about to be asked for.
const HW_PARAMS: u32 = 1 << 24;

/// The names given to the pieces of the chain.
const PIPELINE: u32 = 1;
const HOST: u32 = 0;
const BUFFER: u32 = 1;
const MICROPHONES: u32 = 2;
const SCHEDULER: u32 = 3;

/// The firmware moves a millisecond of sound at a time, and the buffer
/// holds two.
const PERIOD_US: u32 = 1000;
const BUFFER_BYTES: u32 = 2 * RATE / 1000 * FRAME as u32;
/// Memory for a component, that DMA reaches and is fast.
const BUFFER_CAPS: u32 = 0x71;

/// The messages that build the chain, in order.
pub fn build() -> Vec<Vec<u32>> {
    vec![
        // Periods towards memory, periods from the microphones.
        component(HOST, TYPE_HOST, (0, 2), &[CAPTURE, 0, 0]),
        message(BUFFER_NEW, &[BUFFER, TYPE_BUFFER, PIPELINE, 0, 0, BUFFER_BYTES, BUFFER_CAPS, 0, 0]),
        component(MICROPHONES, TYPE_DAI, (2, 0), &[CAPTURE, 0, DAI_DMIC, 0]),
        microphones(),
        message(PIPE_NEW, &[SCHEDULER, PIPELINE, MICROPHONES, 0, PERIOD_US, 0, 5000, 0, 0, 1]),
        message(COMP_CONNECT, &[MICROPHONES, BUFFER]),
        message(COMP_CONNECT, &[BUFFER, HOST]),
        message(PIPE_COMPLETE, &[SCHEDULER]),
    ]
}

/// The sound is to go to the HD Audio stream `tag`, whose buffer is of
/// `bytes` bytes in periods of `period`.
pub fn params(tag: u8, bytes: usize, period: usize) -> Vec<u32> {
    let mut m = message(PCM_PARAMS, &[0; 25]);
    m[2] = HOST;
    m[6] = 84; // the parameters' own size
    m[9] = bytes.div_ceil(4096) as u32;
    m[10] = bytes as u32;
    m[14] = CAPTURE;
    m[15] = S32;
    m[17] = RATE;
    m[18] = 2 << 16 | tag as u32;
    m[19] = 4 << 16 | 4;
    m[20] = period as u32;
    m[21] = 1; // where it is, the stream's registers tell
    m
}

pub fn start() -> Vec<u32> {
    message(TRIGGER_START, &[HOST])
}

pub fn stop() -> Vec<u32> {
    message(TRIGGER_STOP, &[HOST])
}

/// After [`stop`]: before the next [`params`].
pub fn free() -> Vec<u32> {
    message(PCM_FREE, &[HOST])
}

fn message(command: u32, body: &[u32]) -> Vec<u32> {
    let mut m = vec![(body.len() as u32 + 2) * 4, command];
    m.extend_from_slice(body);
    m
}

fn component(id: u32, kind: u32, (sink, source): (u32, u32), rest: &[u32]) -> Vec<u32> {
    // The configuration starts with its size.
    let mut body = vec![id, kind, PIPELINE, 0, 0, 36, 0, sink, source, 0, S32, 0, 0, 0];
    body.extend_from_slice(rest);
    message(COMP_NEW, &body)
}

/// How to listen to the first pair of microphones.
fn microphones() -> Vec<u32> {
    let mut m = message(DAI_CONFIG, &[0; 52]);
    m[2] = DAI_DMIC;
    m[4] = HW_PARAMS | FORMAT_PDM;
    m[13] = 164; // the size from here on
    m[14] = 1;
    (m[15], m[16]) = (2_400_000, 4_800_000); // their clock, in Hz
    m[17] = RATE;
    m[19] = 32;
    m[20] = 60 << 16 | 40; // the clock's duty, in percent
    m[21] = 1; // pairs
    m[24] = 200; // milliseconds to full volume
    m[31] = 1 << 16; // both microphones of pair 0
    m[32] = 1;
    m
}

/// Bare microphones are quiet and off centre: this takes away what is
/// slower than about 30 Hz, and makes the rest ten times (20 dB) stronger.
#[derive(Default)]
pub struct Voice {
    /// Each channel's centre, 256 times finer.
    centre: [i64; 2],
}

impl Voice {
    /// From the 32-bit frames in `from` to the 16-bit ones in `to`, as many
    /// as fit both. Returns how many.
    pub fn convert(&mut self, from: &[u8], to: &mut [i16]) -> usize {
        let frames = from.as_chunks::<FRAME>().0.iter().zip(to.as_chunks_mut::<2>().0);
        frames
            .map(|(from, to)| {
                for ((from, to), centre) in from.as_chunks().0.iter().zip(to).zip(&mut self.centre) {
                    let sample = i32::from_le_bytes(*from) as i64;
                    let sound = sample - (*centre >> 8);
                    *centre += sound;
                    *to = ((sound * 10) >> 16).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
                }
            })
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words that are not zero, as a C compiler lays out the same
    /// message with the project's headers.
    fn words(m: &[u32]) -> Vec<(usize, u32)> {
        m.iter().copied().enumerate().filter(|w| w.1 != 0).collect()
    }

    #[test]
    fn messages_match_the_headers() {
        let sizes: Vec<u32> = build().iter().map(|m| m[0]).collect();
        assert_eq!(sizes, [76, 44, 80, 216, 48, 16, 16, 12]);
        for m in build().iter().chain(&[params(2, 65536, 8192), start(), stop(), free()]) {
            assert_eq!(m[0] as usize, m.len() * 4);
        }
        let expected = [
            (0, 0xd8), (1, 0x80010000), (2, 2), (4, 0x1000006), (13, 0xa4), (14, 1), (15, 0x249f00), (16, 0x493e00), (17, 0xbb80),
            (19, 0x20), (20, 0x3c0028), (21, 1), (24, 0xc8), (31, 0x10000), (32, 1),
        ];
        assert_eq!(words(&microphones()), expected);
        let expected = [
            (0, 0x6c), (1, 0x60010000), (6, 0x54), (9, 0x10), (10, 0x10000), (14, 1), (15, 2), (17, 0xbb80), (18, 0x20002),
            (19, 0x40004), (20, 0x2000), (21, 1),
        ];
        assert_eq!(words(&params(2, 65536, 8192)), expected);
        assert_eq!(words(&build()[4][5..]), [(1, 1000), (3, 5000), (6, 1)]);
    }

    #[test]
    fn voice_is_centred_and_louder() {
        let mut voice = Voice::default();
        let frame = |left: i32, right: i32| [left.to_le_bytes(), right.to_le_bytes()].concat();
        // A constant is no sound.
        let mut out = [1i16; 2];
        for _ in 0..5000 {
            assert_eq!(voice.convert(&frame(1 << 24, -(1 << 24)), &mut out), 1);
        }
        assert!(out.iter().all(|s| s.abs() <= 1), "{out:?}");
        // A step of 100 becomes 1000 on its own channel; a huge one stops
        // at the limits.
        voice.convert(&frame((1 << 24) + (100 << 16), -(1 << 24)), &mut out);
        assert!((998..=1001).contains(&out[0]) && out[1].abs() <= 1, "{out:?}");
        voice.convert(&frame(i32::MAX, i32::MIN), &mut out);
        assert_eq!(out, [i16::MAX, i16::MIN]);
        // Never more frames than there is room or sound for.
        assert_eq!(voice.convert(&[0; 23], &mut [0; 8]), 2);
        assert_eq!(voice.convert(&[0; 64], &mut out), 1);
    }
}
