//! The firmware file: a header and typed, 4-byte aligned sections.

use crate::{Fail, Res};
use alloc::vec::Vec;

const SIGNATURE: u32 = 0x0a4c5749; // "IWL\n"
const HEADER: usize = 88;
/// What the card's memories hold.
pub const TEXT_MAX: usize = 256 * 1024;
pub const DATA_MAX: usize = 80 * 1024;

#[derive(Debug, Default, Clone)]
pub struct Image {
    pub text: Vec<u8>,
    pub data: Vec<u8>,
}

#[derive(Debug, Default, Clone)]
pub struct Firmware {
    /// Major, minor, API and serial number.
    pub version: [u8; 4],
    pub init: Image,
    pub main: Image,
    /// The sensitivity command has its longer form.
    pub enhanced_sensitivity: bool,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

impl Firmware {
    pub fn parse(file: &[u8]) -> Res<Firmware> {
        let short = Fail("firmware file cut short", file.len() as u32);
        if u32_at(file, 0) != Some(0) || u32_at(file, 4) != Some(SIGNATURE) || file.len() < HEADER {
            return Err(Fail("not an Intel firmware file", u32_at(file, 4).unwrap_or(0)));
        }
        let version = u32_at(file, 72).ok_or(short)?.to_be_bytes();
        let mut fw = Firmware { version, ..Firmware::default() };
        let mut at = HEADER;
        while at + 8 <= file.len() {
            let kind = u32_at(file, at).ok_or(short)?;
            let len = u32_at(file, at + 4).ok_or(short)? as usize;
            at += 8;
            let body = file.get(at..at.checked_add(len).ok_or(short)?).ok_or(short)?;
            // The upper half names an alternative; only the common one is used.
            match kind {
                1 => fw.main.text = body.to_vec(),
                2 => fw.main.data = body.to_vec(),
                3 => fw.init.text = body.to_vec(),
                4 => fw.init.data = body.to_vec(),
                14 => fw.enhanced_sensitivity = true,
                _ => {}
            }
            at += len.next_multiple_of(4);
        }
        for image in [&fw.init, &fw.main] {
            for (part, max) in [(&image.text, TEXT_MAX), (&image.data, DATA_MAX)] {
                if part.is_empty() || part.len() > max || !part.len().is_multiple_of(4) {
                    return Err(Fail("firmware section missing or of a bad size", part.len() as u32));
                }
            }
        }
        Ok(fw)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn file() -> Vec<u8> {
        let mut f = alloc::vec![0u8; HEADER];
        f[4..8].copy_from_slice(&SIGNATURE.to_le_bytes());
        f[72..76].copy_from_slice(&0x08530501u32.to_le_bytes());
        for (kind, len, fill) in [(1u32, 64u32, 0x11u8), (2, 32, 0x22), (3, 48, 0x33), (4, 16, 0x44), (14, 0, 0), (18, 3, 9)] {
            f.extend(kind.to_le_bytes());
            f.extend(len.to_le_bytes());
            f.extend(core::iter::repeat_n(fill, len.next_multiple_of(4) as usize));
        }
        f
    }

    #[test]
    fn sections() {
        let fw = Firmware::parse(&file()).unwrap();
        assert_eq!(fw.version, [8, 0x53, 5, 1]);
        assert_eq!((fw.main.text.len(), fw.main.data.len()), (64, 32));
        assert_eq!((fw.init.text[0], fw.init.data[0]), (0x33, 0x44));
        assert!(fw.enhanced_sensitivity);
    }

    #[test]
    fn damaged() {
        let f = file();
        assert!(Firmware::parse(&[]).is_err());
        assert!(Firmware::parse(&f[..100]).is_err());
        assert!(Firmware::parse(&f[..HEADER]).is_err());
        let mut huge = f.clone();
        huge[HEADER + 4..HEADER + 8].fill(0xff);
        assert!(Firmware::parse(&huge).is_err());
    }

    #[test]
    fn shipped_file() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../rootfs/system/firmware/iwn/iwlwifi-5000-5.ucode");
        let fw = Firmware::parse(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(fw.version, [8, 83, 5, 1]);
    }
}
