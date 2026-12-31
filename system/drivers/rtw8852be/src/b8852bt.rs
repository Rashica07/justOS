//! What the RTL8852BT (sold as RTL8852BE-VT, PCI 10ec:b520) decides
//! differently in the channel switch, as pure functions. The rest of its
//! differences are branches next to the 8852B's.
//!
//! From the Linux rtw89 driver v6.18 (rtw8852b_common.c), Copyright(c)
//! 2019-2024 Realtek Corporation, "GPL-2.0 OR BSD-3-Clause", used under
//! BSD-3-Clause; written again in Rust, no code copied.

/// The baseband writes that set both ADCs for 20 MHz, those of one path
/// (rtw8852bt_adc_cfg): register, mask, value of the field. Boards of RFE
/// type 51 and above reset the decimator sooner.
pub fn adc_cfg_20mhz(path: u32, rfe: u8) -> [(u32, u32, u32); 11] {
    let c = path * 0x100;
    let rx_clk = 0x12A0 + path * 0x2000;
    [
        (0xC0D4 + c, 0xF << 7, 0x8),
        (0xC0E8 + c, 0xFFFF << 16, 0x9),
        (0xC0E4 + c, 0x3 << 4, 0x2),
        (rx_clk, 0x1FF << 23, 0x49),
        (0xC0EC + c, 0x3 << 13, 0x0),
        (0xC0D4 + c, 0xF << 11, 0x2),
        (0xC0D4 + c, 0x3 << 26, 0x3),
        (0xC0D8 + c, 0xF << 5, 0xF),
        (0xC0C4 + c, 0x1F << 17, 0x0),
        // The TSSI's ADC clock: one register for both paths.
        (0x0704, 0x3 << 8, 0x0),
        (0xC0EC + c, 0xFF << 16, if rfe >= 51 { 0x2 } else { 0x3 }),
    ]
}

/// The tone left out of the channel estimate on the channels with the
/// 5760 MHz spur (BB 0x42B0 bits 10:0, rtw8852bt_set_csi_tone_idx).
pub fn csi_tone(ch: u8) -> Option<u32> {
    if !matches!(ch, 151 | 153 | 155 | 163) {
        return None;
    }
    let diff = (5760 - (5000 + 5 * ch as i32)) * 1_000_000;
    // s32_div_u32_round_closest, then the remainder in 0..2048.
    Some((diff + 78_125 / 2).div_euclid(78_125).rem_euclid(2048) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adc_settings() {
        let a = adc_cfg_20mhz(0, 1);
        assert_eq!(a[0], (0xC0D4, 0x780, 8));
        assert_eq!(a[3], (0x12A0, 0xFF80_0000, 0x49));
        assert_eq!(a[10], (0xC0EC, 0x00FF_0000, 3));
        let b = adc_cfg_20mhz(1, 51);
        assert_eq!((b[1].0, b[3].0, b[7].0, b[9].0, b[10].2), (0xC1E8, 0x32A0, 0xC1D8, 0x704, 2));
        for (_, mask, v) in a.into_iter().chain(b) {
            assert!(v <= mask >> mask.trailing_zeros());
        }
    }

    #[test]
    fn spur_tones() {
        assert_eq!(csi_tone(151), Some(64));
        assert_eq!(csi_tone(153), Some(1984));
        assert_eq!(csi_tone(149), None);
        assert_eq!(csi_tone(58), None);
    }
}
