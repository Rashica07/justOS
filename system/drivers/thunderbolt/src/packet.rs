//! Packets of ring 0, the control channel: big-endian words followed by
//! their CRC32C.

use alloc::vec::Vec;

/// A frame of the control ring, checksum included.
pub const MAX_FRAME: usize = 256;

pub const READ: u8 = 1;
pub const WRITE: u8 = 2;
pub const ERROR: u8 = 3;
pub const NOTIFY_ACK: u8 = 4;
pub const EVENT: u8 = 5;

fn crc32c(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82f6_3b78 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// Writes `words` as a frame, returns its length; 0 when it does not fit.
pub fn encode(words: &[u32], frame: &mut [u8; MAX_FRAME]) -> usize {
    let len = words.len() * 4;
    if len + 4 > MAX_FRAME {
        return 0;
    }
    for (i, w) in words.iter().enumerate() {
        frame[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes());
    }
    let crc = crc32c(&frame[..len]);
    frame[len..len + 4].copy_from_slice(&crc.to_be_bytes());
    len + 4
}

/// The words of a received frame, if it is whole and its checksum right.
pub fn decode(frame: &[u8]) -> Option<Vec<u32>> {
    // At least a route (two words) and the checksum.
    if frame.len() % 4 != 0 || frame.len() < 12 {
        return None;
    }
    let word = |i: usize| u32::from_be_bytes([frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]);
    let len = frame.len() - 4;
    if crc32c(&frame[..len]) != word(len) {
        return None;
    }
    Some((0..len).step_by(4).map(word).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc() {
        // The check value every description of CRC32C gives.
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
    }

    #[test]
    fn round_trip() {
        let mut frame = [0; MAX_FRAME];
        let n = encode(&[1, 0x0203_0405, 6], &mut frame);
        assert_eq!(n, 16);
        assert_eq!(frame[4..8], [2, 3, 4, 5]);
        assert_eq!(decode(&frame[..n]), Some(alloc::vec![1, 0x0203_0405, 6]));
        assert_eq!(decode(&frame[..n - 1]), None);
        assert_eq!(decode(&frame[..8]), None);
        frame[5] ^= 1;
        assert_eq!(decode(&frame[..n]), None);
        assert_eq!(encode(&[0; 63], &mut frame), 256);
        assert_eq!(encode(&[0; 64], &mut frame), 0);
    }
}
