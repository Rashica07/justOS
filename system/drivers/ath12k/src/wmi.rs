//! WMI for the Wi-Fi 7 firmware: the command and event numbers and most
//! layouts are the ones of the Wi-Fi 6 firmware (ath11k_fw::wmi); four
//! commands are longer (Linux ath12k wmi.h, wmi.c).

use alloc::vec::Vec;
pub use ath11k_fw::wmi::*;

pub const EV_SERVICE_READY_EXT: u32 = 0x4009;
pub const EV_SERVICE_READY_EXT2: u32 = 0x4022;
/// VDEV_START: the card may receive LDPC (ath12k always sets it).
pub const START_LDPC_RX: u32 = 1 << 3;
/// The statistics id of a vdev that has none.
const NO_STATS_ID: u32 = 0xff;
/// The words of the PEER_ASSOC structure (up to the EHT thresholds).
pub const PEER_ASSOC_WORDS: usize = 61;

/// A command with its first TLV (words) made `extra` longer.
fn widen(c: &[u8], extra: &[u32]) -> Vec<u8> {
    let len = usize::from(u16::from_le_bytes([c[4], c[5]]));
    let mut v = Vec::with_capacity(c.len() + extra.len() * 4);
    v.extend_from_slice(&c[..8 + len]);
    for w in extra {
        v.extend_from_slice(&w.to_le_bytes());
    }
    v[4..6].copy_from_slice(&((len + extra.len() * 4) as u16).to_le_bytes());
    v.extend_from_slice(&c[8 + len..]);
    v
}

fn set_word(v: &mut [u8], at: usize, w: u32) {
    v[at..at + 4].copy_from_slice(&w.to_le_bytes());
}

/// INIT for WCN7850: the resources of the Wi-Fi 6 station chips with peer
/// map version 1; no host memory chunks (ath12k sends none).
pub fn init(rf_chains: u32) -> Vec<u8> {
    let mut v = ath11k_fw::wmi::init(&[], rf_chains);
    // Command word, the INIT TLV (7 words), the resources' TLV header;
    // word 56 is the peer map version.
    set_word(&mut v, 4 + 4 + 7 * 4 + 4 + 56 * 4, 1);
    v
}

pub fn vdev_create(vdev: u32, mac: &[u8; 6], streams: u32) -> Vec<u8> {
    // Statistics id: not valid, none.
    widen(&ath11k_fw::wmi::vdev_create(vdev, mac, streams), &[0, NO_STATS_ID])
}

pub fn vdev_start(vdev: u32, ch: u8, ssid: &[u8], streams: u32) -> Vec<u8> {
    // EHT operation and punctured channels: none.
    let mut v = widen(&ath11k_fw::wmi::vdev_start(vdev, ch, ssid, streams), &[0, 0]);
    // The flags are the fifth word.
    set_word(&mut v, 8 + 4 * 4, START_LDPC_RX);
    v
}

/// The access point joined (HT at most).
pub fn peer_assoc(vdev: u32, mac: &[u8; 6], aid: u16, ch: u8, ht: Option<&Ht>) -> Vec<u8> {
    let old = ath11k_fw::wmi::peer_assoc(vdev, mac, aid, ch, ht);
    let len = usize::from(u16::from_le_bytes([old[4], old[5]]));
    let mut v = widen(&old, &alloc::vec![0; PEER_ASSOC_WORDS - len / 4]);
    // After the HE rates (already there): MLO parameters, EHT rates and
    // MLO links, all empty arrays.
    for _ in 0..3 {
        v.extend_from_slice(&[0, 0, tag::ARRAY_STRUCT as u8, 0]);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(t: &[u8], i: usize) -> u32 {
        le32(t, i * 4)
    }

    #[test]
    fn longer_commands() {
        let c = init(2);
        let t = tlvs(&c[4..]);
        assert_eq!((t[0].1.len(), t[1].1.len(), t[2].1.len()), (7 * 4, 72 * 4, 0));
        assert_eq!(word(t[0].1, 6), 0);
        assert_eq!((word(t[1].1, 0), word(t[1].1, 7), word(t[1].1, 13), word(t[1].1, 53), word(t[1].1, 56)), (4, 3, 0, 1, 1));

        let c = vdev_create(0, &[1, 2, 3, 4, 5, 6], 2);
        let t = tlvs(&c[4..]);
        assert_eq!((t[0].1.len(), word(t[0].1, 9), word(t[0].1, 10)), (11 * 4, 0, 0xff));
        assert_eq!(t[1].1.len(), 32);

        let c = vdev_start(0, 36, b"x", 2);
        let t = tlvs(&c[4..]);
        assert_eq!((t[0].1.len(), word(t[0].1, 4), t[1].1.len()), (28 * 4, 8, 6 * 4));
        assert_eq!(t[2], (tag::ARRAY_STRUCT, &[][..]));

        let ht = Ht { caps: 0, ampdu: 0x1b, mcs: [0xff, 0, 0, 0], streams: 1 };
        let c = peer_assoc(0, &[2; 6], 5, 36, Some(&ht));
        let t = tlvs(&c[4..]);
        assert_eq!((t[0].1.len(), word(t[0].1, 4), word(t[0].1, 18)), (61 * 4, 5, 8));
        // Legacy rates, HT rates, VHT set, then four empty arrays.
        assert_eq!(t.len(), 8);
        assert!(t[4..].iter().all(|x| *x == (tag::ARRAY_STRUCT, &[][..])));
    }
}
