//! ath12k protocol pieces that need no hardware. What the card speaks like
//! the Wi-Fi 6 ones (QRTR, QMI, MHI elements, HTC, most of WMI) comes from
//! the ath11k driver's library; here are the differences.
//!
//! Layouts and values follow the Linux v6.12 ath12k driver, Copyright (c)
//! 2018-2021 The Linux Foundation, (c) 2021-2024 Qualcomm Innovation Center,
//! Inc., BSD-3-Clause-Clear licence; written again in Rust, no code copied.
#![cfg_attr(not(test), no_std)]
extern crate alloc;
use alloc::string::String;

pub mod hal;
pub mod wmi;

pub use ath11k_fw::{bdf_segment, le32, mem_request, qrtr, qrtr_ctrl, qrtr_decode, qrtr_encode, respond_mem, wlan_cfg, Qmi, QmiMsg};

pub mod qmi {
    pub use ath11k_fw::qmi::*;
    /// Not the number of the Wi-Fi 6 firmware (0x21).
    pub const FW_READY_IND: u16 = 0x38;
}

/// The host's part in HOST_CAP: its own power state (4), the card's sleep
/// clock (2), a global reset over PCIe (8).
pub const HOST_CAPS: u8 = 0x0e;
pub const HOST_FEATURES: u64 = 1 << 3 | 1 << 4;
/// A piece of firmware memory above this may be asked for again in smaller
/// ones.
pub const MAX_CHUNK: u32 = 2 << 20;

/// The memory the host gives: DDR, M3 dump, calibration database, pageable.
/// The other kinds get address 0.
pub fn host_memory(kind: u32) -> bool {
    matches!(kind, 1 | 3 | 4 | 9)
}

// ---- board-2.bin ----
pub const BOARD_MAGIC: &[u8] = b"QCA-ATH12K-BOARD\0";
pub const IE_BOARD: u32 = 0;
pub const IE_REGDB: u32 = 1;

fn round4(n: usize) -> usize {
    (n + 3) & !3
}

/// The data of the entry of kind `ie_type` named `name`.
pub fn board_entry<'a>(d: &'a [u8], ie_type: u32, name: &str) -> Option<&'a [u8]> {
    if !d.starts_with(BOARD_MAGIC) {
        return None;
    }
    let mut o = round4(BOARD_MAGIC.len());
    while let (Some(id), Some(len)) = (le32(d, o), le32(d, o + 4)) {
        let (s, len) = (o + 8, len as usize);
        let ie = d.get(s..s.checked_add(len)?)?;
        if id == ie_type {
            // Names first, then the data they share.
            let (mut named, mut p) = (false, 0);
            while let (Some(sid), Some(sl)) = (le32(ie, p), le32(ie, p + 4)) {
                let v = ie.get(p + 8..(p + 8).checked_add(sl as usize)?)?;
                match sid {
                    0 => named |= v == name.as_bytes(),
                    1 if named => return Some(v),
                    _ => {}
                }
                p += 8 + round4(sl as usize);
            }
        }
        o = s + round4(len);
    }
    None
}

/// The name a card's board data has: PCI ids (vendor, device, subsystem
/// vendor and device), then what the firmware said of the chip and board.
pub fn board_name(ids: [u16; 4], chip_id: u32, board_id: u32) -> String {
    let [v, d, sv, sd] = ids;
    alloc::format!("bus=pci,vendor={v:04x},device={d:04x},subsystem-vendor={sv:04x},subsystem-device={sd:04x},qmi-chip-id={chip_id},qmi-board-id={board_id}")
}

/// The regulatory data: under the card's name, or the one for the bus.
pub fn find_regdb<'a>(d: &'a [u8], name: &str) -> Option<&'a [u8]> {
    board_entry(d, IE_REGDB, name).or_else(|| board_entry(d, IE_REGDB, "bus=pci"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn sub(id: u32, v: &[u8]) -> Vec<u8> {
        let mut s = [id.to_le_bytes(), (v.len() as u32).to_le_bytes()].concat();
        s.extend_from_slice(v);
        s.resize(round4(s.len()), 0);
        s
    }

    #[test]
    fn board_file() {
        let name = board_name([0x17cb, 0x1107, 0x17cb, 0x3378], 2, 260);
        assert_eq!(name, "bus=pci,vendor=17cb,device=1107,subsystem-vendor=17cb,subsystem-device=3378,qmi-chip-id=2,qmi-board-id=260");
        let mut f = BOARD_MAGIC.to_vec();
        f.resize(20, 0);
        let board = [sub(0, b"other"), sub(0, name.as_bytes()), sub(1, &[7, 8, 9])].concat();
        f.extend(sub(IE_BOARD, &board));
        let reg = [sub(0, b"bus=pci"), sub(1, &[5])].concat();
        f.extend(sub(IE_REGDB, &reg));
        assert_eq!(board_entry(&f, IE_BOARD, &name), Some(&[7, 8, 9][..]));
        assert_eq!(board_entry(&f, IE_BOARD, "bus=pci"), None);
        assert_eq!(find_regdb(&f, &name), Some(&[5][..]));
        assert_eq!(board_entry(&f[..30], IE_BOARD, &name), None);
    }

    #[test]
    fn qmi_differences() {
        assert_eq!((qmi::FW_READY_IND, qmi::FW_MEM_READY_IND), (0x38, 0x37));
        assert!(host_memory(1) && host_memory(9) && !host_memory(2));
    }
}
