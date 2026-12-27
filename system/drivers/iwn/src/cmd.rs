//! The commands' payloads, as bytes.

use crate::rate::RATES;
use alloc::vec::Vec;

pub const RXON: u8 = 16;
pub const EDCA: u8 = 19;
pub const TIMING: u8 = 20;
pub const ADD_NODE: u8 = 24;
pub const TX_DATA: u8 = 28;
pub const LINK_QUALITY: u8 = 78;
pub const WIMAX_COEX: u8 = 90;
pub const CALIB_CONFIG: u8 = 101;
pub const SET_POWER_MODE: u8 = 119;
pub const TXPOWER_DBM: u8 = 149;
pub const TX_ANT_CONFIG: u8 = 152;
pub const BT_COEX: u8 = 155;
pub const SET_CRITICAL_TEMP: u8 = 164;
pub const SET_SENSITIVITY: u8 = 168;
pub const PHY_CALIB: u8 = 176;

/// Node numbers in the firmware's table.
pub const ID_BSS: u8 = 0;
pub const ID_BROADCAST: u8 = 15;

/// The transmit header before the 802.11 one.
pub const TX_HEADER: usize = 56;

const RFLAG_CCK: u8 = 1 << 1;
const TX_NEED_ACK: u32 = 1 << 3;
const TX_LINKQ: u32 = 1 << 4;
const TX_NEED_PADDING: u32 = 1 << 20;

struct Out<const N: usize>([u8; N]);

impl<const N: usize> Out<N> {
    fn new() -> Self {
        Out([0; N])
    }
    fn b(mut self, at: usize, v: &[u8]) -> Self {
        self.0[at..at + v.len()].copy_from_slice(v);
        self
    }
    fn u8(self, at: usize, v: u8) -> Self {
        self.b(at, &[v])
    }
    fn u16(self, at: usize, v: u16) -> Self {
        self.b(at, &v.to_le_bytes())
    }
    fn u32(self, at: usize, v: u32) -> Self {
        self.b(at, &v.to_le_bytes())
    }
}

/// What the receiver is set to.
pub struct Receiver {
    pub mac: [u8; 6],
    pub bssid: [u8; 6],
    pub channel: u8,
    /// The association number, once associated.
    pub aid: Option<u16>,
    pub rx_antennas: u8,
}

pub fn rxon(r: &Receiver) -> [u8; 50] {
    let chains = r.rx_antennas.count_ones() as u16;
    let mut filter = 1 << 2 | 1 << 6; // multicast, and beacons of any network
    if r.bssid == [0; 6] {
        filter |= 1 << 0; // looking around: everything
    }
    if r.aid.is_some() {
        filter |= 1 << 5; // our network
    }
    Out::new()
        .b(0, &r.mac)
        .b(8, &r.bssid)
        .b(16, &r.mac)
        .u8(24, 3) // station
        .u16(26, u16::from(r.rx_antennas) << 1 | chains << 10 | chains << 12)
        .u8(28, if r.aid.is_some() { 0x15 } else { 0xff })
        .u8(29, 0x0f)
        .u16(30, r.aid.unwrap_or(0) & 0x3fff)
        .u32(32, 1 << 0 | 1 << 2 | 1 << 15 | 1 << 30) // 2.4 GHz, automatic, TSF, CTS to self
        .u32(36, filter)
        .u8(40, r.channel)
        .b(42, &[0xff; 3])
        .0
}

/// The standard's default parameters for the four classes, by hardware FIFO
/// (background, best effort, video, voice).
pub fn edca() -> [u8; 36] {
    let mut o = Out::new().u32(0, 1);
    for (i, (min, max, aifs, txop)) in [(15, 1023, 7, 0), (15, 1023, 3, 0), (7, 15, 2, 3008), (3, 7, 2, 1504)].into_iter().enumerate() {
        let at = 4 + i * 8;
        o = o.u16(at, min).u16(at + 2, max).u8(at + 4, aifs).u16(at + 6, txop);
    }
    o.0
}

/// `tsf`: the time in the network's last beacon; `interval` in units of
/// 1024 us.
pub fn timing(tsf: u64, interval: u16) -> [u8; 20] {
    let interval = if interval == 0 { 100 } else { interval };
    let us = u64::from(interval) * 1024;
    Out::new().b(0, &tsf.to_le_bytes()).u16(8, interval).u32(12, (us - tsf % us) as u32).u16(16, 10).0
}

pub fn add_node(id: u8, mac: &[u8; 6]) -> [u8; 92] {
    Out::new().b(4, mac).u8(12, id).0
}

/// The rates tried one after the other: from `first` (an index in `RATES`)
/// down, the slowest for the rest.
pub fn link_quality(id: u8, first: usize, antenna: u8) -> [u8; 88] {
    let mut o = Out::new().u8(0, id).u8(6, antenna).u8(7, 3).u16(12, 4000).u8(14, 3).u8(15, 1);
    for i in 0..16 {
        let (_, plcp, cck) = RATES[first.min(RATES.len() - 1).saturating_sub(i)];
        o = o.u8(20 + i * 4, plcp).u8(21 + i * 4, rate_flags(cck, antenna));
    }
    o.0
}

fn rate_flags(cck: bool, antenna: u8) -> u8 {
    antenna << 6 | if cck { RFLAG_CCK } else { 0 }
}

pub fn tx_power(half_dbm: i8) -> [u8; 4] {
    [half_dbm as u8, 1 << 6, 0x7f, 0]
}

pub fn bt_coex() -> [u8; 12] {
    Out::new().u8(0, 3).u8(1, 30).u8(2, 5).0
}

pub fn critical_temperature(celsius: u32) -> [u8; 12] {
    Out::new().u32(8, celsius).0
}

/// Always awake.
pub fn power_mode(aspm_l0s: bool) -> [u8; 36] {
    Out::new().u16(0, if aspm_l0s { 0 } else { 1 << 3 }).0
}

pub fn calib_config() -> [u8; 92] {
    let all = u32::MAX;
    Out::new().u32(0, all).u32(4, all).u32(8, all).u32(40, all).0
}

pub fn crystal(word: u32) -> [u8; 8] {
    [15, 0, 1, 1, word as u8, (word >> 16) as u8, 0, 0]
}

pub fn initial_gains() -> [u8; 8] {
    [18, 0, 1, 1, 0, 0, 0, 0]
}

/// Detection thresholds at their starting values.
pub fn sensitivity(enhanced: bool) -> Vec<u8> {
    let base = [1u16, 95, 95, 120, 240, 170, 90, 170, 190, 390, 125, 62];
    let more = [0u16, 0, 0, 668, 4, 486, 37, 853, 4, 476, 99, 0];
    let more = if enhanced { &more[..] } else { &[] };
    base.iter().chain(more).flat_map(|v| v.to_le_bytes()).collect()
}

/// The transmit command for `frame`: the header, the 802.11 header and its
/// padding. The rest of the frame follows as it is, from the length also
/// returned. `phys`: where the command (with its 4-byte header) will be.
pub fn transmit(frame: &[u8], associated: bool, antenna: u8, phys: u64) -> (Vec<u8>, usize, u8) {
    let kind = frame[0] & 0x0c;
    let qos = kind == 0x08 && frame[0] & 0x80 != 0;
    let head = if qos { 26 } else { 24 }.min(frame.len());
    let unicast = frame[4] & 1 == 0;
    let to_node = kind == 0x08 && unicast && associated;
    let id = if to_node { ID_BSS } else { ID_BROADCAST };
    let mut flags = 0;
    if unicast {
        flags |= TX_NEED_ACK;
    }
    if to_node {
        flags |= TX_LINKQ;
    }
    if !head.is_multiple_of(4) {
        flags |= TX_NEED_PADDING;
    }
    let timeout = match frame[0] & 0xfc {
        0x00 | 0x20 => 3,
        _ if kind == 0 => 2,
        _ => 0,
    };
    let (_, plcp, cck) = RATES[0];
    let scratch = phys + 12;
    let o = Out::<TX_HEADER>::new()
        .u16(0, frame.len() as u16)
        .u32(4, flags)
        .u8(12, plcp)
        .u8(13, rate_flags(cck, antenna))
        .u8(16, id)
        .u32(40, u32::MAX)
        .u32(44, scratch as u32)
        .u8(48, (scratch >> 32) as u8)
        .u8(49, 60)
        .u8(50, 15)
        .u8(51, if qos { frame[24] & 0xf } else { 8 })
        .u16(52, timeout);
    let mut out = o.0.to_vec();
    out.extend_from_slice(&frame[..head]);
    out.resize(out.len().next_multiple_of(4), 0);
    (out, head, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiver() {
        let mut r = Receiver { mac: [2, 0, 0, 0, 0, 1], bssid: [0; 6], channel: 6, aid: None, rx_antennas: 3 };
        let c = rxon(&r);
        assert_eq!((c[24], c[40], c[28], c[36]), (3, 6, 0xff, 0x45));
        assert_eq!(u16::from_le_bytes([c[26], c[27]]), 6 | 2 << 10 | 2 << 12);
        r.bssid = [4; 6];
        r.aid = Some(0xc001);
        let c = rxon(&r);
        assert_eq!((c[30], c[31], c[36]), (1, 0, 0x64));
    }

    #[test]
    fn next_beacon() {
        let c = timing(102_400 * 3 + 5, 100);
        assert_eq!(u32::from_le_bytes(c[12..16].try_into().unwrap()), 102_395);
        assert_eq!(timing(0, 0)[8], 100);
    }

    #[test]
    fn retry_table() {
        let c = link_quality(0, 5, 2);
        assert_eq!((c[20], c[21]), (0x7, 0x80));
        assert_eq!((c[40], c[41]), (10, 0x82));
        assert_eq!((c[80], c[81]), (10, 0x82));
    }

    #[test]
    fn frames() {
        let mut f = alloc::vec![0u8; 60];
        f[0] = 0x88;
        f[24] = 5;
        let (c, head, id) = transmit(&f, true, 2, 0x1_0000_0000);
        assert_eq!((c.len(), head, id), (56 + 28, 26, ID_BSS));
        assert_eq!(u32::from_le_bytes(c[4..8].try_into().unwrap()), TX_NEED_ACK | TX_LINKQ | TX_NEED_PADDING);
        assert_eq!((c[0], c[44], c[48], c[51]), (60, 12, 1, 5));
        f[0] = 0x40;
        f[4] = 0xff;
        let (c, head, id) = transmit(&f, true, 2, 0);
        assert_eq!((c.len(), head, id, c[4], c[51], c[52]), (80, 24, ID_BROADCAST, 0, 8, 2));
    }

    #[test]
    fn sizes() {
        assert_eq!((sensitivity(false).len(), sensitivity(true).len()), (24, 48));
        assert_eq!(edca()[12..20], [15, 0, 0xff, 3, 3, 0, 0, 0]);
    }
}
