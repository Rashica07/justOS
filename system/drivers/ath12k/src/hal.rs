//! WCN7850's rings and descriptors, as numbers: copy engines, ring ids and
//! registers, data path entries, HTT messages and the receive descriptor.
//!
//! Layouts and values follow the Linux v6.12 ath12k driver (hal.h, hal.c,
//! hal_desc.h, hal_tx.h, hal_rx.c, rx_desc.h, dp.h), Copyright (c)
//! 2018-2021 The Linux Foundation, (c) 2021-2024 Qualcomm Innovation Center,
//! Inc., BSD-3-Clause-Clear licence; written again in Rust, no code copied.

use crate::le32;
use alloc::vec::Vec;

/// The pipes the firmware sees and the services on them are the ones of the
/// Wi-Fi 6 cards; so are HTC, the release of a link descriptor and the
/// queue windows.
pub use ath11k_fw::hal::{htc, link_release, svc, ul_pipe, window, LINK_DESC, RX_BUF, SERVICES, TARGET_CE};

/// The host's side of the copy engines: source entries, buffer size,
/// destination entries. WCN7850 uses the first five; fewer entries than
/// Linux's for the data messages out.
pub const HOST_CE: [(usize, usize, usize); 9] =
    [(16, 2048, 0), (0, 2048, 512), (0, 2048, 64), (32, 2048, 0), (64, 2048, 0), (0, 0, 0), (0, 0, 0), (0, 0, 0), (0, 0, 0)];

// ---------------------------------------------------------------------
// Rings

/// Ring ids: also the index of the ring's pointer in shared memory.
pub mod ring {
    pub const REO2SW0: usize = 0;
    pub const REO2SW1: usize = 1;
    pub const SW2REO: usize = 16;
    pub const REO_CMD: usize = 20;
    pub const REO_STATUS: usize = 21;
    pub const SW2TCL1: usize = 24;
    pub const TCL_CMD: usize = 40;
    pub const TCL_STATUS: usize = 42;
    pub const CE_SRC: usize = 64;
    pub const CE_DST: usize = 81;
    pub const CE_STATUS: usize = 100;
    pub const WBM_IDLE_LINK: usize = 120;
    pub const SW2WBM_RELEASE: usize = 121;
    pub const WBM2SW0: usize = 128;
    /// The ring of receive errors.
    pub const WBM2SW3: usize = 131;
    /// Rings the radio's processor serves start here; their pointers of
    /// ours are in memory.
    pub const LMAC: usize = 160;
    /// The buffers the host gives to the firmware.
    pub const SW2RXDMA_BUF0: usize = 160;
    /// The rings of one MAC are this far from the next one's.
    pub const LMAC_RINGS: usize = 7;
    /// The rings the firmware fills for each MAC.
    pub const MAC_BUF: usize = 161;
    pub const RXDMA2SW0: usize = 185;
    pub const COUNT: usize = 204;
}

pub const REO: usize = 0x00a3_8000;
pub const TCL: usize = 0x00a4_4000;
pub const WBM: usize = 0x00a3_4000;
const CE_SRC_BASE: usize = 0x01b8_0000;
const CE_DST_BASE: usize = 0x01b8_1000;
/// The transmit banks, one word each.
pub const TCL_BANK: usize = 0x00a4_408c;

/// The registers of a ring: its set-up block and its head pointer (the
/// tail pointer is the next word).
pub fn ring_regs(id: usize) -> Option<(usize, usize)> {
    Some(match id {
        ring::REO2SW0 => (REO + 0x8a4, REO + 0x3088),
        1..=4 => (REO + 0x4e4 + (id - 1) * 0x78, REO + 0x3048 + (id - 1) * 8),
        ring::SW2REO => (REO + 0x304, REO + 0x3028),
        ring::REO_CMD => (REO + 0x28c, REO + 0x3020),
        ring::REO_STATUS => (REO + 0xa84, REO + 0x30a8),
        ring::SW2TCL1 => (TCL + 0x900, TCL + 0x2000),
        ring::TCL_CMD => (TCL + 0xb58, TCL + 0x2028),
        ring::TCL_STATUS => (TCL + 0xd38, TCL + 0x2048),
        64..=75 => {
            let b = CE_SRC_BASE + (id - ring::CE_SRC) * 0x2000;
            (b, b + 0x400)
        }
        81..=92 => {
            let b = CE_DST_BASE + (id - ring::CE_DST) * 0x2000;
            (b, b + 0x400)
        }
        100..=111 => {
            let b = CE_DST_BASE + (id - ring::CE_STATUS) * 0x2000;
            (b + 0x58, b + 0x408)
        }
        ring::WBM_IDLE_LINK => (WBM + 0xd3c, WBM + 0x30b8),
        ring::SW2WBM_RELEASE => (WBM + 0x37c, WBM + 0x3010),
        128..=132 => {
            let n = id - ring::WBM2SW0;
            (WBM + 0xe08 + n * 0x78, WBM + 0x30c8 + n * 8)
        }
        _ => return None,
    })
}

/// Received frames spread over the four receive rings by hash, 4 bits a
/// slot.
pub const REO_HASH_MAP: u32 = 0x4321_4321;
/// The four aging thresholds (BE, BK, VI, VO), in microseconds.
pub const REO_AGING: [u32; 4] = [100_000, 100_000, 100_000, 40_000];

// ---------------------------------------------------------------------
// Buffer addresses and descriptors

/// Who gets a buffer back.
pub const RBM_IDLE_DESC: u32 = 1;
pub const RBM_SW0: u32 = 5;
pub const RBM_SW1: u32 = 6;

/// A buffer address entry: the address, its owner and our cookie.
pub fn buf_addr(paddr: u64, rbm: u32, cookie: u32) -> [u32; 2] {
    [paddr as u32, (paddr >> 32) as u32 & 0xff | rbm << 8 | cookie << 12]
}
/// (address, owner, cookie).
pub fn buf_addr_get(w: [u32; 2]) -> (u64, u32, u32) {
    (u64::from(w[0]) | u64::from(w[1] & 0xff) << 32, w[1] >> 8 & 0xf, w[1] >> 12)
}

/// The buffers a link descriptor holds: cookies, up to the first empty one.
pub fn link_buffers(d: &[u8]) -> Vec<u32> {
    let w = |o| le32(d, o).unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..6 {
        let o = 32 + i * 16;
        let (addr, _, cookie) = buf_addr_get([w(o), w(o + 4)]);
        if addr == 0 {
            break;
        }
        out.push(cookie);
    }
    out
}

/// The bank every data frame uses: raw frames (encapsulation 0), no
/// encryption by the card (type 7), station address search, the vdev
/// checked.
pub const BANK: u32 = 7 << 3 | 1 << 11 | 1 << 14;

/// What the peer map says of the peer, for the frames sent to it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ast {
    pub index: u16,
    pub hash: u16,
}

/// A frame to send, raw and not encrypted by the card, in bank 0.
pub fn tcl_data(paddr: u64, id: u32, len: usize, tid: u8, vdev: u32, ast: Ast) -> [u32; 8] {
    let b = buf_addr(paddr, RBM_SW0, id);
    // Metadata: of a vdev (bit 0), its number.
    let meta = 1 | vdev << 2;
    [
        b[0],
        b[1],
        // A buffer, bank 0.
        0,
        meta << 16,
        len as u32 & 0xffff,
        // The TID given here.
        1 | u32::from(tid & 15) << 4 | vdev << 24,
        u32::from(ast.index) | u32::from(ast.hash & 0xf) << 20,
        0,
    ]
}

/// The frame a transmit completion is about. None if the card says it put
/// the cookie elsewhere (its conversion is not set up).
pub fn tx_done_id(e: &[u32]) -> Option<u32> {
    (e[2] >> 30 & 1 == 0).then(|| buf_addr_get([e[0], e[1]]).2)
}

pub const REO_QUEUE: usize = 512;
/// The queue descriptor of one TID: the Wi-Fi 6 one, with "ignore the
/// A-MPDU flag" two bits further up.
pub fn reo_queue(tid: u32) -> [u32; 128] {
    let mut w = ath11k_fw::hal::reo_queue(tid);
    w[2] = w[2] & !(1 << 25) | 1 << 27;
    w
}

// ---------------------------------------------------------------------
// Received frames

/// The receive descriptor in front of a frame: the end-of-MSDU words at 0,
/// the start-of-MPDU words at 144, the 802.11 header copy at 272.
pub const RX_DESC: usize = 400;
pub const MPDU_START_AT: usize = 144;
pub const PKT_HDR_AT: usize = 272;
/// Where its fields are.
const L3_PAD: usize = 50;
const MSDU_LEN: usize = 80;
const DECAP: usize = 84;
const ERRORS: usize = 128;
pub const DONE: usize = 132;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RxInfo {
    /// Where the frame starts in its first buffer, and its whole length.
    pub at: usize,
    pub len: usize,
    pub raw: bool,
    pub bad: bool,
}

/// What the card wrote in front of a frame, or None if it is not finished.
/// The words that describe the whole frame are in its last buffer.
pub fn rx_info(last: &[u8]) -> Option<RxInfo> {
    let w = |o| le32(last, o).unwrap_or(0);
    if w(DONE) >> 31 == 0 {
        return None;
    }
    // A-MSDU, overflow, MSDU and MPDU length, TKIP MIC, decryption, FCS.
    const BAD: u32 = 1 << 12 | 1 << 16 | 1 << 17 | 1 << 27 | 1 << 28 | 1 << 29 | 1 << 31;
    Some(RxInfo {
        at: RX_DESC + (w(L3_PAD - 2) >> 26 & 3) as usize,
        len: (w(MSDU_LEN) & 0x3fff) as usize,
        raw: w(DECAP) >> 8 & 3 == 0,
        bad: w(ERRORS) & BAD != 0,
    })
}

/// One frame out of its buffers, without its checksum.
pub fn rx_frame(bufs: &[Vec<u8>]) -> Option<Vec<u8>> {
    let i = rx_info(bufs.last()?)?;
    let mut f = Vec::with_capacity(i.len);
    for (n, b) in bufs.iter().enumerate() {
        let at = if n == 0 { i.at } else { RX_DESC };
        let left = i.len.saturating_sub(f.len());
        let room = b.len().saturating_sub(at);
        f.extend_from_slice(&b[at.min(b.len())..][..left.min(room)]);
    }
    if i.bad || !i.raw || f.len() != i.len || f.len() < 24 + 4 {
        return None;
    }
    f.truncate(i.len - 4);
    Some(f)
}

/// An entry of a receive ring: buffer, whether the frame goes on in the
/// next one, and whether it is here by the routing (not as an error).
pub fn reo_entry(e: &[u32]) -> (u32, bool, bool) {
    let cookie = buf_addr_get([e[0], e[1]]).2;
    (cookie, e[4] & 1 << 2 != 0, e[7] >> 1 & 3 == 1)
}

/// An entry of the exception ring names a list of buffers (not a buffer).
pub fn reo_is_link(e: &[u32]) -> bool {
    e[7] & 1 != 0
}

// ---------------------------------------------------------------------
// HTT

pub mod htt {
    use super::{Ast, MPDU_START_AT, PKT_HDR_AT, RX_DESC};
    use crate::le32;
    pub use ath11k_fw::hal::htt::{
        parse_version, srng_setup, version_req, Srng, HOST_TO_FW_RXBUF, HW_TO_SW, RX_HOST_BUF, RX_NON_MON_DEST, SW_TO_HW, SW_TO_SW,
        T2H_PEER_MAP, T2H_PEER_MAP2, T2H_VERSION_CONF,
    };

    pub const T2H_PEER_MAP3: u32 = 0x2b;

    /// PEER_MAP in its three versions: the address the firmware now knows,
    /// and how to search for it.
    pub fn parse_peer_map(m: &[u8]) -> Option<([u8; 6], Ast)> {
        if m.len() < 12 {
            return None;
        }
        let w = |o| le32(m, o).unwrap_or(0);
        let (lo, hi) = (w(4).to_le_bytes(), w(8).to_le_bytes());
        let ast = match u32::from(m[0]) {
            T2H_PEER_MAP => Ast::default(),
            T2H_PEER_MAP2 => Ast { index: (w(8) >> 16) as u16, hash: w(12) as u16 },
            T2H_PEER_MAP3 => Ast { index: (w(0) >> 16) as u16, hash: 0 },
            _ => return None,
        };
        Some(([lo[0], lo[1], lo[2], lo[3], hi[0], hi[1]], ast))
    }

    /// RX_RING_SELECTION_CFG for one MAC's buffer ring: which parts of the
    /// descriptor to write (start of MPDU, the frame, end of MSDU), and
    /// which frames (BlockAck requests; data, group, unicast and null).
    pub fn rx_ring_selection(mac: u32) -> [u32; 17] {
        let mut m = [0u32; 17];
        // The host's buffer ring (0), offsets given.
        m[0] = 0xc | (mac + 1) << 8 | RX_HOST_BUF << 16 | 1 << 26;
        m[1] = super::RX_BUF as u32;
        m[4] = 1 << 24;
        m[5] = 1 << 18 | 1 << 21 | 1 << 24;
        m[6] = 1 | 1 << 2 | 1 << 3;
        m[7] = RX_DESC as u32 | (PKT_HDR_AT as u32) << 16;
        m[8] = (MPDU_START_AT as u32) << 16;
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings() {
        // Every ring used has registers, and no two share them.
        let all: Vec<_> = (0..ring::COUNT).filter_map(ring_regs).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(all[..i].iter().all(|b| a.0 != b.0 && a.1 != b.1), "{a:x?}");
        }
        assert_eq!(ring_regs(ring::REO2SW1 + 1), Some((REO + 0x55c, REO + 0x3050)));
        assert_eq!(ring_regs(ring::WBM2SW3), Some((WBM + 0xf70, WBM + 0x30e0)));
        assert_eq!(ring::MAC_BUF + ring::LMAC_RINGS, 168);
        assert!(ring_regs(ring::SW2RXDMA_BUF0).is_none());
    }

    #[test]
    fn descriptors() {
        let w = buf_addr(0x12_3456_7880, RBM_SW1, 0x1234);
        assert_eq!(w, [0x3456_7880, 0x12 | 6 << 8 | 0x1234 << 12]);
        assert_eq!(buf_addr_get(w), (0x12_3456_7880, 6, 0x1234));
        let t = tcl_data(0x1000, 63, 100, 6, 1, Ast { index: 9, hash: 3 });
        assert_eq!(t[1], 5 << 8 | 63 << 12);
        assert_eq!((t[3], t[4], t[5], t[6]), (5 << 16, 100, 1 | 6 << 4 | 1 << 24, 9 | 3 << 20));
        assert_eq!(tx_done_id(&[t[0], t[1], 0]), Some(63));
        assert_eq!(tx_done_id(&[t[0], t[1], 1 << 30]), None);
        assert_eq!(BANK, 0x4838);
        let q = reo_queue(5);
        assert_eq!((q[2] >> 27 & 1, q[2] >> 25 & 1, q[2] >> 11 & 0x3ff), (1, 0, 63));
        assert_eq!(reo_entry(&[0, 7 << 12, 0, 0, 4, 0, 0, 1 << 1]), (7, true, true));
        assert!(reo_is_link(&[0, 0, 0, 0, 0, 0, 0, 1]));
        let mut d = [0u8; 128];
        let a = buf_addr(0x1000, RBM_SW1, 10);
        d[32..36].copy_from_slice(&a[0].to_le_bytes());
        d[36..40].copy_from_slice(&a[1].to_le_bytes());
        assert_eq!(link_buffers(&d), [10]);
    }

    fn put(b: &mut [u8], o: usize, v: u32) {
        b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn received_frames() {
        // 3000 bytes over two buffers, two bytes of padding.
        let mut a = std::vec![0u8; RX_BUF];
        let mut b = std::vec![0u8; RX_BUF];
        put(&mut b, 80, 3000);
        put(&mut b, 48, 2 << 10 << 16);
        a[RX_DESC + 2..].fill(1);
        b[RX_DESC..].fill(2);
        assert!(rx_frame(&[a.clone(), b.clone()]).is_none());
        put(&mut b, 132, 1 << 31);
        let f = rx_frame(&[a.clone(), b.clone()]).unwrap();
        let n = RX_BUF - RX_DESC - 2;
        assert_eq!(f.len(), 2996);
        assert!(f[..n].iter().all(|&x| x == 1) && f[n..].iter().all(|&x| x == 2));
        // A bad checksum, then a frame that is not raw.
        put(&mut b, 128, 1 << 31);
        assert!(rx_frame(&[a.clone(), b.clone()]).is_none());
        put(&mut b, 128, 0);
        put(&mut b, 84, 1 << 8);
        assert!(rx_frame(&[a, b]).is_none());
    }

    #[test]
    fn htt_messages() {
        let mut m = [0u8; 16];
        put(&mut m, 0, 0x1e | 7 << 16);
        put(&mut m, 4, u32::from_le_bytes([1, 2, 3, 4]));
        put(&mut m, 8, 5 | 6 << 8 | 0x22 << 16);
        put(&mut m, 12, 9);
        assert_eq!(htt::parse_peer_map(&m), Some(([1, 2, 3, 4, 5, 6], Ast { index: 0x22, hash: 9 })));
        m[0] = 0x2b;
        assert_eq!(htt::parse_peer_map(&m).map(|p| p.1), Some(Ast { index: 7, hash: 0 }));
        assert_eq!(htt::parse_peer_map(&m[..8]), None);
        let s = htt::rx_ring_selection(1);
        assert_eq!((s[0], s[1], s[6], s[7], s[8], s[9]), (0x0400_020c, 2048, 0xd, 400 | 272 << 16, 144 << 16, 0));
    }
}
