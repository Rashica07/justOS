//! Broadcom `b43` firmware header parsing and PSM/initvals upload helpers.
//!
//! `b43` firmware files (`ucode*.fw`, `pcm*.fw`, `*initvals*.fw`) use an 8-byte
//! big-endian header: `[kind: u8, ver: u8, pad: u16, size_or_count: u32 BE]`.

use crate::regs::{MAC_OBJ_CTL, MAC_OBJ_DATA, MAC_OBJ_SHM, MAC_OBJ_UCODE};
use crate::{Error, Io};

/// Size of the `b43` firmware file header in bytes.
pub const FW_HEADER_LEN: usize = 8;

/// Firmware image kind encoded in byte 0 of the `b43` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FwKind {
    /// PSM microcode (`'u'`).
    Ucode,
    /// PCM / shared memory image (`'p'`).
    Pcm,
    /// Initial register values table (`'i'`).
    InitVals,
}

/// Parsed `b43` firmware file header and payload slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Firmware<'a> {
    pub kind: FwKind,
    pub format_ver: u8,
    pub payload: &'a [u8],
    pub record_count: u32,
}

/// One `(register_offset, width_bytes, value)` entry from an `initvals` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InitVal {
    pub offset: u16,
    pub size: u16,
    pub value: u32,
}

/// Required firmware file set for an 802.11 core revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareSet {
    pub ucode: &'static str,
    pub pcm: &'static str,
    pub initvals: &'static str,
    pub bsinitvals: &'static str,
}

impl FirmwareSet {
    /// Returns the expected `b43` firmware filenames for a given 802.11 core revision.
    pub fn for_core_rev(dot11_rev: u8) -> Option<Self> {
        match dot11_rev {
            5..=10 => Some(Self {
                ucode: "b43/ucode5.fw",
                pcm: "b43/pcm5.fw",
                initvals: "b43/b0g0initvals5.fw",
                bsinitvals: "b43/b0g0bsinitvals5.fw",
            }),
            11..=12 => Some(Self {
                ucode: "b43/ucode11.fw",
                pcm: "b43/pcm5.fw",
                initvals: "b43/b0g0initvals11.fw",
                bsinitvals: "b43/b0g0bsinitvals11.fw",
            }),
            13..=14 => Some(Self {
                ucode: "b43/ucode13.fw",
                pcm: "b43/pcm5.fw",
                initvals: "b43/b0g0initvals13.fw",
                bsinitvals: "b43/b0g0bsinitvals13.fw",
            }),
            15 => Some(Self {
                ucode: "b43/ucode15.fw",
                pcm: "b43/pcm5.fw",
                initvals: "b43/lp0initvals15.fw",
                bsinitvals: "b43/lp0bsinitvals15.fw",
            }),
            _ => None,
        }
    }
}

/// Flag bit in the `b43_iv` `offset_size` field indicating a 32-bit value.
const IV_OFFSET_SIZE_32: u16 = 0x8000;
/// Register offset mask in the `b43_iv` `offset_size` field.
const IV_OFFSET_MASK: u16 = 0x7fff;

/// Decodes one variable-length `b43_iv` entry from the front of `bytes`.
///
/// Each entry is big-endian `[offset_size: u16, value: u16 | u32]`: bit 15 of
/// `offset_size` selects a 32-bit value (6 bytes total) instead of a 16-bit
/// value (4 bytes total), and bits 0..14 hold the MMIO register offset.
fn decode_initval(bytes: &[u8]) -> Option<(InitVal, &[u8])> {
    let hdr = bytes.get(..2)?;
    let offset_size = u16::from_be_bytes([hdr[0], hdr[1]]);
    let offset = offset_size & IV_OFFSET_MASK;
    if offset_size & IV_OFFSET_SIZE_32 != 0 {
        let rest = bytes.get(2..6)?;
        let value = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]);
        Some((InitVal { offset, size: 4, value }, &bytes[6..]))
    } else {
        let rest = bytes.get(2..4)?;
        let value = u16::from_be_bytes([rest[0], rest[1]]) as u32;
        Some((InitVal { offset, size: 2, value }, &bytes[4..]))
    }
}

/// Iterator over variable-length `InitVal` entries in a `b43_iv` payload.
pub struct InitValIter<'a> {
    remaining: &'a [u8],
}

impl Iterator for InitValIter<'_> {
    type Item = InitVal;

    fn next(&mut self) -> Option<Self::Item> {
        let (entry, rest) = decode_initval(self.remaining)?;
        self.remaining = rest;
        Some(entry)
    }
}

/// Parses and validates a `b43` firmware blob.
pub fn parse(data: &[u8]) -> Result<Firmware<'_>, Error> {
    let hdr = data.get(..FW_HEADER_LEN).ok_or(Error::BadFirmware)?;
    let kind = match hdr[0] {
        b'u' => FwKind::Ucode,
        b'p' => FwKind::Pcm,
        b'i' => FwKind::InitVals,
        _ => return Err(Error::BadFirmware),
    };
    let format_ver = hdr[1];
    if format_ver != 1 {
        return Err(Error::BadFirmware);
    }
    let count_or_size = u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    let payload = &data[FW_HEADER_LEN..];

    match kind {
        FwKind::Ucode | FwKind::Pcm => {
            if payload.is_empty() || !payload.len().is_multiple_of(4) || count_or_size as usize != payload.len() {
                return Err(Error::BadFirmware);
            }
        }
        FwKind::InitVals => {
            let mut rest = payload;
            let mut count = 0u32;
            while !rest.is_empty() {
                let (_, next) = decode_initval(rest).ok_or(Error::BadFirmware)?;
                rest = next;
                count = count.checked_add(1).ok_or(Error::BadFirmware)?;
            }
            if count != count_or_size {
                return Err(Error::BadFirmware);
            }
        }
    }

    Ok(Firmware { kind, format_ver, payload, record_count: count_or_size })
}

/// Decodes `InitVal` entries from a parsed `FwKind::InitVals` payload.
pub fn iter_initvals<'a>(fw: &Firmware<'a>) -> Result<InitValIter<'a>, Error> {
    if fw.kind != FwKind::InitVals {
        return Err(Error::BadFirmware);
    }
    Ok(InitValIter { remaining: fw.payload })
}

/// Uploads microcode or PCM words into the 802.11 core's PSM object memory.
pub fn upload_psm<T: Io>(io: &T, fw: &Firmware<'_>) -> Result<(), Error> {
    let bank = match fw.kind {
        FwKind::Ucode => MAC_OBJ_UCODE,
        FwKind::Pcm => MAC_OBJ_SHM,
        FwKind::InitVals => return Err(Error::BadFirmware),
    };
    for (idx, word) in fw.payload.as_chunks::<4>().0.iter().enumerate() {
        let val = u32::from_be_bytes(*word);
        io.write32(MAC_OBJ_CTL, bank | (idx as u32));
        io.write32(MAC_OBJ_DATA, val);
    }
    Ok(())
}

/// Applies an `initvals` table to the 802.11 core's MMIO registers.
pub fn apply_initvals<T: Io>(io: &T, fw: &Firmware<'_>) -> Result<(), Error> {
    for entry in iter_initvals(fw)? {
        match entry.size {
            2 => io.write16(entry.offset as u32, entry.value as u16),
            4 => io.write32(entry.offset as u32, entry.value),
            _ => return Err(Error::BadFirmware),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_should_accept_valid_ucode() {
        let mut blob = [0u8; FW_HEADER_LEN + 8];
        blob[0] = b'u';
        blob[1] = 1;
        blob[4..8].copy_from_slice(&8u32.to_be_bytes());
        blob[8..12].copy_from_slice(&0x1234_5678u32.to_be_bytes());
        blob[12..16].copy_from_slice(&0x9abc_def0u32.to_be_bytes());

        let fw = parse(&blob).expect("valid ucode should parse");
        assert_eq!(fw.kind, FwKind::Ucode);
        assert_eq!(fw.payload.len(), 8);
    }

    #[test]
    fn parse_should_reject_bad_magic_or_size() {
        let mut blob = [0u8; FW_HEADER_LEN + 4];
        blob[0] = b'x';
        blob[1] = 1;
        blob[4..8].copy_from_slice(&4u32.to_be_bytes());
        assert_eq!(parse(&blob), Err(Error::BadFirmware));

        blob[0] = b'u';
        blob[4..8].copy_from_slice(&12u32.to_be_bytes());
        assert_eq!(parse(&blob), Err(Error::BadFirmware));
    }

    #[test]
    fn parse_should_decode_initvals_entries() {
        let mut blob = [0u8; FW_HEADER_LEN + 10];
        blob[0] = b'i';
        blob[1] = 1;
        blob[4..8].copy_from_slice(&2u32.to_be_bytes());
        // Entry 0 (4 bytes): 16-bit write, offset 0x0686, value 0x0b4e
        blob[8..10].copy_from_slice(&0x0686u16.to_be_bytes());
        blob[10..12].copy_from_slice(&0x0b4eu16.to_be_bytes());
        // Entry 1 (6 bytes): 32-bit write (bit 15 set), offset 0x0160, value 0x00010003
        blob[12..14].copy_from_slice(&(0x8000u16 | 0x0160u16).to_be_bytes());
        blob[14..18].copy_from_slice(&0x0001_0003u32.to_be_bytes());

        let fw = parse(&blob).expect("valid initvals should parse");
        let entries: alloc::vec::Vec<_> = iter_initvals(&fw).unwrap().collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0], InitVal { offset: 0x0686, size: 2, value: 0x0b4e });
        assert_eq!(entries[1], InitVal { offset: 0x0160, size: 4, value: 0x0001_0003 });
    }

    #[test]
    fn parse_should_reject_truncated_or_mismatched_initvals() {
        // Entry declares 32-bit write (needs 6 bytes) but only 4 bytes remain.
        let mut truncated = [0u8; FW_HEADER_LEN + 4];
        truncated[0] = b'i';
        truncated[1] = 1;
        truncated[4..8].copy_from_slice(&1u32.to_be_bytes());
        truncated[8..10].copy_from_slice(&(0x8000u16 | 0x0160u16).to_be_bytes());
        assert_eq!(parse(&truncated), Err(Error::BadFirmware));

        // Header declares 2 entries but payload holds 1.
        let mut mismatch = [0u8; FW_HEADER_LEN + 4];
        mismatch[0] = b'i';
        mismatch[1] = 1;
        mismatch[4..8].copy_from_slice(&2u32.to_be_bytes());
        mismatch[8..10].copy_from_slice(&0x0686u16.to_be_bytes());
        mismatch[10..12].copy_from_slice(&0x0b4eu16.to_be_bytes());
        assert_eq!(parse(&mismatch), Err(Error::BadFirmware));
    }
}
