//! The RTL8814A parts of the bring-up, USB only: MAC timings, the baseband
//! and the four radios, channels with the ADC clock and spur settings,
//! transmit power, the I/Q calibration. Two streams and 20 MHz are used.
//!
//! The sequences follow the Linux rtw88 driver (rtw8814a.c), Copyright(c)
//! 2025 Realtek Corporation, dual GPL-2.0/BSD-3-Clause licence; written
//! again in Rust, no code copied.

use crate::hw::{Dev, RCR_INIT};
use rtw88_hw::{self as hw, reg};

/// The baseband page of each path.
const PATH: [u16; 4] = [0x0C00, 0x0E00, 0x1800, 0x1A00];
/// The front-end pin registers of each path, and the shared one.
const RFE: [u16; 4] = [0x0CB0, 0x0EB0, 0x18B4, 0x1AB4];
const RFE_INV: u16 = 0x1ABC;
const SYS_CFG3: u16 = 0x1002;
const CCK_CHECK: u16 = 0x0454;
/// The analogue parts' power, per path.
const AFE_PWR: [u16; 4] = [0x0C60, 0x0E60, 0x1860, 0x1A60];
/// The calibration engine's command and report registers.
const IQK_CMD: u16 = 0x1B00;
const IQK_REPORT: u16 = 0x1B08;
const IQK_TX: u16 = 0x1B38;
const IQK_RX: u16 = 0x1B3C;
/// The registers the calibration changes and gives back.
const IQK_BB: [u16; 14] = [
    0x0A14, 0x0808, 0x0838, 0x090C, 0x0810, 0x0CB0, 0x0EB0, 0x18B4, 0x1AB4, 0x1ABC, 0x09A4, 0x0764, 0x0CBC, 0x0910,
];
/// Upper ends of the narrow-band filter's tone steps.
const NBI: [u32; 27] = [
    25, 55, 85, 115, 135, 155, 185, 205, 225, 245, 265, 285, 305, 335, 355, 375, 395, 415, 435, 455, 485, 505, 525, 555, 585,
    615, 635,
];

impl Dev {
    fn cond_8814a(&self) -> hw::Cond {
        hw::Cond::new(self.cut, 0, self.efuse.rfe).bus(self.usb())
    }

    /// Linux rtw8814a_mac_init.
    pub(crate) fn mac_init_8814a(&self) {
        self.w16(reg::CR, 0x06FF);
        self.run_ops(&hw::mac_ops_8814a(self.cond_8814a()));
        self.w8(reg::AUTO_LLT_V1 + 3, 3 << 1);
        self.w32(0x00B0, 0);
        self.w32(0x00B8, 0);
        self.mask32(0x0440, 0xF_FFFF, 0xF_FFFF);
        self.w16(0x042A, 0x3030);
        self.w16(reg::RXFLTMAP0, 0xFFFF);
        self.w16(reg::RXFLTMAP0 + 2, 0x0400);
        self.w16(reg::RXFLTMAP2, 0xFFFF);
        self.w32(reg::RCR, RCR_INIT);
        self.w8(0x04CA, 0x36);
        self.w8(0x04CB, 0x36);
        for a in [0x0428, 0x063A, 0x0514, 0x0516] {
            self.w16(a, 0x100A);
        }
        for (a, v) in [(0x0508, 0x005E_A42B), (0x050C, 0x0000_A44F), (0x0504, 0x005E_A324), (0x0500, 0x002F_A226)] {
            self.w32(a, v);
        }
        self.set8(0x0420, 1 << 7);
        self.w8(0x0640, 0x80);
        self.w16(reg::BCN_CTRL, 1 << 4 | 1 << 12);
        self.mask32(0x0540, 0xF_FFFF, 0x6404);
        self.w8(0x0558, 5);
        self.w8(0x0559, 2);
        self.w16(0x0510, 0x4413);
        self.w8(0x055D, 0xFF);
        self.w32(0x1448, 0x0807_0807);
        self.w32(0x144C, 0x0807_0807);
        if self.super_speed() {
            // No low-power link states.
            self.clr8(0xF008, 1 << 4 | 1 << 3);
            self.w16(0xF002, 0);
            self.clr8(0x04BC, 1 << 6);
        }
    }

    /// Stage 6: the baseband and radio tables (rtw8814a_phy_set_param).
    pub(crate) fn phy_set_param_8814a(&mut self) -> usize {
        self.set8(reg::SYS_FUNC_EN, 1 << 2);
        self.set8(SYS_CFG3, 3);
        // The four radios on.
        for a in [0x001F, 0x0020, 0x0021, 0x0076] {
            self.w8(a, 7);
        }
        let ops = hw::tables(self.chip, self.cond_8814a());
        let radio = ops.iter().position(|o| matches!(o, hw::Op::Rf(..))).unwrap_or(ops.len());
        self.run_ops(&ops[..radio]);
        let cap = (self.efuse.xtal & 0x3f) as u32;
        self.mask32(0x002C, 0x07FF_8000, cap | cap << 6);
        // CCK through path B.
        self.clr32(0x0A2C, 1 << 18 | 1 << 22);
        self.mask32(0x0A04, 0xF000_0000, 4);
        self.mask32(0x0A04, 0x0F00_0000, 5);
        self.run_ops(&ops[radio..]);
        let k = self.rf_read(0, 0x1C) & 0xF_FFFF;
        for p in 1..4 {
            self.rf_write(p, 0x1C, k);
        }
        self.set32(0x0808, 1 << 28 | 1 << 29);
        self.w8(0x0423, 0xFF);
        self.w32(0x04CC, 0x0201_FFFF);
        self.w8(0x0577, 3);
        self.w8(0x0652, 0);
        self.clr8(reg::GPIO_MUXCFG, 1 << 5);
        // The CCK receive antenna (config_cck_rx_antenna_init).
        self.clr32(0x0A00, 1 << 15);
        self.clr32(0x0A70, 1 << 7);
        self.clr32(0x0A74, 1 << 8);
        self.clr32(0x0A14, 1 << 7);
        self.mask32(0x0A20, 0x30, 1);
        self.set32(0x0A84, 1 << 28);
        // The front end's pins (init_rfe_reg).
        if let Some(pins) = match self.efuse.rfe {
            0 => Some(0xC0),
            1 | 2 => Some(0xF0),
            _ => None,
        } {
            self.mask32(0x1994, 0xF, 0xF);
            self.set8(reg::GPIO_MUXCFG + 2, pins);
        }
        self.clr8(0x04C6, 1 << 3);
        self.w8(0x0652, 235);
        self.w8(0x0421, 0x1F);
        self.w8(0x0070, 0);
        self.w8(0x003E, 0);
        ops.len()
    }

    // -- channels -------------------------------------------------------------

    /// Linux rtw8814a_set_channel at 20 MHz, then the transmit power.
    pub(crate) fn set_channel_8814a(&mut self, ch: u8) {
        let five = ch > 14;
        if self.channel == 0 || five != (self.r8(CCK_CHECK) & 0x80 != 0) {
            self.switch_band_8814a(five);
        }
        self.switch_channel_8814a(ch);
        self.clr32(0x0668, 1 << 7 | 1 << 8);
        self.w8(reg::DATA_SC, 0);
        self.adc_8814a();
        for p in 0..4 {
            self.rf_mask(p, 0x18, 0xC00, 3);
        }
        // Raw cut 0 is cut A.
        if self.cut == 0 {
            self.adc_clock_8814a();
        }
        self.spur_8814a(ch);
        self.tx_power_8814a(ch);
        self.channel = ch;
    }

    /// The ADC for 20 MHz.
    fn adc_8814a(&self) {
        self.mask32(0x08AC, 3, 0);
        self.mask32(0x082C, 0xF000, 6);
    }

    fn switch_band_8814a(&self, five: bool) {
        self.clr8(SYS_CFG3, 1);
        if !five {
            self.mask32(0x0958, 0x1F, 0);
        } else {
            self.w8(CCK_CHECK, 0x80);
            self.set32(0x0A80, 1 << 18);
        }
        // The front end: the pin functions of paths A to D, the inversion.
        const KEEP: u32 = 0;
        let (pins, inv) = match (five, self.efuse.rfe) {
            (false, 2) => ([0x7270_7270, 0x7270_7270, 0x7270_7270, 0x7770_7770], 0x72),
            (false, 1) => ([0x7777_7777; 4], 0x77),
            (false, _) => ([0x7777_7777, 0x7777_7777, 0x7777_7777, KEEP], 0x77),
            (true, 2) => ([0x3717_3717, 0x3717_3717, 0x3717_3717, 0x7717_7717], 0x37),
            (true, 1) => ([0x3317_3317, 0x3317_3317, 0x3317_3317, 0x7717_7717], 0x33),
            (true, _) => ([0x5477_5477; 4], 0x54),
        };
        for (a, v) in RFE.into_iter().zip(pins) {
            if v != KEEP {
                self.w32(a, v);
            }
        }
        self.mask32(RFE_INV, 0x0FF0_0000, inv);
        self.mask32(0x080C, 0xF0, if five { 0 } else { 2 });
        self.mask32(0x0A04, 0x0F00_0000, if five { 0xF } else { 5 });
        // OFDM alone, or with CCK.
        self.mask32(0x0808, 0x3000_0000, if five { 2 } else { 3 });
        if !five {
            self.w8(CCK_CHECK, 0);
            self.clr32(0x0A80, 1 << 18);
        }
        let swing = if five { self.efuse.swing_5g } else { self.efuse.swing_2g };
        for (p, page) in PATH.into_iter().enumerate() {
            self.mask32(page + 0x1C, 0xFFE0_0000, hw::swing_88xxa(swing, p as u8));
        }
        self.adc_8814a();
        self.set8(SYS_CFG3, 1);
    }

    fn switch_channel_8814a(&self, ch: u8) {
        let area = match ch {
            36..=48 => 0x494,
            50..=64 => 0x453,
            100..=116 => 0x452,
            118.. => 0x412,
            _ => 0x96A,
        };
        self.mask32(0x0860, 0x1FFE_0000, area);
        let ag = match ch {
            36..=64 => 0x101,
            100..=140 => 0x301,
            141.. => 0x501,
            _ => 0,
        };
        for p in 0..4 {
            self.rf_mask(p, 0x18, 0x7_03FF, ag << 8 | ch as u32);
        }
        // The gain table of the sub-band.
        match ch {
            36..=64 => self.mask32(0x0958, 0x1F, 1),
            100..=144 => self.mask32(0x0958, 0x1F, 2),
            149.. => self.mask32(0x0958, 0x1F, 3),
            _ => {}
        }
        let cck = match ch {
            1..=11 => [0x1A1B_0030, 0x090E_1317, 0x0000_0204],
            12 | 13 => [0x1A1B_0030, 0x090E_1217, 0x0000_0305],
            14 => [0x1A1B_0030, 0x0000_0E17, 0],
            _ => return,
        };
        for (a, v) in [0x0A20, 0x0A24, 0x0A28].into_iter().zip(cck) {
            self.w32(a, v);
        }
    }

    /// The ADC clock of cut A set again (rtw8814a_adc_clk).
    fn adc_clock_8814a(&self) {
        let (pause, dbg, trx) = (self.r8(reg::TXPAUSE), self.r32(0x08FC), self.r32(0x0808));
        self.w8(reg::TXPAUSE, 0x3F);
        let filter = PATH.map(|p| self.r32(p + 0x10));
        for p in PATH {
            self.w32(p + 0x10, 0);
            self.w32(p + 0x14, 0);
        }
        self.mask32(0x0A14, 0x300, 3);
        self.w32(0x08FC, 0);
        // The receiver idle.
        self.poll32(0x0FA0, 0x803E_0008, 0, 1000, 1);
        self.w8(0x0808, 0x11);
        self.set32(0x090C, 1 << 13);
        self.set8(0x0765, 3 << 1);
        self.set32(0x0804, 1 << 2);
        let all = |base: [u16; 4], v: u32| base.into_iter().for_each(|a| self.w32(a, v));
        all(AFE_PWR, 0x1580_0002);
        all(AFE_PWR, 0x0180_8003);
        self.clr8(0x0765, 1 << 2);
        self.clr32(0x0804, 1 << 2);
        all(PATH.map(|p| p + 0x5C), 0x0D08_0058);
        all(PATH.map(|p| p + 0x5C), 0x0D00_0058);
        all(AFE_PWR, 0x0580_8032);
        self.set8(0x0765, 1 << 2);
        self.set32(0x0804, 1 << 2);
        all(AFE_PWR, 0x0580_8032);
        all(AFE_PWR, 0x0580_0002);
        all(AFE_PWR, 0x0780_8003);
        self.clr8(0x0765, 3 << 1);
        self.clr32(0x0804, 1 << 2);
        self.clr32(0x090C, 1 << 13);
        self.w8(reg::TXPAUSE, pause);
        self.w32(0x08FC, dbg);
        self.w32(0x0808, trx);
        for (p, v) in PATH.into_iter().zip(filter) {
            self.w32(p + 0x10, v);
            self.w32(p + 0x14, 0x0100_0000);
        }
        self.mask32(0x0A14, 0x300, 0);
    }

    /// The card's own spurs masked out (rtw8814a_spur_calibration).
    fn spur_8814a(&mut self, ch: u8) {
        let rfe = self.efuse.rfe;
        let on = ch == 153 && rfe <= 2;
        self.mask32(0x087C, 0xF_E000, if on { 0x1E } else { 0xFC } >> 1);
        self.mask32(0x0874, 1, on as u32);
        for a in [0x0880, 0x0884, 0x0898] {
            self.w32(a, 0);
        }
        if on {
            self.set32(0x089C, 1 << 16);
        } else {
            self.w32(0x089C, 0);
        }
        if rfe == 0 && ch == 140 {
            if self.spur_save.is_none() {
                self.spur_save = Some((self.r32(0x082C), self.r32(0x0830)));
            }
            self.w32(0x082C, 0x7543_8170);
            self.w32(0x0830, 0x79A1_8A0A);
        } else if let Some((a, b)) = self.spur_save {
            self.w32(0x082C, a);
            self.w32(0x0830, b);
        }
        if !matches!(rfe, 0 | 1 | 6 | 7) {
            return;
        }
        let spur = match ch {
            14 => 2480i32,
            4..=8 => 2440,
            _ => {
                self.clr32(0x087C, 1 << 13);
                return;
            }
        };
        let tone = (2412 + (ch as i32 - 1) * 5 - spur).unsigned_abs() << 5;
        let step = NBI.iter().position(|&t| tone < t).map_or(0, |i| i as u32 + 1);
        self.mask32(0x087C, 0xF_C000, step);
        self.set32(0x087C, 1 << 13);
    }

    /// Each rate's power on each path (rtw8814a_set_tx_power_index).
    fn tx_power_8814a(&self, ch: u8) {
        let e = &self.efuse;
        let power = [&e.power, &e.power_b, &e.power_cd[0], &e.power_cd[1]];
        for (path, p) in (0u32..).zip(power) {
            let idx = hw::power_indexes(p, ch, self.chip);
            for (rate, i) in (0u32..).zip(idx) {
                if ch > 14 && rate < 4 {
                    continue;
                }
                let v = 0x0080_1000 | ((i as u32 + 2).min(0x3F) << 24) | path << 8 | rate;
                self.w32(0x1998, v);
                if rate == 0 {
                    self.w32(0x1998, v);
                }
            }
        }
    }

    // -- the I/Q calibration --------------------------------------------------

    /// The I/Q calibration of the four paths, run by the driver on the
    /// card's engine (rtw8814a_phy_calibration); true when every path took.
    pub(crate) fn iqk_8814a(&self) -> bool {
        let five = self.channel > 14;
        let mac = [0x0520, 0x0550].map(|a| (a, self.r32(a)));
        let bb = IQK_BB.map(|a| (a, self.r32(a)));
        let mode = [0, 1, 2, 3].map(|p| self.rf_read(p, 0));
        self.iqk_afe_8814a(true);
        // The MAC quiet, the baseband on the calibration's inputs.
        self.w8(reg::TXPAUSE, 0x3F);
        self.clr32(0x0550, 1 << 3 | 1 << 11);
        self.w8(0x0808, 0);
        self.mask32(0x0838, 0xF, 0xE);
        self.mask32(0x0A14, 0x300, 3);
        for a in RFE {
            self.w32(a, 0x7777_7777);
        }
        self.mask32(RFE_INV, 0x0FF0_0000, 0x77);
        self.mask32(0x0910, 0x00C0_0000, 0);
        self.mask32(0x0CBC, 0xF, 0);

        for p in 0..4 {
            self.rf_mask(p, 0x58, 1 << 19, 1);
        }
        for p in PATH {
            self.mask32(p + 0x94, 1 << 11 | 1 << 10 | 1, 0x401);
        }
        self.w32(IQK_CMD, if five { 0xF800_0FF1 } else { 0xF800_0EF1 });
        self.udelay(1000);
        self.w32(0x0810, 0x2010_1063);
        self.w32(0x090C, 0x0B00_C000);
        for p in 0..4 {
            self.iqk_leak_8814a(p);
        }
        let tx = [0, 1, 2, 3].map(|p| self.iqk_tx_8814a(p));
        let rx = [0, 1, 2, 3].map(|p| self.iqk_rx_8814a(p, five, tx[p as usize]));
        let ok = tx.iter().all(|t| t.is_some()) && !rx.contains(&false);

        self.iqk_reset_8814a();
        self.iqk_afe_8814a(false);
        for (a, v) in mac.into_iter().chain(bb) {
            self.w32(a, v);
        }
        for (p, m) in (0..).zip(mode) {
            self.rf_write(p, 0xEF, 0);
            self.rf_write(p, 0x8F, 0x8_8001);
            self.rf_write(p, 0, m & 0xF_FFFF);
        }
        ok
    }

    /// The analogue parts for the calibration, or back.
    fn iqk_afe_8814a(&self, on: bool) {
        for a in AFE_PWR {
            self.w32(a, if on { 0x0E80_8003 } else { 0x0780_8003 });
        }
        self.set32(0x090C, 1 << 13);
        self.set8(0x0765, 3 << 1);
        self.clr8(0x0765, 3 << 1);
        self.set32(0x0804, 1 << 2);
        self.clr32(0x0804, 1 << 2);
    }

    fn iqk_reset_8814a(&self) {
        for (a, v) in [(IQK_CMD, 0xF800_0000), (0x1B80, 6), (IQK_CMD, 0xF800_0000), (0x1B80, 2)] {
            self.w32(a, v);
        }
    }

    /// The local oscillator's leakage on one path (rtw8814a_lok_one_shot).
    fn iqk_leak_8814a(&self, p: u8) {
        self.mask32(0x09A4, 0x0030_0000, p as u32);
        self.w32(IQK_CMD, 0xF800_0001 | 1 << (p + 4));
        self.udelay(1000);
        if !self.poll32(IQK_CMD, 1, 0, 10, 1000) {
            self.iqk_reset_8814a();
            self.rf_write(p, 0x08, 0x0_8400);
            return;
        }
        self.w32(IQK_CMD, 0xF800_0000 | (p as u32) << 1);
        self.w32(0x1BD4, 0x003F_0001);
        let v = self.r32(0x1BFC);
        let (i, q) = hw::lok_8814a(v);
        self.rf_mask(p, 0x08, 0x0_7C00, i);
        self.rf_mask(p, 0x08, 0xF_8000, q);
    }

    /// One step of the engine on one path, up to four tries: did it take?
    /// The path's results are selected after it.
    fn iqk_shot_8814a(&self, p: u8, step: u32) -> bool {
        let ok = (0..4).any(|_| {
            self.w32(IQK_CMD, 0xF800_0001 | step << 8 | 1 << (p + 4));
            self.udelay(10_000);
            if !self.poll32(IQK_CMD, 1, 0, 20, 1000) {
                self.iqk_reset_8814a();
                return false;
            }
            self.r32(IQK_REPORT) & 1 << 26 == 0
        });
        self.w32(IQK_CMD, 0xF800_0000 | (p as u32) << 1);
        ok
    }

    /// The transmit side of one path: its result.
    fn iqk_tx_8814a(&self, p: u8) -> Option<u32> {
        self.mask32(0x09A4, 0x0030_0000, p as u32);
        self.iqk_shot_8814a(p, 3).then(|| self.r32(IQK_TX))
    }

    /// The receive side of one path; both results put in use.
    fn iqk_rx_8814a(&self, p: u8, five: bool, tx: Option<u32>) -> bool {
        let fill = PATH[p as usize] + 0x94;
        self.mask32(0x09A4, 0x0030_0000, p as u32);
        if !five {
            self.rf_mask(p, 0xDF, 1 << 11, 1);
            self.rf_write(p, 0x56, 0x5_1CE1);
            match p {
                0 | 1 => self.w32(0x0EB0, 0x5477_5477),
                2 => self.w32(0x18B4, 0x5477_5477),
                _ => {
                    self.w32(RFE_INV, 0x7540_0000);
                    self.w32(0x1AB4, 0x7777_7777);
                }
            }
        }
        let rx = self.iqk_shot_8814a(p, 9);
        if rx {
            // The read makes the engine take the result.
            self.w32(IQK_RX, 0x2000_0000);
            self.r32(IQK_RX);
        }
        match tx {
            Some(matrix) => self.w32(IQK_TX, matrix),
            None => self.clr32(fill, 1),
        }
        if !rx {
            self.clr32(fill, 1 << 11 | 1 << 10);
        }
        if !five {
            self.rf_mask(p, 0xDF, 1 << 11, 0);
        }
        rx
    }
}
