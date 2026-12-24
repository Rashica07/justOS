//! The DMA descriptors: buffer descriptors of the rings (pci.h), the short
//! descriptor in front of a firmware command (core.c,
//! rtw89_core_fill_txdesc_fwcmd_v2), the version 2 receive descriptor.

use crate::fw::le32;

/// struct rtw89_rxdesc_short_v2, the chip's h2c_desc_size.
pub const FWCMD_DESC_LEN: usize = 24;
/// RTW89_CORE_RX_TYPE_H2C and _FWDL, and the received kinds.
pub const TYPE_H2C: u32 = 13;
pub const TYPE_FWDL: u32 = 14;
pub const RX_C2H: u32 = 10;

/// The descriptor of a firmware command of `len` bytes, or (`fwdl`) of a
/// piece of firmware.
pub fn fwcmd(len: usize, fwdl: bool) -> [u8; FWCMD_DESC_LEN] {
    let kind = if fwdl { TYPE_FWDL } else { TYPE_H2C };
    let mut d = [0; FWCMD_DESC_LEN];
    d[..4].copy_from_slice(&((len as u32 & 0x3FFF) | kind << 24).to_le_bytes());
    d
}

/// struct rtw89_pci_tx_bd_32: length, LS and the address's bits 32-39.
pub fn txbd(len: usize, dma: u64) -> [u8; 8] {
    bd(len, 1 << 14, dma)
}

/// struct rtw89_pci_rx_bd_32: a buffer of `size` bytes.
pub fn rxbd(size: usize, dma: u64) -> [u8; 8] {
    bd(size, 0, dma)
}

fn bd(len: usize, flags: u16, dma: u64) -> [u8; 8] {
    let opt = flags | ((dma >> 32) as u16 & 0xFF) << 6;
    let mut b = [0u8; 8];
    b[..2].copy_from_slice(&(len as u16).to_le_bytes());
    b[2..4].copy_from_slice(&opt.to_le_bytes());
    b[4..].copy_from_slice(&(dma as u32).to_le_bytes());
    b
}

/// A received packet: its kind and where its payload is in the buffer. A
/// buffer starts with the word the card writes (FS bit 15, LS bit 14), then
/// the descriptor (24 bytes, or 40 when long), the
/// shift, driver info, PHY report and header conversion areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RxPacket {
    pub kind: u32,
    pub at: usize,
    pub len: usize,
}

/// struct rtw89_rxdesc_short_v2 and _long_v2.
const RXD_SHORT: usize = 24;
const RXD_LONG: usize = 40;

pub fn rx(buf: &[u8]) -> Option<RxPacket> {
    let info = le32(buf, 0)?;
    if info & (1 << 14) == 0 {
        return None;
    }
    let w0 = le32(buf, 4)?;
    let len = (w0 & 0x3FFF) as usize;
    let shift = ((w0 >> 14) & 0x3) as usize * 2;
    let drv = ((w0 >> 18) & 0x3) as usize * 8;
    let hdr_cnv = ((w0 >> 20) & 0x3) as usize * 16;
    let phy_rpt = ((w0 >> 22) & 0x3) as usize * 8;
    let rxd = if w0 & (1 << 31) != 0 { RXD_LONG } else { RXD_SHORT };
    let at = 4 + rxd + shift + drv + hdr_cnv + phy_rpt;
    (at.checked_add(len)? <= buf.len()).then_some(RxPacket { kind: (w0 >> 24) & 0x3F, at, len })
}

/// The entries the card filled in a receive ring of `len` entries, given
/// its index and the host's (rtw89_pci_dma_recalc with
/// rx_ring_eq_is_full): the first is the one after `wp`.
pub fn rx_filled(hw: u32, wp: u32, len: u32) -> u32 {
    if hw >= len {
        return 0;
    }
    (hw + len - (wp + 1) % len) % len
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        assert_eq!(&fwcmd(0x123, true)[..4], &[0x23, 0x01, 0, 14]);
        assert_eq!(fwcmd(8, false)[3], 13);
        assert_eq!(txbd(32, 0x2_1234_5678), [32, 0, 0x80, 0x40, 0x78, 0x56, 0x34, 0x12]);
        assert_eq!(rxbd(0x100, 0x1000), [0, 1, 0, 0, 0, 0x10, 0, 0]);
    }

    #[test]
    fn received() {
        let mut b = [0u8; 128];
        b[0..4].copy_from_slice(&(3u32 << 14 | 60).to_le_bytes());
        // 12 bytes of C2H, shift 2, driver info 8, short descriptor.
        b[4..8].copy_from_slice(&(12u32 | 1 << 14 | 1 << 18 | 10 << 24).to_le_bytes());
        assert_eq!(rx(&b), Some(RxPacket { kind: RX_C2H, at: 38, len: 12 }));
        b[4..8].copy_from_slice(&(200u32).to_le_bytes());
        assert_eq!(rx(&b), None);
    }

    #[test]
    fn ring() {
        assert_eq!(rx_filled(0, 63, 64), 0);
        assert_eq!(rx_filled(3, 63, 64), 3);
        assert_eq!(rx_filled(1, 62, 64), 2);
        assert_eq!(rx_filled(64, 62, 64), 0);
    }
}
