//! Realtek 802.11ac PCIe (rtw88) chip data and encoders, kept apart from
//! the driver so that they are tested on the build machine: the register
//! map, the condition-tile walker of the register tables and the RTL8821C
//! tables, the eFuse map, the firmware header, the power sequences, the
//! FIFO layout, the transmit and receive descriptors and the firmware
//! (H2C) messages.
//!
//! The values come from the Linux rtw88 driver (main.h, reg.h, phy.c,
//! efuse.c, fw.c, mac.c, pci.c, tx.h, rx.h, rtw8821c*.c/h), Copyright(c)
//! 2018-2019 Realtek Corporation, dual licensed GPL-2.0 OR BSD-3-Clause;
//! used under the BSD-3-Clause terms, the code written anew.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;

pub mod table8821c;

/// Register addresses (reg.h, rtw8821c.h, pci.h).
pub mod reg {
    pub const SYS_FUNC_EN: u16 = 0x0002;
    pub const SYS_PW_CTRL: u16 = 0x0004;
    pub const SYS_CLK_CTRL: u16 = 0x0008;
    pub const RSV_CTRL: u16 = 0x001C;
    pub const RF_CTRL: u16 = 0x001F;
    pub const AFE_CTRL1: u16 = 0x0024;
    pub const AFE_CTRL2: u16 = 0x0028;
    pub const EFUSE_CTRL: u16 = 0x0030;
    pub const LDO_EFUSE_CTRL: u16 = 0x0034;
    pub const GPIO_MUXCFG: u16 = 0x0040;
    pub const LED_CFG: u16 = 0x004C;
    pub const PAD_CTRL1: u16 = 0x0064;
    pub const HCI_OPT_CTRL: u16 = 0x0074;
    pub const MCUFW_CTRL: u16 = 0x0080;
    pub const HIMR0: u16 = 0x00B0;
    pub const HISR0: u16 = 0x00B4;
    pub const HIMR1: u16 = 0x00B8;
    pub const HISR1: u16 = 0x00BC;
    pub const WLRF1: u16 = 0x00EC;
    pub const SYS_CFG1: u16 = 0x00F0;
    pub const CR: u16 = 0x0100;
    pub const TXDMA_PQ_MAP: u16 = 0x010C;
    pub const RXFF_BNDY: u16 = 0x011C;
    pub const FE1IMR: u16 = 0x0120;
    pub const H2CQ_CSR: u16 = 0x1330;
    pub const FIFOPAGE_CTRL_2: u16 = 0x0204;
    pub const AUTO_LLT_V1: u16 = 0x0208;
    pub const TXDMA_STATUS: u16 = 0x0210;
    pub const RQPN_CTRL_2: u16 = 0x022C;
    pub const FIFOPAGE_INFO_1: u16 = 0x0230;
    pub const FIFOPAGE_INFO_2: u16 = 0x0234;
    pub const FIFOPAGE_INFO_3: u16 = 0x0238;
    pub const FIFOPAGE_INFO_4: u16 = 0x023C;
    pub const FIFOPAGE_INFO_5: u16 = 0x0240;
    pub const H2C_HEAD: u16 = 0x0244;
    pub const H2C_TAIL: u16 = 0x0248;
    pub const H2C_READ_ADDR: u16 = 0x024C;
    pub const H2C_INFO: u16 = 0x0254;
    pub const FWHW_TXQ_CTRL: u16 = 0x0420;
    pub const BCNQ_BDNY_V1: u16 = 0x0424;
    pub const BCNQ1_BDNY_V1: u16 = 0x0456;
    pub const DATA_SC: u16 = 0x0483;
    pub const TXPAUSE: u16 = 0x0522;
    pub const BCN_CTRL: u16 = 0x0550;
    pub const USTIME_TSF: u16 = 0x055C;
    pub const TCR: u16 = 0x0604;
    pub const RCR: u16 = 0x0608;
    pub const MACID: u16 = 0x0610;
    pub const BSSID: u16 = 0x0618;
    pub const USTIME_EDCA: u16 = 0x0638;
    pub const RXFLTMAP0: u16 = 0x06A0;
    pub const RXFLTMAP2: u16 = 0x06A4;
    pub const CCK_CHECK: u16 = 0x0454;
    pub const HMETFR: u16 = 0x01CC;
    pub const HMEBOX0: u16 = 0x01D0;
    pub const HMEBOX0_EX: u16 = 0x01F0;
    pub const CPU_DMEM_CON: u16 = 0x1080;
    pub const CR_EXT: u16 = 0x1100;
    pub const DDMA_CH0SA: u16 = 0x1200;
    pub const DDMA_CH0DA: u16 = 0x1204;
    pub const DDMA_CH0CTRL: u16 = 0x1208;
    pub const LTECOEX_CTRL: u16 = 0x1700;
    pub const LTECOEX_WDATA: u16 = 0x1704;
    pub const LTECOEX_RDATA: u16 = 0x1708;
    pub const FW_DBG7: u16 = 0x10FC;
    pub const H2C_PKT_READADDR: u16 = 0x10D0;
    pub const H2C_PKT_WRITEADDR: u16 = 0x10D4;
    pub const HIMR3: u16 = 0x10B8;
    pub const HISR3: u16 = 0x10BC;
    pub const RFECTL: u16 = 0x0CB8;
    pub const RF_WRITE: u16 = 0x0C90;
    pub const RF_READ_BASE: u16 = 0x2800;
    pub const TXPWR_BASE: u16 = 0x1D00;

    // PCI DMA (pci.h).
    pub const PCI_CTRL: u16 = 0x0300;
    pub const PCI_CTRL3: u16 = 0x0303;
    pub const BCN_WORK: u16 = 0x0383;
    pub const RWPTR_CLR: u16 = 0x039C;
    pub const BCNQ_DESA: u16 = 0x0308;
    pub const RXQ_DESA: u16 = 0x0338;
    pub const RXQ_NUM: u16 = 0x0382;
    pub const RXQ_IDX: u16 = 0x03B4;
    pub const H2CQ_DESA: u16 = 0x1320;
    pub const H2CQ_NUM: u16 = 0x1328;
    pub const H2CQ_IDX: u16 = 0x132C;
    pub const MGMTQ_DESA: u16 = 0x0310;
    pub const MGMTQ_NUM: u16 = 0x0380;
    pub const MGMTQ_IDX: u16 = 0x03B0;
    pub const BEQ_DESA: u16 = 0x0328;
    pub const BEQ_NUM: u16 = 0x0388;
    pub const BEQ_IDX: u16 = 0x03A8;
}

/// Bits of the interrupt registers used.
pub mod irq {
    pub const ROK: u32 = 1 << 0;
    pub const BEDOK: u32 = 1 << 4;
    pub const MGNTDOK: u32 = 1 << 6;
    pub const C2HCMD: u32 = 1 << 10;
    /// HIMR0 as the driver programs it.
    pub const HIMR0: u32 = ROK | (1 << 2) | (1 << 3) | BEDOK | (1 << 5) | MGNTDOK | (1 << 7) | C2HCMD | (1 << 14);
    pub const HIMR1: u32 = 1 << 9;
    pub const HIMR3: u32 = 1 << 16;
}

/// The chips this driver knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Rtl8821c,
}

impl Chip {
    pub fn from_pci(vendor: u16, device: u16) -> Option<Chip> {
        match (vendor, device) {
            (0x10ec, 0xb821) | (0x10ec, 0xc821) => Some(Chip::Rtl8821c),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Chip::Rtl8821c => "RTL8821CE",
        }
    }
    pub fn firmware(self) -> &'static str {
        match self {
            Chip::Rtl8821c => "rtw88/rtw8821c_fw.bin",
        }
    }
}

// ---------------------------------------------------------------------------
// Register tables.

/// What the chip is, as the table conditions see it.
#[derive(Clone, Copy, Debug)]
pub struct Cond {
    pub cut: u8,
    pub pkg: u8,
    pub intf: u8,
    pub rfe: u8,
}

impl Cond {
    /// `cut` from REG_SYS_CFG1, `pkg` from the eFuse, PCIe.
    pub fn new(cut: u8, pkg: u8, rfe: u8) -> Cond {
        Cond { cut: if cut == 0 { 15 } else { cut }, pkg: if pkg == 0 { 15 } else { pkg }, intf: 1, rfe }
    }
    fn matches(&self, tile: u32) -> bool {
        let cut = ((tile >> 24) & 0xf) as u8;
        let pkg = ((tile >> 12) & 0xf) as u8;
        let intf = ((tile >> 8) & 0xf) as u8;
        let rfe = (tile & 0xff) as u8;
        (cut == 0 || cut == self.cut) && (pkg == 0 || pkg == self.pkg) && (intf == 0 || intf == self.intf) && rfe == self.rfe
    }
}

/// Walks a table of (address, value) pairs, giving each pair whose
/// condition holds to `f`.
pub fn walk(table: &[u32], c: Cond, mut f: impl FnMut(u32, u32)) {
    let mut pos = 0u32;
    let mut matched = true;
    let mut skipped = false;
    for &[a, d] in table.as_chunks::<2>().0 {
        if a & (1 << 31) != 0 {
            match (a >> 28) & 3 {
                3 => {
                    matched = true;
                    skipped = false;
                }
                2 => matched = !skipped,
                _ => pos = a,
            }
        } else if a & (1 << 30) != 0 {
            if !skipped {
                matched = c.matches(pos);
                skipped = matched;
            } else {
                matched = false;
            }
        } else if matched {
            f(a, d);
        }
    }
}

/// One step of a register table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Wait this many microseconds.
    Delay(u32),
    W8(u16, u8),
    W32(u16, u32),
    /// Radio register of path A, 20 bits.
    Rf(u8, u32),
}

pub fn mac_op(a: u32, d: u32) -> Op {
    Op::W8(a as u16, d as u8)
}

pub fn bb_op(a: u32, d: u32) -> Op {
    match a {
        0xfe => Op::Delay(50_000),
        0xfd => Op::Delay(5_000),
        0xfc => Op::Delay(1_000),
        0xfb => Op::Delay(50),
        0xfa => Op::Delay(5),
        0xf9 => Op::Delay(1),
        _ => Op::W32(a as u16, d),
    }
}

pub fn rf_op(a: u32, d: u32) -> Op {
    match a {
        0xffe => Op::Delay(50_000),
        0xfe => Op::Delay(100),
        _ => Op::Rf(a as u8, d & 0xfffff),
    }
}

/// Every step of the chip's tables, in the order Linux loads them.
pub fn tables(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk(&table8821c::MAC, c, |a, d| v.push(mac_op(a, d)));
    walk(&table8821c::BB, c, |a, d| v.push(bb_op(a, d)));
    walk(&table8821c::AGC, c, |a, d| v.push(bb_op(a, d)));
    if c.rfe == 2 || c.rfe == 4 {
        walk(&table8821c::AGC_BTG_TYPE2, c, |a, d| v.push(bb_op(a, d)));
    }
    walk(&table8821c::RF_A, c, |a, d| {
        v.push(rf_op(a, d));
        v.push(Op::Delay(1));
    });
    v
}

// ---------------------------------------------------------------------------
// eFuse.

pub const EFUSE_PHYS: usize = 512;
pub const EFUSE_LOG: usize = 512;
pub const EFUSE_PROTECT: usize = 96;

/// The logical map out of the physical eFuse bytes.
pub fn efuse_logical(phy: &[u8]) -> Option<Vec<u8>> {
    let mut log = alloc::vec![0xffu8; EFUSE_LOG];
    let end = phy.len().min(EFUSE_PHYS - EFUSE_PROTECT);
    let mut i = 0;
    while i + 1 < end {
        let (h1, h2) = (phy[i], phy[i + 1]);
        if h1 == 0xff || ((h1 & 0x1f) == 0xf && h2 == 0xff) {
            break;
        }
        let (blk, word_en) = if h1 & 0x1f == 0xf {
            i += 2;
            ((((h2 & 0xf0) >> 1) | ((h1 >> 5) & 7)) as usize, h2 & 0xf)
        } else {
            i += 1;
            (((h1 & 0xf0) >> 4) as usize, h1 & 0xf)
        };
        for w in 0..4 {
            if word_en & (1 << w) != 0 {
                continue;
            }
            let l = (blk << 3) + (w << 1);
            if i + 1 >= end || l + 1 >= EFUSE_LOG {
                return None;
            }
            log[l] = phy[i];
            log[l + 1] = phy[i + 1];
            i += 2;
        }
    }
    Some(log)
}

/// The power indexes of one path, 2.4 and 5 GHz.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TxPower {
    pub cck: [u8; 6],
    pub bw40_2g: [u8; 5],
    pub ofdm_diff_2g: i8,
    pub bw20_diff_2g: i8,
    pub bw40_5g: [u8; 14],
    pub ofdm_diff_5g: i8,
    pub bw20_diff_5g: i8,
}

fn nibble(v: u8) -> i8 {
    ((v << 4) as i8) >> 4
}

/// What the driver uses of the RTL8821CE eFuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Efuse {
    pub mac: [u8; 6],
    pub rfe: u8,
    pub pkg: u8,
    pub rfe_btg: bool,
    pub xtal: u8,
    pub thermal: u8,
    pub swing_2g: u8,
    pub swing_5g: u8,
    pub channel_plan: u8,
    pub power: TxPower,
}

pub fn efuse_parse(log: &[u8]) -> Option<Efuse> {
    if log.len() < 0xd6 {
        return None;
    }
    let rfe = log[0xca] & 0x1f;
    let path = |p: usize| 0x10 + p * 42;
    let two = if rfe == 2 || rfe == 4 { path(1) } else { path(0) };
    let five = path(0) + 15;
    let mut power = TxPower::default();
    power.cck.copy_from_slice(&log[two..two + 6]);
    power.bw40_2g.copy_from_slice(&log[two + 6..two + 11]);
    power.ofdm_diff_2g = nibble(log[two + 11]);
    power.bw20_diff_2g = nibble(log[two + 11] >> 4);
    power.bw40_5g.copy_from_slice(&log[five..five + 14]);
    power.ofdm_diff_5g = nibble(log[five + 14]);
    power.bw20_diff_5g = nibble(log[five + 14] >> 4);
    let mut mac = [0u8; 6];
    mac.copy_from_slice(&log[0xd0..0xd6]);
    Some(Efuse {
        mac,
        rfe,
        pkg: (log[0xca] >> 5) & 1,
        rfe_btg: matches!(rfe, 2 | 4 | 7 | 0xa | 0xc | 0xf),
        xtal: log[0xb9],
        thermal: log[0xba],
        swing_2g: log[0xc6],
        swing_5g: log[0xc7],
        channel_plan: log[0xb8],
        power,
    })
}

/// True if the address can be a card's own (not group, not all ones or zeros).
pub fn mac_valid(m: &[u8; 6]) -> bool {
    m[0] & 1 == 0 && *m != [0; 6] && *m != [0xff; 6]
}

// ---------------------------------------------------------------------------
// Transmit power.

/// The rate group of a channel (phy.c, rtw_get_channel_group).
pub fn channel_group(ch: u8, cck: bool) -> usize {
    match ch {
        1 | 2 | 36..=42 => 0,
        3..=5 | 44..=50 => 1,
        6..=8 | 52..=58 => 2,
        9..=11 | 60..=64 => 3,
        12 | 13 | 100..=106 => 4,
        14 => {
            if cck {
                5
            } else {
                4
            }
        }
        108..=114 => 5,
        116..=122 => 6,
        124..=130 => 7,
        132..=138 => 8,
        140..=144 => 9,
        149..=155 => 10,
        157..=163 => 11,
        165..=171 => 12,
        173..=177 => 13,
        _ => 0,
    }
}

/// The power index of every rate 0..20 (CCK 1-11M, OFDM 6-54M, MCS0-7) at
/// 20 MHz on a channel.
pub fn power_indexes(p: &TxPower, ch: u8) -> [u8; 20] {
    let clamp = |v: i32| v.clamp(0, 0x3f) as u8;
    let mut out = [0u8; 20];
    if ch <= 14 {
        let cck = p.cck[channel_group(ch, true)] as i32;
        let bw40 = p.bw40_2g[channel_group(ch, false).min(4)] as i32;
        for r in out.iter_mut().take(4) {
            *r = clamp(cck);
        }
        for r in out.iter_mut().take(12).skip(4) {
            *r = clamp(bw40 + p.ofdm_diff_2g as i32);
        }
        for r in out.iter_mut().skip(12) {
            *r = clamp(bw40 + p.bw20_diff_2g as i32);
        }
    } else {
        let bw40 = p.bw40_5g[channel_group(ch, false)] as i32;
        for r in out.iter_mut().take(12).skip(4) {
            *r = clamp(bw40 + p.ofdm_diff_5g as i32);
        }
        for r in out.iter_mut().skip(12) {
            *r = clamp(bw40 + p.bw20_diff_5g as i32);
        }
    }
    out
}

/// The baseband swing (0xc1c bits 31:21) from the eFuse setting.
pub fn swing(setting: u8) -> u32 {
    const T: [u32; 4] = [0x200, 0x16a, 0x101, 0xb6];
    let s = if setting > 9 { 0 } else { setting };
    T[(s / 3) as usize]
}

// ---------------------------------------------------------------------------
// Firmware.

/// The firmware's sections, after the 64-byte header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FwInfo {
    pub version: u16,
    pub sub: u8,
    pub h2c_fmt: u16,
    /// (file offset, length with the 8-byte checksum, destination).
    pub sections: [(usize, usize, u32); 3],
    pub count: usize,
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

pub fn fw_parse(b: &[u8]) -> Result<FwInfo, &'static str> {
    if b.len() < 64 {
        return Err("too short");
    }
    let dmem = (le32(b, 0x24) as usize, le32(b, 0x20));
    let imem = (le32(b, 0x30) as usize, le32(b, 0x3c));
    let emem = (le32(b, 0x34) as usize, le32(b, 0x38));
    let has_emem = b[0x18] & (1 << 4) != 0;
    let mut total = 64 + dmem.0 + 8 + imem.0 + 8;
    if has_emem {
        total += emem.0 + 8;
    }
    if dmem.0 == 0 || imem.0 == 0 || total != b.len() {
        return Err("sizes do not add up");
    }
    let mut sections = [(0, 0, 0); 3];
    let mut off = 64;
    let mut count = 0;
    for (len, addr) in [dmem, imem, emem].into_iter().take(if has_emem { 3 } else { 2 }) {
        sections[count] = (off, len + 8, addr & 0x7fff_ffff);
        off += len + 8;
        count += 1;
    }
    Ok(FwInfo {
        version: u16::from_le_bytes([b[4], b[5]]),
        sub: b[6],
        h2c_fmt: u16::from_le_bytes([b[0x1c], b[0x1d]]),
        sections,
        count,
    })
}

// ---------------------------------------------------------------------------
// The FIFO (mac.c, rtw_set_trx_fifo_info and the 8821C page table).

pub const PAGE: u32 = 128;
pub const TXFF_PAGES: u32 = 65536 / PAGE;
pub const RXFF_SIZE: u32 = 16384;
/// Reserved pages: driver 8, H2C extra info 24, H2C station info 8, H2C
/// queue 8, CSI 0, firmware TX buffer 4.
pub const RSVD_PAGES: u32 = 8 + 24 + 8 + 8 + 4;
pub const BOUNDARY: u32 = TXFF_PAGES - RSVD_PAGES;
pub const H2CQ_PAGE: u32 = BOUNDARY + 8 + 24 + 8;
pub const FW_TXBUF_PAGE: u32 = H2CQ_PAGE + 8;
/// High, low, normal, extra queue pages; the rest is public.
pub const QUEUE_PAGES: [u32; 4] = [16, 16, 16, 14];
pub const PUB_PAGES: u32 = BOUNDARY - 16 - 16 - 16 - 14 - 1;
/// TXDMA_PQ_MAP: HI high (3), MG extra (0), BK low (1), BE low (1),
/// VI normal (2), VO normal (2).
pub const PQ_MAP: u16 = (3 << 14) | (1 << 10) | (1 << 8) | (2 << 6) | (2 << 4);

// ---------------------------------------------------------------------------
// Power sequences (rtw8821c.c, PCIe or every interface).

/// One step: offset, mask, value; or a poll (offset, mask, value), or a
/// delay of microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pwr {
    W(u16, u8, u8),
    Poll(u16, u8, u8),
}

use Pwr::{Poll, W};

const B0: u8 = 1;
const B1: u8 = 2;
const B2: u8 = 4;
const B3: u8 = 8;
const B4: u8 = 16;
const B5: u8 = 32;
const B6: u8 = 64;
const B7: u8 = 128;

pub static POWER_ON: [Pwr; 18] = [
    W(0x05, B3 | B4 | B7, 0),
    W(0x300, 0xff, 0),
    W(0x301, 0xff, 0),
    W(0x05, B4 | B3 | B2, 0),
    W(0x75, B0, B0),
    Poll(0x06, B1, B1),
    W(0x75, B0, 0),
    W(0x06, B0, B0),
    W(0x05, B7, 0),
    W(0x05, B4 | B3, 0),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x20, B3, B3),
    W(0x74, B5, B5),
    W(0x22, B1, 0),
    W(0x62, B7 | B6 | B5, B7 | B6 | B5),
    W(0x61, B7 | B6 | B5, 0),
    W(0x7C, B1, 0),
];

pub static POWER_OFF: [Pwr; 12] = [
    W(0x93, B3, 0),
    W(0x1F, 0xff, 0),
    W(0x49, B1, 0),
    W(0x06, B0, B0),
    W(0x02, B1, 0),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x20, B3, 0),
    W(0x67, B5, 0),
    W(0x05, B2, B2),
    W(0x81, B7 | B6, 0),
    W(0x90, B1, 0),
];

// ---------------------------------------------------------------------------
// Descriptors.

pub const TX_DESC: usize = 48;
pub const RX_DESC: usize = 24;

pub mod qsel {
    pub const BE: u8 = 0x00;
    pub const BEACON: u8 = 0x10;
    pub const HIGH: u8 = 0x11;
    pub const MGMT: u8 = 0x12;
    pub const H2C: u8 = 0x13;
}

pub mod rate {
    pub const CCK1M: u8 = 0x00;
    pub const OFDM6M: u8 = 0x04;
    pub const OFDM24M: u8 = 0x08;
    pub const RATEID_G: u8 = 7;
    pub const RATEID_B_20M: u8 = 8;
    pub const RATEID_BG: u8 = 6;
}

/// What goes into a transmit descriptor.
#[derive(Clone, Copy, Debug, Default)]
pub struct TxInfo {
    pub size: u16,
    pub offset: u8,
    pub qsel: u8,
    pub macid: u8,
    pub rate_id: u8,
    pub rate: u8,
    pub bmc: bool,
    pub fixed_rate: bool,
    pub hw_seq: bool,
}

impl TxInfo {
    /// A frame of `size` bytes sent at one fixed legacy rate on `ch`.
    pub fn frame(size: u16, qsel: u8, ch: u8, group: bool, data: bool) -> TxInfo {
        let (rate, rate_id) = if ch > 14 {
            (if data { rate::OFDM24M } else { rate::OFDM6M }, rate::RATEID_G)
        } else if data {
            (rate::OFDM24M, rate::RATEID_BG)
        } else {
            (rate::CCK1M, rate::RATEID_B_20M)
        };
        TxInfo { size, offset: TX_DESC as u8, qsel, macid: 0, rate_id, rate, bmc: group, fixed_rate: true, hw_seq: true }
    }
}

/// The 48-byte transmit descriptor (tx.c, rtw_tx_fill_tx_desc).
pub fn tx_desc(t: &TxInfo) -> [u8; TX_DESC] {
    let mut w = [0u32; 12];
    w[0] = t.size as u32 | (t.offset as u32) << 16 | (t.bmc as u32) << 24 | 1 << 26 | (t.hw_seq as u32) << 31;
    w[1] = (t.macid as u32 & 0x7f) | (t.qsel as u32 & 0x1f) << 8 | (t.rate_id as u32 & 0x1f) << 16;
    if t.qsel == qsel::HIGH {
        w[1] |= 1 << 29;
    }
    if t.fixed_rate {
        w[3] = 1 << 8 | 1 << 10;
    }
    w[4] = t.rate as u32 & 0x7f;
    if t.hw_seq {
        w[8] = 1 << 15;
    }
    let mut b = [0u8; TX_DESC];
    for (i, v) in w.iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// The 16-byte PCIe transmit buffer descriptor of a packet of `len` bytes
/// (descriptor included) at `dma`.
pub fn tx_buf_desc(len: usize, dma: u32, beacon: bool) -> [u8; 16] {
    let mut b = [0u8; 16];
    let mut psb = ((len - 1) / 128 + 1) as u16;
    if beacon {
        psb |= 1 << 15;
    }
    b[0..2].copy_from_slice(&(TX_DESC as u16).to_le_bytes());
    b[2..4].copy_from_slice(&psb.to_le_bytes());
    b[4..8].copy_from_slice(&dma.to_le_bytes());
    b[8..10].copy_from_slice(&((len - TX_DESC) as u16).to_le_bytes());
    b[12..16].copy_from_slice(&(dma + TX_DESC as u32).to_le_bytes());
    b
}

/// A received packet as the receive descriptor tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rx {
    pub len: usize,
    /// Where the 802.11 frame starts, from the descriptor.
    pub start: usize,
    pub crc_err: bool,
    pub icv_err: bool,
    pub c2h: bool,
    /// Where the PHY status is, if any.
    pub phy: Option<usize>,
    pub rate: u8,
}

pub fn rx_desc(b: &[u8]) -> Option<Rx> {
    if b.len() < RX_DESC {
        return None;
    }
    let w0 = le32(b, 0);
    let w2 = le32(b, 8);
    let w3 = le32(b, 12);
    let drv = ((w0 >> 16) & 0xf) as usize * 8;
    let shift = ((w0 >> 24) & 3) as usize;
    Some(Rx {
        len: (w0 & 0x3fff) as usize,
        start: RX_DESC + shift + drv,
        crc_err: w0 & (1 << 14) != 0,
        icv_err: w0 & (1 << 15) != 0,
        c2h: w2 & (1 << 28) != 0,
        phy: if w0 & (1 << 26) != 0 && drv > 0 { Some(RX_DESC + shift) } else { None },
        rate: (w3 & 0x7f) as u8,
    })
}

const LNA0: [i8; 8] = [22, 8, -6, -22, -31, -40, -46, -52];
const LNA1: [i8; 16] = [10, 6, 2, -2, -6, -10, -14, -17, -20, -24, -28, -31, -34, -37, -40, -44];

/// The received signal in dBm from the PHY status (rtw8821c.c, query_phy_status).
pub fn rx_rssi(phy: &[u8], rfe: u8) -> i8 {
    if phy.len() < 16 {
        return -100;
    }
    match phy[0] & 0xf {
        0 => {
            let w3 = le32(phy, 12);
            let vga = ((w3 >> 8) & 0x1f) as i32;
            let lna = ((((w3 >> 23) & 1) << 3) | ((w3 >> 13) & 7)) as usize;
            let gain = if rfe == 0 { LNA0.get(lna).copied().unwrap_or(-52) } else { LNA1[lna & 15] } as i32;
            (gain - 2 * vga).clamp(-100, 0) as i8
        }
        1 => (phy[1] as i32 - 110).clamp(-100, 0) as i8,
        _ => -100,
    }
}

// ---------------------------------------------------------------------------
// H2C.

pub const H2C_PKT: usize = 32;

/// A firmware offload packet (fw.h): category 1, command 0xff, `sub`,
/// `len` bytes of payload after the 8-byte header.
pub fn h2c_packet(sub: u8, payload: &[u8], seq: u16) -> [u8; H2C_PKT] {
    let mut p = [0u8; H2C_PKT];
    p[0] = 1;
    p[1] = 0xff;
    p[2] = sub;
    let total = (8 + payload.len()) as u16;
    p[4..6].copy_from_slice(&total.to_le_bytes());
    p[6..8].copy_from_slice(&seq.to_le_bytes());
    p[8..8 + payload.len()].copy_from_slice(payload);
    p
}

pub const H2C_GENERAL_INFO: u8 = 0x0D;
pub const H2C_IQK: u8 = 0x0E;
pub const H2C_PHYDM_INFO: u8 = 0x11;

/// General info: the firmware's TX buffer, in pages from the boundary.
pub fn general_info() -> [u8; 4] {
    [0, 0, (FW_TXBUF_PAGE - BOUNDARY) as u8, 0]
}

/// PHY info: RFE type, platform 4, cut, path A in and out.
pub fn phydm_info(rfe: u8, cut: u8) -> [u8; 8] {
    [rfe, 4, cut, 1 | 1 << 4, 0, 0, 0, 0]
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn fifo_layout() {
        assert_eq!(RSVD_PAGES, 52);
        assert_eq!(BOUNDARY, 460);
        assert_eq!(H2CQ_PAGE, 500);
        assert_eq!(FW_TXBUF_PAGE, 508);
        assert_eq!(PUB_PAGES, 397);
        assert_eq!(general_info()[2], 48);
        assert_eq!(PQ_MAP, 0xc5a0);
    }

    #[test]
    fn tables_walk() {
        // rfe 0: no AGC type 2, radio writes all below 0x100.
        let ops = tables(Cond::new(0, 0, 0));
        assert!(ops.len() > 3000, "{}", ops.len());
        assert!(ops.iter().all(|o| !matches!(o, Op::W32(a, _) if *a < 0x800)));
        let rf = ops.iter().filter(|o| matches!(o, Op::Rf(..))).count();
        assert!(rf > 500, "{rf}");
        // Every RF address in the table fits a byte, or is the long delay.
        for &[a, _] in table8821c::RF_A.as_chunks::<2>().0 {
            if a & 0xc000_0000 == 0 {
                assert!(a < 0x100 || a == 0xffe, "{a:#x}");
            }
        }
        // rfe 2 brings the BTG AGC table.
        let ops2 = tables(Cond::new(0, 0, 2));
        assert!(ops2.len() > ops.len());
    }

    #[test]
    fn walk_branches() {
        let t = [
            0x8000_0001,
            0, // IF rfe 1
            0x4000_0000,
            0,
            0x100,
            1,
            0x9000_0002,
            0, // ELIF rfe 2
            0x4000_0000,
            0,
            0x100,
            2,
            0xa000_0000,
            0, // ELSE
            0x100,
            3,
            0xb000_0000,
            0, // ENDIF
            0x200,
            9,
        ];
        for (rfe, want) in [(1, 1), (2, 2), (5, 3)] {
            let mut got = std::vec::Vec::new();
            walk(&t, Cond::new(0, 0, rfe), |a, d| got.push((a, d)));
            assert_eq!(got, [(0x100, want), (0x200, 9)], "rfe {rfe}");
        }
    }

    #[test]
    fn efuse_map() {
        // One 1-byte header: block 0x1a (0xd0 / 8), words 0..2 written.
        let mut phy = std::vec![0xffu8; 512];
        // Block 0xd0/8 = 26 needs the 2-byte header.
        phy[0] = ((26 & 7) << 5) as u8 | 0x0f;
        phy[1] = (((26 >> 3) << 4) as u8) | 0b1000;
        phy[2..8].copy_from_slice(&[0x00, 0xe0, 0x4c, 0x88, 0x21, 0xc0]);
        // Block 0x19 (0xc8): rfe at 0xca = word 1.
        phy[8] = ((25 & 7) << 5) as u8 | 0x0f;
        phy[9] = (((25 >> 3) << 4) as u8) | 0b1101;
        phy[10] = 0x22; // 0xca: rfe 2, package bit 5 set
        phy[11] = 0;
        // Block 1 (0x08..0x0f) and 2 (0x10): 1-byte header.
        phy[12] = (2 << 4) | 0b1110;
        phy[13] = 0x2d;
        phy[14] = 0x2e;
        let log = efuse_logical(&phy).unwrap();
        let e = efuse_parse(&log).unwrap();
        assert_eq!(e.mac, [0x00, 0xe0, 0x4c, 0x88, 0x21, 0xc0]);
        assert_eq!(e.rfe, 2);
        assert_eq!(e.pkg, 1);
        assert!(e.rfe_btg);
        assert!(mac_valid(&e.mac));
        assert_eq!(log[0x10], 0x2d);
        // rfe 2 takes 2.4 GHz from path B, still unwritten.
        assert_eq!(e.power.cck[0], 0xff);
    }

    #[test]
    fn power() {
        let mut bw40_5g = [0; 14];
        bw40_5g[0] = 50;
        let p = TxPower {
            cck: [30, 31, 32, 33, 34, 35],
            bw40_2g: [40, 41, 42, 43, 44],
            ofdm_diff_2g: 2,
            bw20_diff_2g: -1,
            bw40_5g,
            ofdm_diff_5g: -2,
            ..Default::default()
        };
        let i = power_indexes(&p, 1);
        assert_eq!(&i[..4], &[30; 4]);
        assert_eq!(i[4], 42);
        assert_eq!(i[12], 39);
        let i = power_indexes(&p, 14);
        assert_eq!(i[0], 35);
        assert_eq!(i[4], 46);
        let i = power_indexes(&p, 36);
        assert_eq!(i[0], 0);
        assert_eq!(i[4], 48);
        assert_eq!(nibble(0xf), -1);
        assert_eq!(nibble(0x7), 7);
        assert_eq!(swing(0), 0x200);
        assert_eq!(swing(4), 0x16a);
        assert_eq!(swing(12), 0x200);
    }

    #[test]
    fn firmware_file() {
        let Ok(b) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../rootfs/system/firmware/rtw88/rtw8821c_fw.bin")) else {
            return;
        };
        let f = fw_parse(&b).unwrap();
        assert_eq!(f.count, 3);
        assert_eq!(f.sections[0], (64, 0x7ce8 + 8, 0x0020_0000));
        assert_eq!(f.sections[1].2, 0x0003_0000);
        assert_eq!(f.sections[2].2, 0x0010_0000);
        assert_eq!(f.version, 24);
        assert!(fw_parse(&b[..b.len() - 1]).is_err());
    }

    #[test]
    fn descriptors() {
        let t = TxInfo::frame(100, qsel::MGMT, 6, true, false);
        let d = tx_desc(&t);
        assert_eq!(le32(&d, 0), 100 | 48 << 16 | 1 << 24 | 1 << 26 | 1 << 31);
        assert_eq!(le32(&d, 4), 0x12 << 8 | 8 << 16);
        assert_eq!(le32(&d, 12), 0x500);
        assert_eq!(le32(&d, 32), 1 << 15);
        let b = tx_buf_desc(148, 0x1000, false);
        assert_eq!(&b[..8], &[48, 0, 2, 0, 0, 0x10, 0, 0]);
        assert_eq!(&b[8..16], &[100, 0, 0, 0, 0x30, 0x10, 0, 0]);
        assert_eq!(tx_buf_desc(129, 0, true)[3], 0x80);

        let mut r = [0u8; 64];
        let w0: u32 = 30 | 1 << 26 | 4 << 16 | 1 << 24;
        r[..4].copy_from_slice(&w0.to_le_bytes());
        let x = rx_desc(&r).unwrap();
        assert_eq!(x.len, 30);
        assert_eq!(x.start, 24 + 1 + 32);
        assert_eq!(x.phy, Some(25));
        let mut phy = [0u8; 16];
        phy[0] = 1;
        phy[1] = 60;
        assert_eq!(rx_rssi(&phy, 0), -50);
        phy[0] = 0;
        let w3: u32 = 10 << 8 | 1 << 13; // vga 10, lna 1
        phy[12..16].copy_from_slice(&w3.to_le_bytes());
        assert_eq!(rx_rssi(&phy, 0), 8 - 20);
        assert_eq!(rx_rssi(&phy, 1), 6 - 20);
    }

    #[test]
    fn h2c() {
        let p = h2c_packet(H2C_PHYDM_INFO, &phydm_info(2, 3), 7);
        assert_eq!(&p[..8], &[1, 0xff, 0x11, 0, 16, 0, 7, 0]);
        assert_eq!(&p[8..12], &[2, 4, 3, 0x11]);
        let g = h2c_packet(H2C_GENERAL_INFO, &general_info(), 0);
        assert_eq!(&g[4..6], &[12, 0]);
        assert_eq!(g[10], 48);
        assert_eq!(Chip::from_pci(0x10ec, 0xc821), Some(Chip::Rtl8821c));
        assert_eq!(Chip::from_pci(0x10ec, 0x8852), None);
    }

    #[test]
    fn power_sequences() {
        assert!(POWER_ON.iter().any(|p| matches!(p, Pwr::Poll(0x05, 1, 0))));
        assert_eq!(POWER_OFF.len(), 12);
    }
}
