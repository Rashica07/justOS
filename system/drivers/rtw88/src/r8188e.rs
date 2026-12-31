//! The RTL8188EU parts of the bring-up (one 802.11n stream at 2.4 GHz,
//! USB only): power on, the MAC, the baseband and radio set-up, channels,
//! and the I/Q calibration, which the driver does itself.
//!
//! The sequences follow the FreeBSD rtwn driver (sys/dev/rtwn/rtl8188e,
//! rtl8192c), Copyright (c) 2010 Damien Bergamini, 2015 Stefan Sperling,
//! 2015-2016 Andriy Voskoboinyk, ISC and BSD-2-Clause licences; written
//! again in Rust, no code copied. The tables are in `table8188e.rs`.

use crate::hw::{Dev, Res, RCR_APP_PHYSTS, RCR_INIT_11N};
use crate::r8723d::TXAGC;
use rtw88_hw::{self as hw, reg, Chip};

/// What the calibration writes over and puts back after each round.
pub(crate) const IQK_BB: [u16; 9] = [0x0a04, 0x0c04, 0x0870, 0x0874, 0x0c08, 0x0860, 0x0864, 0x0b68, 0x0b6c];
/// The converters' registers, put back at the end.
pub(crate) const IQK_ADDA: [u16; 16] = [
    0x085c, 0x0e6c, 0x0e70, 0x0e74, 0x0e78, 0x0e7c, 0x0e80, 0x0e84, 0x0e88, 0x0e8c, 0x0ed0, 0x0ed4, 0x0ed8, 0x0edc,
    0x0ee0, 0x0eec,
];

impl Dev {
    pub(crate) fn power_on_8188e(&self) -> Res<()> {
        self.run_power(self.chip.power_usb(true))?;
        // The DMA engines, the protocol blocks, security, the 32K timer.
        self.w16(reg::CR, 0);
        self.w16(reg::CR, 0x063F);
        Ok(())
    }

    /// Stage 5: the MAC table, the queues' pages, filters, timings and
    /// beacons, then the transmitter and receiver on. The RTL8192C's too.
    pub(crate) fn mac_init_8188e(&mut self) -> Res<()> {
        let old = self.chip == Chip::Rtl8192c;
        self.w8(reg::HMETFR, 0xf);
        self.run_ops(&if old { hw::mac_ops_8192c() } else { hw::mac_ops_8188e() });
        self.llt_88xxa()?;
        let f = self.fifo;
        let q = f.queues;
        self.w8(0x0214, q[2] as u8);
        self.w32(0x0200, (1 << 31) | q[0] | (q[1] << 8) | (f.pub_pages << 16));
        for a in [0x0424, 0x0425, 0x045D, 0x0114, 0x0209] {
            self.w8(a, f.boundary as u8);
        }
        // The queues' endpoints; bit 2, receive aggregation, stays off.
        let v = self.r16(reg::TXDMA_PQ_MAP);
        self.w16(reg::TXDMA_PQ_MAP, (v & 3) | self.pq_map);
        self.w16(0x0116, (f.rxff_size - 1) as u16);
        // Pages of 128 bytes both ways.
        self.w8(0x0104, 0x11);
        // Data with a bad descriptor offset dropped.
        self.w16(0x020C, self.r16(0x020C) | (1 << 9));
        // Driver info in front of received frames.
        self.w8(0x060F, 4);
        // Interrupts, told through their own endpoint.
        self.w32(0x00B4, 0xffff_ffff);
        if old {
            self.w32(0x00B0, 0xffff_ffff);
        } else {
            self.w32(0x00B0, 0x2400_0300);
            self.w32(0x00B8, 0x0000_0f00);
            self.set8(0xFE55, 1 << 4);
        }
        // One descriptor per USB transfer.
        self.mask32(0x0208, 0xf0, self.chip.usb_agg_desc() as u32);
        // Receive filters, group addresses.
        self.w32(reg::RCR, RCR_INIT_11N | RCR_APP_PHYSTS);
        self.w16(reg::RXFLTMAP0, 0xffff);
        self.w16(reg::RXFLTMAP0 + 2, 0x0400);
        self.w16(reg::RXFLTMAP2, 0xffff);
        self.w32(0x0620, 0xffff_ffff);
        self.w32(0x0624, 0xffff_ffff);
        self.mask32(reg::CR, 0x3_0000, 2);
        // Basic rates, retries, timings, the access categories.
        self.mask32(0x0440, 0xfffff, 0xffff1);
        self.w16(0x042A, 0x3030);
        for a in [0x0428, 0x063A, 0x0514, 0x0516] {
            self.w16(a, 0x100a);
        }
        self.w32(0x0508, 0x005E_A42B);
        self.w32(0x050C, 0x0000_A44F);
        self.w32(0x0504, 0x005E_A324);
        self.w32(0x0500, 0x002F_A226);
        self.set8(reg::FWHW_TXQ_CTRL, 1 << 7);
        self.w8(0x0640, 0x40);
        // Beacons.
        self.w8(0x0551, 0x10);
        self.w16(0x0540, 0x6404);
        self.w8(0x0558, 5);
        self.w8(0x0559, 2);
        self.w16(0x0510, 0x660f);
        // The transmitter and the receiver.
        self.set8(reg::CR, 0xC0);
        Ok(())
    }

    /// Stage 6: the baseband, gain and radio tables, the crystal, the
    /// settings that follow them.
    pub(crate) fn phy_set_param_8188e(&mut self) -> usize {
        self.w16(reg::SYS_FUNC_EN, self.r16(reg::SYS_FUNC_EN) | (1 << 13) | 3);
        self.w8(reg::RF_CTRL, 7);
        // USB analogue and digital, the baseband out of reset.
        self.w8(reg::SYS_FUNC_EN, 0x17);
        let bb = hw::tables(self.chip, hw::Cond::new(self.cut, 0, 0).bus(true));
        self.run_ops(&bb);
        let x = (self.efuse.xtal & 0x3f) as u32;
        self.mask32(0x0024, 0x007f_f800, x | (x << 6));
        // The radio: its serial interface driven by us meanwhile.
        let env = self.r32(0x0870) & 0x10;
        self.set32(0x0860, 1 << 20);
        self.udelay(1);
        self.set32(0x0860, 1 << 4);
        self.udelay(1);
        self.clr32(0x0824, 0x400);
        self.udelay(1);
        self.clr32(0x0824, 0x800);
        self.udelay(1);
        let rf = hw::rf_ops_8188e();
        self.run_ops(&rf);
        self.mask32(0x0870, 0x10, env >> 4);
        // CCK and OFDM on.
        self.set32(0x0800, (1 << 24) | (1 << 25));
        // The CCK high power bit, for the signal strength.
        self.cck_bnd.0 = (self.r32(0x0824) & 0x200 != 0) as u8;
        self.w8(0x0423, 0xff);
        self.w32(0x04CC, 0x0201_ffff);
        self.w8(0x0652, 0);
        self.clr8(reg::GPIO_MUXCFG, 1 << 5);
        // Rate fallback, one step a retry.
        for i in 0..8 {
            self.w8(0x0430 + i, i as u8 + 1);
            self.w8(0x0438 + i, i as u8 + 1);
        }
        // Stations: none has a link but number 0, ours.
        self.w32(0x0484, 0xffff_fffe);
        self.w32(0x0488, 0xffff_ffff);
        self.w8(0xFE58, 0);
        bb.len() + rf.len()
    }

    /// Channels 1 to 13, 20 MHz.
    pub(crate) fn set_channel_8188e(&self, ch: u8) {
        let idx = hw::power_indexes(&self.efuse.power, ch, self.chip);
        for (i, &(a, m)) in TXAGC.iter().enumerate() {
            self.mask32(a, m, idx[i] as u32);
        }
        self.set8(0x0603, 1 << 2);
        self.clr32(0x0800, 1);
        self.clr32(0x0900, 1);
        let v = self.rf_read(0, 0x18);
        self.rf_write(0, 0x18, (v & !0xfff) | 0xc00 | ch as u32);
        self.channel_mac(false);
    }

    /// The I/Q calibration, two rounds that agree out of three, then the
    /// LC calibration of the radio.
    pub(crate) fn iqk_8188e(&self) -> bool {
        let adda = IQK_ADDA.map(|a| self.r32(a));
        let bb = IQK_BB.map(|a| self.r32(a));
        let hssi = self.r32(0x0820);
        let mac = (self.r8(reg::TXPAUSE), self.r8(0x0550), self.r8(0x0551), self.r8(reg::GPIO_MUXCFG));

        let mut last = None;
        let mut good = None;
        for _ in 0..3 {
            self.w32(IQK_ADDA[0], 0x0b1b_25a0);
            for a in &IQK_ADDA[1..] {
                self.w32(*a, 0x0bdb_25a0);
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
            self.w8(reg::TXPAUSE, 0x3f);
            self.w8(0x0550, mac.1 & !8);
            self.w8(0x0551, mac.2 & !8);
            self.w8(reg::GPIO_MUXCFG, mac.3 & !0x20);
            self.w32(0x0b68, 0x0f60_0000);
            self.w32(0x0e28, 0x8080_0000);
            self.w32(0x0e40, 0x0100_7c00);
            self.w32(0x0e44, 0x0100_4800);
            // Twice; the second answer counts.
            self.iqk_chain_8188e();
            let r = self.iqk_chain_8188e();
            for (a, v) in IQK_BB.iter().zip(bb) {
                self.w32(*a, v);
            }
            self.w32(0x0e28, 0);
            self.w32(0x0840, 0x0003_2ed3);
            if let (Some(a), Some(b)) = (last, r) {
                if hw::iqk_agree(&a, &b) {
                    good = r;
                    break;
                }
            }
            last = r;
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

        if let Some([tx0, tx1, rx0, rx1]) = good {
            let (x, y) = hw::iqk_tx_8188e(tx0, tx1, self.r32(0x0c80) >> 22);
            self.mask32(0x0c80, 0x3ff, x.0);
            self.mask32(0x0c4c, 1 << 31, x.1);
            self.mask32(0x0c94, 0xf000_0000, y.0 >> 6);
            self.mask32(0x0c80, 0x003f_0000, y.0 & 0x3f);
            self.mask32(0x0c4c, 1 << 29, y.1);
            self.mask32(0x0c14, 0x3ff, rx0);
            self.mask32(0x0c14, 0xfc00, rx1 & 0x3f);
            self.mask32(0x0ca0, 0xf000_0000, rx1 >> 6);
        }
        self.lck_8723d();
        good.is_some()
    }

    /// One transmit and one receive calibration of the only path: its four
    /// results, or none when either failed.
    fn iqk_chain_8188e(&self) -> Option<[u32; 4]> {
        let field = |a: u16| (self.r32(a) >> 16) & 0x3ff;
        let lut = |pa: u32| {
            self.w32(0x0e28, 0);
            self.rf_write(0, 0xef, 0x800a0);
            self.rf_write(0, 0x30, 0x30000);
            self.rf_write(0, 0x31, 0xf);
            self.rf_write(0, 0x32, pa);
            self.w32(0x0e28, 0x8080_0000);
        };
        let shot = |tones: [u32; 4]| {
            for (a, v) in [0x0e30, 0x0e34, 0x0e38, 0x0e3c].into_iter().zip(tones) {
                self.w32(a, v);
            }
            self.w32(0x0e4c, 0x0046_a911);
            self.w32(0x0e48, 0xf900_0000);
            self.w32(0x0e48, 0xf800_0000);
            justdrv::sleep_ms(10);
        };
        lut(0xf117b);
        self.w32(0x0e40, 0x0100_7c00);
        self.w32(0x0e44, 0x8100_4800);
        shot([0x1000_8c1c, 0x3000_8c1c, 0x8216_0804, 0x2816_0000]);
        if self.r32(0x0eac) & (1 << 28) != 0 {
            return None;
        }
        let (tx0, tx1) = (field(0x0e94), field(0x0e9c));
        if tx0 == 0x142 || tx1 == 0x042 {
            return None;
        }
        self.w32(0x0e40, 0x8000_7c00 | (tx0 << 16) | tx1);
        lut(0xf7ffa);
        self.w32(0x0e44, 0x0100_4800);
        shot([0x3000_8c1c, 0x1000_8c1c, 0x8216_0c05, 0x2816_0c05]);
        if self.r32(0x0eac) & (1 << 27) != 0 {
            return None;
        }
        let (rx0, rx1) = (field(0x0ea4), field(0x0eac));
        if rx0 == 0x132 || rx1 == 0x036 {
            return None;
        }
        Some([tx0, tx1, rx0, rx1])
    }
}
