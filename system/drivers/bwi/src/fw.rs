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
            let expected = (count_or_size as usize).checked_mul(8).ok_or(Error::BadFirmware)?;
            if payload.len() != expected {
                return Err(Error::BadFirmware);
            }
        }
    }

    Ok(Firmware { kind, format_ver, payload, record_count: count_or_size })
}

/// Decodes `InitVal` entries from a parsed `FwKind::InitVals` payload.
pub fn iter_initvals<'a>(fw: &Firmware<'a>) -> Result<impl Iterator<Item = InitVal> + 'a, Error> {
    if fw.kind != FwKind::InitVals {
        return Err(Error::BadFirmware);
    }
    Ok(fw.payload.as_chunks::<8>().0.iter().map(|c| InitVal {
        offset: u16::from_be_bytes([c[0], c[1]]),
        size: u16::from_be_bytes([c[2], c[3]]),
        value: u32::from_be_bytes([c[4], c[5], c[6], c[7]]),
    }))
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
        let mut blob = [0u8; FW_HEADER_LEN + 16];
        blob[0] = b'i';
        blob[1] = 1;
        blob[4..8].copy_from_slice(&2u32.to_be_bytes());
        // Entry 0: offset 0x0600, size 2, value 0x1234
        blob[8..10].copy_from_slice(&0x0600u16.to_be_bytes());
        blob[10..12].copy_from_slice(&2u16.to_be_bytes());
        blob[12..16].copy_from_slice(&0x1234u32.to_be_bytes());
        // Entry 1: offset 0x0120, size 4, value 0xdeadbeef
        blob[16..18].copy_from_slice(&0x0120u16.to_be_bytes());
        blob[18..20].copy_from_slice(&4u16.to_be_bytes());
        blob[20..24].copy_from_slice(&0xdead_beefu32.to_be_bytes());

        let fw = parse(&blob).expect("valid initvals should parse");
        let entries: alloc::vec::Vec<_> = iter_initvals(&fw).unwrap().collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0], InitVal { offset: 0x0600, size: 2, value: 0x1234 });
        assert_eq!(entries[1], InitVal { offset: 0x0120, size: 4, value: 0xdead_beef });
    }
}
