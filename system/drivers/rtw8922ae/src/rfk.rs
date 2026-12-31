//! The calibrations of the radio: the firmware runs them, the driver asks
//! (rtw89_fw_h2c_rf_*) and reads one report each (rtw89_phy_c2h_rfk_*).
//! The commands are those of firmware 0.35.71.0; an older one took shorter
//! forms, which this driver doesn't know.

use crate::channel::Chan;
use crate::fw::{elements, ELEMENT_TXPWR_TRK};
use crate::h2c::Cmd;
use crate::regs::H2C_CAT_OUTSRC;
use alloc::vec::Vec;

const H2C_CL_OUTSRC_RF_FW_RFK: u32 = 0xB;
const FUNC_TSSI: u32 = 0;
const FUNC_IQK: u32 = 1;
const FUNC_DPK: u32 = 3;
const FUNC_TXGAPK: u32 = 4;
const FUNC_DACK: u32 = 5;
const FUNC_RXDCK: u32 = 6;
const FUNC_PRE_NOTIFY: u32 = 8;

const RF_AB: u8 = 3;
const MLO_1_PLUS_1_1RF: u32 = 0x1011;
const MLO_2_PLUS_0_1RF: u32 = 0x1002;

/// `rtw89_rfk_report::state` of a calibration that went well.
pub const STATE_OK: u8 = 1;

fn cmd(func: u32, body: Vec<u8>) -> Cmd {
    Cmd { cat: H2C_CAT_OUTSRC, class: H2C_CL_OUTSRC_RF_FW_RFK, func, dack: false, body }
}

/// The state in a firmware message, when it is the report of a calibration.
pub fn report(c2h: &[u8]) -> Option<u8> {
    const CAT_OUTSRC: u8 = 2;
    const CLASS_RFK_REPORT: u8 = 9;
    const FUNC_STATE: u8 = 0;
    let at_8 = c2h.get(8)?;
    (c2h[0] == CLASS_RFK_REPORT << 2 | CAT_OUTSRC && c2h[1] == FUNC_STATE).then_some(*at_8)
}

/// What comes next (rtw89_fw_h2c_rf_pre_ntfy). Without a channel: the two
/// radios on their own, as at the start, no channel calibrated yet.
pub fn pre_notify(phy: u8, on: Option<Chan>) -> Cmd {
    let (ch, band) = on.map_or((0, 0), |c| (c.num as u32, c.five_ghz as u32));
    let mut w = [0u32; 21];
    // Per radio, the channels of the three result tables (the driver uses
    // the first one alone), then their bands.
    for path in 0..2 {
        w[3 * path] = ch;
        w[6 + 3 * path] = band;
        w[13 + path] = ch;
        w[15 + path] = band;
    }
    w[12] = if on.is_some() { MLO_2_PLUS_0_1RF } else { MLO_1_PLUS_1_1RF };
    w[17] = phy as u32;
    // One link per radio; the widths after it stay 0, 20 MHz.
    w[18] = on.is_none() as u32;
    cmd(FUNC_PRE_NOTIFY, w.iter().flat_map(|w| w.to_le_bytes()).collect())
}

/// The converters' DC offsets (rtw89_fw_h2c_rf_dack).
pub fn dack(phy: u8) -> Cmd {
    cmd(FUNC_DACK, [12, phy as u32, 0].iter().flat_map(|w| w.to_le_bytes()).collect())
}

/// The receiver's DC offset (rtw89_fw_h2c_rf_rxdck).
pub fn rxdck(phy: u8, c: Chan, channel: bool) -> Cmd {
    cmd(FUNC_RXDCK, alloc::vec![9, phy, 0, RF_AB, c.five_ghz as u8, 0, c.num, 0, channel as u8])
}

/// The transmit gain steps (rtw89_fw_h2c_rf_txgapk).
pub fn txgapk(c: Chan, cv: u8) -> Cmd {
    cmd(FUNC_TXGAPK, alloc::vec![8, 2, 0, RF_AB, c.five_ghz as u8, 0, c.num, cv])
}

/// The I/Q balance (rtw89_fw_h2c_rf_iqk).
pub fn iqk(c: Chan, cv: u8) -> Cmd {
    cmd(FUNC_IQK, alloc::vec![8, 0, 0, RF_AB, c.five_ghz as u8, 0, c.num, cv])
}

/// The power amplifier's distortion (rtw89_fw_h2c_rf_dpk).
pub fn dpk(c: Chan) -> Cmd {
    cmd(FUNC_DPK, alloc::vec![8, 0, 1, RF_AB, c.five_ghz as u8, 0, c.num, 0])
}

/// The factory's transmit power corrections of one path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathTssi {
    pub cck: [i8; 6],
    /// 2.4 GHz (5 groups), then 5 GHz (14).
    pub ofdm: [i8; 19],
    /// 0xFF: not measured.
    pub thermal: u8,
}

/// phy_tssi_get_cck_group.
fn cck_group(ch: u8) -> usize {
    match ch {
        3..=5 => 1,
        6..=8 => 2,
        9..=11 => 3,
        12..=13 => 4,
        14 => 5,
        _ => 0,
    }
}

/// phy_tssi_get_ofdm_group, for the 20 MHz channels of [`Chan`] (rtw89 also
/// averages two groups on the centres of wider channels).
fn ofdm_group(ch: u8) -> usize {
    match ch {
        0..=2 => 0,
        3..=5 => 1,
        6..=8 => 2,
        9..=11 => 3,
        12..=35 => 4,
        36..=99 => 5 + ((ch - 36) / 8).min(3) as usize,
        100..=148 => 9 + ((ch - 100) / 8).min(5) as usize,
        _ => 15 + ((ch - 149) / 8).min(3) as usize,
    }
}

const TRACK_ROW: usize = 30;

/// The power corrections against temperature of path `path`, as it gets
/// hotter and colder than at the factory (rtw89_build_txpwr_trk_tbl_from_elm).
fn track(file: &[u8], c: Chan, path: usize) -> Option<(&[u8], &[u8])> {
    let e = elements(file).into_iter().find(|e| e.id == ELEMENT_TXPWR_TRK)?;
    let bitmap = u32::from_le_bytes(file[e.offset - 8..e.offset - 4].try_into().ok()?);
    let data = &file[e.offset..e.offset + e.size];
    // 6 GHz types 0-3 have four rows each, 5 GHz 4-7 three, 2.4 GHz one.
    let rows = |t: usize| match t {
        0..=3 => 4,
        4..=7 => 3,
        _ => 1,
    };
    let row = |t: usize, band: usize| {
        let n = (0..t).filter(|t| bitmap >> t & 1 != 0).map(rows).sum::<usize>() + band;
        (bitmap >> t & 1 != 0).then(|| data.get(n * TRACK_ROW..(n + 1) * TRACK_ROW)).flatten()
    };
    let (first, band) = match c.num {
        _ if !c.five_ghz => (8, 0),
        0..=99 => (4, 0),
        100..=148 => (4, 1),
        _ => (4, 2),
    };
    // Path B before path A, colder before hotter.
    let cold = first + if path == 0 { 2 } else { 0 };
    Some((row(cold + 1, band)?, row(cold, band)?))
}

/// rtw89_phy_rfk_tssi_fill_fwcmd_tmeter_tbl for one path.
fn thermal_table(hot: &[u8], cold: &[u8]) -> [u8; 128] {
    let mut t = [0u8; 128];
    for i in 0..64 {
        t[i] = hot[i.min(TRACK_ROW - 1)];
        t[127 - i] = (cold[(i + 1).min(TRACK_ROW - 1)] as i8).wrapping_neg() as u8;
    }
    for w in t.as_chunks_mut::<4>().0 {
        w.reverse();
    }
    t
}

/// The closed loop of the transmit power (rtw89_fw_h2c_rf_tssi). `scan`: the
/// short form while networks are looked for.
pub fn tssi(file: &[u8], c: Chan, cv: u8, rfe: u8, factory: &[PathTssi; 2], scan: bool) -> Option<Cmd> {
    const LEN: u16 = 300;
    // Fields of a byte per path, from the ninth byte of the command: the
    // corrections at 20 MHz and up, and those of the factory.
    const CCK: [usize; 3] = [1, 2, 3];
    const OFDM: [usize; 6] = [5, 6, 7, 8, 9, 10];
    const THERMAL: usize = 40;
    const TABLES: usize = 42;
    const BLANK_THERMAL: u8 = 0x38;
    let mut b = alloc::vec![0u8; LEN as usize];
    b[..2].copy_from_slice(&LEN.to_le_bytes());
    b[2..8].copy_from_slice(&[0, c.num, 0, c.five_ghz as u8, 1, cv]);
    for (path, f) in factory.iter().enumerate() {
        for i in CCK {
            b[8 + 2 * i + path] = f.cck[cck_group(c.num)] as u8;
        }
        for i in OFDM {
            b[8 + 2 * i + path] = f.ofdm[ofdm_group(c.num)] as u8;
        }
        if f.thermal == 0xFF {
            b[THERMAL + path] = BLANK_THERMAL;
            continue;
        }
        b[THERMAL + path] = f.thermal;
        let (hot, cold) = track(file, c, path)?;
        b[TABLES + 128 * path..][..128].copy_from_slice(&thermal_table(hot, cold));
    }
    b[298] = scan as u8;
    b[299] = rfe;
    Some(cmd(FUNC_TSSI, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &[u8] = include_bytes!("../firmware/rtw8922a_fw-3.bin");

    fn ch(n: u8) -> Chan {
        Chan::new(n).unwrap()
    }

    fn word(c: &Cmd, i: usize) -> u32 {
        u32::from_le_bytes(c.body[i * 4..i * 4 + 4].try_into().unwrap())
    }

    #[test]
    fn notices() {
        let p = pre_notify(1, None);
        assert_eq!((p.body.len(), word(&p, 12), word(&p, 17), word(&p, 18)), (84, 0x1011, 1, 1));
        let p = pre_notify(0, Some(ch(44)));
        assert_eq!([0, 1, 3, 6, 9, 12, 13, 14, 15, 16, 18].map(|i| word(&p, i)), [44, 0, 44, 1, 1, 0x1002, 44, 44, 1, 1, 0]);
    }

    #[test]
    fn small_commands() {
        assert_eq!(iqk(ch(36), 1).body, [8, 0, 0, 3, 1, 0, 36, 1]);
        assert_eq!(txgapk(ch(6), 1).body, [8, 2, 0, 3, 0, 0, 6, 1]);
        assert_eq!(dpk(ch(6)).body, [8, 0, 1, 3, 0, 0, 6, 0]);
        assert_eq!(rxdck(1, ch(1), true).body, [9, 1, 0, 3, 0, 0, 1, 0, 1]);
        assert_eq!(dack(1).body, [12, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn reports() {
        assert_eq!(report(&[0x26, 0, 0, 0, 10, 0, 0, 0, 1, 0]), Some(STATE_OK));
        assert_eq!(report(&[0x26, 6, 0, 0, 10, 0, 0, 0, 1, 0]), None);
        assert_eq!(report(&[0x22, 0, 0, 0, 10, 0, 0, 0, 1, 0]), None);
        assert_eq!(report(&[0x26, 0, 0, 0]), None);
    }

    #[test]
    fn groups() {
        let g = |l: &[u8]| l.iter().map(|&c| ofdm_group(c)).collect::<Vec<_>>();
        assert_eq!(g(&[1, 3, 8, 9, 14, 36, 40, 44, 64]), [0, 1, 2, 3, 4, 5, 5, 6, 8]);
        assert_eq!(g(&[100, 104, 108, 140, 144, 149, 153, 157, 177]), [9, 9, 10, 14, 14, 15, 15, 16, 18]);
    }

    #[test]
    fn power_loop() {
        let one = PathTssi { cck: [1, 2, 3, 4, 5, 6], ofdm: core::array::from_fn(|i| 10 + i as i8), thermal: 0x30 };
        let blank = PathTssi { cck: [-1; 6], ofdm: [-2; 19], thermal: 0xFF };
        let t = tssi(FILE, ch(6), 1, 2, &[one, blank], false).unwrap().body;
        assert_eq!((t.len(), &t[..8]), (300, &[44, 1, 0, 6, 0, 0, 1, 1][..]));
        assert_eq!(t[8..18], [0, 0, 3, 255, 3, 255, 3, 255, 0, 0]);
        assert_eq!((t[18], t[19], t[28], t[30]), (12, 254, 12, 0));
        assert_eq!((t[40], t[41], t[298], t[299]), (0x30, 0x38, 0, 2));
        assert!(t[42..170].iter().any(|&b| b != 0) && t[170..298].iter().all(|&b| b == 0));
        assert_eq!(tssi(FILE, ch(149), 1, 2, &[one; 2], true).unwrap().body[298], 1);
    }

    #[test]
    fn temperature_rows() {
        // Every row the driver can ask for is there and climbs from zero,
        // which a wrong offset would not give.
        for c in [1, 36, 100, 149] {
            for path in 0..2 {
                let (hot, cold) = track(FILE, ch(c), path).unwrap();
                for r in [hot, cold] {
                    assert_eq!(r[0], 0, "channel {c} path {path}");
                    assert!(r.windows(2).all(|w| w[0] as i8 <= w[1] as i8), "channel {c} path {path}: {r:?}");
                }
            }
        }
        let hot: Vec<u8> = (0..30).collect();
        let t = thermal_table(&hot, &hot);
        assert_eq!((&t[..4], &t[124..]), (&[3, 2, 1, 0][..], &[255, 254, 253, 252][..]));
        assert_eq!((t[60], t[64]), (29, 227));
    }
}
