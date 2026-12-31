//! SPROM shadow-area reader, CRC-8 validator, and field parser.

use alloc::vec;
use alloc::vec::Vec;

use crate::regs::*;
use crate::{Error, Io};

/// Parsed metadata extracted from the card's SPROM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sprom {
    /// SPROM revision byte (1–4).
    pub revision: u8,
    /// Primary 802.11b/g wireless MAC address (`il0mac`), if known for this rev.
    pub il0_mac: Option<[u8; 6]>,
    /// Low 16 bits of board flags (`boardflags_lo`), if known for this rev.
    pub boardflags_lo: Option<u16>,
}

/// Updates a Broadcom SPROM CRC-8 state with one input byte (LSB-first).
pub fn crc8_byte(mut crc: u8, data: u8) -> u8 {
    crc ^= data;
    for _ in 0..8 {
        if crc & 1 != 0 {
            crc = (crc >> 1) ^ SPROM_CRC8_POLY;
        } else {
            crc >>= 1;
        }
    }
    crc
}

/// Computes the expected CRC-8 byte over all SPROM words except the final CRC byte.
pub fn compute_crc8(words: &[u16]) -> u8 {
    let mut crc = 0xFFu8;
    let Some((&last, prefix)) = words.split_last() else {
        return crc ^ 0xFF;
    };
    for &w in prefix {
        crc = crc8_byte(crc, w as u8);
        crc = crc8_byte(crc, (w >> 8) as u8);
    }
    // Include the revision (low byte of the final word), exclude the CRC (high byte).
    crc = crc8_byte(crc, last as u8);
    crc ^ 0xFF
}

/// Reads `count` little-endian 16-bit words from BAR0 starting at `SSB_SPROM_BASE`.
pub fn read_words<T: Io>(io: &T, count: usize) -> Vec<u16> {
    let mut out = vec![0u16; count];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = io.read16(SSB_SPROM_BASE + (i * 2) as u32);
    }
    out
}

/// Reads a big-endian 6-byte MAC address from three consecutive SPROM words.
fn read_mac(words: &[u16], byte_offset: usize) -> Option<[u8; 6]> {
    let idx = byte_offset / 2;
    let slice = words.get(idx..idx + 3)?;
    Some([(slice[0] >> 8) as u8, slice[0] as u8, (slice[1] >> 8) as u8, slice[1] as u8, (slice[2] >> 8) as u8, slice[2] as u8])
}

/// Validates and parses an SPROM word slice (either 64 words for rev 1–3 or 220 for rev 4+).
pub fn parse(words: &[u16]) -> Result<Sprom, Error> {
    let last = *words.last().ok_or(Error::UnsupportedSprom(0))?;
    let revision = last as u8;
    let stored_crc = (last >> 8) as u8;
    let actual_crc = compute_crc8(words);
    if actual_crc != stored_crc {
        return Err(Error::BadSpromCrc { expected: stored_crc, actual: actual_crc });
    }

    match (words.len(), revision) {
        (SPROM_WORDS_R123, 1..=3) => Ok(Sprom {
            revision,
            il0_mac: read_mac(words, SPROM1_IL0MAC_BYTE),
            boardflags_lo: words.get(SPROM1_BOARDFLAGS_LO_BYTE / 2).copied(),
        }),
        // Rev 4 layout differs; we validate CRC-8 and report revision without guessing offsets.
        (SPROM_WORDS_R4, 4..=15) => Ok(Sprom { revision, il0_mac: None, boardflags_lo: None }),
        _ => Err(Error::UnsupportedSprom(revision)),
    }
}

/// Reads SPROM rev 1–3 first; if revision is >= 4, reads the full 220-word rev 4 image.
pub fn read_and_parse<T: Io>(io: &T) -> Result<Sprom, Error> {
    let r123 = read_words(io, SPROM_WORDS_R123);
    if let Ok(sprom) = parse(&r123) {
        return Ok(sprom);
    }
    let r4 = read_words(io, SPROM_WORDS_R4);
    parse(&r4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_should_validate_r123_sprom_and_extract_mac() {
        let mut words = [0u16; SPROM_WORDS_R123];
        // il0mac = 00:1a:2b:3c:4d:5e
        words[SPROM1_IL0MAC_BYTE / 2] = 0x001a;
        words[SPROM1_IL0MAC_BYTE / 2 + 1] = 0x2b3c;
        words[SPROM1_IL0MAC_BYTE / 2 + 2] = 0x4d5e;
        words[SPROM1_BOARDFLAGS_LO_BYTE / 2] = 0x0200;
        words[SPROM_WORDS_R123 - 1] = 2; // rev 2
        let crc = compute_crc8(&words);
        words[SPROM_WORDS_R123 - 1] = ((crc as u16) << 8) | 2;

        let sprom = parse(&words).expect("valid SPROM rev 2 should parse");
        assert_eq!(sprom.revision, 2);
        assert_eq!(sprom.il0_mac, Some([0x00, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e]));
        assert_eq!(sprom.boardflags_lo, Some(0x0200));
    }

    #[test]
    fn parse_should_reject_corrupted_crc() {
        let mut words = [0u16; SPROM_WORDS_R123];
        words[SPROM_WORDS_R123 - 1] = 2;
        let crc = compute_crc8(&words);
        words[SPROM_WORDS_R123 - 1] = (((crc ^ 0x55) as u16) << 8) | 2;

        assert_eq!(parse(&words), Err(Error::BadSpromCrc { expected: crc ^ 0x55, actual: crc }));
    }

    #[test]
    fn parse_should_validate_r4_crc_without_guessing_mac() {
        let mut words = [0u16; SPROM_WORDS_R4];
        words[SPROM_WORDS_R4 - 1] = 4;
        let crc = compute_crc8(&words);
        words[SPROM_WORDS_R4 - 1] = ((crc as u16) << 8) | 4;

        let sprom = parse(&words).expect("valid SPROM rev 4 should validate");
        assert_eq!(sprom.revision, 4);
        assert_eq!(sprom.il0_mac, None);
    }
}
