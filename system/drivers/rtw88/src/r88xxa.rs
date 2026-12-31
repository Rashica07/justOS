//! The parts of the bring-up the RTL8821A (USB dongles RTL8811AU and
//! RTL8821AU) and the RTL8812A share: an 802.11ac radio on the older MAC,
//! so power on, buffer pages, MAC settings, bands and channels, radio reads
//! and transmit power are their own, and so is the I/Q calibration, which
//! the driver does (the RTL8821A's here, the RTL8812A's in r8812a.rs).
//!
//! The sequences follow the Linux rtw88 driver (rtw88xxa.c, rtw8821a.c),
//! Copyright(c) 2024 Realtek Corporation, dual GPL-2.0/BSD-3-Clause
//! licence; written again in Rust, no code copied.

use crate::hw::{Dev, Fail, Res, RCR_APP_PHYSTS, RCR_INIT_11N};
use alloc::vec::Vec;
use rtw88_hw::{self as hw, reg, Chip};

const APS_FSMCO: u16 = 0x0004;
const LDO_SWR_CTRL: u16 = 0x007C;
const RF_B_CTRL: u16 = 0x0076;
const HMETFR: u16 = 0x01CC;
const LLT_INIT: u16 = 0x01E0;
const RQPN: u16 = 0x0200;
const DWBCN0_CTRL: u16 = 0x0208;
const TXDMA_OFFSET_CHK: u16 = 0x020C;
const RQPN_NPQ: u16 = 0x0214;
const RXDMA_STATUS: u16 = 0x0288;
pub(crate) const TXPKT_EMPTY: u16 = 0x041A;
pub(crate) const RRSR: u16 = 0x0440;
pub(crate) const BCN_CTRL: u16 = 0x0550;
pub(crate) const RXPSEL: u16 = 0x0808;
const CCASEL: u16 = 0x082C;
const HSSI_READ: u16 = 0x08B0;
const TXSCALE_A: u16 = 0x0C1C;
const RFE_PINMUX_A: u16 = 0x0CB0;
const RFE_INV_A: u16 = 0x0CB4;
const USB_MOD: u16 = 0xF008;
const USB3_RXITV: u16 = 0xF050;
const USB_HRPWM: u16 = 0xFE58;

/// The third cut of the chip.
pub(crate) const CUT_C: u8 = 2;

/// MAC and baseband, AFE and radio registers the calibration restores.
const IQK_MACBB: [u16; 8] = [0x520, 0x550, 0x808, 0xa04, 0x90c, 0xc00, 0x838, 0x82c];
const IQK_AFE: [u16; 4] = [0xc5c, 0xc60, 0xc64, 0xc68];
const IQK_RF: [u8; 3] = [0x65, 0x8f, 0x00];

impl Dev {
    // -- Radio ----------------------------------------------------------------

    /// A radio register: the address into HSSI_READ, then the serial or
    /// parallel read-back (rtw88xxa_phy_read_rf). The RTL8821A has path A;
    /// the RTL8812A but its third cut reads with the CCA held.
    pub(crate) fn rf_read_88xxa(&self, path: u8, addr: u8) -> u32 {
        let two = self.chip == Chip::Rtl8812a;
        let hold = two && addr != 0 && self.cut != CUT_C;
        let b = (path & 1) as u16;
        let pi = self.r32(0x0C00 + 0x200 * b) & (1 << 2) != 0;
        if hold {
            self.set32(0x0838, 1 << 3);
        }
        self.mask32(HSSI_READ, 0xff, addr as u32);
        if !two || self.cut == CUT_C {
            self.udelay(20);
        }
        let v = self.r32(if pi { 0x0D04 } else { 0x0D08 } + 0x40 * b) & 0xfffff;
        if hold {
            self.clr32(0x0838, 1 << 3);
        }
        v
    }

    // -- Power ----------------------------------------------------------------

    fn reset_8051(&self) {
        let io = if self.chip == Chip::Rtl8812a { 1 << 3 } else { 1 << 0 };
        self.clr8(reg::RSV_CTRL, 1 << 1);
        self.clr8(reg::RSV_CTRL + 1, io);
        self.clr8(reg::SYS_FUNC_EN + 1, 1 << 2);
        self.clr8(reg::RSV_CTRL, 1 << 1);
        self.set8(reg::RSV_CTRL + 1, io);
        self.set8(reg::SYS_FUNC_EN + 1, 1 << 2);
    }

    /// A firmware left running by an earlier start: everything stopped
    /// (rtw88xxa_hw_reset).
    fn hw_reset_88xxa(&self) {
        if self.r8(reg::MCUFW_CTRL) & (1 << 7) == 0 {
            return;
        }
        self.reset_8051();
        self.w8(reg::MCUFW_CTRL, 0);
        self.set32(0x08B4, 1 << 6);
        self.clr8(reg::SYS_FUNC_EN, 0x03);
        self.w8(reg::RF_CTRL, 0);
        self.w16(reg::CR, 0);
        // The MAC off by its state machine.
        self.set8(APS_FSMCO + 1, 1 << 1);
        self.poll8(APS_FSMCO + 1, 1 << 1, 0, 5000, 1);
        self.set8(APS_FSMCO + 1, 1 << 0);
        self.clr8(reg::SYS_FUNC_EN + 1, (1 << 4) | (1 << 7));
        self.set8(reg::SYS_FUNC_EN + 1, (1 << 4) | (1 << 7));
    }

    /// The card powered and its buffer pages linked: what Linux does up to
    /// the firmware download (rtw88xxa_power_on).
    pub(crate) fn power_on_88xxa(&self) -> Res<()> {
        if self.chip == Chip::Rtl8812a {
            for v in [5, 7] {
                self.w8(reg::RF_CTRL, v);
                self.w8(RF_B_CTRL, v);
            }
        }
        self.hw_reset_88xxa();
        self.run_power(self.chip.power_usb(true))?;
        self.w16(reg::CR, 0);
        // The DMA engines, the protocol blocks, security, the 32K timer.
        self.w16(reg::CR, 0x063F);
        if self.r8(reg::SYS_CFG1 + 3) & 1 != 0 {
            self.set8(LDO_SWR_CTRL, 1 << 6);
        }
        self.llt_88xxa()?;
        self.set32(TXDMA_OFFSET_CHK, 1 << 9);
        Ok(())
    }

    fn llt_write(&self, page: u32, next: u32) -> Res<()> {
        self.w32(LLT_INIT, (1 << 30) | (page << 8) | next);
        if !self.poll32(LLT_INIT, 3 << 30, 0, 20, 1) {
            return Err(Fail("LLT write timed out", page));
        }
        Ok(())
    }

    /// The list of buffer pages: those of the queues in a chain that ends,
    /// the reserved ones in a ring (rtw88xxa_llt_init).
    pub(crate) fn llt_88xxa(&self) -> Res<()> {
        let (b, end) = (self.fifo.boundary, self.fifo.txff_pages - 1);
        for p in 0..b - 1 {
            self.llt_write(p, p + 1)?;
        }
        self.llt_write(b - 1, 0xff)?;
        for p in b..end {
            self.llt_write(p, p + 1)?;
        }
        self.llt_write(end, b)
    }

    // -- MAC ------------------------------------------------------------------

    pub(crate) fn cond_88xxa(&self) -> hw::Cond {
        let e = &self.efuse;
        if self.chip == Chip::Rtl8812a {
            // Here the tables ask for the amplifiers and Bluetooth.
            let board = e.ext | (e.rfe_btg as u8) << 4;
            return hw::Cond { amp: e.amp, ..hw::Cond::new(self.cut, e.pkg, board).bus(self.usb()) };
        }
        hw::Cond::new(self.cut, e.pkg, e.rfe).bus(self.usb())
    }

    /// The MAC after the firmware download (the middle of
    /// rtw88xxa_power_on, up to the transmitter and receiver on).
    pub(crate) fn mac_init_88xxa(&mut self) -> Res<()> {
        self.w8(HMETFR, 0xf);
        let two = self.chip == Chip::Rtl8812a;
        let c = self.cond_88xxa();
        self.run_ops(&if two { hw::mac_ops_8812a(c) } else { hw::mac_ops_8821a(c) });
        // Queue pages and boundaries.
        let f = self.fifo;
        let q = f.queues;
        self.w32(RQPN_NPQ, q[2] | (q[3] << 16));
        self.w32(RQPN, (1 << 31) | q[0] | (q[1] << 8) | (f.pub_pages << 16));
        let b = f.boundary as u8;
        for a in [0x0424, 0x0425, 0x045D, 0x0114, DWBCN0_CTRL + 1] {
            self.w8(a, b);
        }
        let v = self.r16(reg::TXDMA_PQ_MAP);
        self.w16(reg::TXDMA_PQ_MAP, (v & 7) | self.pq_map);
        if self.pq_map == hw::PQ_MAP {
            // Four endpoints: the high queue without a limit.
            self.w8(0x05A7, 0xff);
        }
        self.w16(0x0116, (f.rxff_size - hw::REPORT_BUF - 1) as u16);
        if two {
            self.w8(0x0104, 0x30);
        }
        // Driver info in front of received frames, no interrupts, the
        // network type.
        self.w8(0x060F, 4);
        self.w32(reg::HIMR0, 0);
        self.w32(0x00B8, 0);
        self.mask32(reg::CR, 0x3_0000, 2);
        // Receive filters, group addresses, basic rates, timings.
        self.w32(reg::RCR, RCR_INIT_11N);
        self.set32(reg::RCR, RCR_APP_PHYSTS);
        self.w16(reg::RXFLTMAP0, 0xffff);
        self.w16(reg::RXFLTMAP0 + 2, 0x0400);
        self.w16(reg::RXFLTMAP2, 0xffff);
        self.w32(0x0620, 0xffff_ffff);
        self.w32(0x0624, 0xffff_ffff);
        self.mask32(RRSR, 0xfffff, 0xffff1);
        self.w16(0x042A, 0x3030);
        for a in [0x0428, 0x063A, 0x0514, 0x0516] {
            self.w16(a, 0x100a);
        }
        self.w32(0x0508, 0x005E_A42B);
        self.w32(0x050C, 0x0000_A44F);
        self.w32(0x0504, 0x005E_A324);
        self.w32(0x0500, 0x002F_A226);
        self.w8(0x055C, 0x50);
        self.w8(0x0638, 0x50);
        self.set8(reg::FWHW_TXQ_CTRL, 1 << 7);
        self.w8(0x0640, 0x80);
        // Descriptors per USB transfer.
        let n = self.chip.usb_agg_desc();
        self.mask32(DWBCN0_CTRL, 0xf0, n as u32);
        if !two {
            self.w8(0x0228, n << 1);
        }
        // Beacons.
        let bcn: u16 = (1 << 4) | if self.efuse.rfe_btg { 1 << 3 } else { 0 };
        self.w16(BCN_CTRL, bcn | (bcn << 8));
        self.mask32(0x0540, 0xfffff, 0x6404);
        self.w8(0x0558, 5);
        self.w8(0x0559, 2);
        self.w16(0x0510, 0x4413);
        self.w8(0x055D, 0xff);
        // USB and aggregation.
        self.usb_interface_cfg();
        self.w8(USB3_RXITV, 1);
        self.w16(RXDMA_STATUS, 0x7400);
        self.w8(RXDMA_STATUS + 1, 0xf5);
        self.w8(0x0456, if two { 0x70 } else { 0x5e });
        self.w32(0x0458, 0xffff_ffff);
        self.w8(0x055C, 0x50);
        self.w8(0x0638, 0x50);
        if self.super_speed() {
            self.clr8(USB_MOD, 0x18);
        }
        self.set8(0x04C7, 1 << 7);
        self.w8(0x060C, 0x18);
        self.w8(0x0512, 0);
        self.w16(0x04CA, 0x1f1f);
        if two {
            self.clr8(reg::FWHW_TXQ_CTRL, 1 << 7);
        } else {
            self.w8(reg::FWHW_TXQ_CTRL, 0x80);
            self.w32(0x0460, 0x0308_7777);
        }
        self.set8(reg::RSV_CTRL, (1 << 5) | (1 << 6));
        // The rate fallback tables.
        for (a, v) in [
            (0x0444, 0x10),
            (0x0448, 0xffff_f000),
            (0x044C, 0x10),
            (0x0450, 0x003f_f000),
            (0x048C, 0x15),
            (0x0490, 0x003f_f000),
            (0x0494, 0x15),
            (0x0498, 0xffcf_f000),
        ] {
            self.w32(a, v);
        }
        // Transmitter and receiver on.
        self.set8(reg::CR, (1 << 6) | (1 << 7));
        Ok(())
    }

    // -- Baseband and radio ---------------------------------------------------

    /// Stage 6: the baseband and radio tables, 2.4 GHz, and the end of
    /// rtw88xxa_power_on.
    pub(crate) fn phy_set_param_88xxa(&mut self) -> usize {
        self.set8(reg::SYS_FUNC_EN, 1 << 2);
        self.set8(reg::SYS_FUNC_EN, 0x03);
        self.w8(reg::RF_CTRL, 7);
        self.w8(RF_B_CTRL, 7);
        let mut ops = hw::tables(self.chip, self.cond_88xxa());
        if self.paths == 1 {
            ops.retain(|o| !matches!(o, hw::Op::Rf(1, ..)));
        }
        // The crystal trim between the baseband tables and the radio's.
        let radio = ops.iter().position(|o| matches!(o, hw::Op::Rf(..))).unwrap_or(ops.len());
        self.run_ops(&ops[..radio]);
        let cap = (self.efuse.xtal & 0x3f) as u32;
        let trim = if self.chip == Chip::Rtl8812a { 0x7FF8_0000 } else { 0x00FF_F000 };
        self.mask32(0x002C, trim, cap | (cap << 6));
        self.run_ops(&ops[radio..]);
        if self.chip == Chip::Rtl8812a && self.paths == 1 {
            self.config_1t_8812a();
        }
        self.switch_band_88xxa(false);
        self.w32(0x0670, 3 << 30);
        self.w8(0x0423, 0xff);
        self.w32(0x04CC, 0x0201_ffff);
        self.w8(0x0652, 0);
        self.clr32(reg::GPIO_MUXCFG, 1 << 5);
        self.clr8(0x04C6, 1 << 3);
        self.w8(reg::FWHW_TXQ_CTRL + 1, 0x0f);
        self.w8(0x02BF, 1);
        self.w16(0x04F0, 0x3df0);
        self.w8(0x0070, 0);
        self.w8(0x003E, 0);
        self.w8(USB_HRPWM, 0);
        self.set32(reg::FWHW_TXQ_CTRL, 1 << 12);
        ops.len()
    }

    /// The antenna switch, the front end, the AGC and the basic rates of a
    /// band (rtw88xxa_switch_band, rtw8821a_phy_set_ext_band_switch).
    fn switch_band_88xxa(&self, five: bool) {
        if self.chip == Chip::Rtl8812a {
            self.switch_band_8812a(five);
        } else {
            self.switch_band_8821a(five);
        }
        let s = if five { self.efuse.swing_5g } else { self.efuse.swing_2g };
        self.mask32(TXSCALE_A, 0xffe0_0000, hw::swing_88xxa(s, 0));
        self.mask32(0x0E1C, 0xffe0_0000, hw::swing_88xxa(s, 1));
    }

    fn switch_band_8821a(&self, five: bool) {
        // The antenna to Wi-Fi: with Bluetooth on the board, as the
        // coexistence code does for Wi-Fi alone (COEX_SET_ANT_WONLY).
        self.clr32(reg::LED_CFG, 1 << 23);
        self.set32(reg::LED_CFG, 1 << 24);
        if self.efuse.rfe_btg {
            self.clr8(0x0765, 3 << 3);
        }
        self.mask32(RFE_INV_A, 0xff, 0x77);
        self.mask32(RFE_INV_A, 0x3000_0000, if five { 2 } else { 1 });
        if five {
            self.front_end_88xxa(5, 4);
            self.set8(reg::CCK_CHECK, 1 << 7);
            // The queues drained before the CCK receiver goes away.
            self.drain_88xxa();
            self.set32(RXPSEL, (1 << 28) | (1 << 29));
            self.mask32(TXSCALE_A, 0xf00, 1);
            self.mask32(0x080C, 0xf0, 0);
            self.mask32(0x0A04, 0x0f00_0000, 0xf);
            self.mask32(RRSR, 0xfffff, 0x150);
        } else {
            self.set32(RXPSEL, (1 << 28) | (1 << 29));
            self.front_end_88xxa(7, 7);
            self.mask32(TXSCALE_A, 0xf00, 0);
            self.mask32(0x080C, 0xf0, 1);
            self.mask32(0x0A04, 0x0f00_0000, 1);
            self.mask32(RRSR, 0xfffff, 0x15f);
            self.clr8(reg::CCK_CHECK, 1 << 7);
        }
    }

    /// Waits, for a while, until the transmit queues are empty.
    pub(crate) fn drain_88xxa(&self) {
        for _ in 0..50 {
            if self.r16(TXPKT_EMPTY) & 0x30 == 0x30 {
                break;
            }
            self.udelay(50);
        }
    }

    /// The front-end control pins, no external amplifiers.
    fn front_end_88xxa(&self, pin3: u32, pin1: u32) {
        self.mask32(RFE_PINMUX_A, 0xf000, pin3);
        self.mask32(RFE_PINMUX_A, 0xf0, pin1);
        self.clr32(RFE_INV_A, (1 << 20) | (1 << 22));
        self.mask32(RFE_PINMUX_A, 0x7, 7);
        self.mask32(RFE_PINMUX_A, 0x700, 7);
    }

    /// Tunes to `ch`, 20 MHz (rtw88xxa_set_channel).
    pub(crate) fn set_channel_88xxa(&mut self, ch: u8) {
        let five = ch > 14;
        if (self.r8(reg::CCK_CHECK) & (1 << 7) != 0) != five {
            self.switch_band_88xxa(five);
        }
        let area = match ch {
            36..=48 => 0x494,
            50..=64 => 0x453,
            100..=116 => 0x452,
            118.. => 0x412,
            _ => 0x96a,
        };
        self.mask32(0x0860, 0x1ffe_0000, area);
        let band = match ch {
            36..=64 => 0x101,
            100..=140 => 0x301,
            141.. => 0x501,
            _ => 0,
        };
        let two = self.chip == Chip::Rtl8812a;
        for p in 0..self.paths {
            self.rf_mask(p, 0x18, (3 << 17) | (1 << 16) | (3 << 8), band);
            if two {
                self.fix_spur_8812a(ch);
            }
            self.rf_mask(p, 0x18, 0xff, ch as u32);
        }
        // 20 MHz.
        self.clr32(0x0668, (1 << 7) | (1 << 8));
        self.w8(reg::DATA_SC, 0);
        self.mask32(0x08AC, 0x0030_03C3, 0x0030_0200);
        self.clr32(0x08C4, 1 << 30);
        self.mask32(0x0848, 0x03C0_0000, if self.paths > 1 { 7 } else { 8 });
        if two {
            self.fix_spur_8812a(ch);
        }
        for p in 0..self.paths {
            self.rf_mask(p, 0x18, 3 << 10, 3);
        }
        // Transmit power: CCK (2.4 GHz only), OFDM, MCS0-7.
        for p in 0..self.paths {
            let o = p as u16 * 0x200;
            let e = if p == 0 { &self.efuse.power } else { &self.efuse.power_b };
            let idx = hw::power_indexes(e, ch, self.chip);
            for (i, w) in idx.chunks(4).enumerate().skip(five as usize) {
                self.w32(0x0C20 + o + (i as u16) * 4, u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
            }
            self.mask32(0x0C54 + o, 0xff_ffff, hw::power_training_88xxa(idx[19]));
        }
    }

    // -- I/Q calibration (rtw8821a_iqk) ---------------------------------------

    /// Register page C (false) or C1, where the calibration block is.
    pub(crate) fn page_c1(&self, on: bool) {
        self.mask32(CCASEL, 1 << 31, on as u32);
    }

    /// One shot of the calibration block, 10 ms.
    fn iqk_shot(&self) {
        self.w32(0x0980, 0xfa00_0000);
        self.w32(0x0980, 0xf800_0000);
        justdrv::sleep_ms(10);
        self.w32(0x0CB8, 0);
    }

    /// Result `sel` of the block, 11 bits.
    fn iqk_result(&self, sel: u32) -> u32 {
        self.w32(0x0CB8, sel);
        (self.r32(0x0D00) >> 16) & 0x7ff
    }

    fn iqk_rf(&self, regs: &[(u8, u32)]) {
        for &(a, v) in regs {
            self.rf_write(0, a, v);
        }
    }

    /// The tones and the block's set-up shared by the oscillator and
    /// transmit steps; ends on page C1.
    fn iqk_tx_setup(&self, w984: u32, wc88: u32, wc8c: u32) {
        self.w32(0x090C, 0x8000);
        self.set32(0x0C94, 1);
        self.w32(0x0978, 0x2900_2000);
        self.w32(0x097C, 0xa900_2000);
        self.w32(0x0984, w984);
        self.page_c1(true);
        self.w32(0x0C88, wc88);
        self.w32(0x0C8C, wc8c);
        self.w32(0x0C80, 0x1800_8c10);
        self.w32(0x0C84, 0x3800_8c10);
        self.w32(0x0CB8, 0x0010_0000);
    }

    /// The local oscillator leakage step.
    fn iqk_lok(&self, five: bool) {
        self.page_c1(false);
        self.w32(0x0C60, 0x7777_7777);
        self.w32(0x0C64, 0x7777_7777);
        self.w32(0x0C68, 0x1979_1979);
        self.mask32(0x0C00, 0xf, 4);
        self.mask32(0x0C5C, 7 << 24, 7);
        self.rf_write(0, 0xef, 0x80002);
        self.rf_mask(0, 0x18, 0xc00, 3);
        self.iqk_rf(&[(0x30, 0x20000), (0x31, 0x0003f), (0x32, 0xf3fc3), (0x65, 0x931d5), (0x8f, 0x8a001)]);
        self.iqk_tx_setup(0x0046_2910, 0x8214_03f4, if five { 0x6816_3e96 } else { 0x2816_3e96 });
        self.iqk_shot();
        self.page_c1(false);
        let v = (self.rf_read(0, 0x08) & 0xffc00) >> 10;
        self.rf_mask(0, 0x58, 0x7fe00, v);
    }

    /// The transmit step: X and Y, 11 bits.
    fn iqk_tx(&self, five: bool) -> (u32, u32) {
        self.page_c1(false);
        self.iqk_rf(&[
            (0xef, 0x80000),
            (0x30, 0x20000),
            (0x31, 0x0003f),
            (0x32, 0xf3fc3),
            (0x65, 0x931d5),
            (0x8f, 0x8a001),
            (0xef, 0x00000),
        ]);
        self.iqk_tx_setup(0x0046_a910, 0x8214_03e3, if five { 0x4016_3e96 } else { 0x0016_3e96 });
        self.iqk_shot();
        (self.iqk_result(0x0200_0000), self.iqk_result(0x0400_0000))
    }

    /// The receive step with the transmit result in: X and Y, or None when
    /// the block failed ten times.
    fn iqk_rx(&self, tx: (u32, u32)) -> Option<(u32, u32)> {
        self.page_c1(false);
        self.iqk_rf(&[
            (0xef, 0x80000),
            (0x30, 0x30000),
            (0x31, 0x0002f),
            (0x32, 0xfffbb),
            (0x8f, 0x88001),
            (0x65, 0x931d8),
            (0xef, 0x00000),
        ]);
        self.mask32(0x0978, 0x03FF_8000, tx.0);
        self.mask32(0x0978, 0x7FF, tx.1);
        self.set32(0x0978, 1 << 31);
        self.clr32(0x0978, 1 << 31);
        self.w32(0x090C, 0x8000);
        self.w32(0x0984, 0x0046_a911);
        self.page_c1(true);
        self.w32(0x0C80, 0x3800_8c10);
        self.w32(0x0C84, 0x1800_8c10);
        self.w32(0x0C88, 0x0214_0119);
        self.w32(0x0C8C, 0x2816_0d00);
        self.w32(0x0CB8, 0x0010_0000);
        for _ in 0..10 {
            self.iqk_shot();
            if self.r32(0x0D00) & (1 << 11) == 0 {
                return Some((self.iqk_result(0x0600_0000), self.iqk_result(0x0800_0000)));
            }
        }
        None
    }

    /// The I/Q calibration, up to three rounds until two agree; true when
    /// both the transmit and receive values were found. The neutral values
    /// stay otherwise.
    pub(crate) fn iqk_8821a(&mut self) -> bool {
        let five = self.channel > 14;
        self.page_c1(false);
        let macbb: Vec<u32> = IQK_MACBB.iter().map(|&a| self.r32(a)).collect();
        let afe: Vec<u32> = IQK_AFE.iter().map(|&a| self.r32(a)).collect();
        let rf: Vec<u32> = IQK_RF.iter().map(|&a| self.rf_read(0, a)).collect();
        // Transmission paused, beacons and the receiver off.
        self.w8(0x0522, 0x3f);
        self.w16(BCN_CTRL, self.r16(BCN_CTRL) & !((1 << 11) | (1 << 3)));
        self.w8(RXPSEL, 0);
        self.mask32(0x0838, 0xf, 0xc);
        self.w8(0x0A07, 0xf);

        let sign = |(x, y): (u32, u32)| (hw::iqk_signed_8821a(x), hw::iqk_signed_8821a(y));
        let mut txs = Vec::new();
        let mut rxs = Vec::new();
        for _ in 0..3 {
            self.iqk_lok(five);
            let tx = self.iqk_tx(five);
            txs.push(sign(tx));
            if let Some(rx) = self.iqk_rx(tx) {
                rxs.push(sign(rx));
            }
        }
        let tx = hw::iqk_agree_8821a(&txs, 3);
        let rx = hw::iqk_agree_8821a(&rxs, 4);

        // Everything back, the block to rest.
        self.page_c1(false);
        for (&a, &v) in IQK_RF.iter().zip(&rf) {
            self.rf_write(0, a, v);
        }
        for (&a, &v) in IQK_AFE.iter().zip(&afe) {
            self.w32(a, v);
        }
        self.page_c1(true);
        for (a, v) in [
            (0x0C80, 0),
            (0x0C84, 0),
            (0x0C88, 0),
            (0x0C8C, 0x3c00_0000),
            (0x0C90, 0x80),
            (0x0C94, 0),
            (0x0CC4, 0x2004_0000),
            (0x0CC8, 0x2000_0000),
            (0x0CB8, 0),
        ] {
            self.w32(a, v);
        }
        // The results: transmit on page C1, receive on page C.
        let t = tx.unwrap_or((0x200, 0));
        self.mask32(0x0CCC, 0x7ff, t.1 as u32 & 0x7ff);
        self.mask32(0x0CD4, 0x7ff, t.0 as u32 & 0x7ff);
        self.page_c1(false);
        let r = rx.map(|(x, y)| (x >> 1, y >> 1)).unwrap_or((0x100, 0));
        self.mask32(0x0C10, 0x3ff, r.0 as u32 & 0x3ff);
        self.mask32(0x0C10, 0x03ff_0000, r.1 as u32 & 0x3ff);
        for (&a, &v) in IQK_MACBB.iter().zip(&macbb) {
            self.w32(a, v);
        }
        tx.is_some() && rx.is_some()
    }
}
