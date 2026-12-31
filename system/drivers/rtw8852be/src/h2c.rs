//! The bodies of the firmware commands the driver sends after the
//! download (the H2C header comes from [`crate::desc::H2cSeq`]), and the
//! header of what the firmware sends back (C2H).
//!
//! Layouts from the Linux rtw89 driver (fw.c, fw.h, cam.c, cam.h, phy.c),
//! Copyright(c) 2019-2022 Realtek Corporation, used under BSD-3-Clause;
//! written again in Rust, no code copied.

use crate::desc::{field, get, CAT_MAC, CAT_OUTSRC};
use alloc::vec::Vec;

/// One command: category, class, function, whether the firmware should
/// say it is done, and the body.
pub struct Cmd {
    pub cat: u32,
    pub class: u32,
    pub func: u32,
    pub dack: bool,
    pub body: Vec<u8>,
}

fn words(w: &[u32]) -> Vec<u8> {
    let mut v = Vec::with_capacity(w.len() * 4);
    for x in w {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v
}

// Classes and functions (fw.h).
pub const CL_MAC_ADDR_CAM_UPDATE: u32 = 6;
pub const FUNC_MAC_ADDR_CAM_UPD: u32 = 0;
pub const CL_MAC_FR_EXCHG: u32 = 5;
pub const FUNC_MAC_CCTLINFO_UD: u32 = 2;
/// The same table on the 8852C (h2c_cctl_func_id).
pub const FUNC_MAC_CCTLINFO_UD_V1: u32 = 0xA;
pub const CL_BA_CAM: u32 = 0xC;
pub const FUNC_MAC_BA_CAM: u32 = 0;
pub const CL_OUTSRC_RA: u32 = 1;
pub const FUNC_OUTSRC_RA_MACIDCFG: u32 = 0;
pub const CL_MAC_MEDIA_RPT: u32 = 8;
pub const FUNC_MAC_JOININFO: u32 = 0;
pub const FUNC_MAC_FWROLE_MAINTAIN: u32 = 4;
pub const CL_OUTSRC_RF_REG_A: u32 = 8;
pub const CL_OUTSRC_RF_REG_B: u32 = 9;

/// Entries of a radio table the firmware gets a copy of, per command
/// (RTW89_H2C_RF_PAGE_SIZE), and at most this many commands per path.
pub const RF_PAGE_SIZE: usize = 500;
pub const RF_PAGE_NUM: usize = 3;

/// The radio table entries the firmware keeps (rtw89_phy_config_rf_reg_v1:
/// every register from 0x100 up), as rtw89_phy_rf_reg_h2c sends them:
/// one word per entry, the address in bits 27:20 and the value in 19:0,
/// at most [`RF_PAGE_SIZE`] per command.
pub fn rf_reg_pages(path: u32, regs: &[(u32, u32)]) -> Vec<Cmd> {
    let class = if path == 0 { CL_OUTSRC_RF_REG_A } else { CL_OUTSRC_RF_REG_B };
    regs.chunks(RF_PAGE_SIZE)
        .take(RF_PAGE_NUM)
        .enumerate()
        .map(|(page, c)| {
            let w: Vec<u32> = c.iter().map(|&(a, d)| (a << 20) | (d & 0xFFFFF)).collect();
            Cmd { cat: CAT_OUTSRC, class, func: page as u32, dack: false, body: words(&w) }
        })
        .collect()
}

/// The station role of a port (rtw89_fw_h2c_role_maintain, RTW89_ROLE_CREATE
/// of a client, wifi role STATION).
pub fn role_maintain(mac_id: u8, port: u8) -> Cmd {
    const SELF_ROLE_CLIENT: u32 = 0;
    const UPD_MODE_CREATE: u32 = 0;
    const WIFI_ROLE_STATION: u32 = 1;
    let w0 = field(mac_id as u32, 7, 0)
        | field(SELF_ROLE_CLIENT, 9, 8)
        | field(UPD_MODE_CREATE, 12, 10)
        | field(WIFI_ROLE_STATION, 16, 13)
        | field(0, 18, 17)
        | field(port as u32, 21, 19);
    Cmd { cat: CAT_MAC, class: CL_MAC_MEDIA_RPT, func: FUNC_MAC_FWROLE_MAINTAIN, dack: true, body: words(&[w0]) }
}

/// Net types (RTW89_NET_TYPE_*).
pub const NET_TYPE_NO_LINK: u32 = 0;
pub const NET_TYPE_INFRA: u32 = 2;

/// Joined or left (rtw89_fw_h2c_join_info): `connected` false is the
/// "dis_conn" the driver sends right after creating the role.
pub fn join_info(mac_id: u8, port: u8, connected: bool) -> Cmd {
    const WIFI_ROLE_STATION: u32 = 1;
    let net = if connected { NET_TYPE_INFRA } else { NET_TYPE_NO_LINK };
    let w0 = field(mac_id as u32, 7, 0)
        | (!connected as u32) << 8
        | field(port as u32, 23, 21)
        | field(net, 25, 24)
        | field(WIFI_ROLE_STATION, 29, 26);
    Cmd { cat: CAT_MAC, class: CL_MAC_MEDIA_RPT, func: FUNC_MAC_JOININFO, dack: true, body: words(&[w0]) }
}

/// The hash the address CAM keeps of an address (rtw89_cam_addr_hash,
/// mask start 0): every byte XORed.
pub fn addr_hash(a: &[u8; 6]) -> u8 {
    a.iter().fold(0, |h, b| h ^ b)
}

/// The address CAM entry of the station (rtw89_cam_fill_addr_cam_info and
/// rtw89_cam_fill_bssid_cam_info, version 0 as on the 8852B): entry 0,
/// `own` is the card's address, `bssid` the access point's (zero before a
/// link). The entry makes the MAC answer frames sent to `own` (ACKs).
pub fn addr_cam(own: &[u8; 6], bssid: &[u8; 6], linked: bool, mac_id: u8, port: u8) -> Cmd {
    const ADDR_CAM_ENT_SIZE: u32 = 0x40;
    const BSSID_CAM_ENT_SIZE: u32 = 0x08;
    let net = if linked { NET_TYPE_INFRA } else { NET_TYPE_NO_LINK };
    let tma = bssid;
    let mut w = [0u32; 15];
    w[1] = field(0, 7, 0) | field(0, 15, 8) | field(ADDR_CAM_ENT_SIZE, 23, 16);
    w[2] = 1 | field(net, 2, 1) | field(addr_hash(own) as u32, 23, 16) | field(addr_hash(tma) as u32, 31, 24);
    w[3] = field(0, 5, 0);
    w[4] = u32::from_le_bytes([own[0], own[1], own[2], own[3]]);
    w[5] = u32::from_le_bytes([own[4], own[5], tma[0], tma[1]]);
    w[6] = u32::from_le_bytes([tma[2], tma[3], tma[4], tma[5]]);
    w[8] = field(mac_id as u32, 7, 0) | field(port as u32, 10, 8) | field(port as u32, 13, 11);
    w[12] = field(0, 7, 0) | field(0, 15, 8) | field(BSSID_CAM_ENT_SIZE, 23, 16);
    w[13] = linked as u32 | field(0x3F, 7, 2) | field(bssid[0] as u32, 23, 16) | field(bssid[1] as u32, 31, 24);
    w[14] = u32::from_le_bytes([bssid[2], bssid[3], bssid[4], bssid[5]]);
    Cmd { cat: CAT_MAC, class: CL_MAC_ADDR_CAM_UPDATE, func: FUNC_MAC_ADDR_CAM_UPD, dack: true, body: words(&w) }
}

/// The default CMAC control table of a MAC id (rtw89_fw_h2c_default_cmac_tbl,
/// two transmit paths as the 8852B has): eight data words, each followed
/// eight words later by the mask of the fields set. `c`: the 8852C, whose
/// table has another number and no transmit paths here. `one_path`: the
/// 8851B's single radio.
pub fn default_cmac_tbl(mac_id: u8, c: bool, one_path: bool) -> Cmd {
    let mut w = [0u32; 17];
    w[0] = field(mac_id as u32, 6, 0) | 1 << 7;
    // w1: MGQ_RPT_EN off.
    w[9] |= 1 << 21;
    if !c {
        // w5: TXPWR_MODE 0.
        w[13] |= field(0x7, 11, 9);
        // w6: both paths on, path A -> 0, path B -> 1, no antenna select
        // (__rtw89_fw_h2c_set_tx_path; one path: A alone).
        let (paths, map_b) = if one_path { (1, 0) } else { (3, 1) };
        w[6] = field(paths, 19, 16) | field(0, 21, 20) | field(map_b, 23, 22);
        w[14] |= field(0xF, 19, 16) | field(0xFF, 27, 20) | field(0xF, 31, 28);
    }
    // w7: Doppler and power tolerance 0.
    w[15] |= field(0x3, 19, 18) | field(0xF, 27, 24);
    cmac_cmd(&w, c)
}

fn cmac_cmd(w: &[u32; 17], c: bool) -> Cmd {
    let func = if c { FUNC_MAC_CCTLINFO_UD_V1 } else { FUNC_MAC_CCTLINFO_UD };
    Cmd { cat: CAT_MAC, class: CL_MAC_FR_EXCHG, func, dack: true, body: words(w) }
}

/// The CMAC control table once joined (rtw89_fw_h2c_assoc_cmac_tbl, without
/// the 802.11ax fields): the retries' lowest rates, the limits of the
/// descriptors, frames towards an access point, the port.
pub fn assoc_cmac_tbl(mac_id: u8, port: u8, ch: u8, c: bool) -> Cmd {
    let lowest = if ch > 14 { crate::desc::RATE_OFDM6 } else { crate::desc::RATE_CCK1 };
    let mut w = [0u32; 17];
    w[0] = field(mac_id as u32, 6, 0) | 1 << 7;
    // w1: DISRTSFB, DISDATAFB.
    w[1] = 1 << 25 | 1 << 26;
    w[9] = w[1];
    // w2: RTS_RTY_LOWEST_RATE, RTS_TXCNT_LMT_SEL 0.
    w[2] = field(lowest, 31, 28);
    w[10] = field(0xF, 31, 28) | 1 << 11;
    // w3: DATA_TXCNT_LMT_SEL 0.
    w[11] = 1 << 6;
    // w5: MULTI_PORT_ID.
    w[5] = field(port as u32, 2, 0);
    w[13] = field(7, 2, 0);
    // w6: BSR_QUEUE_SIZE_FORMAT, of 802.11ax only.
    w[14] = 1 << 13;
    // w7: ULDL.
    w[7] = 1 << 17;
    w[15] = 1 << 17;
    cmac_cmd(&w, c)
}

/// What the firmware's rate adaptation may use with an 802.11n access point
/// at 20 MHz (rtw89_phy_ra_sta_update, rtw89_phy_ra_assoc, rtw89_fw_h2c_ra).
/// `mcs` and `info`: what the access point receives and its HT
/// capabilities; `rssi` in dBm.
pub fn ra_ht(mac_id: u8, mcs: [u8; 4], info: u16, ch: u8, rssi: i8) -> Cmd {
    // RTW89_RA_MODE_*: CCK 1, OFDM 2, HT 4.
    let mode = if ch > 14 { 6 } else { 7 };
    let two = mcs[1] != 0;
    // The rates from bit 0 up: CCK, OFDM (from 4), MCS 0-7 (from 12) and
    // 8-15 (from 24). Of the old ones only 1 and 5.5 Mbit/s and 6 Mbit/s,
    // as a last resort.
    let mask = (mcs[0] as u64) << 12 | (mcs[1] as u64) << 24 | if ch > 14 { 0x10 } else { 0x15 };
    // Where to begin: from the top with a strong signal.
    let level = match rssi as i32 + 110 {
        41.. => 1,
        21..=40 => 2,
        2..=20 => 3,
        _ => 0,
    };
    let w0 = field(mode, 5, 1)
        | field(mac_id as u32, 15, 8)
        | field(level, 19, 18)
        | 1 << 20
        | ((info >> 5 & 1) as u32) << 21
        | ((info & 1) as u32) << 22
        | ((info & 0x300 != 0) as u32) << 23
        | field(two as u32, 26, 24);
    let w = [w0, mask as u32, (mask >> 32) as u32, 0];
    Cmd { cat: CAT_OUTSRC, class: CL_OUTSRC_RA, func: FUNC_OUTSRC_RA_MACIDCFG, dack: false, body: words(&w) }
}

/// The entry of the block acknowledgement table kept for a TID: 0 and 5
/// have one, for the others the hardware makes its own
/// (rtw89_core_acquire_sta_ba_entry).
fn ba_entry(tid: u8) -> Option<u32> {
    match tid {
        0 => Some(0),
        5 => Some(1),
        _ => None,
    }
}

/// An agreement to receive aggregated frames, of at most 64
/// (rtw89_fw_h2c_ba_cam): `ssn` is the first number, `None` ends it.
pub fn ba_cam(mac_id: u8, tid: u8, ssn: Option<u16>, c: bool) -> Option<Cmd> {
    let entry = ba_entry(tid)?;
    let mut w = [field(mac_id as u32, 15, 8), 0];
    if c {
        w[1] = field(entry, 31, 28);
    } else {
        w[0] |= field(entry, 3, 2);
    }
    if let Some(ssn) = ssn {
        // Valid, and the window starts at `ssn`.
        w[0] |= 3 | field(tid as u32, 7, 4) | field(ssn as u32, 31, 20);
        w[1] |= (c as u32) << 8;
    }
    Some(Cmd { cat: CAT_MAC, class: CL_BA_CAM, func: FUNC_MAC_BA_CAM, dack: true, body: words(&w) })
}

/// The 8852C's entries for the agreements the hardware handles by itself
/// (rtw89_fw_h2c_init_dynamic_ba_cam_v0_ext): eight, after the eight fixed.
pub fn ba_cam_dynamic() -> impl Iterator<Item = Cmd> {
    (0..8u32).map(|uid| {
        let w = [1, field(uid, 7, 0) | field(8 + uid, 31, 28)];
        Cmd { cat: CAT_MAC, class: CL_BA_CAM, func: FUNC_MAC_BA_CAM, dack: true, body: words(&w) }
    })
}

/// What the firmware sent (the C2H header, 8 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct C2h {
    pub cat: u32,
    pub class: u32,
    pub func: u32,
    pub len: usize,
}

pub const C2H_HDR_LEN: usize = 8;
/// The firmware's acknowledgements (class FW_INFO of category MAC, the
/// "done ack" function 1 and "receive ack" function 0).
pub const C2H_CL_FW_INFO: u32 = 0;
pub const C2H_FUNC_REC_ACK: u32 = 0;
pub const C2H_FUNC_DONE_ACK: u32 = 1;

pub fn c2h(p: &[u8]) -> Option<C2h> {
    if p.len() < C2H_HDR_LEN {
        return None;
    }
    let w0 = u32::from_le_bytes(p[0..4].try_into().ok()?);
    let w1 = u32::from_le_bytes(p[4..8].try_into().ok()?);
    Some(C2h { cat: get(w0, 1, 0), class: get(w0, 7, 2), func: get(w0, 15, 8), len: get(w1, 13, 0) as usize })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(c: &Cmd, i: usize) -> u32 {
        u32::from_le_bytes(c.body[i * 4..i * 4 + 4].try_into().unwrap())
    }

    #[test]
    fn rf_pages() {
        let regs: Vec<(u32, u32)> = (0..1100).map(|i| (0x100 + (i % 0xFF), i)).collect();
        let p = rf_reg_pages(1, &regs);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].body.len(), 2000);
        assert_eq!(p[2].body.len(), 400);
        assert_eq!((p[1].class, p[1].func, p[1].cat), (CL_OUTSRC_RF_REG_B, 1, CAT_OUTSRC));
        assert_eq!(w(&p[0], 0), 0x100 << 20);
        assert_eq!(w(&p[0], 1), (0x101 << 20) | 1);
    }

    #[test]
    fn roles() {
        let r = role_maintain(0, 0);
        assert_eq!(r.body.len(), 4);
        assert_eq!(w(&r, 0), 1 << 13);
        let j = join_info(0, 0, false);
        assert_eq!(w(&j, 0), 1 << 8 | 1 << 26);
        let j = join_info(3, 0, true);
        assert_eq!(w(&j, 0), 3 | 2 << 24 | 1 << 26);
    }

    #[test]
    fn cam() {
        let own = [0x00, 0xE0, 0x4C, 0x12, 0x34, 0x56];
        let ap = [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF];
        let c = addr_cam(&own, &ap, true, 0, 0);
        assert_eq!(c.body.len(), 60);
        assert_eq!(w(&c, 1), 0x40 << 16);
        assert_eq!(w(&c, 2) & 7, 1 | 2 << 1);
        assert_eq!((w(&c, 2) >> 16) as u8, addr_hash(&own));
        assert_eq!(w(&c, 4), 0x124C_E000);
        assert_eq!(w(&c, 5), 0xBBAA_5634);
        assert_eq!(w(&c, 6), 0xFFEE_DDCC);
        assert_eq!(w(&c, 13), 1 | 0x3F << 2 | 0xAA << 16 | 0xBB << 24);
        assert_eq!(addr_hash(&[1, 2, 4, 8, 16, 32]), 63);
    }

    #[test]
    fn cmac() {
        let c = default_cmac_tbl(0, true, false);
        assert_eq!((c.func, w(&c, 6), w(&c, 13), w(&c, 14)), (10, 0, 0, 0));
        assert_eq!(w(&c, 15), 3 << 18 | 0xF << 24);
        let c = assoc_cmac_tbl(1, 0, 36, false);
        assert_eq!((c.func, c.body.len()), (2, 68));
        assert_eq!((w(&c, 0), w(&c, 1), w(&c, 2), w(&c, 7)), (0x81, 3 << 25, 4 << 28, 1 << 17));
        assert_eq!(w(&c, 10), 0xF000_0800);
        assert_eq!(w(&assoc_cmac_tbl(0, 0, 6, true), 2), 0);
        let c = default_cmac_tbl(0, false, true);
        assert_eq!((w(&c, 6), w(&c, 14)), (1 << 16, 0xFFFF_0000));
        let c = default_cmac_tbl(0, false, false);
        assert_eq!(c.func, 2);
        assert_eq!(c.body.len(), 68);
        assert_eq!(w(&c, 0), 1 << 7);
        assert_eq!(w(&c, 6), 3 << 16 | 1 << 22);
        assert_eq!(w(&c, 14), 0xFFFF_0000);
    }

    #[test]
    fn rates_11n() {
        let c = ra_ht(0, [0xFF, 0xFF, 0, 0], 1 << 5, 36, -50);
        assert_eq!((c.cat, c.class, c.func, c.dack, c.body.len()), (CAT_OUTSRC, 1, 0, false, 16));
        // OFDM and HT, level 1, all new, short guard interval, two streams.
        assert_eq!(w(&c, 0), 6 << 1 | 1 << 18 | 1 << 20 | 1 << 21 | 1 << 24);
        assert_eq!((w(&c, 1), w(&c, 2), w(&c, 3)), (0xFF0F_F010, 0, 0));
        let c = ra_ht(0, [0xFF, 0, 0, 0], 0x101, 6, -85);
        assert_eq!(w(&c, 0), 7 << 1 | 2 << 18 | 1 << 20 | 1 << 22 | 1 << 23);
        assert_eq!(w(&c, 1), 0x000F_F015);
        assert_eq!(get(w(&ra_ht(0, [0xFF; 4], 0, 6, -100), 0), 19, 18), 3);
        assert_eq!(get(w(&ra_ht(0, [0xFF; 4], 0, 6, -128), 0), 19, 18), 0);
    }

    #[test]
    fn agreements() {
        let c = ba_cam(2, 5, Some(0x123), false).unwrap();
        assert_eq!((c.cat, c.class, c.func, c.dack), (CAT_MAC, 12, 0, true));
        assert_eq!((w(&c, 0), w(&c, 1)), (3 | 1 << 2 | 5 << 4 | 2 << 8 | 0x123 << 20, 0));
        let c = ba_cam(0, 5, Some(1), true).unwrap();
        assert_eq!((w(&c, 0), w(&c, 1)), (3 | 5 << 4 | 1 << 20, 1 << 8 | 1 << 28));
        let c = ba_cam(0, 5, None, false).unwrap();
        assert_eq!((w(&c, 0), w(&c, 1)), (1 << 2, 0));
        assert!(ba_cam(0, 3, Some(1), false).is_none());
        let v: Vec<_> = ba_cam_dynamic().map(|c| (w(&c, 0), w(&c, 1))).collect();
        assert_eq!((v.len(), v[0], v[7]), (8, (1, 8 << 28), (1, 7 | 15 << 28)));
    }

    #[test]
    fn c2h_header() {
        let mut p = [0u8; 12];
        p[0..4].copy_from_slice(&(1u32 | 5 << 2 | 7 << 8).to_le_bytes());
        p[4..8].copy_from_slice(&12u32.to_le_bytes());
        assert_eq!(c2h(&p), Some(C2h { cat: 1, class: 5, func: 7, len: 12 }));
        assert_eq!(c2h(&p[..4]), None);
    }
}
