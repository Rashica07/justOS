//! The parts of the MT7612U/MT7662U/MT7632U driver that need no hardware:
//! the register map, the start-up table, the EEPROM, the transmit powers,
//! the packet descriptors and the firmware messages. Tested on the build
//! machine.
//!
//! From the Linux mt76 driver (mt76x02*, mt76x2), Copyright (C) 2016 Felix
//! Fietkau <nbd@nbd.name>, Copyright (C) 2018 Lorenzo Bianconi
//! <lorenzo.bianconi83@gmail.com>, BSD-3-Clause-Clear licence (see
//! README.md). Rewritten.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;

/// Registers of the MAC space, and (`CFG` flag) of the USB configuration
/// space, which another vendor request reaches.
pub mod reg {
    /// Marks an address of the configuration space.
    pub const CFG: u32 = 1 << 30;
    pub const ASIC_VERSION: u32 = 0x0000;
    pub const EFUSE_CTRL: u32 = 0x0024;
    pub const EFUSE_DATA: u32 = 0x0028;
    pub const COEXCFG0: u32 = 0x0040;
    pub const WLAN_FUN_CTRL: u32 = 0x0080;
    pub const XO_CTRL5: u32 = 0x0114 | CFG;
    pub const XO_CTRL6: u32 = 0x0118 | CFG;
    pub const XO_CTRL7: u32 = 0x011c;
    pub const U3DMA_CFG: u32 = 0x9018 | CFG;
    pub const INT_SOURCE: u32 = 0x0200;
    pub const INT_MASK: u32 = 0x0204;
    /// A frame was received.
    pub const INT_RX: u32 = 1;
    pub const WPDMA_GLO_CFG: u32 = 0x0208;
    pub const WPDMA_RST_IDX: u32 = 0x020c;
    pub const WMM_AIFSN: u32 = 0x0214;
    pub const WMM_CWMIN: u32 = 0x0218;
    pub const WMM_CWMAX: u32 = 0x021c;
    pub const FCE_DMA_ADDR: u32 = 0x0230;
    pub const FCE_DMA_LEN: u32 = 0x0234;
    pub const US_CYC_CFG: u32 = 0x02a4;
    pub const TX_RING: u32 = 0x0300;
    pub const RX_RING: u32 = 0x03c0;
    pub const PBF_SYS_CTRL: u32 = 0x0400;
    pub const PBF_TX_MAX_PCNT: u32 = 0x0408;
    pub const PBF_RX_MAX_PCNT: u32 = 0x040c;
    pub const RXQ_STA: u32 = 0x0430;
    pub const MCU_CLOCK_CTL: u32 = 0x0708;
    pub const INT_LEVEL: u32 = 0x0718;
    pub const COM_REG0: u32 = 0x0730;
    /// What the window at 0x80000 shows.
    pub const PCIE_REMAP: u32 = 0x074c;
    pub const SEMAPHORE_03: u32 = 0x07bc;
    pub const FCE_PSE_CTRL: u32 = 0x0800;
    pub const FCE_L2_STUFF: u32 = 0x080c;
    pub const FCE_CPU_BASE: u32 = 0x09a0;
    pub const FCE_CPU_MAX: u32 = 0x09a4;
    pub const FCE_CPU_IDX: u32 = 0x09a8;
    pub const FCE_PDMA: u32 = 0x09c4;
    pub const FCE_SKIP_FS: u32 = 0x0a6c;
    pub const MAC_CSR0: u32 = 0x1000;
    pub const MAC_SYS_CTRL: u32 = 0x1004;
    pub const MAC_ADDR_DW0: u32 = 0x1008;
    pub const MAC_ADDR_DW1: u32 = 0x100c;
    pub const MAC_BSSID_DW0: u32 = 0x1010;
    pub const MAC_BSSID_DW1: u32 = 0x1014;
    pub const MAX_LEN_CFG: u32 = 0x1018;
    pub const WCID_DROP: u32 = 0x106c;
    pub const BCN_BYPASS_MASK: u32 = 0x108c;
    pub const APC_BSSID: u32 = 0x1090;
    pub const XIFS_TIME_CFG: u32 = 0x1100;
    pub const BKOFF_SLOT_CFG: u32 = 0x1104;
    pub const BEACON_TIME_CFG: u32 = 0x1114;
    pub const INT_TIMER_CFG: u32 = 0x1128;
    pub const INT_TIMER_EN: u32 = 0x112c;
    pub const ED_CCA_TIMER: u32 = 0x1140;
    pub const MAC_STATUS: u32 = 0x1200;
    pub const BB_PA_MODE_CFG0: u32 = 0x1214;
    pub const BB_PA_MODE_CFG1: u32 = 0x1218;
    pub const RF_PA_MODE_CFG0: u32 = 0x121c;
    pub const RF_PA_MODE_CFG1: u32 = 0x1220;
    pub const RF_PA_MODE_ADJ0: u32 = 0x1228;
    pub const RF_PA_MODE_ADJ1: u32 = 0x122c;
    pub const TX_PWR_CFG_0: u32 = 0x1314;
    pub const TX_PWR_CFG_1: u32 = 0x1318;
    pub const TX_PWR_CFG_2: u32 = 0x131c;
    pub const TX_PWR_CFG_3: u32 = 0x1320;
    pub const TX_PWR_CFG_4: u32 = 0x1324;
    pub const TX_PIN_CFG: u32 = 0x1328;
    pub const TX_BAND_CFG: u32 = 0x132c;
    pub const TX_SW_CFG0: u32 = 0x1330;
    pub const TX_SW_CFG1: u32 = 0x1334;
    pub const TXOP_CTRL_CFG: u32 = 0x1340;
    pub const TX_RTS_CFG: u32 = 0x1344;
    pub const TX_LINK_CFG: u32 = 0x1350;
    pub const TX0_RF_GAIN_CORR: u32 = 0x13a0;
    pub const TX1_RF_GAIN_CORR: u32 = 0x13a4;
    pub const TX_ALC_CFG_2: u32 = 0x13a8;
    pub const TX_ALC_CFG_3: u32 = 0x13ac;
    pub const TX_ALC_CFG_0: u32 = 0x13b0;
    pub const TX_ALC_CFG_1: u32 = 0x13b4;
    pub const TX_ALC_CFG_4: u32 = 0x13c0;
    pub const TX_PWR_CFG_7: u32 = 0x13d4;
    pub const TX_PWR_CFG_8: u32 = 0x13d8;
    pub const TX_PWR_CFG_9: u32 = 0x13dc;
    pub const RX_FILTR_CFG: u32 = 0x1400;
    pub const AUTO_RSP_CFG: u32 = 0x1404;
    pub const EXT_CCA_CFG: u32 = 0x141c;
    pub const TXOP_HLDR_ET: u32 = 0x1608;
    pub const RX_STAT_0: u32 = 0x1700;
    pub const RX_STAT_1: u32 = 0x1704;
    pub const TX_STA_1: u32 = 0x1710;
    pub const TX_STAT_FIFO: u32 = 0x1718;
    pub const TX_AGG_CNT0: u32 = 0x1720;
    pub const TX_AGG_CNT1: u32 = 0x174c;
    pub const WCID_ADDR: u32 = 0x1800;
    pub const WCID_RATE: u32 = 0x1c00;
    pub const WCID_ATTR: u32 = 0xa800;
    pub const SKEY_0: u32 = 0xac00;
    pub const SKEY_MODE_0: u32 = 0xb000;
    pub const SKEY_MODE_1: u32 = 0xb3f0;
    pub const SKEY_1: u32 = 0xb400;
    pub const TEMP_SENSOR: u32 = 0x1_d000;

    pub const fn core(n: u32) -> u32 {
        0x2000 + n * 4
    }
    pub const fn ibi(n: u32) -> u32 {
        0x2100 + n * 4
    }
    pub const fn agc(n: u32) -> u32 {
        0x2300 + n * 4
    }
    pub const fn txo(n: u32) -> u32 {
        0x2600 + n * 4
    }
    pub const fn txbe(n: u32) -> u32 {
        0x2700 + n * 4
    }
    pub const fn rxo(n: u32) -> u32 {
        0x2900 + n * 4
    }
}

/// Revisions of the chip (low half of ASIC_VERSION).
pub const REV_E3: u16 = 0x22;
pub const REV_E4: u16 = 0x33;

/// The first values of the MAC (mt76x2/init.c, mt76_write_mac_initvals).
pub static MAC_INIT: &[(u32, u32)] = &[
    (0x0400, 0x0008_0c00),
    (0x0404, 0x1efe_bcff),
    (0x0800, 1),
    (0x1004, 0),
    (0x1018, 0x003e_3f00),
    (0x1030, 0xaaa9_9887),
    (0x1034, 0x0000_00aa),
    (0x1100, 0x33a4_0d0a),
    (0x1104, 0x0000_0209),
    (0x1118, 0x0042_2010),
    (0x1204, 0),
    (0x1238, 0x0017_00c8),
    (0x1330, 0x0010_1001),
    (0x1334, 0x0001_0000),
    (0x1338, 0),
    (0x1340, 0x0400_583f),
    (0x1344, 0x00ff_ff20),
    (0x1348, 0x000a_2290),
    (0x134c, 0x47f0_1f0f),
    (0x1380, 0x002c_00dc),
    (0x13e0, 0xe3f4_2004),
    (0x13e4, 0xe3f4_2084),
    (0x13e8, 0xe3f4_2104),
    (0x13ec, 0x0006_0fff),
    (0x1400, 0x0001_5f97),
    (0x1408, 0x0000_017f),
    (0x140c, 0x0000_4003),
    (0x150c, 3),
    (0x1608, 2),
    (0x0a44, 0),
    (0x0260, 0),
    (0x0250, 0),
    (0x120c, 0),
    (0x1264, 0),
    (0x13c0, 0),
    (0x13c8, 0),
    (0x1314, 0x3a3a_3a3a),
    (0x1318, 0x3a3a_3a3a),
    (0x131c, 0x3a3a_3a3a),
    (0x1320, 0x3a3a_3a3a),
    (0x1324, 0x3a3a_3a3a),
    (0x13d4, 0x3a3a_3a3a),
    (0x13d8, 0x0000_003a),
    (0x13dc, 0x0000_003a),
    (0x0024, 0x0000_d000),
    (0x0a38, 0x0000_000a),
    (0x0824, 0x6040_1c18),
    (0x0210, 0x94ff_0000),
    (0x1478, 4),
    (0x1384, 0x0000_1818),
    (0x1358, 0xedcb_a980),
    (0x1648, 0x0083_0083),
    (0x1410, 0x0000_01ff),
    (0x1350, 0x0000_1020),
    // The protection of CCK, OFDM and 802.11n frames.
    (0x1364, 0x07f4_0003),
    (0x1368, 0x07f4_2004),
    (0x136c, 0x0175_2004),
    (0x1370, 0x03f5_2084),
    (0x1374, 0x0175_2004),
    (0x1378, 0x03f5_2084),
];

// ---- EEPROM ----------------------------------------------------------------

pub const EEPROM_SIZE: usize = 512;

/// The dongle's memory: address, board, factory trims.
pub struct Eeprom(pub [u8; EEPROM_SIZE]);

fn valid(b: u8) -> bool {
    b != 0 && b != 0xff
}

/// Sign and magnitude: the bit below `size` set means positive.
fn sign_extend(v: u8, size: u32) -> i8 {
    let sign = v & 1 << (size - 1) != 0;
    let m = (v & ((1 << (size - 1)) - 1)) as i8;
    if sign {
        m
    } else {
        -m
    }
}

/// The same with an "in use" bit above.
fn optional(v: u8, size: u32) -> i8 {
    if v & 1 << size != 0 {
        sign_extend(v, size)
    } else {
        0
    }
}

fn rate_power(b: u8) -> i8 {
    if valid(b) {
        optional(b, 7)
    } else {
        0
    }
}

/// Transmit calibration of one antenna.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Chain {
    pub slope: u8,
    pub offset: u8,
    pub target: u8,
    pub delta: i8,
}

/// Receive calibration of a channel.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct RxGain {
    pub high_gain: [i8; 2],
    pub rssi_offset: [i8; 2],
    pub lna_gain: i8,
    pub mcu_gain: u32,
}

/// Transmit power relative to the target, in half dB, for each rate.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rates {
    pub cck: [i8; 4],
    pub ofdm: [i8; 8],
    pub ht: [i8; 16],
    pub vht: [i8; 2],
}

impl Rates {
    fn each(&mut self, mut f: impl FnMut(&mut i8)) {
        self.cck.iter_mut().chain(&mut self.ofdm).chain(&mut self.ht).chain(&mut self.vht).for_each(&mut f);
    }
}

pub fn is_5g(ch: u8) -> bool {
    ch > 14
}

impl Eeprom {
    pub fn b(&self, off: usize) -> u8 {
        self.0[off]
    }

    pub fn w(&self, off: usize) -> u16 {
        u16::from_le_bytes([self.0[off], self.0[off + 1]])
    }

    pub fn mac(&self) -> [u8; 6] {
        core::array::from_fn(|i| self.0[4 + i])
    }

    /// Which bands the board has: 2.4 GHz, 5 GHz.
    pub fn bands(&self) -> (bool, bool) {
        match self.w(0x34) >> 12 & 3 {
            1 => (true, false),
            2 => (false, true),
            _ => (true, true),
        }
    }

    /// A power amplifier outside the chip.
    pub fn ext_pa(&self, five: bool) -> bool {
        self.w(0x34) & if five { 1 << 9 } else { 1 << 8 } == 0
    }

    pub fn ext_lna(&self, five: bool) -> bool {
        self.w(0x36) & if five { 1 << 3 } else { 1 << 2 } != 0
    }

    /// The chip measures its transmit power itself.
    pub fn tssi(&self) -> bool {
        let temp = self.w(0x54) & 1 << 15 != 0 && self.w(0x36) & 1 << 1 != 0;
        !temp && self.w(0x36) & 1 << 13 != 0
    }

    /// For the PCI Express cards without their own measure of the power:
    /// the correction for `temp`, in half dB, from the reference
    /// temperature and the slopes of the board. `None`: not wanted.
    pub fn temperature_correction(&self, five: bool, temp: u8) -> Option<i8> {
        if self.w(0x54) & 1 << 15 == 0 || self.w(0x36) & 1 << 1 == 0 || !self.ext_pa(five) {
            return None;
        }
        let reference = (self.w(0x54) >> 8 & 0x7f) as i32;
        let (slope, bounds) = if five { (self.w(0xf2), self.b(0x54)) } else { (self.w(0xf4), self.b(0x53)) };
        let (high, low) = ((slope & 0xff) as i32, (slope >> 8) as i32);
        if high == 0 || low == 0 {
            return None;
        }
        let t = (temp as i32 - reference) * 1789 / 1000 + 25;
        let db = if t > 25 { (t - 25) / high } else { (25 - t) / low };
        Some((db.clamp(-((bounds & 15) as i32), (bounds >> 4) as i32) * 2) as i8)
    }

    /// The board part of the "load the tables" message.
    pub fn cr_config(&self) -> u32 {
        1 << 31 | (self.w(0x34) >> 8) as u32 & 0xff | (self.w(0x36) as u32) << 8 & 0xff00
    }

    /// The crystal's trim: the values for XO_CTRL5 (C2_VAL) and XO_CTRL7.
    pub fn crystal(&self) -> (u8, Option<u32>) {
        let v = self.w(0x9e);
        let mut offset = (v & 0x7f) as i16;
        if v & 0xff == 0xff {
            offset = 0;
        } else if v & 0x80 != 0 {
            offset = -offset;
        }
        let mut c = (v >> 8) as u8;
        if !valid(c) {
            c = self.b(0x3a);
            if !valid(c) {
                c = 0x14;
            }
        }
        let c = ((c & 0x7f) as i16 + offset) as u8 & 0x7f;
        let xo7 = match self.w(0x42) >> 9 & 3 {
            0 => Some(0x5c1f_ee80),
            1 => Some(0x5c1f_eed0),
            _ => None,
        };
        (c, xo7)
    }

    pub fn rx_gain(&self, ch: u8) -> RxGain {
        let five = is_5g(ch);
        let val = if !five {
            self.b(0xf9)
        } else {
            match group(ch) {
                0 => self.b(0xfa),
                1 => self.b(0xfb),
                2 => self.b(0xfc),
                3 => self.b(0xfd),
                4 => self.b(0xfe),
                _ => self.b(0xff),
            }
        };
        let high_gain = if valid(val) { [sign_extend(val, 4), sign_extend(val >> 4, 4)] } else { [0; 2] };
        let off = if five { 0x4a } else { 0x46 };
        let rssi_offset = [rate_power(self.b(off)), rate_power(self.b(off + 1))];
        let lna2 = self.b(0x44);
        let first = self.b(0x45);
        let or_first = |v: u8| if valid(v) { v } else { first };
        let lna5 = [first, or_first(self.b(0x49)), or_first(self.b(0x4d))];
        let mcu_gain = u32::from_le_bytes([lna2, lna5[0], lna5[1], lna5[2]]);
        let lna = match ch {
            _ if self.ext_lna(five) => 0,
            0..=14 => lna2,
            15..=64 => lna5[0],
            65..=128 => lna5[1],
            _ => lna5[2],
        };
        RxGain { high_gain, rssi_offset, lna_gain: if lna == 0xff { 0 } else { lna as i8 }, mcu_gain }
    }

    /// The two antennas' calibration and the target power of a channel.
    pub fn power_info(&self, ch: u8) -> ([Chain; 2], u8) {
        let five = is_5g(ch);
        let (bases, idx) = if five {
            let g = group(ch) * 5;
            let idx = match ch {
                0..=43 => 3,
                44..=51 => 4,
                52..=57 => 3,
                58..=97 => 4,
                98..=105 => 3,
                106..=115 => 4,
                116..=129 => 3,
                130..=148 => 4,
                149..=156 => 3,
                _ => 4,
            };
            ([0x62 + g, 0x80 + g], idx)
        } else {
            let idx = match ch {
                0..=5 => 3,
                6..=10 => 4,
                _ => 5,
            };
            ([0x56, 0x5c], idx)
        };
        let chains = bases.map(|b| Chain { slope: self.b(b), offset: self.b(b + 1), target: self.b(b + 2), delta: rate_power(self.b(b + idx)) });
        let mut target = if five { self.b(0xf8) } else { self.b(0xf7) };
        if self.tssi() || !valid(target) {
            target = chains[0].target;
        }
        (chains, target)
    }

    pub fn rates(&self, ch: u8) -> Rates {
        let five = is_5g(ch);
        let mut r = Rates::default();
        let pair = |off: usize| [rate_power(self.b(off)), rate_power(self.b(off + 1))];
        // The low byte of each word is for its first two rates.
        let fill = |to: &mut [i8], off: usize| {
            let p = pair(off);
            to.iter_mut().enumerate().for_each(|(i, t)| *t = p[i / 2]);
        };
        if !five {
            fill(&mut r.cck, 0xa0);
        }
        fill(&mut r.ofdm[..4], if five { 0xb2 } else { 0xa2 });
        fill(&mut r.ofdm[4..], if five { 0xb4 } else { 0xa4 });
        for i in 0..4 {
            fill(&mut r.ht[i * 4..i * 4 + 4], 0xa6 + i * 2);
        }
        // On 2.4 GHz mt76 shifts this word away: zero.
        if five {
            r.vht = [rate_power(self.b(0xbf)); 2];
        }
        r
    }
}

/// The calibration group of a 5 GHz channel (mt76x2_get_cal_channel_group).
fn group(ch: u8) -> usize {
    match ch {
        184..=196 => 0,
        0..=48 => 1,
        49..=64 => 2,
        65..=114 => 3,
        115..=144 => 4,
        _ => 5,
    }
}

/// The most each antenna may send, in half dBm: 20 dBm together.
pub const POWER_LIMIT: i8 = 40 - 6;

/// Register writes that set the transmit power of a channel
/// (mt76x2_phy_set_txpower).
pub fn tx_power(e: &Eeprom, ch: u8, limit: i8) -> [(u32, u32); 9] {
    let (chain, target) = e.power_info(ch);
    let target = target as i16;
    let mut t = e.rates(ch);
    t.each(|p| *p = (*p as i16 + target).min(limit as i16) as i8);
    let mut base = i8::MAX;
    t.each(|p| {
        if *p != 0 {
            base = base.min(*p);
        }
    });
    let mut base = if base == i8::MAX { 0 } else { base as i16 };
    let delta = base - target;
    let mut p: [i16; 2] = core::array::from_fn(|i| chain[i].target as i16 + chain[i].delta as i16 + delta);
    let gain = p[0].min(p[1]);
    if gain < 0 {
        base -= gain;
        p = p.map(|p| p - gain);
    } else if gain > 0x2f {
        base -= gain - 0x2f;
        p = [0x2f; 2];
    }
    t.each(|v| *v = (*v as i16 - base) as i8);
    let c = p.map(|p| p.clamp(0, 0x3f) as u32);
    let w = |a: i8, b: i8, c: i8, d: i8| u32::from_le_bytes([a, b, c, d].map(|v| v as u8 & 0x3f));
    [
        (reg::TX_ALC_CFG_0, c[0] | c[1] << 8),
        (reg::TX_PWR_CFG_0, w(t.cck[0], t.cck[2], t.ofdm[0], t.ofdm[2])),
        (reg::TX_PWR_CFG_1, w(t.ofdm[4], t.ofdm[6], t.ht[0], t.ht[2])),
        (reg::TX_PWR_CFG_2, w(t.ht[4], t.ht[6], t.ht[8], t.ht[10])),
        (reg::TX_PWR_CFG_3, w(t.ht[12], t.ht[14], t.ht[0], t.ht[2])),
        (reg::TX_PWR_CFG_4, w(t.ht[4], t.ht[6], 0, 0)),
        (reg::TX_PWR_CFG_7, w(t.ofdm[7], t.vht[0], t.ht[7], t.vht[1])),
        (reg::TX_PWR_CFG_8, w(t.ht[14], 0, t.vht[0], t.vht[1])),
        (reg::TX_PWR_CFG_9, w(t.ht[7], 0, t.vht[0], t.vht[1])),
    ]
}

/// The power amplifier settings of a band (mt76x2_phy_set_txpower_regs).
pub fn pa_regs(five: bool, ext: bool) -> [(u32, u32); 11] {
    let (pa, alc, adj, gain, alc4) = match (five, ext) {
        (false, true) => ([0x0100_55ff, 0x0055_0055], [0x3516_0a00, 0x3516_0a06], [0xec00, 0xec00], [0x3c3c_023c; 2], 0x1818),
        (false, false) => ([0x0100_55ff, 0x0055_0055], [0x3516_0a00, 0x3516_0a06], [0xf400_0200, 0xfa00_0200], [0x0f3c_3c3c; 2], 0x0606),
        (true, true) => ([0x0000_ffff, 0x00ff_00ff], [0x2f0f_0400, 0x2f0f_0476], [0x0400_0000; 2], [0x363c_023c; 2], 0x1818),
        (true, false) => ([0x0000_ffff, 0x00ff_00ff], [0x1b0f_0400, 0x1b0f_0476], [0; 2], [0x383c_023c, 0x2428_2e28], 0),
    };
    [
        (reg::TX_ALC_CFG_2, alc[0]),
        (reg::TX_ALC_CFG_3, alc[1]),
        (reg::BB_PA_MODE_CFG0, pa[0]),
        (reg::BB_PA_MODE_CFG1, pa[1]),
        (reg::RF_PA_MODE_CFG0, pa[0]),
        (reg::RF_PA_MODE_CFG1, pa[1]),
        (reg::RF_PA_MODE_ADJ0, adj[0]),
        (reg::RF_PA_MODE_ADJ1, adj[1]),
        (reg::TX0_RF_GAIN_CORR, gain[0]),
        (reg::TX1_RF_GAIN_CORR, gain[1]),
        (reg::TX_ALC_CFG_4, alc4),
    ]
}

// ---- Firmware ---------------------------------------------------------------

pub mod cmd {
    pub const FUN_SET: u8 = 1;
    pub const LOAD_CR: u8 = 2;
    pub const INIT_GAIN: u8 = 3;
    pub const POWER_SAVING: u8 = 20;
    pub const SWITCH_CHANNEL: u8 = 30;
    pub const CALIBRATION: u8 = 31;
}

pub mod cal {
    pub const R: u32 = 1;
    pub const TEMP_SENSOR: u32 = 2;
    pub const RXDCOC: u32 = 3;
    pub const RC: u32 = 4;
    pub const LC: u32 = 6;
    pub const TX_LOFT: u32 = 7;
    pub const TXIQ: u32 = 8;
    pub const TSSI: u32 = 9;
    pub const TSSI_COMP: u32 = 10;
    pub const DPD: u32 = 11;
    pub const RXIQC_FI: u32 = 12;
    pub const TX_SHAPING: u32 = 15;
}

const PORT_CPU_TX: u32 = 2 << 27;
const TYPE_CMD: u32 = 1 << 30;

const fn up4(n: usize) -> usize {
    (n + 3) & !3
}

/// A command for the firmware, as sent on the first bulk OUT endpoint. A
/// `seq` of 0 asks for no answer.
pub fn command(kind: u8, seq: u8, data: &[u8]) -> Vec<u8> {
    let len = up4(data.len());
    let info = len as u32 | (seq as u32 & 15) << 16 | (kind as u32) << 20 | PORT_CPU_TX | TYPE_CMD;
    let mut v = Vec::with_capacity(len + 8);
    v.extend_from_slice(&info.to_le_bytes());
    v.extend_from_slice(data);
    v.resize(len + 8, 0);
    v
}

/// The answer to command `seq` says "done" (`None`: another one's).
pub fn answer(buf: &[u8], seq: u8) -> Option<bool> {
    let v = u32::from_le_bytes(buf.get(..4)?.try_into().ok()?);
    (v >> 16 & 15 == seq as u32).then_some(v >> 20 & 15 == 0)
}

/// A piece of firmware, as sent on the first bulk OUT endpoint.
pub fn chunk(data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(data.len() + 12);
    v.extend_from_slice(&(data.len() as u32 | PORT_CPU_TX | TYPE_CMD).to_le_bytes());
    v.extend_from_slice(data);
    v.resize(4 + up4(data.len()) + 4, 0);
    v
}

/// The ROM patch behind its 30-byte header.
pub fn patch_body(f: &[u8]) -> Option<&[u8]> {
    f.get(30..).filter(|b| !b.is_empty())
}

/// The firmware file: its version and two parts.
pub struct Firmware<'a> {
    pub build: u16,
    pub version: u16,
    /// The interrupt vectors are its first 64 bytes.
    pub ilm: &'a [u8],
    pub dlm: &'a [u8],
}

pub fn firmware(f: &[u8]) -> Option<Firmware<'_>> {
    let d = |o: usize| Some(u32::from_le_bytes(f.get(o..o + 4)?.try_into().ok()?) as usize);
    let (ilm, dlm) = (d(0)?, d(4)?);
    let v = d(8)?;
    if ilm <= 64 || dlm == 0 || ilm.checked_add(dlm)?.checked_add(32)? != f.len() {
        return None;
    }
    Some(Firmware { build: v as u16, version: (v >> 16) as u16, ilm: &f[32..32 + ilm], dlm: &f[32 + ilm..] })
}

/// "Go to channel" (20 MHz). It is sent twice; the second time `ext` says
/// where the channel lies.
pub fn switch_channel(ch: u8, ext: u8) -> [u8; 8] {
    [ch, 0, 0, 0, 0x02, 0x02, ext, 0]
}

pub fn two_words(a: u32, b: u32) -> [u8; 8] {
    ((b as u64) << 32 | a as u64).to_le_bytes()
}

// ---- Packets ----------------------------------------------------------------

/// The length of an 802.11 header.
pub fn header_len(f: &[u8]) -> usize {
    let (c0, c1) = (f[0], f[1]);
    if c0 >> 2 & 3 != 2 {
        return 24;
    }
    let mut n = if c1 & 3 == 3 { 30 } else { 24 };
    if c0 & 0x80 != 0 {
        n += if c1 & 0x80 != 0 { 6 } else { 2 };
    }
    n
}

/// A rate in the form of the descriptors: index, short guard interval,
/// modulation.
pub mod rate {
    pub const CCK_1M: u16 = 0;
    pub const OFDM_6M: u16 = 1 << 13;
    pub const OFDM_24M: u16 = 1 << 13 | 4;
    pub const HT: u16 = 2 << 13;
    pub const SGI: u16 = 1 << 9;
}

/// The access point in the chip's station table.
pub const PEER: u8 = 1;
/// No entry of the table.
pub const NO_PEER: u8 = 0xff;

/// How to send a frame.
#[derive(Clone, Copy, Debug)]
pub struct Tx {
    pub rate: u16,
    pub wcid: u8,
    /// Aggregate: the longest (frames - 1) and the receiver's spacing code.
    pub agg: Option<(u8, u8)>,
    pub rev: u16,
}

/// A frame behind its USB and packet descriptors.
pub fn tx_packet(frame: &[u8], t: &Tx) -> Vec<u8> {
    let hdr = header_len(frame).min(frame.len());
    let pad = up4(hdr) - hdr;
    let len = up4(20 + frame.len() + pad);
    let mut v = Vec::with_capacity(len + 8);
    // An 802.11 frame, ready made (no key of the chip), data queue.
    let info = len as u32 | 1 << 19 | 1 << 24 | 2 << 25;
    v.extend_from_slice(&info.to_le_bytes());
    let ht = t.rate >> 13 >= 2;
    let mut flags = 0u16;
    let mut ack = (frame[4] & 1 == 0) as u8;
    if let Some((most, spacing)) = t.agg {
        flags |= 1 << 4 | (spacing.clamp(5, 7) as u16) << 5;
        ack |= most.min(63) << 2;
    }
    // Probe responses and beacons carry the chip's clock.
    if matches!(frame[0], 0x50 | 0x80) {
        flags |= 1 << 3;
    }
    let stream = if t.rev >= REV_E4 {
        0x13
    } else if t.rev >= REV_E3 && !ht {
        0x93
    } else {
        0
    };
    v.extend_from_slice(&flags.to_le_bytes());
    v.extend_from_slice(&t.rate.to_le_bytes());
    v.extend_from_slice(&[ack, t.wcid]);
    v.extend_from_slice(&(frame.len() as u16).to_le_bytes());
    v.extend_from_slice(&[0; 8]);
    v.extend_from_slice(&[0, stream, 0, 0]);
    v.extend_from_slice(&frame[..hdr]);
    v.resize(v.len() + pad, 0);
    v.extend_from_slice(&frame[hdr..]);
    v.resize(4 + len + 4, 0);
    v
}

/// A received frame and its signal.
#[derive(Debug, PartialEq)]
pub struct Rx {
    pub data: Vec<u8>,
    pub rssi: i8,
}

/// One bulk IN transfer: one frame behind a length and a 32-byte
/// descriptor. `Err` is a damaged one.
pub fn rx_packet(buf: &[u8], g: &RxGain) -> Result<Rx, &'static str> {
    if buf.len() < 4 + 32 + 4 {
        return Err("short");
    }
    let dma = u16::from_le_bytes([buf[0], buf[1]]) as usize;
    if !dma.is_multiple_of(4) || dma < 32 || dma + 4 > buf.len() {
        return Err("length");
    }
    let w = |o: usize| u32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]);
    let (info, ctl) = (w(4), w(8));
    if info & 1 << 8 != 0 {
        return Err("checksum");
    }
    let len = (ctl >> 16 & 0x3fff) as usize;
    let body = &buf[36..4 + dma];
    let pad = if info & 1 << 14 != 0 { 2 } else { 0 };
    if len < 10 || len + pad > body.len() {
        return Err("frame length");
    }
    let mut data = Vec::with_capacity(len);
    if pad != 0 && len >= 24 {
        let h = header_len(body).min(len);
        data.extend_from_slice(&body[..h]);
        data.extend_from_slice(&body[h + pad..len + pad]);
    } else {
        data.extend_from_slice(&body[..len]);
    }
    let rssi = (0..2).map(|i| buf[16 + i] as i8 as i16 + g.rssi_offset[i] as i16 - g.lna_gain as i16).max().unwrap_or(-100);
    Ok(Rx { data, rssi: rssi.clamp(-128, 0) as i8 })
}

// ---- PCI Express --------------------------------------------------------------

/// Where the card shows a register: the configuration space of the dongles
/// is the bus's own at 0x10000, except for the crystal's trims.
pub fn mmio_addr(r: u32) -> u32 {
    match r & !reg::CFG {
        a if r & reg::CFG == 0 => a,
        a @ 0x100..0x120 => a,
        a => a | 0x1_0000,
    }
}

/// The 20 bytes before a frame to send.
pub const TXWI: usize = 20;

/// The rings' descriptors: address, control, second address, info.
pub mod desc {
    use super::{header_len, up4, TXWI};
    use alloc::vec::Vec;

    /// In the control word: the chip has finished with it.
    pub const DONE: u32 = 1 << 31;
    const LAST_0: u32 = 1 << 30;
    const LAST_1: u32 = 1 << 14;

    /// The control word for one buffer.
    pub fn first(len: usize, last: bool) -> u32 {
        (len as u32 & 0x3fff) << 16 | if last { LAST_0 } else { 0 }
    }

    /// The control word for two buffers.
    pub fn two(a: usize, b: usize) -> u32 {
        first(a, false) | b as u32 & 0x3fff | LAST_1
    }

    /// Length, and whether the frame goes on in the next buffer.
    pub fn received(ctrl: u32) -> (usize, bool) {
        ((ctrl >> 16 & 0x3fff) as usize, ctrl & LAST_0 == 0)
    }

    /// A packet of [`super::tx_packet`] whose frame is `frame` bytes long:
    /// the info word, which holds no length here, and TXWI and frame.
    pub fn frame(packet: &[u8], frame: usize) -> (u32, &[u8]) {
        let hdr = header_len(&packet[4 + TXWI..]).min(frame);
        let info = u32::from_le_bytes([packet[0], packet[1], packet[2], packet[3]]);
        (info & !0xffff, &packet[4..4 + TXWI + frame + up4(hdr) - hdr])
    }

    /// A message of [`super::command`]: the info word and the body.
    pub fn message(m: &[u8]) -> (u32, &[u8]) {
        (u32::from_le_bytes([m[0], m[1], m[2], m[3]]), &m[4..m.len() - 4])
    }

    /// Received bytes as a dongle sends them, for [`super::rx_packet`].
    pub fn rx_frame(data: &[u8]) -> Vec<u8> {
        let len = up4(data.len());
        let mut v = Vec::with_capacity(len + 8);
        v.extend_from_slice(&(len as u32).to_le_bytes());
        v.extend_from_slice(data);
        v.resize(len + 8, 0);
        v
    }
}

// ---- Choice of the rate -------------------------------------------------------

/// The rate for an 802.11n access point. The chip lowers it by itself for
/// each repetition of a frame; which to begin with comes from the signal
/// and from how many repetitions there were.
#[derive(Clone, Copy, Debug)]
pub struct RateChoice {
    mcs: [u8; 2],
    short_gi: bool,
    /// dB taken off the signal, because of the repetitions.
    back: i16,
}

/// The signal each MCS wants on 20 MHz (802.11n, table 20-22), dBm.
const SENSITIVITY: [i16; 8] = [-82, -79, -77, -74, -70, -66, -65, -64];

impl RateChoice {
    pub fn new(mcs: [u8; 4], info: u16) -> RateChoice {
        RateChoice { mcs: [mcs[0], mcs[1]], short_gi: info & 1 << 5 != 0, back: 0 }
    }

    pub fn rate(&self, rssi: i16) -> u16 {
        let s = rssi - self.back - 6;
        let best = |set: u8, s: i16| (0..8).rev().find(|&i| set & 1 << i != 0 && s >= SENSITIVITY[i as usize]);
        // Two streams want 3 dB more, and are worth it from MCS 11 up.
        let mcs = match (best(self.mcs[1], s - 3), best(self.mcs[0], s)) {
            (Some(two), one) if two >= 3 && one.is_none_or(|o| two * 2 > o) => 8 + two,
            (_, Some(one)) => one,
            _ => 0,
        };
        let gi = if self.short_gi && mcs & 7 >= 4 { rate::SGI } else { 0 };
        rate::HT | mcs as u16 | gi
    }

    /// Frames sent and repetitions since the last time.
    pub fn sent(&mut self, ok: u32, again: u32) {
        if ok + again < 8 {
            return;
        }
        if again > ok {
            self.back = (self.back + 3).min(24);
        } else if again * 4 < ok {
            self.back = (self.back - 1).max(-3);
        }
    }
}

// ---- Receive gain ---------------------------------------------------------------

/// The receive gain, followed once a second (mt76x2_phy_update_channel_gain).
#[derive(Clone, Copy, Debug, Default)]
pub struct Agc {
    /// The gains the firmware set for the channel.
    pub init: [u8; 2],
    cur: [u8; 2],
    low: i8,
    adjust: i16,
}

/// What the gain step wants written.
#[derive(Debug, PartialEq)]
pub struct AgcStep {
    pub writes: Vec<(u32, u32)>,
}

impl Agc {
    pub fn new(init: [u8; 2]) -> Agc {
        Agc { init, cur: init, low: -1, adjust: 0 }
    }

    /// `false_cca` is the count of signals that were not 802.11.
    pub fn step(&mut self, rssi: i16, false_cca: u32, five: bool, ext_lna: bool) -> AgcStep {
        let low = (rssi > -68) as i8 + (rssi > -82) as i8;
        let mut w = Vec::new();
        let same = self.low >= 0 && self.low & 2 == low & 2;
        self.low = low;
        if same {
            let limit = if low > 0 { 16 } else { 4 };
            if false_cca > 800 && self.adjust < limit {
                self.adjust += 2;
            } else if (false_cca < 10 && self.adjust > 0) || (self.adjust >= limit && false_cca < 500) {
                self.adjust -= 2;
            } else {
                return AgcStep { writes: w };
            }
        } else {
            w.push((reg::rxo(14), 0x0056_0423));
            let delta = if ext_lna { 10 } else { 14 };
            let strong = low == 2;
            let a35 = match (strong, five) {
                (true, _) => 0x0808_0808,
                (false, true) => 0x1111_1116,
                (false, false) => 0x1111_1516,
            };
            let gain_delta;
            if strong {
                w.push((reg::rxo(18), 0xf000_a990));
                w.push((reg::agc(35), a35));
                w.push((reg::agc(37), 0x0808_0808));
                gain_delta = delta;
                self.adjust = 0;
            } else {
                w.push((reg::rxo(18), 0xf000_a991));
                w.push((reg::agc(35), a35));
                w.push((reg::agc(37), 0x2121_262c));
                gain_delta = 0;
                self.adjust = delta as i16;
            }
            self.cur = self.init.map(|g| g.saturating_sub(gain_delta));
        }
        let val = if ext_lna && !five { 0x0f36_00f8 } else { 0x1836_00f8 };
        for i in 0..2 {
            let g = (self.cur[i] as i16 - self.adjust) as u32 & 0x7f;
            w.push((reg::agc(8 + i as u32), val | g << 8));
        }
        AgcStep { writes: w }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eeprom(set: &[(usize, u8)]) -> Eeprom {
        let mut e = [0u8; EEPROM_SIZE];
        for &(o, v) in set {
            e[o] = v;
        }
        Eeprom(e)
    }

    #[test]
    fn card_addresses() {
        assert_eq!(mmio_addr(reg::MAC_CSR0), 0x1000);
        assert_eq!(mmio_addr(reg::CFG | 0x148), 0x1_0148);
        assert_eq!(mmio_addr(reg::CFG | 0x1204), 0x1_1204);
        assert_eq!(mmio_addr(reg::XO_CTRL5), 0x114);
        assert_eq!(mmio_addr(reg::XO_CTRL6), 0x118);
    }

    #[test]
    fn card_descriptors() {
        // A QoS header of 26 bytes, padded to 28.
        let mut f = [0x55u8; 40];
        (f[0], f[1], f[4]) = (0x88, 1, 0);
        let t = Tx { rate: rate::OFDM_24M, wcid: 1, agg: None, rev: REV_E3 };
        let p = tx_packet(&f, &t);
        let (info, body) = desc::frame(&p, f.len());
        assert_eq!(info, 1 << 19 | 1 << 24 | 2 << 25);
        assert_eq!(body.len(), TXWI + 42);
        assert_eq!((&body[TXWI..TXWI + 26], &body[TXWI + 28..]), (&f[..26], &f[26..]));
        assert_eq!(desc::two(TXWI, 42), 20 << 16 | 42 | 1 << 14);

        let m = command(cmd::FUN_SET, 3, &two_words(1, 1));
        let (info, body) = desc::message(&m);
        assert_eq!((info & 0xffff, info >> 16 & 15), (8, 3));
        assert_eq!(body, two_words(1, 1));

        assert_eq!(desc::received(desc::DONE | desc::first(100, true)), (100, false));
        assert_eq!(desc::received(desc::DONE | desc::first(4096, false)), (4096, true));
    }

    #[test]
    fn card_frame_received() {
        // RXWI of 32 bytes, then 14 bytes of an acknowledged frame.
        let mut d = [0u8; 46];
        d[4..8].copy_from_slice(&(14u32 << 16).to_le_bytes());
        d[32..].copy_from_slice(&[7; 14]);
        let r = rx_packet(&desc::rx_frame(&d), &RxGain::default()).unwrap();
        assert_eq!(r.data, [7; 14]);
        assert!(rx_packet(&desc::rx_frame(&[]), &RxGain::default()).is_err());
    }

    #[test]
    fn card_temperature() {
        // Reference 40, at most 3 dB up and 2 down, a dB each 10 and 5 degrees.
        let set = [(0x55, 0x80 | 40), (0x54, 0x32), (0x36, 2), (0xf2, 10), (0xf3, 5)];
        let e = eeprom(&set);
        assert_eq!(e.temperature_correction(true, 40), Some(0));
        assert_eq!(e.temperature_correction(true, 52), Some(4));
        assert_eq!(e.temperature_correction(true, 90), Some(6));
        assert_eq!(eeprom(&set[2..]).temperature_correction(true, 52), None);
        // No slopes for 2.4 GHz.
        assert_eq!(e.temperature_correction(false, 52), None);
    }

    #[test]
    fn protection_words() {
        // rate | control << 16 | long NAV off, short on | allowed | threshold
        let f = |rate: u32, ctrl: u32, allow: u32, thr: u32| rate | ctrl << 16 | 1 << 18 | allow << 20 | thr << 26;
        let get = |r| MAC_INIT.iter().find(|x| x.0 == r).unwrap().1;
        assert_eq!(get(0x1364), f(3, 0, 0x3f, 1));
        assert_eq!(get(0x1368), f(0x2004, 0, 0x3f, 1));
        assert_eq!(get(0x136c), f(0x2004, 1, 0x17, 0));
        assert_eq!(get(0x1370), f(0x2084, 1, 0x3f, 0));
    }

    #[test]
    fn signed_bytes() {
        assert_eq!(sign_extend(0b1010, 4), 2);
        assert_eq!(sign_extend(0b0011, 4), -3);
        assert_eq!(rate_power(0xc4), 4);
        assert_eq!(rate_power(0x84), -4);
        assert_eq!(rate_power(0x44), 0);
        assert_eq!(rate_power(0xff), 0);
    }

    #[test]
    fn crystal_trim() {
        assert_eq!(eeprom(&[(0x9e, 0x82), (0x9f, 0x20)]).crystal(), (0x1e, Some(0x5c1f_ee80)));
        assert_eq!(eeprom(&[(0x9e, 0xff), (0x9f, 0xff), (0x43, 2)]).crystal(), (0x14, Some(0x5c1f_eed0)));
        assert_eq!(eeprom(&[(0x9e, 3), (0x3a, 0x30), (0x43, 6)]).crystal(), (0x33, None));
    }

    #[test]
    fn power_of_a_channel() {
        // Both antennas 30 (15 dBm) and 32, no rate differences.
        let e = eeprom(&[(0x58, 30), (0x5e, 32), (0xf7, 30)]);
        let w = tx_power(&e, 1, POWER_LIMIT);
        assert_eq!(w[0], (reg::TX_ALC_CFG_0, 30 | 32 << 8));
        assert!(w[1..].iter().all(|x| x.1 == 0));
        // CCK 4 half dB more, over the limit of 32.
        let e = eeprom(&[(0x58, 30), (0x5e, 30), (0xf7, 30), (0xa0, 0xc4)]);
        let w = tx_power(&e, 1, 32);
        assert_eq!(w[0].1, 30 | 30 << 8);
        assert_eq!(w[1].1, 2);
        // A target over the limit lowers the start.
        let e = eeprom(&[(0x58, 40), (0x5e, 40), (0xf7, 40)]);
        assert_eq!(tx_power(&e, 6, 34)[0].1, 34 | 34 << 8);
        // An empty EEPROM gives zero, not a panic.
        assert_eq!(tx_power(&eeprom(&[]), 36, 34)[0].1, 0);
    }

    #[test]
    fn five_ghz_groups() {
        let e = eeprom(&[(0x62 + 5 + 2, 28), (0x62 + 5 + 4, 0xc2), (0x80 + 25 + 2, 26)]);
        let (c, t) = e.power_info(44);
        assert_eq!((c[0].target, c[0].delta, t), (28, 2, 28));
        assert_eq!(e.power_info(161).0[1].target, 26);
    }

    #[test]
    fn firmware_file() {
        let mut f = alloc::vec![0u8; 32 + 80 + 8];
        f[0] = 80;
        f[4] = 8;
        f[10] = 1;
        let p = firmware(&f).unwrap();
        assert_eq!((p.version, p.ilm.len(), p.dlm.len()), (1, 80, 8));
        f.push(0);
        assert!(firmware(&f).is_none());
        assert!(firmware(&[]).is_none());
        assert!(patch_body(&[0; 30]).is_none());
    }

    #[test]
    fn shipped_firmware() {
        let f = include_bytes!("../../../../rootfs/system/firmware/mediatek/mt7662.bin");
        let p = firmware(f).unwrap();
        assert_eq!((p.ilm.len(), p.dlm.len()), (0xfbc0, 0x4414));
        let r = include_bytes!("../../../../rootfs/system/firmware/mediatek/mt7662_rom_patch.bin");
        assert_eq!(patch_body(r).unwrap().len(), r.len() - 30);
    }

    #[test]
    fn commands() {
        let c = command(cmd::CALIBRATION, 5, &two_words(cal::RC, 0));
        assert_eq!(c.len(), 16);
        assert_eq!(u32::from_le_bytes(c[..4].try_into().unwrap()), 0x5000_0000 | 31 << 20 | 5 << 16 | 8);
        assert_eq!(c[4], 4);
        assert_eq!(answer(&(5u32 << 16).to_le_bytes(), 5), Some(true));
        assert_eq!(answer(&(5u32 << 16 | 1 << 20).to_le_bytes(), 5), Some(false));
        assert_eq!(answer(&(4u32 << 16).to_le_bytes(), 5), None);
        assert_eq!(chunk(&[1; 6]).len(), 4 + 8 + 4);
    }

    #[test]
    fn sent_frame() {
        // A QoS data frame: 26 bytes of header, two of padding.
        let mut f = alloc::vec![0u8; 26 + 5];
        f[0] = 0x88;
        f[26..].fill(7);
        let v = tx_packet(&f, &Tx { rate: rate::HT | 7, wcid: PEER, agg: Some((31, 0)), rev: REV_E4 });
        let len = u16::from_le_bytes([v[0], v[1]]) as usize;
        assert_eq!(len, 56);
        assert_eq!(v.len(), 4 + len + 4);
        assert_eq!(u16::from_le_bytes([v[4], v[5]]), 1 << 4 | 5 << 5);
        assert_eq!((v[8], v[9]), (1 | 31 << 2, PEER));
        assert_eq!(u16::from_le_bytes([v[10], v[11]]), 31);
        assert_eq!(v[21], 0x13);
        assert_eq!(v[24], 0x88);
        assert_eq!(&v[50..52], &[0, 0]);
        assert_eq!(&v[52..57], &[7; 5]);
    }

    #[test]
    fn group_frames_want_no_answer() {
        let mut f = [0u8; 24];
        f[0] = 0x40;
        f[4] = 0xff;
        let v = tx_packet(&f, &Tx { rate: 0, wcid: NO_PEER, agg: None, rev: 0 });
        assert_eq!((v[8], v[9]), (0, 0xff));
        assert_eq!(v.len(), 4 + 44 + 4);
    }

    #[test]
    fn received_frame() {
        let g = RxGain { rssi_offset: [2, 0], lna_gain: 5, ..RxGain::default() };
        let mut b = alloc::vec![0u8; 4 + 32 + 32 + 4];
        b[0] = 64;
        b[4..8].copy_from_slice(&(1u32 << 14).to_le_bytes());
        b[8..12].copy_from_slice(&(28u32 << 16).to_le_bytes());
        (b[16], b[17]) = (-50i8 as u8, -60i8 as u8);
        b[36] = 0x88;
        b[36 + 28] = 9;
        let r = rx_packet(&b, &g).unwrap();
        assert_eq!((r.data.len(), r.data[26], r.rssi), (28, 9, -53));
        b[5] |= 1;
        assert_eq!(rx_packet(&b, &g), Err("checksum"));
        b[0] = 200;
        assert_eq!(rx_packet(&b, &g), Err("length"));
        assert!(rx_packet(&b[..20], &g).is_err());
    }

    #[test]
    fn rates_follow_the_signal() {
        let mut c = RateChoice::new([0xff, 0xff, 0, 0], 1 << 5);
        assert_eq!(c.rate(-40), rate::HT | rate::SGI | 15);
        assert_eq!(c.rate(-90), rate::HT);
        let near = c.rate(-60) & 0x3f;
        for _ in 0..8 {
            c.sent(10, 30);
        }
        assert!(c.rate(-60) & 0x3f < near);
        let one = RateChoice::new([0xff, 0, 0, 0], 0);
        assert_eq!(one.rate(-40), rate::HT | 7);
    }

    #[test]
    fn gain_steps() {
        let mut a = Agc::new([0x30, 0x32]);
        let s = a.step(-75, 0, false, false);
        assert_eq!(s.writes.last(), Some(&(reg::agc(9), 0x1836_00f8 | (0x32 - 14) << 8)));
        assert_eq!(a.step(-75, 100, false, false).writes, []);
        assert_eq!(a.step(-75, 5, false, false).writes.len(), 2);
        let s = a.step(-40, 0, false, false);
        assert_eq!(s.writes[1], (reg::rxo(18), 0xf000_a990));
    }
}
