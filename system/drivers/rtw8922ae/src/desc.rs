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
pub const RX_WIFI: u32 = 0;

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

/// DMA channels (enum rtw89_tx_channel) and queue selectors (enum
/// rtw89_tx_qsel) this driver sends frames on, by rtw89_core_get_ch_dma.
pub const CH_ACH0: u32 = 0;
pub const CH_B0MG: u32 = 8;
pub const QSEL_BE: u32 = 0x00;
pub const QSEL_B0_MGMT: u32 = 0x12;

/// Hardware rates (enum rtw89_hw_rate).
pub const RATE_CCK1: u32 = 0x0;
pub const RATE_OFDM6: u32 = 0x4;
pub const RATE_OFDM12: u32 = 0x6;

/// struct rtw89_txwd_body_v2 and rtw89_txwd_info_v2.
const WD_WORDS: usize = 16;
/// struct rtw89_pci_tx_wp_info.
const WP_INFO_LEN: usize = 8;
/// struct rtw89_pci_tx_addr_info_32_v1, and the bytes one of them covers.
const ADDR_INFO_LEN: usize = 6;
const ADDR_INFO_MAX: usize = 2044;
const ADDR_INFO_NR: usize = 10;
/// RTW89_PCI_TXWD_PAGE_SIZE.
pub const WD_PAGE_LEN: usize = 128;

/// What the transmit descriptor of a frame says (the part of struct
/// rtw89_tx_desc_info this driver uses).
#[derive(Clone, Copy, Default, Debug)]
pub struct TxDesc {
    pub ch_dma: u32,
    pub qsel: u32,
    pub mac_id: u32,
    pub seq: u32,
    /// Send at `rate`, with no fallback to slower ones; else the firmware
    /// picks and `rate` is the slowest a retry may use.
    pub fixed: bool,
    pub rate: u32,
    /// Broadcast or multicast: no RTS.
    pub bmc: bool,
    /// Aggregation: at most how many frames less one, and the spacing the
    /// receiver needs.
    pub agg: Option<(u8, u8)>,
}

impl TxDesc {
    /// A management frame (rtw89_core_tx_update_mgmt_info). The version 2
    /// descriptor of rtw89 does not ask the card to number it: `seq` is the
    /// number in the frame's header.
    pub fn mgmt(rate: u32, seq: u32, bmc: bool) -> TxDesc {
        TxDesc { ch_dma: CH_B0MG, qsel: QSEL_B0_MGMT, seq, fixed: true, rate, bmc, ..TxDesc::default() }
    }

    /// A data frame on the best-effort queue
    /// (rtw89_core_tx_update_data_info).
    pub fn data(rate: u32, seq: u32, bmc: bool) -> TxDesc {
        TxDesc { ch_dma: CH_ACH0, qsel: QSEL_BE, seq, rate, bmc, ..TxDesc::default() }
    }

    /// rtw89_core_fill_txdesc_v2 with the WD info, for a frame of `len`
    /// bytes in `pieces` address entries.
    fn words(&self, len: usize, pieces: u32) -> [u32; WD_WORDS] {
        let (num, density) = self.agg.unwrap_or((0, 0));
        let mut w = [0u32; WD_WORDS];
        w[0] = 1 << 7 | (self.ch_dma & 0xF) << 16 | 1 << 22;
        w[1] = pieces << 26;
        w[2] = len as u32 & 0x3FFF | (self.agg.is_some() as u32) << 14 | (self.qsel & 0x3F) << 17 | (self.mac_id & 0xFF) << 24;
        w[3] = self.seq & 0xFFF;
        if self.fixed {
            w[7] = 1 << 31 | (self.rate & 0xFFF) << 16;
            w[8] = 1 << 10;
        } else {
            w[9] = (self.rate & 0xFFF) << 16;
        }
        w[9] |= num as u32;
        w[10] = (density as u32 & 0x7) << 18;
        w[12] = (!self.bmc as u32) << 27 | 1 << 31;
        w
    }
}

/// Fills a WD page (rtw89_pci_txwd_submit): the descriptor, the page's
/// number (`seq`, which the release report gives back) and where the frame
/// is (rtw89_pci_fill_txaddr_info_v1). Returns the page's length, or None
/// for a frame the address entries cannot cover.
pub fn wd_page(out: &mut [u8], desc: &TxDesc, seq: u16, len: usize, dma: u64) -> Option<usize> {
    let pieces = len.div_ceil(ADDR_INFO_MAX);
    let at = WD_WORDS * 4 + WP_INFO_LEN;
    let end = at + pieces * ADDR_INFO_LEN;
    if pieces == 0 || pieces > ADDR_INFO_NR || len > 0x3FFF || out.len() < end {
        return None;
    }
    for (i, v) in desc.words(len, pieces as u32).iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out[at - WP_INFO_LEN..at].fill(0);
    out[at - WP_INFO_LEN..at - WP_INFO_LEN + 2].copy_from_slice(&(seq | 1 << 15).to_le_bytes());
    for (i, e) in out[at..end].as_chunks_mut::<ADDR_INFO_LEN>().0.iter_mut().enumerate() {
        let from = i * ADDR_INFO_MAX;
        let part = (len - from).min(ADDR_INFO_MAX);
        let dma = dma + from as u64;
        let last = (i + 1 == pieces) as u16;
        let opt = part as u16 | ((dma >> 32) as u16 & 0xF) << 11 | last << 15;
        e[..2].copy_from_slice(&opt.to_le_bytes());
        e[2..].copy_from_slice(&(dma as u32).to_le_bytes());
    }
    Some(end)
}

/// The free slots of a transmit ring (rtw89_pci_get_avail_txbd_num): one
/// stays empty.
pub fn ring_free(len: u32, wp: u32, rp: u32) -> u32 {
    (rp + len - wp - 1) % len
}

/// The tag in the word the card writes at the start of a receive buffer.
pub fn rx_tag(buf: &[u8]) -> u32 {
    le32(buf, 0).map_or(0, |w| (w >> 16) & 0x1FFF)
}

/// The tag expected after `tag` (rtw89_pci_validate_rx_tag): 1 to 0x1FFF,
/// again from 1.
pub fn next_tag(tag: u32) -> u32 {
    if tag >= 0x1FFF {
        1
    } else {
        tag + 1
    }
}

/// A received packet (rtw89_core_query_rxdesc_v2): its kind and where its
/// payload is in the buffer. A buffer starts with the word the card writes
/// (LS bit 14), then the descriptor (24 bytes, or 40 when long), the shift,
/// driver info, PHY report and header conversion areas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RxPacket {
    pub kind: u32,
    pub at: usize,
    pub len: usize,
    /// For a frame (RX_WIFI): bad checksum, bad decryption check, decrypted
    /// by the card, addressed to this station, its rate and the PPDU it
    /// came in.
    pub crc_err: bool,
    pub icv_err: bool,
    pub hw_dec: bool,
    pub a1_match: bool,
    pub rate: u32,
    pub ppdu_cnt: u32,
    /// The signal in dBm, when the PHY's report says one.
    pub rssi: Option<i8>,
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
    if at + len > buf.len() {
        return None;
    }
    let w3 = le32(buf, 16)?;
    let w4 = le32(buf, 20)?;
    // rtw89_core_update_rx_status_by_ppdu's short form: quarters of a dB
    // above -110 dBm, in the eight bytes in front of the shift.
    let rssi = (phy_rpt == 8).then(|| le32(buf, 4 + rxd)).flatten().map(|w| (w & 0xFFF) as u16);
    let rssi = rssi.filter(|&r| r > 1 && r >> 2 <= 110).map(|r| ((r >> 2) as i16 - 110) as i8);
    Some(RxPacket {
        kind: (w0 >> 24) & 0x3F,
        at,
        len,
        crc_err: w3 & 1 << 6 != 0,
        icv_err: w3 & 1 << 7 != 0,
        hw_dec: w3 & 1 << 8 != 0,
        a1_match: w3 & 1 << 10 != 0,
        rate: w4 >> 20,
        ppdu_cnt: (w4 >> 8) & 0x7,
        rssi,
    })
}

/// A release report: the WD page, its queue and how the sending went (0:
/// acknowledged). The 8922A reports in the first format
/// (rtw89_pci_parse_rpp), not in the later _v1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rpp {
    pub seq: u32,
    pub qsel: u32,
    pub status: u32,
}

/// The release reports in a buffer of the report queue
/// (rtw89_pci_release_tx_skbs).
pub fn rpps(buf: &[u8]) -> impl Iterator<Item = Rpp> + '_ {
    let end = le32(buf, 0).map_or(0, |w| (w & 0x3FFF) as usize).min(buf.len());
    let body = rx(buf).and_then(|p| buf.get(p.at..end)).unwrap_or(&[]);
    body.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).map(|w| Rpp {
        seq: (w >> 16) & 0x7FFF,
        qsel: (w >> 8) & 0x1F,
        status: (w >> 13) & 0x7,
    })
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
        assert_eq!(rx(&b), Some(RxPacket { kind: RX_C2H, at: 38, len: 12, ..RxPacket::default() }));
        b[4..8].copy_from_slice(&(200u32).to_le_bytes());
        assert_eq!(rx(&b), None);
    }

    #[test]
    fn frame() {
        let mut b = [0u8; 128];
        b[0..4].copy_from_slice(&(7u32 << 16 | 1 << 14 | 80).to_le_bytes());
        // Long descriptor, 8 bytes of PHY report.
        b[4..8].copy_from_slice(&(30u32 | 1 << 22 | 1 << 31).to_le_bytes());
        b[16..20].copy_from_slice(&(1u32 << 8 | 1 << 10).to_le_bytes());
        b[20..24].copy_from_slice(&(0x10Fu32 << 20 | 5 << 8).to_le_bytes());
        let p = rx(&b).unwrap();
        assert_eq!((p.kind, p.at, p.len, p.rate, p.ppdu_cnt), (RX_WIFI, 52, 30, 0x10F, 5));
        assert!(p.hw_dec && p.a1_match && !p.crc_err && !p.icv_err);
        assert_eq!(p.rssi, None);
        // 60 dB and a half above -110 dBm; the other bits are not ours.
        b[44..48].copy_from_slice(&(242u32 | 0xF000).to_le_bytes());
        assert_eq!(rx(&b).unwrap().rssi, Some(-50));
        b[44..48].copy_from_slice(&(444u32).to_le_bytes());
        assert_eq!(rx(&b).unwrap().rssi, None);
        assert_eq!(rx_tag(&b), 7);
        assert_eq!((next_tag(0), next_tag(7), next_tag(0x1FFF)), (1, 8, 1));
    }

    #[test]
    fn page() {
        let w = |b: &[u8], i: usize| le32(b, i * 4).unwrap();
        let mut b = [0xFFu8; WD_PAGE_LEN];
        let mut d = TxDesc::mgmt(RATE_OFDM6, 0x123, false);
        d.mac_id = 2;
        assert_eq!(wd_page(&mut b, &d, 5, 60, 0x2_1234_5678), Some(78));
        assert_eq!(w(&b, 0), 0x0048_0080);
        assert_eq!(w(&b, 1), 1 << 26);
        assert_eq!(w(&b, 2), 2 << 24 | 0x12 << 17 | 60);
        assert_eq!((w(&b, 3), w(&b, 7), w(&b, 8)), (0x123, 0x8004_0000, 0x400));
        assert_eq!((w(&b, 9), w(&b, 12)), (0, 0x8800_0000));
        assert_eq!(&b[64..78], &[5, 0x80, 0, 0, 0, 0, 0, 0, 60, 0x90, 0x78, 0x56, 0x34, 0x12]);

        // Two pieces; the firmware's rate, aggregated.
        let d = TxDesc { agg: Some((63, 5)), ..TxDesc::data(RATE_CCK1, 1, true) };
        assert_eq!(wd_page(&mut b, &d, 0, 3000, 0x1000), Some(84));
        assert_eq!((w(&b, 1), w(&b, 2)), (2 << 26, 1 << 14 | 3000));
        assert_eq!((w(&b, 7), w(&b, 8), w(&b, 9), w(&b, 10)), (0, 0, 63, 5 << 18));
        assert_eq!(w(&b, 12), 1 << 31);
        assert_eq!(&b[72..84], &[0xFC, 0x07, 0, 0x10, 0, 0, 0xBC, 0x83, 0xFC, 0x17, 0, 0]);
        assert_eq!(wd_page(&mut b, &d, 0, 0, 0), None);
        assert_eq!(wd_page(&mut b[..80], &d, 0, 3000, 0), None);
    }

    #[test]
    fn reports() {
        let mut b = [0u8; 64];
        b[0..4].copy_from_slice(&(3u32 << 14 | 36).to_le_bytes());
        b[4..8].copy_from_slice(&(8u32).to_le_bytes());
        b[28..32].copy_from_slice(&(9u32 << 16 | 0x12 << 8 | 1).to_le_bytes());
        b[32..36].copy_from_slice(&(10u32 << 16 | 1 << 13).to_le_bytes());
        let mut r = rpps(&b);
        assert_eq!(r.next(), Some(Rpp { seq: 9, qsel: QSEL_B0_MGMT, status: 0 }));
        assert_eq!(r.next(), Some(Rpp { seq: 10, qsel: QSEL_BE, status: 1 }));
        assert_eq!(r.next(), None);
        assert_eq!(rpps(&[0; 8]).count(), 0);
    }

    #[test]
    fn ring() {
        assert_eq!((ring_free(64, 0, 0), ring_free(64, 63, 0), ring_free(64, 2, 5)), (63, 0, 2));
        assert_eq!(rx_filled(0, 63, 64), 0);
        assert_eq!(rx_filled(3, 63, 64), 3);
        assert_eq!(rx_filled(1, 62, 64), 2);
        assert_eq!(rx_filled(64, 62, 64), 0);
    }
}
