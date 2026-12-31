//! The pure part of setting a 20 MHz channel on 2.4 or 5 GHz: frequency,
//! band, the channel index of the baseband, the CCK thresholds and filter,
//! the digital power compensation and the gain table of the firmware file
//! (rtw8922a.c, phy.c, phy_be.c).

/// A 20 MHz channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chan {
    pub num: u8,
    pub five_ghz: bool,
    /// Centre frequency in MHz.
    pub freq: u16,
}

impl Chan {
    /// Channels 1-14 and the 5 GHz channels rtw89 knows (36-64, 100-144,
    /// 149-177, every four).
    pub fn new(num: u8) -> Option<Chan> {
        let (five_ghz, freq) = match num {
            1..=13 => (false, 2407 + 5 * num as u16),
            14 => (false, 2484),
            36..=64 | 100..=144 if num.is_multiple_of(4) => (true, 5000 + 5 * num as u16),
            149..=177 if num % 4 == 1 => (true, 5000 + 5 * num as u16),
            _ => return None,
        };
        Some(Chan { num, five_ghz, freq })
    }

    /// rtw89_encode_chan_idx: base index in bits 7:4, offset in 3:0.
    pub fn chan_idx(&self) -> u8 {
        if !self.five_ghz {
            return self.num & 0xF;
        }
        // rtw89_ch_base_table[2..=5].
        let (idx, base) = [(5, 149), (4, 132), (3, 100), (2, 36)].into_iter().find(|&(_, b)| self.num >= b).unwrap_or((2, 36));
        idx << 4 | ((self.num - base) >> 1) & 0xF
    }

    /// enum rtw89_phy_gain_band_be of the channel's subband.
    pub fn gain_band(&self) -> usize {
        match self.num {
            _ if !self.five_ghz => 0,
            36..=64 => 1,
            100..=144 => 2,
            _ => 3,
        }
    }

    /// DIV_ROUND_CLOSEST(1 << 18, freq), for R_FC0INV.
    pub fn sco(&self) -> u32 {
        ((1 << 18) + self.freq as u32 / 2) / self.freq as u32
    }
}

/// rtw8922a_sco_barker_threshold and _cck_threshold, channels 1-14.
pub const SCO_BARKER: [u32; 14] =
    [0x1fe4f, 0x1ff5e, 0x2006c, 0x2017b, 0x2028a, 0x20399, 0x204a8, 0x205b6, 0x206c5, 0x207d4, 0x208e3, 0x209f2, 0x20b00, 0x20d8a];
pub const SCO_CCK: [u32; 14] =
    [0x2bdac, 0x2bf21, 0x2c095, 0x2c209, 0x2c37e, 0x2c4f2, 0x2c666, 0x2c7db, 0x2c94f, 0x2cac3, 0x2cc38, 0x2cdac, 0x2cf21, 0x2d29e];
/// rtw8922a_set_cck_parameters: the eight CCK filter words, for channel 14
/// and for the others.
pub const CCK_FILTER_14: [u32; 8] = [0x3b13ff, 0x1c42de, 0xfdb0ad, 0xf60f6e, 0xfd8f92, 0x02d011, 0x01c02c, 0xfff00a];
pub const CCK_FILTER: [u32; 8] = [0x3a63ca, 0x2a833f, 0x1491f8, 0x03c0b0, 0xfccff1, 0xfccfc3, 0xfebfdc, 0xffdff7];

/// rtw8922a_digital_pwr_comp_val[1] (two spatial streams).
pub const PWR_COMP_2SS: [u32; 22] = [
    0x012C0096, 0x044C02BC, 0x00322710, 0x015E0096, 0x03C8028A, 0x0BB80708, 0x17701194, 0x04030201, 0x05050505, 0x01000505, 0x07060504,
    0x09090908, 0x09070400, 0x0E0D0C0B, 0x03000E0E, 0x0D0B0907, 0x1010100F, 0x0B080500, 0x1512100D, 0x05001515, 0x100D0B08, 0x15151512,
];

const BANDS: usize = 4;

/// struct rtw89_phy_bb_gain_info_be for the 2.4 and 5 GHz bands: indexed by
/// gain band, bandwidth class (0: 20/40 MHz) and path where rtw89 does.
#[derive(Clone, Default)]
pub struct BbGain {
    pub lna: [[[[u8; 7]; 2]; 2]; BANDS],
    pub tia: [[[[u8; 2]; 2]; 2]; BANDS],
    pub lna_op1db: [[[[u8; 7]; 2]; 2]; BANDS],
    pub tia_lna_op1db: [[[[u8; 8]; 2]; 2]; BANDS],
    pub rpl_20: [[u8; 2]; BANDS],
    pub rpl_40: [[[u8; 2]; 2]; BANDS],
    pub rpl_80: [[[u8; 4]; 2]; BANDS],
    pub rpl_160: [[[u8; 8]; 2]; BANDS],
    /// What the factory measured on this card, when it did.
    pub factory: Option<RxGain>,
}

/// The receive gain error of each path measured at the factory, in quarters
/// of a dB: 2.4 GHz CCK, 2.4 GHz OFDM, 5 GHz low, middle and high.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RxGain(pub [[i8; 5]; 2]);

impl RxGain {
    /// rtw8922a_set_rx_gain_normal_cck: the bias of 20 and 40 MHz, and the
    /// offset of the received power level.
    pub fn cck(&self, path: usize) -> (u32, u32) {
        let v = self.0[path][0].wrapping_neg();
        let fraction = (v & 3) as u32;
        let whole = (v >> 2) as i32 + 0xDC;
        if fraction == 0 {
            (0, whole as u32 & 0xFF)
        } else {
            ((4 - fraction) << 1, (whole + 1) as u32 & 0xFF)
        }
    }

    /// rtw8922a_set_rx_gain_normal_ofdm: the RSSI offset, and the
    /// compensation spread over three signed bytes.
    pub fn ofdm(&self, path: usize, gain_band: usize) -> (u32, [u32; 3]) {
        let v = self.0[path][gain_band + 1] as i32;
        let mut left = v * -4;
        let parts = [(); 3].map(|()| {
            let part = left.clamp(i8::MIN as i32, i8::MAX as i32);
            left -= part;
            part as u32 & 0xFF
        });
        ((v + 0xF8) as u32 & 0xFF, parts)
    }
}

fn bytes(to: &mut [u8], data: u32) {
    for (i, b) in to.iter_mut().enumerate() {
        *b = (data >> (8 * i)) as u8;
    }
}

impl BbGain {
    /// rtw89_phy_config_bb_gain_be over the selected entries of the
    /// BB_GAIN element. The address packs type, path and bandwidth, gain
    /// band and configuration type.
    pub fn parse(&mut self, entries: &[(u32, u32)]) {
        for &(addr, data) in entries {
            let [kind, path_bw, band, cfg] = addr.to_le_bytes();
            let (path, bw, band) = ((path_bw & 0xF) as usize, (path_bw >> 4) as usize, band as usize);
            if bw >= 2 || band >= BANDS || path >= 2 || (0xF9..=0xFE).contains(&addr) {
                continue;
            }
            match (cfg, kind) {
                (0, 0) => bytes(&mut self.lna[band][bw][path][..4], data),
                (0, 1) => bytes(&mut self.lna[band][bw][path][4..], data),
                (0, 2) => bytes(&mut self.tia[band][bw][path], data),
                (1, _) => {
                    // Sub-type 1 (high nibble) is the bandwidth.
                    let half = if kind & 0xF == 0 { 0 } else { 4 };
                    match kind >> 4 {
                        0 => self.rpl_20[band][path] = data as u8,
                        1 => bytes(&mut self.rpl_40[band][path], data),
                        2 => bytes(&mut self.rpl_80[band][path], data),
                        3 => bytes(&mut self.rpl_160[band][path][half..half + 4], data),
                        _ => {}
                    }
                }
                (3, 0) => bytes(&mut self.lna_op1db[band][bw][path][..4], data),
                (3, 1) => bytes(&mut self.lna_op1db[band][bw][path][4..], data),
                (3, 2) => bytes(&mut self.tia_lna_op1db[band][bw][path][..4], data),
                (3, 3) => bytes(&mut self.tia_lna_op1db[band][bw][path][4..], data),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_gain() {
        let g = RxGain([[4, -8, 0, 0, 100], [-3, 0, 0, 0, -128]]);
        // -4 is one whole dB down; 3 is a dB up less a quarter (bias 1 << 1).
        assert_eq!(g.cck(0), (0, 0xDB));
        assert_eq!(g.cck(1), (2, 0xDD));
        assert_eq!(g.ofdm(0, 0), (0xF0, [32, 0, 0]));
        assert_eq!(g.ofdm(0, 1), (0xF8, [0, 0, 0]));
        // -400 = -128 - 128 - 144, the last one cut to -128.
        assert_eq!(g.ofdm(0, 3), (0x5C, [0x80, 0x80, 0x80]));
        assert_eq!(g.ofdm(1, 3), (0x78, [127, 127, 127]));
    }

    #[test]
    fn channels() {
        let c = Chan::new(1).unwrap();
        assert_eq!((c.freq, c.chan_idx(), c.gain_band(), c.sco()), (2412, 1, 0, 109));
        let c = Chan::new(36).unwrap();
        assert_eq!((c.freq, c.chan_idx(), c.gain_band(), c.sco()), (5180, 0x20, 1, 51));
        assert_eq!(Chan::new(40).unwrap().chan_idx(), 0x22);
        assert_eq!(Chan::new(100).unwrap().chan_idx(), 0x30);
        assert_eq!(Chan::new(149).unwrap().chan_idx(), 0x50);
        assert_eq!(Chan::new(14).unwrap().freq, 2484);
        for n in [0, 15, 37, 68, 150, 181] {
            assert_eq!(Chan::new(n), None, "{n}");
        }
    }

    #[test]
    fn gain_table() {
        let mut g = BbGain::default();
        g.parse(&[
            // type 1, path 1, bandwidth 0, band 2, configuration 0.
            (0x0002_0101, 0x0033_2211),
            // rpl offsets, 160 MHz upper half, path 0, band 1.
            (0x0101_0031, 0x0403_0201),
            // Out of range: band 9.
            (0x0009_0000, 0xFFFF_FFFF),
        ]);
        assert_eq!(g.lna[2][0][1], [0, 0, 0, 0, 0x11, 0x22, 0x33]);
        assert_eq!(g.rpl_160[1][0], [0, 0, 0, 0, 1, 2, 3, 4]);
    }

    #[test]
    fn shipped_gain_table() {
        let file = include_bytes!("../firmware/rtw8922a_fw-3.bin");
        let t = crate::fw::table(file, crate::fw::ELEMENT_BB_GAIN).unwrap();
        let t = crate::phytbl::select(&t, 1, 1).unwrap();
        let mut g = BbGain::default();
        g.parse(&t);
        // Both paths of both ends of the spectrum get gains.
        for band in [0, 3] {
            for path in 0..2 {
                assert!(g.lna[band][0][path].iter().any(|&v| v != 0), "band {band} path {path}");
            }
        }
    }
}
