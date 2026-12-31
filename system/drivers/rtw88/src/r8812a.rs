//! What the RTL8812A (USB dongles RTL8812AU) does its own way beside
//! r88xxa.rs: the front end with its external amplifiers, the bands, the
//! one-antenna set-up, the 2.4 GHz spur on channels 13 and 14 and the I/Q
//! calibration of two paths at once.
//!
//! The sequences follow the Linux rtw88 driver (rtw8812a.c, rtw88xxa.c),
//! Copyright(c) 2024 Realtek Corporation, dual GPL-2.0/BSD-3-Clause
//! licence; written again in Rust, no code copied.

use crate::hw::Dev;
use crate::r88xxa::{BCN_CTRL, CUT_C, RRSR, RXPSEL};
use alloc::vec::Vec;
use rtw88_hw::{self as hw, reg};

/// The front-end pins and their inversion on path A; path B 0x200 above.
const PINMUX: u16 = 0x0CB0;
const INV: u16 = 0x0CB4;
const INV_MASK: u32 = 0x3ff0_0000;
const ANTSEL_SW: u16 = 0x0900;
/// From the registers of path A to those of path B.
const PATH: [u16; 2] = [0, 0x200];

/// MAC and baseband, AFE and radio registers the calibration restores.
const MACBB: [u16; 9] = [0x520, 0x550, 0x808, 0xa04, 0x90c, 0xc00, 0xe00, 0x838, 0x82c];
const AFE: [u16; 6] = [0xc5c, 0xc60, 0xc64, 0xc68, 0xcb0, 0xcb4];
const RF: [u8; 3] = [0x65, 0x8f, 0x00];

/// One path of a calibration step: its rounds, and their answer.
#[derive(Default)]
struct Side {
    rounds: Vec<(i32, i32)>,
    retries: usize,
    answer: Option<(i32, i32)>,
}

impl Side {
    /// A round read from the block; two that agree end the step.
    fn round(&mut self, x: u32, y: u32) {
        self.rounds.push((hw::iqk_signed_8821a(x), hw::iqk_signed_8821a(y)));
        self.answer = hw::iqk_agree_8821a(&self.rounds, 4);
    }
    fn spent(&self) -> bool {
        self.retries + self.rounds.len() >= 10
    }
}

impl Dev {
    /// The transmit and receive paths, from two bytes of the physical eFuse
    /// (rtw8812a's part of rtw88xxa_read_efuse): 1 says one, anything else
    /// two.
    pub(crate) fn antennas_8812a(&self) -> u8 {
        for addr in [1019, 1018] {
            let Ok(v) = self.read_efuse_byte(addr) else { break };
            for n in [v >> 5, (v >> 1) & 7] {
                if n != 0 {
                    return if n == 1 { 1 } else { 2 };
                }
            }
        }
        2
    }

    /// `v` to the register of path A and to the one of path B.
    fn both(&self, addr: u16, v: u32) {
        for o in PATH {
            self.w32(addr + o, v);
        }
    }

    fn both_mask(&self, addr: u16, mask: u32, v: u32) {
        for o in PATH {
            self.mask32(addr + o, mask, v);
        }
    }

    // -- Bands and channels ---------------------------------------------------

    /// The second path off (rtw8812a_config_1t).
    pub(crate) fn config_1t_8812a(&self) {
        self.mask32(RXPSEL, 0xff, 0x11);
        self.mask32(0x080C, 0xffff, 0x1111);
        self.mask32(0x0A04, 0x0c00_0000, 0);
        self.mask32(0x08BC, 0xc000_0060, 4);
        self.mask32(0x0E00, 0xf, 4);
        for a in [0x0E90, 0x0E60, 0x0E64] {
            self.w32(a, 0);
        }
    }

    /// The front end, the AGC, the CCK receiver and the basic rates of a
    /// band (the RTL8812A in rtw88xxa_switch_band).
    pub(crate) fn switch_band_8812a(&self, five: bool) {
        if five {
            self.set8(reg::CCK_CHECK, 1 << 7);
            // The queues drained before the CCK receiver goes away.
            self.drain_88xxa();
        }
        self.set32(RXPSEL, (1 << 28) | (1 << 29));
        self.mask32(0x0834, 0x3, if five { 2 } else { 1 });
        self.mask32(0x0830, 0x3_E000, if five { 0x15 } else { 0x17 });
        // The packet detector's threshold.
        let weak = !five && self.paths == 1 && self.efuse.ext & 1 == 0;
        self.mask32(0x0830, 0xE, if weak { 2 } else { 4 });
        self.mask32(0x082C, 0x3, five as u32);
        if five {
            self.front_end_5g();
        } else {
            self.front_end_2g();
        }
        self.mask32(0x080C, 0xf0, !five as u32);
        self.mask32(0x0A04, 0x0f00_0000, if five { 0xf } else { 1 });
        self.mask32(RRSR, 0xfffff, if five { 0x150 } else { 0x15f });
        if !five {
            self.clr8(reg::CCK_CHECK, 1 << 7);
        }
    }

    /// Path A's pins shared with Bluetooth: its own are left alone.
    fn front_end_btg(&self, pins: u32, inv: u32) {
        self.mask32(PINMUX, 0xff_ffff, pins & 0xff_ffff);
        self.mask32(INV, 0x33f0_0000, 0);
        self.w32(PINMUX + 0x200, pins);
        self.mask32(INV + 0x200, INV_MASK, inv);
    }

    fn front_end_2g(&self) {
        match self.efuse.rfe {
            1 if self.efuse.rfe_btg => self.front_end_btg(0x7777_7777, 0),
            0..=2 => {
                self.both(PINMUX, 0x7777_7777);
                self.both_mask(INV, INV_MASK, 0);
            }
            3 => {
                self.both(PINMUX, 0x5433_7770);
                self.both_mask(INV, INV_MASK, 0x010);
                self.mask32(ANTSEL_SW, 0x303, 1);
            }
            4 => {
                self.both(PINMUX, 0x7777_7777);
                self.both_mask(INV, INV_MASK, 0x001);
            }
            5 => {
                self.w8(PINMUX + 2, 0x77);
                self.w32(PINMUX + 0x200, 0x7777_7777);
                self.clr8(INV + 3, 1);
                self.mask32(INV + 0x200, INV_MASK, 0);
            }
            6 => {
                self.both(PINMUX, 0x0777_2770);
                self.both(INV, 0x77);
            }
            _ => {}
        }
    }

    fn front_end_5g(&self) {
        match self.efuse.rfe {
            0 => {
                self.both(PINMUX, 0x7733_7717);
                self.both_mask(INV, INV_MASK, 0x010);
            }
            1 if self.efuse.rfe_btg => self.front_end_btg(0x7733_7717, 0),
            1 => {
                self.both(PINMUX, 0x7733_7717);
                self.both_mask(INV, INV_MASK, 0);
            }
            2 | 4 => {
                self.both(PINMUX, 0x7733_7777);
                self.both_mask(INV, INV_MASK, 0x010);
            }
            3 => {
                self.both(PINMUX, 0x5433_7717);
                self.both_mask(INV, INV_MASK, 0x010);
                self.mask32(ANTSEL_SW, 0x303, 1);
            }
            5 => {
                self.w8(PINMUX + 2, 0x33);
                self.w32(PINMUX + 0x200, 0x7733_7777);
                self.set8(INV + 3, 1);
                self.mask32(INV + 0x200, INV_MASK, 0x010);
            }
            6 => {
                self.both(PINMUX, 0x0773_7717);
                self.both(INV, 0x77);
            }
            _ => {}
        }
    }

    /// The converter's clock moved away from channels 13 and 14, 20 MHz
    /// (rtw8812a_phy_fix_spur).
    pub(crate) fn fix_spur_8812a(&self, ch: u8) {
        let top = matches!(ch, 13 | 14);
        if self.cut == CUT_C {
            self.mask32(0x08AC, 0xC00, 2);
            self.mask32(0x08AC, 0x300, if top { 3 } else { 2 });
            self.mask32(0x08C4, 1 << 30, top as u32);
        } else if ch <= 14 {
            self.mask32(0x08AC, 0x300, if top { 3 } else { 2 });
        }
    }

    // -- I/Q calibration (rtw8812a_iqk) ---------------------------------------

    /// The tones, the block and the two transmitters; ends on page C1.
    fn iqk_tx_setup_8812a(&self, five: bool) {
        let e = &self.efuse;
        let odd = e.rfe == 1;
        self.page_c1(false);
        self.both(0x0C60, 0x7777_7777);
        self.both(0x0C64, 0x7777_7777);
        self.both(0x0C68, 0x1979_1979);
        self.both_mask(0x0C00, 0xf, 4);
        self.both_mask(0x0C5C, 7 << 24, 7);
        for p in 0..2 {
            for (a, v) in [(0xef, 0x80002), (0x30, 0x20000), (0x31, 0x3fffd), (0x32, 0xfe83f), (0x65, 0x931d5), (0x8f, 0x8a001)] {
                self.rf_write(p, a, v);
            }
        }
        self.w32(0x090C, 0x8000);
        self.both_mask(0x0C94, 1, 1);
        self.w32(0x0978, 0x2900_2000);
        self.w32(0x097C, 0xa900_2000);
        self.w32(0x0984, 0x0046_2910);
        self.page_c1(true);
        self.both(
            0x0C88,
            match (e.ext & 8 != 0, odd) {
                (true, true) => 0x8214_03e3,
                (true, false) => 0x8214_03f7,
                _ => 0x8214_03f1,
            },
        );
        if five {
            self.both(0x0C8C, 0x6816_3e96);
        } else {
            self.both(0x0C8C, 0x2816_3e96);
            if e.rfe == 3 {
                self.w32(0x0C88, if e.ext & 2 != 0 { 0x8214_03e3 } else { 0x8214_03f7 });
            }
        }
        self.both(0x0C80, 0x1800_8c10);
        self.both(0x0C84, 0x3800_8c10);
        self.both(0x0CE8, 0);
    }

    /// The block's word about a path.
    fn iqk_word(&self, p: usize) -> u32 {
        self.r32([0x0D00, 0x0D40][p])
    }

    /// One result of the block, 11 bits.
    fn iqk_value(&self, p: usize, sel: u32) -> u32 {
        self.w32(0x0CB8 + PATH[p], sel);
        (self.iqk_word(p) >> 16) & 0x7ff
    }

    /// Waits up to 20 ms for the block to finish the paths in `need`.
    fn iqk_wait(&self, need: [bool; 2]) -> bool {
        for _ in 0..20 {
            if (0..2).all(|p| !need[p] || self.iqk_word(p) & (1 << 10) != 0) {
                return true;
            }
            justdrv::sleep_ms(1);
        }
        false
    }

    /// The transmit step, both paths at once, until two rounds agree.
    fn iqk_tx_8812a(&self) -> [Option<(i32, i32)>; 2] {
        let mut s = [Side::default(), Side::default()];
        while s.iter().any(|x| x.answer.is_none()) && !s.iter().any(Side::spent) {
            self.both(0x0CB8, 0x0010_0000);
            self.w32(0x0980, 0xfa00_0000);
            self.w32(0x0980, 0xf800_0000);
            justdrv::sleep_ms(10);
            self.both(0x0CB8, 0);
            let ready = self.iqk_wait([true; 2]);
            for (p, x) in s.iter_mut().enumerate() {
                if ready && x.answer.is_some() {
                    continue;
                }
                if ready && self.iqk_word(p) & (1 << 12) == 0 {
                    x.round(self.iqk_value(p, 0x0200_0000), self.iqk_value(p, 0x0400_0000));
                } else {
                    x.retries += 1;
                }
            }
        }
        s.map(|x| x.answer)
    }

    /// The receivers of the paths whose transmitter is done, then the
    /// receive step with its values in, one path's shot after the other's.
    fn iqk_rx_8812a(&self, tx: [Option<(i32, i32)>; 2]) -> [Option<(i32, i32)>; 2] {
        let odd = self.efuse.rfe == 1;
        let on = tx.map(|t| t.is_some());
        self.page_c1(false);
        for p in 0..2u8 {
            // The oscillator leakage found by the transmit step.
            let v = (self.rf_read(p, 0x08) & 0xffc00) >> 10;
            self.rf_mask(p, 0x58, 0x7fe00, v);
        }
        for p in (0..2u8).filter(|&p| on[p as usize]) {
            for (a, v) in
                [(0xef, 0x80000), (0x30, 0x30000), (0x31, 0x3f7ff), (0x32, 0xfe7bf), (0x8f, 0x88001), (0x65, 0x931d1), (0xef, 0)]
            {
                self.rf_write(p, a, v);
            }
        }
        self.set32(0x0978, 1 << 31);
        self.clr32(0x0978, 1 << 31);
        self.w32(0x090C, 0x8000);
        self.w32(0x0984, 0x0046_a890);
        self.both(PINMUX, 0x7777_7717);
        self.both(INV, if odd { 0x77 } else { 0x0200_0077 });
        self.page_c1(true);
        for o in (0..2).filter(|&p| on[p]).map(|p| PATH[p]) {
            self.w32(0x0C80 + o, 0x3800_8c10);
            self.w32(0x0C84 + o, 0x1800_8c10);
            self.w32(0x0C88 + o, 0x8214_0119);
        }
        let mut s = [Side::default(), Side::default()];
        let pending = |s: &[Side; 2]| (0..2).any(|p| on[p] && s[p].answer.is_none());
        while pending(&s) && !s.iter().any(|x| x.spent() || x.rounds.len() >= 3) {
            for p in 0..2 {
                let Some((x, y)) = tx[p] else { continue };
                self.page_c1(false);
                self.mask32(0x0978, 0x03FF_8000, x as u32 & 0x7ff);
                self.mask32(0x0978, 0x7FF, y as u32 & 0x7ff);
                self.page_c1(true);
                let o = PATH[p];
                self.w32(0x0C8C + o, if odd { 0x2816_1500 } else { [0x2816_0cc0, 0x2816_0ca0][p] });
                self.w32(0x0CB8 + o, 0x0030_0000);
                self.w32(0x0CB8 + o, 0x0010_0000);
                justdrv::sleep_ms(5);
                self.w32(0x0C8C + o, 0x3c00_0000);
                self.w32(0x0CB8 + o, 0);
            }
            let ready = self.iqk_wait(on);
            for (p, x) in s.iter_mut().enumerate() {
                if !on[p] || (ready && x.answer.is_some()) {
                    continue;
                }
                if ready && self.iqk_word(p) & (1 << 11) == 0 {
                    x.round(self.iqk_value(p, 0x0600_0000), self.iqk_value(p, 0x0800_0000));
                } else {
                    x.retries += 1;
                }
            }
        }
        s.map(|x| x.answer)
    }

    /// What the block leaves on page C1 when it is done.
    fn iqk_rest(&self, o: u16) {
        self.page_c1(true);
        self.set32(0x0C90 + o, 1 << 7);
        self.set32(0x0CC4 + o, (1 << 18) | (1 << 29));
        self.set32(0x0CC8 + o, 1 << 29);
    }

    /// The I/Q calibration of both paths and the AGC of the channel
    /// (rtw8812a_phy_calibration); true when transmit and receive values
    /// were found for both. The neutral values go in otherwise. A card of
    /// one antenna never finishes its second path, in Linux neither.
    pub(crate) fn iqk_8812a(&mut self) -> bool {
        let five = self.channel > 14;
        self.page_c1(false);
        let macbb = MACBB.map(|a| self.r32(a));
        self.page_c1(true);
        let sel = PATH.map(|o| self.r32(0x0CB8 + o));
        self.page_c1(false);
        let afe = PATH.map(|o| AFE.map(|a| self.r32(a + o)));
        let rf = [0, 1].map(|p| RF.map(|a| self.rf_read(p, a)));
        // Transmission paused, beacons and the receiver off.
        self.w8(0x0522, 0x3f);
        self.w16(BCN_CTRL, self.r16(BCN_CTRL) & !((1 << 11) | (1 << 3)));
        self.w8(RXPSEL, 0);
        self.mask32(0x0838, 0xf, 0xc);
        self.w8(0x0A07, 0xf);

        self.iqk_tx_setup_8812a(five);
        let tx = self.iqk_tx_8812a();
        let rx = self.iqk_rx_8812a(tx);

        // The results: transmit on page C1, receive on page C.
        for p in 0..2 {
            let o = PATH[p];
            self.iqk_rest(o);
            let (x, y) = tx[p].unwrap_or((0x200, 0));
            self.mask32(0x0CCC + o, 0x7ff, y as u32 & 0x7ff);
            self.mask32(0x0CD4 + o, 0x7ff, x as u32 & 0x7ff);
            self.page_c1(false);
            let (x, y) = hw::iqk_rx_fill_8812a(rx[p]);
            self.mask32(0x0C10 + o, 0x3ff, x);
            self.mask32(0x0C10 + o, 0x03ff_0000, y);
        }

        // Everything back, the block to rest.
        for (p, saved) in (0u8..).zip(rf) {
            for (a, v) in RF.into_iter().zip(saved) {
                self.rf_write(p, a, v);
            }
            self.rf_write(p, 0xef, 0);
        }
        for p in 0..2 {
            for (a, v) in AFE.into_iter().zip(afe[p]) {
                self.w32(a + PATH[p], v);
            }
        }
        for p in 0..2 {
            let o = PATH[p];
            self.page_c1(true);
            for a in [0x0C80, 0x0C84, 0x0C88] {
                self.w32(a + o, 0);
            }
            self.w32(0x0C8C + o, 0x3c00_0000);
            self.iqk_rest(o);
            self.w32(0x0CB8 + o, sel[p]);
        }
        self.page_c1(false);
        for (a, v) in MACBB.into_iter().zip(macbb) {
            self.w32(a, v);
        }
        self.run_ops(&hw::agc_diff_8812a(self.channel, self.cond_88xxa()));
        tx.iter().chain(&rx).all(Option::is_some)
    }
}
