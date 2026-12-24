//! The few firmware commands of the bring-up (fw.c, fw.h): each is an 8-byte
//! header (category, class, function, sequence, length) and a body.

use crate::regs::*;
use alloc::vec::Vec;

pub const HDR_LEN: usize = 8;

/// rtw89_h2c_pkt_set_hdr: FWCMD_TYPE_H2C, with the total length and the
/// receive / done acknowledgements asked for.
pub fn header(cat: u32, class: u32, func: u32, seq: u8, body: usize, rack: bool, dack: bool) -> [u8; HDR_LEN] {
    let w0 = FWCMD_TYPE_H2C << 16 | (cat & 0x3) | (class & 0x3F) << 2 | (func & 0xFF) << 8 | (seq as u32) << 24;
    let w1 = ((body + HDR_LEN) as u32 & 0x3FFF) | (rack as u32) << 14 | (dack as u32) << 15;
    let mut h = [0; HDR_LEN];
    h[..4].copy_from_slice(&w0.to_le_bytes());
    h[4..].copy_from_slice(&w1.to_le_bytes());
    h
}

/// The sequence number of the commands (rtw89_h2c_pkt_set_hdr: every fourth
/// one asks for a receive acknowledgement).
#[derive(Default)]
pub struct Seq(pub u8);

impl Seq {
    pub fn next(&mut self, c: &Cmd) -> Vec<u8> {
        let mut p = header(c.cat, c.class, c.func, self.0, c.body.len(), self.0.is_multiple_of(4), c.dack).to_vec();
        p.extend_from_slice(&c.body);
        self.0 = self.0.wrapping_add(1);
        p
    }
}

/// The header of the firmware header download (rtw89_h2c_pkt_set_hdr_fwdl):
/// no acknowledgements, the sequence not moved.
pub fn fwdl_header(seq: u8, body: &[u8]) -> Vec<u8> {
    let mut p = header(H2C_CAT_MAC, H2C_CL_MAC_FWDL, H2C_FUNC_MAC_FWHDR_DL, seq, body.len(), false, false).to_vec();
    p.extend_from_slice(body);
    p
}

pub struct Cmd {
    pub cat: u32,
    pub class: u32,
    pub func: u32,
    pub dack: bool,
    pub body: Vec<u8>,
}

fn mac_cmd(class: u32, func: u32, w: u32) -> Cmd {
    Cmd { cat: H2C_CAT_MAC, class, func, dack: true, body: w.to_le_bytes().to_vec() }
}

/// rtw89_fw_h2c_init_ba_cam_users.
pub fn ba_cam_init(users: u32, offset: u32, band: u32) -> Cmd {
    mac_cmd(H2C_CL_BA_CAM, H2C_FUNC_MAC_BA_CAM_INIT, (users & 0xFF) | (offset & 0xFF) << 12 | (band & 1) << 24)
}

/// rtw89_fw_h2c_notify_dbcc.
pub fn notify_dbcc(on: bool) -> Cmd {
    mac_cmd(H2C_CL_MAC_MEDIA_RPT, H2C_FUNC_NOTIFY_DBCC, on as u32)
}

/// rtw89_fw_h2c_set_ofld_cfg: its eight fixed bytes.
pub fn ofld_cfg() -> Cmd {
    Cmd { cat: H2C_CAT_MAC, class: H2C_CL_MAC_FW_OFLD, func: H2C_FUNC_OFLD_CFG, dack: true, body: [9, 0, 0, 0, 0x5E, 0, 0, 0].to_vec() }
}

/// RTW89_H2C_RF_PAGE_SIZE entries per command, RTW89_H2C_RF_PAGE_NUM.
const RF_PAGE_SIZE: usize = 500;
const RF_PAGE_NUM: usize = 3;

/// The radio table entries the firmware keeps (rtw89_fw_h2c_rf_reg): every
/// register from 0x100 up, address in bits 27:20 and value in 19:0.
pub fn rf_reg_pages(path: u8, regs: &[(u32, u32)]) -> Result<Vec<Cmd>, &'static str> {
    let kept: Vec<u32> = regs.iter().filter(|r| r.0 >= 0x100).map(|&(a, d)| a << 20 | d).collect();
    if kept.len() > RF_PAGE_SIZE * RF_PAGE_NUM {
        return Err("radio table longer than the firmware keeps");
    }
    let class = if path == 0 { H2C_CL_OUTSRC_RF_REG_A } else { H2C_CL_OUTSRC_RF_REG_B };
    Ok(kept
        .chunks(RF_PAGE_SIZE)
        .enumerate()
        .map(|(page, c)| Cmd {
            cat: H2C_CAT_OUTSRC,
            class,
            func: page as u32,
            dack: false,
            body: c.iter().flat_map(|w| w.to_le_bytes()).collect(),
        })
        .collect())
}

/// `v` in the bits `hi`..=`lo` of a word.
const fn field(v: u32, hi: u32, lo: u32) -> u32 {
    (v & (u32::MAX >> (31 - (hi - lo)))) << lo
}

fn words_cmd(cat: u32, class: u32, func: u32, dack: bool, w: &[u32]) -> Cmd {
    Cmd { cat, class, func, dack, body: w.iter().flat_map(|w| w.to_le_bytes()).collect() }
}

/// The station role of a port (rtw89_fw_h2c_role_maintain, RTW89_ROLE_CREATE
/// of a client, wifi role STATION, on the first radio).
pub fn role_maintain(mac_id: u8, port: u8) -> Cmd {
    const WIFI_ROLE_STATION: u32 = 1;
    mac_cmd(
        H2C_CL_MAC_MEDIA_RPT,
        H2C_FUNC_MAC_FWROLE_MAINTAIN,
        field(mac_id as u32, 7, 0) | field(WIFI_ROLE_STATION, 16, 13) | field(port as u32, 21, 19),
    )
}

/// Net types (RTW89_NET_TYPE_*).
const NET_TYPE_NO_LINK: u32 = 0;
const NET_TYPE_INFRA: u32 = 2;

/// Joined or left (rtw89_fw_h2c_join_info, the three words of version 1).
/// The station says it is an 802.11n one: the kernel joins no other way.
pub fn join_info(mac_id: u8, port: u8, connected: bool) -> Cmd {
    const WIFI_ROLE_STATION: u32 = 1;
    const MLO_MODE_MLSR: u32 = 1;
    // IEEE80211_EML_CAP_EMLSR_{PADDING,TRANSITION}_DELAY_256US.
    const PADDING_256US: u32 = 4;
    const TRANSITION_256US: u32 = 5;
    let net = if connected { NET_TYPE_INFRA } else { NET_TYPE_NO_LINK };
    let w0 = field(mac_id as u32, 7, 0)
        | (!connected as u32) << 8
        | field(port as u32, 23, 21)
        | field(net, 25, 24)
        | field(WIFI_ROLE_STATION, 29, 26);
    let w1 = field(mac_id as u32, 11, 4) | MLO_MODE_MLSR << 12 | field(PADDING_256US, 18, 16) | field(TRANSITION_256US, 21, 19);
    words_cmd(H2C_CAT_MAC, H2C_CL_MAC_MEDIA_RPT, H2C_FUNC_MAC_JOININFO, true, &[w0, w1, 0])
}

/// The hash the address CAM keeps of an address (rtw89_cam_addr_hash, mask
/// start 0): every byte XORed.
fn addr_hash(a: &[u8; 6]) -> u32 {
    a.iter().fold(0, |h, b| h ^ b) as u32
}

/// The station's entry 0 of the address and BSSID CAMs
/// (rtw89_cam_fill_addr_cam_info, rtw89_cam_fill_bssid_cam_info): `own` is
/// the card's address, `bssid` the access point's, zero before a link. With
/// it the MAC acknowledges the frames sent to `own`.
pub fn addr_cam(own: &[u8; 6], bssid: &[u8; 6], linked: bool, mac_id: u8, port: u8) -> Cmd {
    const ADDR_CAM_ENT_SIZE: u32 = 0x40;
    const BSSID_CAM_ENT_SIZE: u32 = 0x08;
    let net = if linked { NET_TYPE_INFRA } else { NET_TYPE_NO_LINK };
    let mut w = [0u32; 15];
    w[1] = field(ADDR_CAM_ENT_SIZE, 23, 16);
    w[2] = 1 | field(net, 2, 1) | field(addr_hash(own), 23, 16) | field(addr_hash(bssid), 31, 24);
    w[4] = u32::from_le_bytes([own[0], own[1], own[2], own[3]]);
    w[5] = u32::from_le_bytes([own[4], own[5], bssid[0], bssid[1]]);
    w[6] = u32::from_le_bytes([bssid[2], bssid[3], bssid[4], bssid[5]]);
    w[8] = field(mac_id as u32, 7, 0) | field(port as u32, 10, 8) | field(port as u32, 13, 11);
    w[12] = field(BSSID_CAM_ENT_SIZE, 23, 16);
    w[13] = linked as u32 | field(0x3F, 7, 2) | field(bssid[0] as u32, 23, 16) | field(bssid[1] as u32, 31, 24);
    w[14] = u32::from_le_bytes([bssid[2], bssid[3], bssid[4], bssid[5]]);
    words_cmd(H2C_CAT_MAC, H2C_CL_MAC_ADDR_CAM_UPDATE, H2C_FUNC_MAC_ADDR_CAM_UPD, true, &w)
}

/// A change to the CMAC control table of a MAC id (rtw89_h2c_cctlinfo_ud_g7):
/// the id, sixteen data words, sixteen masks of the bits to take. `set` has
/// the word's number, its value and its mask.
fn cmac_tbl(mac_id: u8, dack: bool, set: &[(usize, u32, u32)]) -> Cmd {
    let mut w = [0u32; 33];
    w[0] = field(mac_id as u32, 6, 0) | 1 << 7;
    for &(i, v, m) in set {
        w[1 + i] = v;
        w[17 + i] = m;
    }
    words_cmd(H2C_CAT_MAC, H2C_CL_MAC_FR_EXCHG, H2C_FUNC_MAC_CCTLINFO_UD_G7, dack, &w)
}

/// rtw89_fw_h2c_default_cmac_tbl_g7: every field (the CCTLINFO_G7_Wn_ALL
/// masks), nearly all zero.
pub fn default_cmac_tbl(mac_id: u8) -> Cmd {
    cmac_tbl(
        mac_id,
        true,
        &[
            // DATARATE.
            (0, 4, 0xFFF7_FFFF),
            // DATA_RTY_LOWEST_RATE, RTSRATE, RTS_RTY_LOWEST_RATE.
            (1, 4 | field(0xA, 27, 16) | field(4, 31, 28), 0xFFFF_FFFF),
            (2, 0, 0xFFFF_FFFF),
            (3, 0, 0xFFFF_FFFF),
            // ACT_SUBCH_CBW: no part of the channel punctured.
            (4, 0xFFFF_0000, 0xFFFF_DFFF),
            // NOMINAL_PKT_PADDING0 to 4: 2 each.
            (5, 0x2AA, 0xFFFF_7FFF),
            // RESP_REF_RATE.
            (6, field(0xB, 23, 12), 0x80FF_FFFF),
            // NC, NR, CB, CSI_PARA_EN, CSI_FIX_RATE.
            (7, 1 | 1 << 3 | 1 << 8 | 1 << 15 | field(0xB, 27, 16), 0xEFFF_EFFF),
            (8, 0, 0xFFFF),
            (14, 0, 0xFFFF_FFFF),
            (15, 0, 0x0FFF_FFFF),
        ],
    )
}

/// Once joined (rtw89_fw_h2c_assoc_cmac_tbl_g7, for an access point without
/// 802.11ax and 802.11be): the retries' lowest rate, the limits of the
/// descriptors, the port, no packet padding, frames towards an access point.
pub fn assoc_cmac_tbl(mac_id: u8, port: u8, aid: u16, ch: u8) -> Cmd {
    let lowest = if ch > 14 { crate::desc::RATE_OFDM6 } else { crate::desc::RATE_CCK1 };
    const FALLBACK_OFF: u32 = 1 << 25 | 1 << 26;
    cmac_tbl(
        mac_id,
        true,
        &[
            // DISRTSFB, DISDATAFB.
            (0, FALLBACK_OFF, FALLBACK_OFF),
            // RTS_RTY_LOWEST_RATE.
            (1, field(lowest, 31, 28), 0xF << 28),
            // DATA_TXCNT_LMT_SEL, RTS_TXCNT_LMT_SEL.
            (2, 0, 1 << 6),
            (3, 0, 1 << 30),
            // MULTI_PORT_ID.
            (4, field(port as u32, 2, 0), 7),
            (5, 0, 0x3FF),
            // AID12_PAID, ULDL.
            (6, field(aid as u32, 11, 0) | 1 << 31, 0xFFF | 1 << 31),
            // BSR_QUEUE_SIZE_FORMAT, of 802.11ax only.
            (8, 0, 1 << 1),
        ],
    )
}

/// The size of the block acknowledgements to expect for aggregates of
/// `frames` (rtw89_fw_h2c_ampdu_cmac_tbl_g7).
pub fn ampdu_cmac_tbl(mac_id: u8, frames: u16) -> Cmd {
    let map = match frames {
        0..=0x20 => 3,
        0x21..=0x40 => 0,
        0x41..=0x80 => 1,
        0x81..=0x100 => 2,
        0x101..=0x200 => 4,
        _ => 5,
    };
    cmac_tbl(mac_id, false, &[(3, field(map, 14, 12), 7 << 12)])
}

/// rtw89_fw_h2c_default_dmac_tbl_v2: every field of the thirteen words of
/// the DMAC control table (the DCTLINFO_V2_Wn_ALL masks) to zero.
pub fn default_dmac_tbl(mac_id: u8) -> Cmd {
    let mut w = [0u32; 27];
    w[0] = field(mac_id as u32, 6, 0) | 1 << 7;
    w[14..].fill(u32::MAX);
    w[14 + 4] = 0xFFFF_FFE0;
    w[14 + 5] = 0xFFFF_FF0F;
    w[14 + 12] = 0xFFFF;
    words_cmd(H2C_CAT_MAC, H2C_CL_MAC_FR_EXCHG, H2C_FUNC_MAC_DCTLINFO_UD_V2, false, &w)
}

/// Stops or starts a MAC id's queues (rtw89_fw_h2c_macid_pause, the form of
/// the firmware from 0.34.11): four groups of pause, pause mask, sleep and
/// sleep mask, four words each; only the first group is used.
pub fn macid_pause(mac_id: u8, pause: bool) -> Cmd {
    let mut w = [0u32; 64];
    let (grp, bit) = ((mac_id >> 5 & 3) as usize, 1 << (mac_id & 31));
    if pause {
        w[grp] = bit;
        w[8 + grp] = bit;
    }
    w[4 + grp] = bit;
    w[12 + grp] = bit;
    words_cmd(H2C_CAT_MAC, H2C_CL_MAC_FW_OFLD, H2C_FUNC_MAC_MACID_PAUSE_SLEEP, false, &w)
}

/// What the firmware's rate adaptation may use with an 802.11n access point
/// at 20 MHz (rtw89_phy_ra_sta_update, rtw89_phy_ra_assoc, rtw89_fw_h2c_ra).
/// `mcs` and `info`: what the access point receives and its HT capabilities;
/// `rssi` in dBm.
pub fn ra_ht(mac_id: u8, mcs: [u8; 4], info: u16, ch: u8, rssi: i8) -> Cmd {
    // RTW89_RA_MODE_*: CCK 1, OFDM 2, HT 4.
    let mode = if ch > 14 { 6 } else { 7 };
    // The rates from bit 0 up: CCK, OFDM (from 4), MCS 0-7 (from 12) and
    // 8-15 (from 24). Of the old ones only 1 and 5.5 Mbit/s and 6 Mbit/s, as
    // a last resort.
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
        | field((mcs[1] != 0) as u32, 26, 24);
    // Version 1 says the mode again, in seven bits, and the width (20 MHz).
    let w = [w0, mask as u32, (mask >> 32) as u32, 0, field(mode, 6, 0), 0];
    words_cmd(H2C_CAT_OUTSRC, H2C_CL_OUTSRC_RA, H2C_FUNC_OUTSRC_RA_MACIDCFG, false, &w)
}

/// An agreement to receive aggregates of at most 64 frames
/// (rtw89_fw_h2c_ba_cam_v1): `ssn` is the first number, `None` ends it. The
/// entries of the agreements asked for come after the eight the hardware
/// makes by itself; with one access point there is one for each TID.
pub fn ba_cam(mac_id: u8, tid: u8, ssn: Option<u16>) -> Cmd {
    const DYNAMIC: u32 = 8;
    let tid = field(tid as u32, 2, 0);
    let w0 = ssn.is_some() as u32
        | 1 << 1
        | tid << 4
        | field(mac_id as u32, 15, 8)
        | field(ssn.unwrap_or(0) as u32, 31, 20);
    words_cmd(H2C_CAT_MAC, H2C_CL_BA_CAM, H2C_FUNC_MAC_BA_CAM_V1, true, &[w0, 1 << 8 | (DYNAMIC + tid) << 24])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers() {
        let mut s = Seq::default();
        let c = ba_cam_init(1, 4, 1);
        let p = s.next(&c);
        // H2C type 0, MAC category, BA CAM class 0xC, function 2, sequence
        // 0; 12 bytes, receive and done acknowledgements.
        assert_eq!(p, [0x31, 0x02, 0, 0, 12, 0xC0, 0, 0, 0x01, 0x40, 0, 0x01]);
        assert_eq!(s.next(&c)[3], 1);
        assert_eq!(fwdl_header(2, &[0; 4])[..5], [0x0D, 0, 0, 2, 12]);
    }

    #[test]
    fn radio_pages() {
        let regs: Vec<(u32, u32)> = (0..1100).map(|i| (0x100 + i % 0xFF, i)).chain([(0x10, 1)]).collect();
        let p = rf_reg_pages(1, &regs).unwrap();
        assert_eq!((p.len(), p[0].body.len(), p[2].body.len()), (3, 2000, 400));
        assert_eq!((p[1].func, p[1].class), (1, H2C_CL_OUTSRC_RF_REG_B));
    }

    fn w(c: &Cmd, i: usize) -> u32 {
        u32::from_le_bytes(c.body[i * 4..i * 4 + 4].try_into().unwrap())
    }

    #[test]
    fn station() {
        assert_eq!(w(&role_maintain(3, 1), 0), 3 | 1 << 13 | 1 << 19);
        let j = join_info(2, 0, true);
        assert_eq!((j.body.len(), w(&j, 0), w(&j, 1)), (12, 2 | 2 << 24 | 1 << 26, 2 << 4 | 1 << 12 | 4 << 16 | 5 << 19));
        assert_eq!(w(&join_info(0, 0, false), 0), 1 << 8 | 1 << 26);
        let a = addr_cam(&[2, 3, 4, 5, 6, 7], &[0x10, 0x20, 0x30, 0x40, 0x50, 0x60], true, 0, 0);
        assert_eq!(a.body.len(), 60);
        assert_eq!(w(&a, 2), 1 | 2 << 1 | 0x01 << 16 | 0x70 << 24);
        assert_eq!(a.body[16..28], [2, 3, 4, 5, 6, 7, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60]);
        assert_eq!(a.body[52..], [0xFD, 0, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60]);
    }

    #[test]
    fn control_tables() {
        let d = default_cmac_tbl(5);
        assert_eq!((d.body.len(), w(&d, 0), w(&d, 1), w(&d, 17)), (132, 0x85, 4, 0xFFF7_FFFF));
        // No value outside its mask, in any of the tables.
        for c in [d, assoc_cmac_tbl(0, 1, 7, 36), ampdu_cmac_tbl(0, 64), ampdu_cmac_tbl(0, 32)] {
            assert!((0..16).all(|i| w(&c, 1 + i) & !w(&c, 17 + i) == 0));
        }
        assert_eq!(w(&assoc_cmac_tbl(0, 1, 7, 36), 2), 4 << 28);
        assert_eq!(w(&assoc_cmac_tbl(0, 1, 7, 6), 2), 0);
        assert_eq!((w(&ampdu_cmac_tbl(0, 32), 4), w(&ampdu_cmac_tbl(0, 64), 4)), (3 << 12, 0));
        let m = default_dmac_tbl(0);
        assert_eq!((m.body.len(), w(&m, 13), w(&m, 14), w(&m, 26)), (108, 0, u32::MAX, 0xFFFF));
    }

    #[test]
    fn queues_rates_and_agreements() {
        let p = macid_pause(33, true);
        assert_eq!((p.body.len(), w(&p, 1), w(&p, 5), w(&p, 9), w(&p, 13)), (256, 2, 2, 2, 2));
        let p = macid_pause(0, false);
        assert_eq!((w(&p, 0), w(&p, 4), w(&p, 8), w(&p, 12)), (0, 1, 0, 1));
        let r = ra_ht(0, [0xFF, 0xFF, 0, 0], 0x21, 6, -50);
        assert_eq!((r.body.len(), w(&r, 1), w(&r, 2), w(&r, 4)), (24, 0xFF0F_F015, 0, 7));
        let b = ba_cam(0, 5, Some(0x123));
        assert_eq!((w(&b, 0), w(&b, 1)), (0x1230_0053, 13 << 24 | 1 << 8));
        assert_eq!(w(&ba_cam(0, 5, None), 0), 0x52);
    }
}
