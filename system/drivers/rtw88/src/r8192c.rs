//! The RTL8188CUS, RTL8188RU and RTL8192CU parts of the bring-up
//! (802.11n at 2.4 GHz, one or two paths, USB only). Much is as on the
//! younger RTL8188EU, see `r8188e.rs`; here are the power sequence, the
//! board's tables, the second path and the calibration.
//!
//! The sequences follow the FreeBSD rtwn driver (sys/dev/rtwn/rtl8192c),
//! Copyright (c) 2010 Damien Bergamini, 2015 Stefan Sperling, 2015-2016
//! Andriy Voskoboinyk, ISC and BSD-2-Clause licences; written again in
//! Rust, no code copied. The tables are in `table8192c.rs`.

use crate::hw::{Dev, Fail, Res};
use crate::r8188e::{IQK_ADDA, IQK_BB};
use crate::r8723d::TXAGC;
use rtw88_hw::{self as hw, reg};

const APS_FSMCO: u16 = 0x0004;
const LDOV12D: u16 = 0x0021;
const APSD_CTRL: u16 = 0x0600;

impl Dev {
    /// The board from the version register; the eFuse adds its kind later.
    pub(crate) fn board_8192c(&mut self, id: u32) {
        self.board = hw::Board92c::new(id, self.r32(0x00EC));
        self.paths = 1 + self.board.two_rx as u8;
    }

    fn wait_8192c(&self, a: u16, mask: u32, val: u32, tries: u32, step_us: u32) -> Res<()> {
        if self.poll32(a, mask, val, tries, step_us) { Ok(()) } else { Err(Fail("power on: no answer", a as u32)) }
    }

    pub(crate) fn power_on_8192c(&self) -> Res<()> {
        // The eFuse loaded by itself.
        self.wait_8192c(APS_FSMCO, 1 << 1, 1 << 1, 5000, 10)?;
        // The power registers unlocked, the regulator on PWM.
        self.w8(reg::RSV_CTRL, 0);
        self.w8(0x0011, 0x2b);
        self.udelay(100);
        if self.r8(LDOV12D) & 1 == 0 {
            self.set8(LDOV12D, 1);
            self.udelay(100);
            self.clr8(0x0000, 1);
        }
        // The MAC powers itself on.
        self.set8(APS_FSMCO + 1, 1);
        self.wait_8192c(APS_FSMCO, 1 << 8, 0, 5000, 10)?;
        // Radio, GPIO and LEDs on, the radio no longer isolated.
        self.w16(APS_FSMCO, 0x0812);
        self.clr8(0x0001, 1 << 1);
        self.clr8(APSD_CTRL, 1 << 6);
        self.wait_8192c(APSD_CTRL, 1 << 7, 0, 1000, 50)?;
        // The DMA engines, the protocol blocks, security, the 32K timer.
        self.w16(reg::CR, self.r16(reg::CR) | 0x063F);
        self.w8(0xFE10, 0x19);
        Ok(())
    }

    /// Stage 6: the baseband, gain and radio tables of the board, the
    /// settings that follow them.
    pub(crate) fn phy_set_param_8192c(&mut self) -> usize {
        let b = self.board;
        self.w16(reg::SYS_FUNC_EN, self.r16(reg::SYS_FUNC_EN) | (1 << 13) | 3);
        self.w16(0x0028, 0xdb83);
        self.w8(reg::RF_CTRL, 7);
        // USB analogue and digital, the baseband out of reset.
        self.w8(reg::SYS_FUNC_EN, 0x17);
        self.w8(0x0022, 0x0f);
        self.w8(0x0015, 0xe9);
        self.w8(0x0025, 0x80);
        let mut n = 0;
        let bb = hw::bb_ops_8192c(&b);
        self.run_ops(&bb);
        n += bb.len();
        if b.two_rx && !b.two_tx {
            // Two receivers, one transmitter: the second path only listens.
            self.mask32(0x0804, 0x3, 2);
            self.mask32(0x090c, 0x0030_0033, 0x0020_0022);
            self.mask32(0x0a04, 0xff00_0000, 0x45);
            self.mask32(0x0c04, 0xff, 0x23);
            self.mask32(0x0c70, 0x30, 1);
            for a in [0x0e74, 0x0e78, 0x0e7c, 0x0e80, 0x0e88] {
                self.mask32(a, 0x0c00_0000, 2);
            }
        }
        let agc = hw::agc_ops_8192c(&b);
        self.run_ops(&agc);
        n += agc.len();
        // The CCK high power bit, for the signal strength.
        self.cck_bnd.0 = (self.r32(0x0824) & 0x200 != 0) as u8;

        for c in 0..self.paths {
            // The serial interface of the path driven by us meanwhile.
            let shift = 16 * c as u32;
            let (oe, hssi) = (0x0860 + 4 * c as u16, 0x0824 + 8 * c as u16);
            let env = self.r32(0x0870) & 0x10 << shift;
            self.set32(oe, 1 << 20);
            self.udelay(1);
            self.set32(oe, 1 << 4);
            self.udelay(1);
            self.clr32(hssi, 0x400);
            self.udelay(1);
            self.clr32(hssi, 0x800);
            self.udelay(1);
            let rf = hw::rf_ops_8192c(&b, c);
            self.run_ops(&rf);
            n += rf.len();
            let v = self.r32(0x0870);
            self.w32(0x0870, v & !(0x10 << shift) | env);
        }
        if b.umc_a() {
            self.rf_write(0, 0x1a, 0x30255);
            self.rf_write(0, 0x1b, 0x50a00);
        }
        // CCK and OFDM on.
        self.set32(0x0800, (1 << 24) | (1 << 25));
        if !b.two_rx {
            // The antenna switch under the baseband.
            self.set8(0x004E, 1 << 7);
            self.set32(0x0878, 1 << 13);
            self.clr8(0x004E, 1 << 7);
        }
        // Aggregates: their lengths by rate, the pause, the frames.
        self.w32(0x0458, 0x9999_7631);
        self.w8(0x051A, 0x16);
        self.w16(0x04CA, 0x0708);
        n
    }

    /// Channels 1 to 13, 20 MHz.
    pub(crate) fn set_channel_8192c(&self, ch: u8) {
        for c in 0..1 + self.board.two_tx as u8 {
            let idx = hw::power_8192c(&self.efuse.power_8192c, &self.board, ch, c);
            let regs = if c == 0 { &TXAGC } else { &hw::TXAGC_B_8192C };
            for (&(a, m), v) in regs.iter().zip(idx) {
                self.mask32(a, m, v as u32);
            }
        }
        for c in 0..self.paths {
            let v = self.rf_read(c, 0x18);
            self.rf_write(c, 0x18, v & !0x3ff | ch as u32);
        }
        self.set8(0x0603, 1 << 2);
        self.clr32(0x0800, 1);
        self.clr32(0x0900, 1);
        self.set32(0x0884, 1 << 10);
        let v = self.rf_read(0, 0x18);
        self.rf_write(0, 0x18, v & !0xfff | 0x400 | ch as u32);
        self.channel_mac(false);
    }

    /// The I/Q calibration, two rounds that agree out of three, then the
    /// LC calibration, the USB PHY and the power amplifier's bias.
    pub(crate) fn iqk_8192c(&self) -> bool {
        let two = self.board.two_tx;
        let adda = IQK_ADDA.map(|a| self.r32(a));
        let bb = IQK_BB.map(|a| self.r32(a));
        let hssi = self.r32(0x0820);
        let mac = (self.r8(reg::TXPAUSE), self.r8(0x0550), self.r8(0x0551), self.r8(reg::GPIO_MUXCFG));

        let mut last: Option<[Option<[u32; 4]>; 2]> = None;
        let mut good = [None; 2];
        for _ in 0..3 {
            self.w32(IQK_ADDA[0], if two { 0x04db_25a4 } else { 0x0b1b_25a0 });
            for a in &IQK_ADDA[1..] {
                self.w32(*a, if two { 0x04db_25a4 } else { 0x0bdb_25a0 });
            }
            self.w32(0x0820, hssi | 0x100);
            self.w32(0x0828, hssi | 0x100);
            self.set32(0x0a04, 0x0f00_0000);
            self.w32(0x0c04, 0x03a0_5600);
            self.w32(0x0c08, 0x0008_00e4);
            self.w32(0x0874, 0x2220_4000);
            self.set32(0x0870, 0x0400_0400);
            self.clr32(0x0860, 0x400);
            self.clr32(0x0864, 0x400);
            if two {
                self.w32(0x0840, 0x0001_0000);
                self.w32(0x0844, 0x0001_0000);
            }
            self.w8(reg::TXPAUSE, 0x3f);
            self.w8(0x0550, mac.1 & !8);
            self.w8(0x0551, mac.2 & !8);
            self.w8(reg::GPIO_MUXCFG, mac.3 & !0x20);
            self.w32(0x0b68, 0x0008_0000);
            if two {
                self.w32(0x0b6c, 0x0008_0000);
            }
            self.w32(0x0e28, 0x8080_0000);
            self.w32(0x0e40, 0x0100_7c00);
            self.w32(0x0e44, 0x0100_4800);
            // Twice; the second answer counts.
            self.iqk_chain_8192c(0);
            let mut r = [self.iqk_chain_8192c(0), None];
            if two {
                // The first path in standby.
                self.w32(0x0e28, 0);
                self.w32(0x0840, 0x0001_0000);
                self.w32(0x0e28, 0x8080_0000);
                for a in IQK_ADDA {
                    self.w32(a, 0x0b1b_25a4);
                }
                self.iqk_chain_8192c(1);
                r[1] = self.iqk_chain_8192c(1);
            }
            for (a, v) in IQK_BB.iter().zip(bb) {
                self.w32(*a, v);
            }
            self.w32(0x0e28, 0);
            self.w32(0x0840, 0x0003_2ed3);
            if two {
                self.w32(0x0844, 0x0003_2ed3);
            }
            if let Some(l) = last {
                let same = |c: usize| matches!((l[c], r[c]), (Some(a), Some(b)) if hw::iqk_agree(&a, &b));
                if same(0) && (!two || same(1)) {
                    good = r;
                    break;
                }
            }
            last = Some(r);
        }

        if hssi & 0x100 == 0 {
            self.w32(0x0820, hssi);
            self.w32(0x0828, hssi);
        }
        for (a, v) in IQK_ADDA.iter().zip(adda) {
            self.w32(*a, v);
        }
        self.w8(reg::TXPAUSE, mac.0);
        self.w8(0x0550, mac.1);
        self.w8(0x0551, mac.2);
        self.w8(reg::GPIO_MUXCFG, mac.3);
        self.w32(0x0e30, 0x0100_8c00);
        self.w32(0x0e34, 0x0100_8c00);

        for (c, r) in good.into_iter().enumerate() {
            let Some([tx0, tx1, rx0, rx1]) = r else { continue };
            let c = c as u16;
            // Gain, high bits, receiver; the half bits of path B are lower.
            let (gain, high, rx, half) = (0x0c80 + 8 * c, 0x0c94 + 8 * c, 0x0c14 + 8 * c, 31 - 4 * c as u32);
            let (x, y) = hw::iqk_tx_8188e(tx0, tx1, self.r32(gain) >> 22);
            self.mask32(gain, 0x3ff, x.0);
            self.mask32(0x0c4c, 1 << half, x.1);
            self.mask32(high, 0xf000_0000, y.0 >> 6);
            self.mask32(gain, 0x003f_0000, y.0 & 0x3f);
            self.mask32(0x0c4c, 1 << (half - 2), y.1);
            self.mask32(rx, 0x3ff, rx0);
            self.mask32(rx, 0xfc00, rx1 & 0x3f);
            if c == 0 {
                self.mask32(0x0ca0, 0xf000_0000, rx1 >> 6);
            } else {
                self.mask32(0x0c78, 0x0000_f000, rx1 >> 6);
            }
        }
        self.lck_8723d();
        self.w8(0xFE40, 0xe0);
        self.w8(0xFE41, 0x8d);
        self.w8(0xFE42, 0x80);
        self.pa_bias_8192c();
        good[0].is_some()
    }

    /// The power amplifier's bias, where the factory did not set it.
    fn pa_bias_8192c(&self) {
        let pa = self.efuse_phys.get(0x1fa).copied().unwrap_or(0xff);
        for c in 0..self.paths {
            if pa & 1 << c == 0 {
                for v in [0x0f406, 0x4f406, 0x8f406, 0xcf406] {
                    self.rf_write(c, 0x15, v);
                }
            }
        }
        if pa & 0x10 == 0 {
            self.w8(0x0016, self.r8(0x0016) & !0xf0 | 0x90);
        }
    }

    /// One transmit and receive calibration of a path: its four results,
    /// or none when either failed.
    fn iqk_chain_8192c(&self, c: u16) -> Option<[u32; 4]> {
        let field = |a: u16| (self.r32(a) >> 16) & 0x3ff;
        if c == 0 {
            let two = self.board.two_tx;
            self.w32(0x0e30, 0x1000_8c1f);
            self.w32(0x0e34, 0x1000_8c1f);
            self.w32(0x0e38, 0x8214_0102);
            self.w32(0x0e3c, if two { 0x2816_0202 } else { 0x2816_0502 });
            if two {
                self.w32(0x0e50, 0x1000_8c22);
                self.w32(0x0e54, 0x1000_8c22);
                self.w32(0x0e58, 0x8214_0102);
                self.w32(0x0e5c, 0x2816_0202);
            }
            self.w32(0x0e4c, 0x0010_28d1);
            self.w32(0x0e48, 0xf900_0000);
            self.w32(0x0e48, 0xf800_0000);
        } else {
            self.w32(0x0e60, 2);
            self.w32(0x0e60, 0);
        }
        justdrv::sleep_ms(10);
        let status = self.r32(0x0eac);
        let o = 0x20 * c;
        let r = [field(0x0e94 + o), field(0x0e9c + o), field(0x0ea4 + o), field(0x0eac + o)];
        hw::iqk_valid_8192c(status, c as u32, &r).then_some(r)
    }
}
