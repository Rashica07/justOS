//! What the RTL8851B (one antenna) decides differently from the 8852B,
//! as pure functions: its calibration bytes in the efuse, the channel
//! values of the baseband and the radio, the writes after the NCTL table.
//!
//! From the Linux rtw89 driver v6.18 (rtw8851b.c, rtw8851b_rfk.c,
//! rtw8851b_rfk_table.c, efuse.c, util.h), Copyright(c) 2022-2023 Realtek
//! Corporation, "GPL-2.0 OR BSD-3-Clause", used under BSD-3-Clause;
//! written again in Rust, no code copied.

/// The physical efuse's calibration area (phycap_addr, phycap_size).
pub const PHYCAP_ADDR: usize = 0x580;
pub const PHYCAP_SIZE: usize = 128;
/// The physical efuse byte with the chip cut in bits 7:4, read when the
/// register still says cut A (rtw89_read_efuse_ver).
pub const EF_CV_OFFSET: usize = 0x5EA;

/// The cut of [`EF_CV_OFFSET`]'s byte; 15 means none was written.
pub fn efuse_cv(b: u8) -> Option<u8> {
    Some(b >> 4).filter(|&v| v != 15)
}

/// The 8851B's own calibration bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhyCap {
    /// The ADC's delay setting (0x5AF, bits 4:0).
    pub adc_td: u8,
    /// Thermal meter trim (0x5DF), if the factory wrote it.
    pub thermal: Option<u8>,
    /// Power amplifier bias trim (0x5DE), if the factory wrote it.
    pub pa_bias: Option<u8>,
}

impl PhyCap {
    /// `map`: [`PHYCAP_SIZE`] bytes from [`PHYCAP_ADDR`].
    pub fn parse(map: &[u8]) -> PhyCap {
        let at = |a: usize| map.get(a - PHYCAP_ADDR).copied().unwrap_or(0xFF);
        let written = |v: u8| (v != 0xFF).then_some(v);
        PhyCap { adc_td: at(0x5AF) & 0x1F, thermal: written(at(0x5DF)), pa_bias: written(at(0x5DE)) }
    }
}

/// RF 0x43 bits 19:16 from the thermal trim (rtw8851b_thermal_trim).
pub fn thermal_setting(raw: u8) -> u32 {
    (((raw & 1) << 3) | ((raw & 0x1F) >> 1)) as u32
}

/// The 2.4 GHz and 5 GHz values of the bias trim (RF 0x60 bits 15:12 and
/// 19:16, rtw8851b_pa_bias_trim).
pub fn pa_bias_setting(raw: u8) -> (u32, u32) {
    ((raw & 0xF) as u32, (raw >> 4) as u32)
}

/// BB 0xC0D8 bits 8:5 (rtw8851b_bw_setting's adc_bw_sel).
pub fn adc_bw_sel(adc_td: u8) -> u32 {
    match adc_td {
        0x11 => 0x5,
        0x09 => 0x3,
        _ => 0x4,
    }
}

/// Whether the board switches between two antennas with GPIO 16 and 17
/// (rtw8851b_rfe_gpio).
pub fn rfe_has_antenna_switch(rfe: u8) -> bool {
    rfe <= 50 && rfe % 3 == 2
}

/// The bit of BB 0x5868 where the two antenna switch outputs of a state
/// start (rtw8851b_bb_gpio_trsw).
pub fn trsw_shift(tx_path_en: u32, trsw_tx: u32, trsw_rx: u32) -> u32 {
    16 + (tx_path_en * 4 + trsw_tx * 2 + trsw_rx) * 2
}

/// RF 0x18 for a channel, the width left as it was (_ch_setting).
pub fn rf18_channel(old: u32, ch: u8) -> u32 {
    let mut v = old & 0xFFFFF & !(0x3 << 16 | 1 << 15 | 1 << 14 | 1 << 13 | 0x3 << 8 | 0xFF);
    v |= ch as u32;
    if ch > 14 {
        v |= 1 << 16 | 1 << 8;
    }
    v | 1 << 12
}

/// RF 0x18 at 20 MHz (_bw_setting).
pub fn rf18_20mhz(old: u32) -> u32 {
    let v = old & 0xFFFFF & !(0x3 << 10) | 3 << 10;
    v & !(1 << 15 | 1 << 14 | 1 << 13 | 1 << 12) | 1 << 12
}

/// The frequency (MHz) of the spur inside a 20 MHz channel, if it has one
/// (rtw8851b_spur_freq).
pub fn spur_freq(ch: u8) -> Option<u32> {
    match ch {
        151 | 153 | 155 | 163 => Some(5760),
        54 | 58 => Some(5280),
        _ => None,
    }
}

/// s32_div_u32_round_closest.
fn div_closest(a: i32, b: i32) -> i32 {
    (a + b / 2).div_euclid(b)
}

/// How far the spur is from the centre of channel `ch`, in Hz.
fn spur_offset(ch: u8) -> Option<i32> {
    Some((spur_freq(ch)? as i32 - (5000 + 5 * ch as i32)) * 1_000_000)
}

/// The notch filter for the spur: tone (BB 0x46E4 bits 7:0) and fraction
/// (bits 11:10), for 20 MHz (rtw8851b_set_nbi_tone_idx).
pub fn nbi_tone(ch: u8) -> Option<(u32, u32)> {
    let diff = spur_offset(ch)?;
    let (idx, frac) = (diff.div_euclid(312_500), diff.rem_euclid(312_500));
    Some(((idx + 32).rem_euclid(64) as u32, div_closest(frac, 78_125) as u32))
}

/// The tone left out of the channel estimate (BB 0x42B0 bits 10:0,
/// rtw8851b_set_csi_tone_idx).
pub fn csi_tone(ch: u8) -> Option<u32> {
    Some(div_closest(spur_offset(ch)?, 78_125).rem_euclid(2048) as u32)
}

/// The crest factor reduction and clipping of a 20 MHz channel
/// (rtw8851b_set_cfr): BB 0x4B30 bits 9:0 and 19:10, 0x4B3C bits 15:12
/// and 19:16. Gentler at the two ends of the 2.4 GHz band.
pub fn cfr(ch: u8) -> [u32; 4] {
    if ch == 1 || ch == 13 {
        [0xF8, 0x120, 0x0, 0x3]
    } else {
        [0x120, 0x3FF, 0x3, 0x7]
    }
}

/// The baseband writes after the NCTL table (rtw8851b_nctl_post_defs):
/// register, mask, value of the field.
pub const NCTL_POST: [(u32, u32, u32); 17] = [
    (0x5864, 0x1800_0000, 0x3),
    (0x7864, 0x1800_0000, 0x3),
    (0x030C, 0xFF00_0000, 0x13),
    (0x032C, 0xFFFF_0000, 0x0041),
    (0x12B8, 0x1000_0000, 0x1),
    (0x2008, 0x01FF_FFFF, 0x00F_FFFF),
    (0x0C60, 0x0000_0003, 0x3),
    (0x0C6C, 0x0000_0001, 0x1),
    (0x58AC, 0x0800_0000, 0x1),
    (0x78AC, 0x0800_0000, 0x1),
    (0x0730, 0x0000_3800, 0x7),
    (0x2730, 0x0000_3800, 0x7),
    (0x0C7C, 0x00E0_0000, 0x1),
    (0x58C0, 0x0001_FFFF, 0x0),
    (0x78C0, 0x0001_FFFF, 0x0),
    (0x58FC, 0x3F00_0000, 0x0),
    (0x78FC, 0x3F00_0000, 0x0),
];

/// Offsets in the logical efuse (struct rtw8851b_efuse; the 8852B's are
/// the same).
pub const EFUSE_RFE_TYPE: usize = 0x2CA;
pub const EFUSE_COUNTRY: usize = 0x2CB;
pub const EFUSE_PCIE_MAC: usize = 0x400;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phytbl;
    use alloc::vec::Vec;

    #[test]
    fn efuse_layout() {
        // struct rtw8851b_efuse, field by field: rsvd[0x210], the TSSI of
        // path A (6 + 5 + 7 + 14), rsvd1[136], then single bytes.
        let channel_plan = 0x210 + (6 + 5 + 7 + 14) + 136;
        // channel_plan, xtal_k, rsvd2, iqk_lck, rsvd3[8], eeprom_version,
        // customer_id, two bb swings, trk mode, trx path, then rfe_type.
        let rfe = channel_plan + 4 + 8 + 6;
        assert_eq!(rfe, EFUSE_RFE_TYPE);
        assert_eq!(rfe + 1, EFUSE_COUNTRY);
        // country_code[2], rsvd4[3], therm, rsvd5[3], five gains with four
        // bytes between, rsvd10[35], 6 + 5 power indexes, 3 bytes of
        // nibbles, rsvd11[0xf2], then the PCIe part with the MAC address.
        let mac = rfe + 1 + 2 + 3 + 1 + 3 + 9 + 35 + 6 + 5 + 3 + 0xF2;
        assert_eq!(mac, EFUSE_PCIE_MAC);
    }

    #[test]
    fn calibration_bytes() {
        let mut m = [0xFFu8; PHYCAP_SIZE];
        assert_eq!(PhyCap::parse(&m), PhyCap { adc_td: 0x1F, thermal: None, pa_bias: None });
        m[0x2F] = 0xF1;
        m[0x5F] = 0x13;
        m[0x5E] = 0xA5;
        assert_eq!(PhyCap::parse(&m), PhyCap { adc_td: 0x11, thermal: Some(0x13), pa_bias: Some(0xA5) });
        assert_eq!(thermal_setting(0x13), 1 << 3 | 0x09);
        assert_eq!(pa_bias_setting(0xA5), (5, 10));
        assert_eq!((adc_bw_sel(0x11), adc_bw_sel(0x09), adc_bw_sel(0x19), adc_bw_sel(0)), (5, 3, 4, 4));
        assert_eq!(efuse_cv(0x1F), Some(1));
        assert_eq!(efuse_cv(0xF0), None);
        assert!(rfe_has_antenna_switch(2) && rfe_has_antenna_switch(50));
        assert!(!rfe_has_antenna_switch(1) && !rfe_has_antenna_switch(3) && !rfe_has_antenna_switch(53));
        assert_eq!((trsw_shift(0, 0, 0), trsw_shift(1, 1, 1)), (16, 30));
    }

    #[test]
    fn channel_values() {
        // Channel 6 from a radio left at 80 MHz on channel 36.
        let old = 1 << 16 | 1 << 8 | 1 << 10 | 1 << 15 | 36;
        assert_eq!(rf18_channel(old, 6), 1 << 10 | 1 << 12 | 6);
        assert_eq!(rf18_20mhz(rf18_channel(old, 6)), 3 << 10 | 1 << 12 | 6);
        assert_eq!(rf18_20mhz(rf18_channel(0xC0000, 149)), 0xC0000 | 1 << 16 | 1 << 8 | 3 << 10 | 1 << 12 | 149);
        // 5760 - 5765 MHz: 16 tones of 312.5 kHz below the centre, 64 of
        // 78.125 kHz.
        assert_eq!(nbi_tone(153), Some((16, 0)));
        assert_eq!(csi_tone(153), Some(2048 - 64));
        // 5760 - 5755: 16 above.
        assert_eq!(nbi_tone(151), Some((48, 0)));
        assert_eq!(csi_tone(151), Some(64));
        assert_eq!(nbi_tone(149), None);
        assert_eq!(csi_tone(6), None);
        assert_eq!(cfr(1), [0xF8, 0x120, 0, 3]);
        assert_eq!(cfr(36), [0x120, 0x3FF, 3, 7]);
    }

    #[test]
    fn nctl_post_values_fit() {
        for (reg, mask, v) in NCTL_POST {
            assert!(reg < 0x8000 && v <= mask >> mask.trailing_zeros(), "{reg:#x}");
        }
    }

    /// The blob made from rtw8851b_table.c: the entry counts and the first
    /// and last pair of each array, as they are in the source.
    #[test]
    fn shipped_tables() {
        let blob = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/firmware/rtw8851b_tables.bin")).unwrap();
        let t = phytbl::blob_tables(&blob);
        let ids: Vec<u32> = t.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, [phytbl::ELM_BB_REG, phytbl::ELM_RADIO_A, phytbl::ELM_RF_NCTL]);
        let ends = |i: usize| (t[i].1.regs.len(), t[i].1.regs[0], *t[i].1.regs.last().unwrap());
        assert_eq!(ends(0), (977, (0x704, 0x601E_0500), (0x0F8, 0x2023_0307)));
        assert_eq!(ends(1), (978, (0xF001_0000, 0), (0x0FE, 0x28)));
        assert_eq!(ends(2), (991, (0x8000, 0x8), (0x8088, 0)));
        // Every RFE type and cut the radio's headlines name picks a branch.
        let heads: Vec<u32> = t[1].1.regs.iter().take_while(|r| r.0 >> 28 == 0xF).map(|r| r.0 & 0x0FFF_FFFF).collect();
        assert!(!heads.is_empty());
        for h in heads {
            let (rfe, cv) = ((h >> 16) as u8, h as u8);
            for (_, tbl) in &t {
                assert!(!phytbl::select(&tbl.regs, rfe, cv).unwrap().is_empty(), "RFE {rfe} cut {cv}");
            }
        }
    }
}
