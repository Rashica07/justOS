//! The efuse: the physical map read over the efuse registers holds logical
//! blocks of (header, words) entries (efuse_be.c, rtw89_eeprom_parser_be);
//! the RF block holds the board type, a separate secure block says which
//! firmware signature the chip accepts (rtw89_efuse_read_fw_secure_be).

use crate::channel::RxGain;
use crate::fw::{Secure, MSS_DEV_FWSEC_DEF};
use crate::rfk::PathTssi;
use alloc::vec::Vec;

/// rtw8922a: physical_efuse_size and sec_ctrl_efuse_size.
pub const PHYSICAL_SIZE: usize = 0x1300;
const SEC_CTRL_SIZE: usize = 4;
/// rtw8922a_efuse_blocks: offset (page in the top half) and size.
pub const RF_BLOCK: (u32, usize) = (0x1_0000, 0x240);
/// Where the secure block is in the physical map.
pub const SECURE_AT: u32 = 0x1580;
/// Offsets inside the RF block (struct rtw8922a_efuse).
pub const RF_COUNTRY: usize = 0x00;
pub const RF_XTAL_K: usize = 0xB9;
pub const RF_RFE_TYPE: usize = 0xCA;
/// struct rtw8922a_rx_gain of the two paths: 2.4 GHz OFDM, 2.4 GHz CCK, 5 GHz
/// low, middle, high. Then, further on, eight bytes per path for 6 GHz.
const RF_RX_GAIN: [usize; 2] = [0xD4, 0xD9];
const RF_RX_GAIN_6G: usize = 0x1A8;

/// rtw8922a_efuse_parsing_gain_offset: None when the card holds none (all
/// the bytes blank, or all zero).
pub fn rx_gain(rf: &[u8]) -> Option<RxGain> {
    let near = &rf[RF_RX_GAIN[0]..RF_RX_GAIN[0] + 10];
    let far = &rf[RF_RX_GAIN_6G..RF_RX_GAIN_6G + 16];
    if [0xFF, 0].iter().any(|&blank| near.iter().chain(far).all(|&b| b == blank)) {
        return None;
    }
    Some(RxGain(RF_RX_GAIN.map(|at| {
        // Sign and size to two's complement.
        [1, 0, 2, 3, 4].map(|i| match rf[at + i] {
            t if t & 0x80 != 0 => (t ^ 0x7F).wrapping_add(1) as i8,
            t => t as i8,
        })
    })))
}

/// struct rtw8922a_tssi_offset of the two paths, and their temperatures at
/// the factory.
const RF_TSSI: [usize; 2] = [0x10, 0x3A];
const RF_THERM: usize = 0xD0;

/// rtw8922a_efuse_parsing_tssi, without 6 GHz.
pub fn tssi(rf: &[u8]) -> [PathTssi; 2] {
    core::array::from_fn(|path| {
        let b = &rf[RF_TSSI[path]..];
        PathTssi {
            cck: core::array::from_fn(|i| b[i] as i8),
            // Seven bytes between the 2.4 and the 5 GHz groups.
            ofdm: core::array::from_fn(|i| b[if i < 5 { 6 + i } else { 13 + i }] as i8),
            thermal: rf[RF_THERM + path],
        }
    })
}

/// The logical block `(offset, size)` out of the physical map; bytes no
/// entry writes stay 0xFF.
pub fn logical(phys: &[u8], block: (u32, usize)) -> Vec<u8> {
    let page = block.0 >> 16;
    let min = (block.0 & 0xFFFF) as usize;
    let max = min + block.1;
    let mut log = alloc::vec![0xFF; block.1];
    let mut at = SEC_CTRL_SIZE;
    while at + 3 <= phys.len() {
        let (h1, h2, h3) = (phys[at], phys[at + 1], phys[at + 2]);
        if h1 == 0xFF || h2 == 0xFF || h3 == 0xFF {
            break;
        }
        at += 3;
        let hdr = (h1 as u32) << 16 | (h2 as u32) << 8 | h3 as u32;
        let entry_page = (hdr >> 17) & 0x7;
        let blk = ((hdr >> 4) & 0x1FFF) as usize;
        let word_en = hdr & 0xF;
        for i in 0..4 {
            if word_en & (1 << i) != 0 {
                continue;
            }
            if at + 2 > phys.len() {
                return log;
            }
            let idx = (blk << 3) + (i << 1);
            if entry_page == page && idx >= min && idx + 1 < max {
                log[idx - min] = phys[at];
                log[idx - min + 1] = phys[at + 1];
            }
            at += 2;
        }
    }
    log
}

/// The secure block (four bytes at [`SECURE_AT`]): None when the chip does
/// not use secure boot or the block says nothing usable.
pub fn secure(b: [u8; 4]) -> Option<Secure> {
    let sel = u16::from_le_bytes([b[2], b[3]]);
    if sel == 0xFFFF {
        return None;
    }
    let idx = crypto_index(sel)?;
    // MSS_DEV_TYPE of the low nibble of the first byte.
    let mss_dev_type = match b[0] & 0xF {
        0xC => 0,
        0xA => 1,
        0x9 => 2,
        0x6 => 3,
        0xF => MSS_DEV_FWSEC_DEF,
        _ => return None,
    };
    let cust = (b[0] >> 4) as u32 | (((b[1] >> 6) & 1) as u32) << 4;
    Some(Secure { sb_sel_mgn: [0x800_0100, 0xC00_0180][idx], mss_dev_type, cust_idx: 0x1F - cust, key_num: 0xF - (b[1] & 0xF) as u32 })
}

/// get_sb_cryp_sel_idx: the low byte has exactly one of its four bit pairs
/// (bit i and bit 7 - i) at zero, the high byte is a nibble and its inverse.
fn crypto_index(sel: u16) -> Option<usize> {
    let form = sel as u8;
    let pick = (sel >> 8) as u8;
    let mut zero = None;
    let mut zeros = 0;
    for i in 0..4 {
        let (a, b) = ((form >> i) & 1, (form >> (7 - i)) & 1);
        if a != b {
            return None;
        }
        if a == 0 {
            zero = Some(i);
            zeros += 1;
        }
    }
    if zeros != 1 || (pick & 0xF) ^ (pick >> 4) != 0xF {
        return None;
    }
    let n = zero? * 16 + (pick & 0xF) as usize;
    (n < 2).then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_offsets() {
        let mut rf = [0u8; 0x240];
        rf[0x10..0x3A].copy_from_slice(&core::array::from_fn::<u8, 42, _>(|i| i as u8));
        (rf[0x3A], rf[0xD1]) = (0xFE, 0x2A);
        let [a, b] = tssi(&rf);
        assert_eq!((a.cck, a.ofdm[0], a.ofdm[4], a.ofdm[5], a.ofdm[18]), ([0, 1, 2, 3, 4, 5], 6, 10, 18, 31));
        assert_eq!((b.cck[0], b.ofdm[18], b.thermal, a.thermal), (-2, 0, 0x2A, 0));
    }

    #[test]
    fn logical_block() {
        let mut p = alloc::vec![0xFFu8; 64];
        // Page 1, block 0x19 (bytes 0xC8..0xD0), words 1 and 2 enabled.
        let hdr: u32 = 1 << 17 | 0x19 << 4 | 0b1001;
        p[4..7].copy_from_slice(&hdr.to_be_bytes()[1..]);
        p[7..11].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
        // Another page: skipped.
        let hdr: u32 = 2 << 17 | 0x19 << 4 | 0b1110;
        p[11..14].copy_from_slice(&hdr.to_be_bytes()[1..]);
        p[14..16].copy_from_slice(&[0x55, 0x66]);
        let log = logical(&p, RF_BLOCK);
        assert_eq!(log.len(), 0x240);
        assert_eq!(log[RF_RFE_TYPE], 0x11);
        assert_eq!(&log[0xC8..0xD0], &[0xFF, 0xFF, 0x11, 0x22, 0x33, 0x44, 0xFF, 0xFF]);
        assert!(logical(&[0xFF; 64], RF_BLOCK).iter().all(|&b| b == 0xFF));
    }

    #[test]
    fn factory_gain() {
        assert_eq!(rx_gain(&[0xFF; 0x240]), None);
        assert_eq!(rx_gain(&[0; 0x240]), None);
        let mut rf = [0u8; 0x240];
        rf[0xD4..0xDE].copy_from_slice(&[1, 2, 3, 4, 5, 0x81, 0x82, 0x83, 0x80, 0x7F]);
        assert_eq!(rx_gain(&rf), Some(RxGain([[2, 1, 3, 4, 5], [-2, -1, -3, 0, 127]])));
    }

    #[test]
    fn secure_block() {
        assert_eq!(secure([0xFF; 4]), None);
        // Form: pair 0 at zero (bits 0 and 7), others one; selector 1.
        let s = secure([0xFC, 0xBF, 0x7E, 0xE1]).unwrap();
        assert_eq!(s, Secure { sb_sel_mgn: 0xC00_0180, mss_dev_type: 0, cust_idx: 0x1F - 0xF, key_num: 0 });
        assert_eq!(secure([0xF0, 0xBF, 0x7E, 0xE1]), None);
        assert_eq!(secure([0xFC, 0xBF, 0x7E, 0x11]), None);
    }
}
