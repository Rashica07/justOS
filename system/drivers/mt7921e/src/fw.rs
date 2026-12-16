//! What the MediaTek MT7921/MT7922 driver needs that does not touch the
//! card: the register map of BAR 0, the two firmware files (the ROM patch
//! and the RAM code) taken apart, the descriptors of the DMA rings, the
//! messages to the card's MCU and the frames it hands back.
//!
//! The layouts come from the Linux mt76 driver (mt7921/, mt792x_*.c,
//! mt76_connac*.c, mt76_connac2_mac.h), Copyright (C) 2016-2024 MediaTek
//! Inc., Felix Fietkau, Lorenzo Bianconi, Sean Wang and others, licensed
//! ISC; written again in Rust, no code copied.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

// ---------------------------------------------------------------------
// Registers

/// The window through which the rest of the chip's address space is seen
/// (the "L1 remap"): the high half of the address goes to `L1_REMAP`, the
/// low half is the offset in the window at `L1_WINDOW`.
pub const L1_REMAP: u32 = 0xfe24c;
pub const L1_WINDOW: u32 = 0x40000;

/// Where a chip address is in BAR 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    /// At this offset of the BAR.
    Bar(u32),
    /// Through the L1 window: base (the high 16 bits), then the offset in
    /// the window.
    Window(u16, u16),
}

/// The fixed part of the map: chip address, BAR offset, size.
static FIXED_MAP: [(u32, u32, u32); 44] = [
    (0x820d0000, 0x30000, 0x10000),
    (0x820ed000, 0x24800, 0x800),
    (0x820e4000, 0x21000, 0x400),
    (0x820e7000, 0x21e00, 0x200),
    (0x820eb000, 0x24200, 0x400),
    (0x820e2000, 0x20800, 0x400),
    (0x820e3000, 0x20c00, 0x400),
    (0x820e5000, 0x21400, 0x800),
    (0x00400000, 0x80000, 0x10000),
    (0x00410000, 0x90000, 0x10000),
    (0x40000000, 0x70000, 0x10000),
    (0x54000000, 0x02000, 0x1000),
    (0x55000000, 0x03000, 0x1000),
    (0x58000000, 0x06000, 0x1000),
    (0x59000000, 0x07000, 0x1000),
    (0x7c000000, 0xf0000, 0x10000),
    (0x7c020000, 0xd0000, 0x10000),
    (0x7c060000, 0xe0000, 0x10000),
    (0x80020000, 0xb0000, 0x10000),
    (0x81020000, 0xc0000, 0x10000),
    (0x820c0000, 0x08000, 0x4000),
    (0x820c8000, 0x0c000, 0x2000),
    (0x820cc000, 0x0e000, 0x1000),
    (0x820cd000, 0x0f000, 0x1000),
    (0x74030000, 0x10000, 0x10000),
    (0x820ce000, 0x21c00, 0x200),
    (0x820cf000, 0x22000, 0x1000),
    (0x820e0000, 0x20000, 0x400),
    (0x820e1000, 0x20400, 0x200),
    (0x820e9000, 0x23400, 0x200),
    (0x820ea000, 0x24000, 0x200),
    (0x820ec000, 0x24600, 0x200),
    (0x820f0000, 0xa0000, 0x400),
    (0x820f1000, 0xa0600, 0x200),
    (0x820f2000, 0xa0800, 0x400),
    (0x820f3000, 0xa0c00, 0x400),
    (0x820f4000, 0xa1000, 0x400),
    (0x820f5000, 0xa1400, 0x800),
    (0x820f7000, 0xa1e00, 0x200),
    (0x820f9000, 0xa3400, 0x200),
    (0x820fa000, 0xa4000, 0x200),
    (0x820fb000, 0xa4200, 0x400),
    (0x820fc000, 0xa4600, 0x200),
    (0x820fd000, 0xa4800, 0x800),
];

/// Where `addr` is: the BAR's own registers (below 1 MiB), the fixed
/// map, or the L1 window for the ranges it serves. `None` for the rest
/// (the driver uses none of it).
pub fn locate(addr: u32) -> Option<Where> {
    if addr < 0x100000 {
        return Some(Where::Bar(addr));
    }
    for &(phys, maps, size) in FIXED_MAP.iter() {
        if addr >= phys && addr - phys <= size {
            return Some(Where::Bar(maps + (addr - phys)));
        }
    }
    let l1 = (0x18000000..0x18c00000).contains(&addr)
        || (0x70000000..0x78000000).contains(&addr)
        || (0x7c000000..0x7c400000).contains(&addr);
    if l1 {
        return Some(Where::Window((addr >> 16) as u16, addr as u16));
    }
    None
}

/// Registers, by chip address (see [`locate`]).
pub mod reg {
    pub const WFDMA0: u32 = 0xd4000;
    pub const HOST_INT_STA: u32 = WFDMA0 + 0x200;
    pub const HOST_INT_ENA: u32 = WFDMA0 + 0x204;
    pub const GLO_CFG: u32 = WFDMA0 + 0x208;
    pub const RST_DTX_PTR: u32 = WFDMA0 + 0x20c;
    pub const GLO_CFG_EXT0: u32 = WFDMA0 + 0x2b0;
    pub const PRI_DLY_INT_CFG0: u32 = WFDMA0 + 0x2f0;
    pub const RST: u32 = WFDMA0 + 0x100;
    pub const MCU_CMD: u32 = WFDMA0 + 0x1f0;
    pub const MCU2HOST_SW_INT_ENA: u32 = WFDMA0 + 0x1f4;
    pub const TX_RING_BASE: u32 = WFDMA0 + 0x300;
    pub const RX_EVENT_RING: u32 = WFDMA0 + 0x500;
    pub const RX_DATA_RING: u32 = WFDMA0 + 0x520;
    pub const RX_WA_RING: u32 = WFDMA0 + 0x540;
    pub const RX_PREFETCH: u32 = WFDMA0 + 0x680;
    pub const TX_PREFETCH: u32 = WFDMA0 + 0x600;
    pub const PCIE_MAC_INT_ENABLE: u32 = 0x10188;
    pub const PCIE_MAC_PM: u32 = 0x10194;
    pub const WFDMA_DUMMY_CR: u32 = 0x54000120;
    pub const DMASHDL_SW_CONTROL: u32 = 0x7c026004;
    pub const CONN_ON_LPCTL: u32 = 0x7c060010;
    pub const CONN_ON_MISC: u32 = 0x7c0600f0;
    pub const TOP_LPCR_HOST_BAND0: u32 = 0x70010010;
    pub const HW_BOUND: u32 = 0x70010020;
    pub const HW_CHIPID: u32 = 0x70010200;
    pub const HW_REV: u32 = 0x70010204;
    pub const WFSYS_RST_7921: u32 = 0x18000140;
    pub const WFSYS_RST_7922: u32 = 0x7c000140;
    pub const SWDEF_MODE: u32 = 0x41f23c;
    pub const MDP_DCR0: u32 = 0x820cd000;
    pub const MDP_DCR1: u32 = 0x820cd004;
    pub const WTBL_UPDATE: u32 = 0x820d4230;
    pub const DMA_DCR0: u32 = 0x820e7000;
    pub const WTBLOFF_RSCR: u32 = 0x820e9008;

    // GLO_CFG
    pub const TX_DMA_EN: u32 = 1 << 0;
    pub const TX_DMA_BUSY: u32 = 1 << 1;
    pub const RX_DMA_EN: u32 = 1 << 2;
    pub const RX_DMA_BUSY: u32 = 1 << 3;
    pub const TX_WB_DDONE: u32 = 1 << 6;
    pub const FIFO_LITTLE_ENDIAN: u32 = 1 << 12;
    pub const CSR_DISP_BASE_PTR_CHAIN_EN: u32 = 1 << 15;
    pub const OMIT_RX_INFO_PFET2: u32 = 1 << 21;
    pub const OMIT_RX_INFO: u32 = 1 << 27;
    pub const OMIT_TX_INFO: u32 = 1 << 28;
    pub const CLK_GAT_DIS: u32 = 1 << 30;
    pub const DMA_SIZE_3: u32 = 3 << 4;
    pub const FIFO_DIS_CHECK: u32 = 1 << 11;
    pub const RX_WB_DDONE: u32 = 1 << 13;

    // Interrupts (HOST_INT_STA / HOST_INT_ENA).
    pub const INT_RX_DONE_WM: u32 = 1 << 0;
    pub const INT_RX_DONE_DATA: u32 = 1 << 2;
    pub const INT_TX_DONE_BAND0: u32 = 1 << 4;
    pub const INT_RX_DONE_WM2: u32 = 1 << 22;
    pub const INT_TX_DONE_FWDL: u32 = 1 << 26;
    pub const INT_TX_DONE_MCU_WM: u32 = 1 << 27;
    pub const INT_MCU_CMD: u32 = 1 << 29;
    pub const INT_ALL: u32 =
        INT_RX_DONE_WM | INT_RX_DONE_DATA | INT_TX_DONE_BAND0 | INT_RX_DONE_WM2 | INT_TX_DONE_FWDL | INT_TX_DONE_MCU_WM | INT_MCU_CMD;
}

// ---------------------------------------------------------------------
// Chips and firmware files

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    Mt7921,
    Mt7922,
    Mt7920,
}

impl Chip {
    /// From the chip id register (and, for the MT7921, the strapping that
    /// tells the MT7920 apart).
    pub fn from_id(id: u32, bound: u32) -> Option<Chip> {
        match id & 0xffff {
            0x7961 if bound & (1 << 7) != 0 => Some(Chip::Mt7920),
            0x7961 => Some(Chip::Mt7921),
            0x7922 => Some(Chip::Mt7922),
            0x7920 => Some(Chip::Mt7920),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Chip::Mt7921 => "MT7921",
            Chip::Mt7922 => "MT7922",
            Chip::Mt7920 => "MT7920",
        }
    }

    /// The ROM patch and the RAM code, under `system/firmware`.
    pub fn firmware(self) -> (&'static str, &'static str) {
        match self {
            Chip::Mt7921 => ("mediatek/WIFI_MT7961_patch_mcu_1_2_hdr.bin", "mediatek/WIFI_RAM_CODE_MT7961_1.bin"),
            Chip::Mt7922 => ("mediatek/WIFI_MT7922_patch_mcu_1_1_hdr.bin", "mediatek/WIFI_RAM_CODE_MT7922_1.bin"),
            Chip::Mt7920 => ("mediatek/WIFI_MT7961_patch_mcu_1a_2_hdr.bin", "mediatek/WIFI_RAM_CODE_MT7961_1a.bin"),
        }
    }

    pub fn wfsys_reset(self) -> u32 {
        if self == Chip::Mt7922 { reg::WFSYS_RST_7922 } else { reg::WFSYS_RST_7921 }
    }
}

// Download modes.
pub const DL_ENCRYPT: u32 = 1 << 0;
pub const DL_RESET_IV: u32 = 1 << 3;
pub const DL_ENCRY_MODE_SEL: u32 = 1 << 6;
pub const DL_NEED_RSP: u32 = 1 << 31;

/// One piece of a firmware file to copy to the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Where it goes in the card.
    pub addr: u32,
    /// Where it is in the file, and its length.
    pub offset: usize,
    pub len: usize,
    pub mode: u32,
}

fn be32(d: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn le32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn le16(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}

fn text(d: &[u8]) -> String {
    d.iter().take_while(|&&b| b != 0).map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '?' }).collect()
}

/// The ROM patch: a 96-byte header, then 64-byte section records.
#[derive(Debug)]
pub struct Patch {
    pub build: String,
    pub sections: Vec<Piece>,
}

pub fn parse_patch(d: &[u8]) -> Result<Patch, &'static str> {
    if d.len() < 96 {
        return Err("patch shorter than its header");
    }
    let n = be32(d, 44) as usize;
    if n == 0 || n > 16 || 96 + n * 64 > d.len() {
        return Err("patch: bad region count");
    }
    let mut sections = Vec::new();
    for i in 0..n {
        let s = 96 + i * 64;
        if be32(d, s) & 0xffff != 2 {
            return Err("patch: section of unknown type");
        }
        let offset = be32(d, s + 4) as usize;
        let addr = be32(d, s + 12);
        let len = be32(d, s + 16) as usize;
        let key = be32(d, s + 20);
        if offset.checked_add(len).is_none_or(|e| e > d.len()) {
            return Err("patch: section beyond the end of the file");
        }
        let mut mode = DL_NEED_RSP;
        if key != 0xffff_ffff {
            match key >> 24 {
                1 => mode |= DL_ENCRYPT | ((key & 0xff) << 1 & 6) | DL_RESET_IV,
                2 => mode |= DL_ENCRYPT | DL_ENCRY_MODE_SEL | DL_RESET_IV,
                _ => {}
            }
        }
        sections.push(Piece { addr, offset, len, mode });
    }
    Ok(Patch { build: text(&d[..16]), sections })
}

/// The RAM code: the regions' data from the start of the file, then 40-byte
/// region records, then a 36-byte trailer.
#[derive(Debug)]
pub struct Ram {
    pub version: String,
    pub build: String,
    pub regions: Vec<Piece>,
    /// The address the firmware starts at, if one region says so.
    pub start: Option<u32>,
}

const FEATURE_ENCRYPT: u8 = 1 << 0;
const FEATURE_KEY_IDX: u8 = 3 << 1;
const FEATURE_ENCRY_MODE: u8 = 1 << 4;
const FEATURE_OVERRIDE_ADDR: u8 = 1 << 5;
const FEATURE_NON_DL: u8 = 1 << 6;

pub fn parse_ram(d: &[u8]) -> Result<Ram, &'static str> {
    if d.len() < 36 {
        return Err("RAM code shorter than its trailer");
    }
    let t = d.len() - 36;
    let n = d[t + 2] as usize;
    if n == 0 || t < n * 40 {
        return Err("RAM code: bad region count");
    }
    let first = t - n * 40;
    let mut regions = Vec::new();
    let mut start = None;
    let mut offset = 0usize;
    for i in 0..n {
        let r = first + i * 40;
        let addr = le32(d, r + 16);
        let len = le32(d, r + 20) as usize;
        let fs = d[r + 24];
        if fs & FEATURE_NON_DL == 0 {
            if offset + len > first {
                return Err("RAM code: region beyond its data");
            }
            if fs & FEATURE_OVERRIDE_ADDR != 0 {
                start = Some(addr);
            }
            let mut mode = DL_NEED_RSP | ((((fs & FEATURE_KEY_IDX) >> 1) as u32) << 1);
            if fs & FEATURE_ENCRYPT != 0 {
                mode |= DL_ENCRYPT | DL_RESET_IV;
            }
            if fs & FEATURE_ENCRY_MODE != 0 {
                mode |= DL_ENCRY_MODE_SEL;
            }
            regions.push(Piece { addr, offset, len, mode });
        }
        offset += len;
    }
    Ok(Ram { version: text(&d[t + 7..t + 17]), build: text(&d[t + 17..t + 32]), regions, start })
}

// ---------------------------------------------------------------------
// DMA descriptors

/// The control word of a ring descriptor.
pub const DESC_LEN0_SHIFT: u32 = 16;
pub const DESC_LEN0_MASK: u32 = 0x3fff;
pub const DESC_LAST_SEC0: u32 = 1 << 30;
pub const DESC_DONE: u32 = 1 << 31;

// ---------------------------------------------------------------------
// MCU messages

/// How a command is addressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    /// A plain command (the firmware download ones).
    Plain(u8),
    /// A "CE" command; `true` for a query.
    Ce(u8, bool),
    /// An extended command (id 0xed, the real id in ext_cid).
    Ext(u8),
    /// A "unified" command (its own, smaller header).
    Uni(u16),
}

pub mod cmd {
    use super::Cmd;
    pub const TARGET_ADDRESS_LEN_REQ: Cmd = Cmd::Plain(0x01);
    pub const FW_START_REQ: Cmd = Cmd::Plain(0x02);
    pub const PATCH_START_REQ: Cmd = Cmd::Plain(0x05);
    pub const PATCH_FINISH_REQ: Cmd = Cmd::Plain(0x07);
    pub const PATCH_SEM_CONTROL: Cmd = Cmd::Plain(0x10);
    pub const FW_SCATTER: Cmd = Cmd::Plain(0xee);
    pub const SET_RX_FILTER: Cmd = Cmd::Ce(0x0a, false);
    pub const SET_CHAN_DOMAIN: Cmd = Cmd::Ce(0x0f, false);
    pub const GET_NIC_CAPAB: Cmd = Cmd::Ce(0x8a, false);
    pub const RADIO_ON_OFF_CTRL: Cmd = Cmd::Ext(0x05);
    pub const CHANNEL_SWITCH: Cmd = Cmd::Ext(0x08);
    pub const EFUSE_BUFFER_MODE: Cmd = Cmd::Ext(0x21);
    pub const MAC_INIT_CTRL: Cmd = Cmd::Ext(0x46);
    pub const SET_RX_PATH: Cmd = Cmd::Ext(0x4e);
    pub const DEV_INFO_UPDATE: Cmd = Cmd::Uni(1);
    pub const BSS_INFO_UPDATE: Cmd = Cmd::Uni(2);
    pub const STA_REC_UPDATE: Cmd = Cmd::Uni(3);
}

/// The MCU's packet id.
const MCU_PKT_ID: u8 = 0xa0;

/// A message to the MCU: the header for `c`, then `payload`. The firmware
/// download chunks (`FW_SCATTER`) go without one.
pub fn mcu_message(c: Cmd, seq: u8, payload: &[u8]) -> Vec<u8> {
    if c == cmd::FW_SCATTER {
        return payload.to_vec();
    }
    let hdr = if matches!(c, Cmd::Uni(_)) { 48 } else { 64 };
    let total = hdr + payload.len();
    let mut m = alloc::vec![0u8; total];
    // TXD0: length, packet format "command", queue "MCU port RX Q0".
    let txd0 = total as u32 | (2 << 23) | (0x20 << 25);
    // TXD1: long format, header format "command".
    let txd1 = (1u32 << 31) | (1 << 16);
    m[0..4].copy_from_slice(&txd0.to_le_bytes());
    m[4..8].copy_from_slice(&txd1.to_le_bytes());
    m[32..34].copy_from_slice(&((total - 32) as u16).to_le_bytes());
    match c {
        Cmd::Uni(id) => {
            m[34..36].copy_from_slice(&id.to_le_bytes());
            m[37] = MCU_PKT_ID;
            m[39] = seq;
            // s2d_index 0 (host to N9), option: ack, unified, set.
            m[43] = 7;
        }
        _ => {
            // pq_id: port MCU, queue RX Q0.
            m[34..36].copy_from_slice(&0x8000u16.to_le_bytes());
            let (id, ext, set_query) = match c {
                Cmd::Plain(id) => (id, 0, 3),
                Cmd::Ce(id, query) => (id, 0, if query { 0 } else { 1 }),
                Cmd::Ext(ext) => (0xed, ext, 1),
                Cmd::Uni(_) => unreachable!(),
            };
            m[36] = id;
            m[37] = MCU_PKT_ID;
            m[38] = set_query;
            m[39] = seq;
            m[41] = ext;
            m[43] = (ext != 0) as u8;
        }
    }
    m[hdr..].copy_from_slice(payload);
    m
}

/// What a received packet is (bits 31:27 of its first word).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packet {
    /// A received frame.
    Frame,
    /// Sent frames the card is done with.
    TxFree,
    /// A message from the MCU.
    Event,
    Other(u8),
}

pub fn packet_kind(d: &[u8]) -> Packet {
    if d.len() < 4 {
        return Packet::Other(0xff);
    }
    let w = le32(d, 0);
    match (w >> 27) as u8 {
        2 | 8 => Packet::Frame,
        6 => Packet::TxFree,
        7 if (w >> 16) & 0xf == 1 => Packet::Frame,
        7 => Packet::Event,
        k => Packet::Other(k),
    }
}

/// An MCU event's header fields (36 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub eid: u8,
    pub seq: u8,
    pub ext_eid: u8,
}

pub const EVENT_HDR: usize = 36;

pub fn event(d: &[u8]) -> Option<Event> {
    if d.len() < EVENT_HDR {
        return None;
    }
    Some(Event { eid: d[28], seq: d[29], ext_eid: d[32] })
}

/// How a response to `c` (already matched on its sequence number) says
/// how the command went: `Ok(())`, `Err(status)`, or `None` if it is
/// another command's (unified commands carry their id back).
pub fn response_status(c: Cmd, d: &[u8]) -> Option<Result<(), u32>> {
    match c {
        cmd::PATCH_FINISH_REQ => Some(match d.get(32) {
            Some(0) => Ok(()),
            Some(&s) => Err(s as u32),
            None => Err(u32::MAX),
        }),
        Cmd::Uni(id) => {
            if d.len() < EVENT_HDR + 8 {
                return Some(Err(u32::MAX));
            }
            if d[EVENT_HDR] as u16 != id {
                return None;
            }
            let s = le32(d, EVENT_HDR + 4);
            Some(if s == 0 { Ok(()) } else { Err(s) })
        }
        _ => Some(Ok(())),
    }
}

/// The byte PATCH_SEM_CONTROL answers with.
pub fn sem_status(d: &[u8]) -> u8 {
    d.get(32).copied().unwrap_or(0xff)
}

pub const SEM_GET: u32 = 1;
pub const SEM_RELEASE: u32 = 0;
pub const SEM_ALREADY: u8 = 1;
pub const SEM_TAKEN: u8 = 2;
pub const SEM_RELEASED: u8 = 3;

/// The command that announces a download to `addr`.
pub fn download_cmd(addr: u32) -> Cmd {
    if matches!(addr, 0x200000 | 0x900000 | 0xe0002800) { cmd::PATCH_START_REQ } else { cmd::TARGET_ADDRESS_LEN_REQ }
}

/// Little helper to build payloads.
#[derive(Default)]
pub struct Buf(pub Vec<u8>);

impl Buf {
    pub fn u8(mut self, v: u8) -> Buf {
        self.0.push(v);
        self
    }
    pub fn u16(mut self, v: u16) -> Buf {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u32(mut self, v: u32) -> Buf {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn bytes(mut self, v: &[u8]) -> Buf {
        self.0.extend_from_slice(v);
        self
    }
    pub fn zero(mut self, n: usize) -> Buf {
        self.0.resize(self.0.len() + n, 0);
        self
    }
}

pub fn u32s(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The first channel numbers of 5 GHz.
pub fn band(ch: u8) -> u8 {
    if ch > 14 { 1 } else { 0 }
}

/// CHANNEL_SWITCH and SET_RX_PATH: 20 MHz on `ch`, two antennas.
pub fn chan_info(ch: u8, rx_path: bool) -> Vec<u8> {
    let antennas = 3u8;
    Buf::default()
        .u8(ch) // control channel
        .u8(ch) // centre channel
        .u8(0) // 20 MHz
        .u8(antennas.count_ones() as u8)
        .u8(if rx_path { antennas } else { antennas.count_ones() as u8 })
        .u8(0) // switch reason: normal
        .u8(0) // band index
        .u8(0) // centre channel 2
        .u16(0) // CAC case
        .u8(band(ch))
        .u8(0)
        .u32(0) // out-of-band frequency
        .u8(0) // TX power drop
        .u8(0)
        .u8(0)
        .zero(57)
        .0
}

/// SET_RX_FILTER: frames of other networks too (the station scans by
/// listening), none with a bad checksum.
pub fn rx_filter() -> Vec<u8> {
    const ENABLE: u32 = 1 << 31;
    const OTHER_BSS: u32 = 1 << 6;
    Buf::default().zero(4).u8(1).zero(3).u32(ENABLE | OTHER_BSS).u32(0).u8(0).zero(51).0
}

/// SET_CHAN_DOMAIN: the channels the radio may use (world domain "00").
pub fn chan_domain(channels: &[u8]) -> Vec<u8> {
    let n2 = channels.iter().filter(|&&c| c <= 14).count() as u8;
    let n5 = channels.len() as u8 - n2;
    let mut b = Buf::default().bytes(b"00\0\0").u8(0).u8(3).u8(3).u8(0).u8(n2).u8(n5).u8(0).u8(0);
    for &c in channels {
        b = b.u16(c as u16).u16(0).u32(0);
    }
    b.0
}

/// The MAC address out of GET_NIC_CAPAB's answer (the whole event).
pub fn nic_mac(d: &[u8]) -> Option<[u8; 6]> {
    if d.len() < EVENT_HDR + 4 {
        return None;
    }
    let n = le16(d, EVENT_HDR);
    let mut o = EVENT_HDR + 4;
    for _ in 0..n {
        if o + 8 > d.len() {
            return None;
        }
        let kind = le32(d, o);
        let len = le32(d, o + 4) as usize;
        o += 8;
        if o + len > d.len() {
            return None;
        }
        if kind == 7 && len >= 6 {
            let mut m = [0u8; 6];
            m.copy_from_slice(&d[o..o + 6]);
            return Some(m);
        }
        o += len;
    }
    None
}

// Indexes of the hardware's station table.
/// The access point.
pub const WCID_PEER: u16 = 1;
/// Our own interface's entry (broadcast and frames before there is a peer).
pub const WCID_VIF: u16 = 19;

/// DEV_INFO_UPDATE: our interface (own MAC 0) with address `mac`.
pub fn dev_info(mac: &[u8; 6], active: bool) -> Vec<u8> {
    Buf::default().u8(0).u8(0).u16(0).u16(0).u16(12).u8(active as u8).u8(0).bytes(mac).0
}

const CONNECTION_INFRA_STA: u32 = 0x10001;
const CONNECTION_INFRA_AP: u32 = 0x10002;

/// BSS_INFO_UPDATE, basic and QoS: the network we are a station of.
/// `connected` false while authenticating and once left.
pub fn bss_basic(bssid: &[u8; 6], ch: u8, connected: bool) -> Vec<u8> {
    // PHY modes: 802.11b/g/n or a/n; basic PHY: DSSS+ERP or OFDM.
    let (phymode, basic_phy) = if band(ch) == 0 { (0x0e, 0x03) } else { (0x11, 0x08) };
    Buf::default()
        .u8(0)
        .zero(3)
        .u16(0) // tag: basic
        .u16(32)
        .u8(1) // active
        .u8(0) // own MAC index
        .u8(0) // hardware BSS index
        .u8(0) // band index
        .u32(CONNECTION_INFRA_STA)
        .u8(!connected as u8)
        .u8(0) // WMM index
        .bytes(bssid)
        .u16(WCID_VIF)
        .u16(100) // beacon interval
        .u8(1) // DTIM period
        .u8(phymode)
        .u16(WCID_VIF)
        .u16(basic_phy)
        .u8(0)
        .u8(0)
        .u16(15) // tag: QBSS
        .u16(8)
        .u8(1)
        .zero(3)
        .0
}

/// BSS_INFO_UPDATE, RLM: the channel of the network.
pub fn bss_rlm(ch: u8) -> Vec<u8> {
    Buf::default().u8(0).zero(3).u16(2).u16(16).u8(ch).u8(ch).u8(0).u8(0).u8(2).u8(3).u8(1).u8(0).u8(0).u8(band(ch)).zero(2).0
}

/// The station's state, as STA_REC_STATE says it.
pub const STA_NONE: u8 = 0;
pub const STA_ASSOC: u8 = 2;

/// STA_REC_UPDATE. `peer` is the access point's address for its entry
/// (WCID_PEER); `None` for our own entry (WCID_VIF), whose peer is the
/// network's address `bssid`. `enable` false takes the entry down.
pub fn sta_rec(peer: Option<&[u8; 6]>, bssid: &[u8; 6], ch: u8, aid: u16, enable: bool, state: u8, newly: bool) -> Vec<u8> {
    let wcid = if peer.is_some() { WCID_PEER } else { WCID_VIF };
    let mut tlvs: Vec<u8> = Vec::new();
    let mut n = 0u16;
    if let Some(addr) = peer {
        let conn_state = if enable { 2 } else { 0 };
        let mut extra = 1u16;
        if newly && enable {
            extra |= 2;
        }
        tlvs.extend(Buf::default().u16(0).u16(20).u32(CONNECTION_INFRA_AP).u8(conn_state).u8(1).u16(aid).bytes(addr).u16(extra).0);
        n += 1;
        if enable {
            let (basic_rate, phy_type, legacy) =
                if band(ch) == 0 { (0x000f, 0x03u8, (0xffu16 << 6) | 0xf) } else { (0x0015, 0x08, 0xff << 6) };
            // STA_REC_PHY
            tlvs.extend(Buf::default().u16(0x15).u16(12).u16(basic_rate).u8(phy_type).u8(0).u8(0).u8(0).u8(0).u8(0).0);
            // STA_REC_RA
            tlvs.extend(Buf::default().u16(1).u16(16).u16(legacy).zero(10).0);
            // STA_REC_STATE
            tlvs.extend(Buf::default().u16(7).u16(12).u32(0).u8(state).u8(0).u8(0).u8(0).0);
            n += 3;
        }
    }
    // STA_REC_WTBL with its own header and, when enabled, the nested
    // generic, RX and header translation entries.
    let mut nested: Vec<u8> = Vec::new();
    let mut wn = 0u16;
    if enable {
        let (addr, muar) = match peer {
            Some(a) => (a, 0u8),
            None => (bssid, 0xe),
        };
        nested.extend(Buf::default().u16(0).u16(20).bytes(addr).u8(muar).u8(0).u8(0).u8(1).u8(0).u8(0).u16(aid).u8(0).u8(0).0);
        nested.extend(Buf::default().u16(1).u16(12).u8(0).u8(peer.is_some() as u8).u8(1).u8(1).zero(4).0);
        nested.extend(Buf::default().u16(6).u16(8).u8(1).u8(0).u8(1).u8(0).0);
        wn = 3;
    }
    let wtbl_len = 4 + 8 + nested.len();
    tlvs.extend(Buf::default().u16(13).u16(wtbl_len as u16).u8(wcid as u8).u8(1).u16(wn).u8((wcid >> 8) as u8).zero(3).0);
    tlvs.extend(nested);
    n += 1;
    let muar = if peer.is_some() { 0 } else { 0xe };
    let mut m = Buf::default().u8(0).u8(wcid as u8).u16(n).u8(1).u8(muar).u8((wcid >> 8) as u8).u8(0).0;
    m.extend(tlvs);
    m
}

// ---------------------------------------------------------------------
// Data path

/// The transmit descriptor and the pointer to the frame: what the ring
/// descriptor points to.
pub const TXWI_LEN: usize = 64;

/// 802.11 header length of a frame (no QoS padding, no HT control past
/// the QoS field unless the order bit says so).
pub fn header_len(f: &[u8]) -> usize {
    let fc0 = f[0];
    let fc1 = f.get(1).copied().unwrap_or(0);
    let ftype = (fc0 >> 2) & 3;
    match ftype {
        0 => 24,
        1 => match fc0 >> 4 {
            0xb | 0xa | 0x8 | 0x9 | 0xe | 0xf => 16, // RTS, PS-Poll, BAR, BA, CF-End
            _ => 10,
        },
        _ => {
            let mut n = if fc1 & 3 == 3 { 30 } else { 24 };
            if fc0 & 0x80 != 0 {
                n += 2;
                if fc1 & 0x80 != 0 {
                    n += 4;
                }
            }
            n
        }
    }
}

/// The rate for a frame: mode << 6 | index; CCK 1 Mb/s, OFDM 6 or 24 Mb/s.
pub const RATE_CCK_1M: u16 = 0;
pub const RATE_OFDM_6M: u16 = (1 << 6) | 11;
pub const RATE_OFDM_24M: u16 = (1 << 6) | 9;

/// Fills `out` (TXWI_LEN bytes) for `frame` at `frame_phys`, sent at
/// `rate` from station entry `wcid`, with `token` to find it again in
/// the card's "done" reports.
pub fn txwi(out: &mut [u8], frame: &[u8], frame_phys: u32, wcid: u16, rate: u16, token: u16) {
    let fc0 = frame[0];
    let ftype = ((fc0 >> 2) & 3) as u32;
    let stype = (fc0 >> 4) as u32;
    let group = frame[4] & 1 != 0;
    let data = ftype == 2;
    let tid = if data && fc0 & 0x80 != 0 { (frame[header_len(frame) - 2] & 7) as u32 } else { 0 };
    // Management frames go to the "always TX" queue, data to best effort.
    let q_idx = if data { 1u32 } else { 0x10 };
    let w = [
        (frame.len() as u32 + 32) | (q_idx << 25),
        (1u32 << 31) | (wcid as u32 & 0x3ff) | (2 << 16) | (((header_len(frame) / 2) as u32) << 11) | (tid << 20),
        (ftype << 4) | stype | ((group as u32) << 10) | (1 << 31) | (1 << 13),
        (15 << 11) | (1 << 28) | if group { 1 } else { 0 },
        0,
        0,
        (1 << 2) | ((rate as u32) << 16),
        (ftype << 20) | (stype << 16),
    ];
    out[..32].copy_from_slice(&u32s(&w));
    // The hardware TX pointer: the token, then the one buffer.
    out[32..34].copy_from_slice(&(token | 0x8000).to_le_bytes());
    out[34..40].fill(0);
    out[40..44].copy_from_slice(&frame_phys.to_le_bytes());
    out[44..46].copy_from_slice(&((frame.len() as u16 & 0xfff) | 0x8000).to_le_bytes());
    out[46..64].fill(0);
}

/// The tokens a "TX free" report gives back.
pub fn tx_free(d: &[u8]) -> Vec<u16> {
    let mut out = Vec::new();
    if d.len() < 8 {
        return out;
    }
    let count = (le16(d, 2) & 0x3ff) as usize;
    let mut o = 8;
    let mut i = 0;
    while i < count && o + 4 <= d.len() {
        let w = le32(d, o);
        o += 4;
        i += 1;
        if w & (1 << 31) != 0 {
            // A station marker, not a frame; it does not count.
            continue;
        }
        out.push(((w >> 16) & 0x7fff) as u16);
    }
    out
}

/// A received 802.11 frame out of a "normal" packet.
#[derive(Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    pub data: &'a [u8],
    pub channel: u8,
    pub rssi: i8,
}

pub fn rx_frame(d: &[u8]) -> Option<Frame<'_>> {
    if d.len() < 24 {
        return None;
    }
    let len = (le32(d, 0) & 0xffff) as usize;
    let d = if len >= 24 && len <= d.len() { &d[..len] } else { d };
    let rxd1 = le32(d, 4);
    let rxd2 = le32(d, 8);
    let rxd3 = le32(d, 12);
    if rxd1 & ((1 << 27) | (1 << 25)) != 0 || rxd2 & ((1 << 13) | (1 << 24) | (1 << 23)) != 0 {
        return None;
    }
    let mut o = 24;
    if rxd1 & (1 << 14) != 0 {
        o += 16;
    }
    if rxd1 & (1 << 11) != 0 {
        o += 16;
    }
    if rxd1 & (1 << 12) != 0 {
        o += 8;
    }
    let mut rssi = -100i8;
    if rxd1 & (1 << 13) != 0 {
        if o + 8 > d.len() {
            return None;
        }
        let rcpi = (le32(d, o + 4) & 0xff) as i32;
        rssi = ((rcpi - 220) / 2).clamp(-127, 0) as i8;
        o += 8;
        if rxd1 & (1 << 15) != 0 {
            o += 72;
        }
    }
    o += 2 * ((rxd2 >> 14) & 3) as usize;
    if o + 10 > d.len() {
        return None;
    }
    Some(Frame { data: &d[o..], channel: ((rxd3 >> 8) & 0xff) as u8, rssi })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn file(name: &str) -> Vec<u8> {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../rootfs/system/firmware").join(name);
        std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    }

    #[test]
    fn register_map() {
        assert_eq!(locate(0xd4208), Some(Where::Bar(0xd4208)));
        assert_eq!(locate(reg::CONN_ON_LPCTL), Some(Where::Bar(0xe0010)));
        assert_eq!(locate(reg::CONN_ON_MISC), Some(Where::Bar(0xe00f0)));
        assert_eq!(locate(reg::WFDMA_DUMMY_CR), Some(Where::Bar(0x2120)));
        assert_eq!(locate(reg::DMASHDL_SW_CONTROL), Some(Where::Bar(0xd6004)));
        assert_eq!(locate(reg::SWDEF_MODE), Some(Where::Bar(0x9f23c)));
        assert_eq!(locate(reg::MDP_DCR1), Some(Where::Bar(0xf004)));
        assert_eq!(locate(reg::WTBL_UPDATE), Some(Where::Bar(0x34230)));
        assert_eq!(locate(reg::DMA_DCR0), Some(Where::Bar(0x21e00)));
        assert_eq!(locate(reg::WTBLOFF_RSCR), Some(Where::Bar(0x23408)));
        assert_eq!(locate(reg::WFSYS_RST_7921), Some(Where::Window(0x1800, 0x0140)));
        assert_eq!(locate(reg::HW_CHIPID), Some(Where::Window(0x7001, 0x0200)));
        assert_eq!(locate(0x9000_0000), None);
    }

    #[test]
    fn chips() {
        assert_eq!(Chip::from_id(0x7961, 0), Some(Chip::Mt7921));
        assert_eq!(Chip::from_id(0x7961, 0x80), Some(Chip::Mt7920));
        assert_eq!(Chip::from_id(0x7922, 0), Some(Chip::Mt7922));
        assert_eq!(Chip::from_id(0x7915, 0), None);
    }

    #[test]
    fn patches() {
        let p = parse_patch(&file(Chip::Mt7921.firmware().0)).unwrap();
        assert_eq!(p.sections, [Piece { addr: 0x900000, offset: 0xa0, len: 0x16780, mode: DL_NEED_RSP }]);
        let p = parse_patch(&file(Chip::Mt7922.firmware().0)).unwrap();
        assert_eq!(p.sections.len(), 1);
        assert_eq!(p.sections[0].addr, 0x900000);
        assert_eq!(p.sections[0].mode, DL_NEED_RSP | DL_ENCRYPT | DL_RESET_IV);
        assert!(p.build.starts_with("20"));
        let p = parse_patch(&file(Chip::Mt7920.firmware().0)).unwrap();
        assert!(!p.sections.is_empty());
        assert_eq!(download_cmd(0x900000), cmd::PATCH_START_REQ);
        assert_eq!(download_cmd(0x2015c00), cmd::TARGET_ADDRESS_LEN_REQ);
    }

    #[test]
    fn ram_code() {
        let d = file(Chip::Mt7921.firmware().1);
        let r = parse_ram(&d).unwrap();
        assert_eq!(r.regions.len(), 4);
        assert_eq!(r.start, Some(0x915000));
        assert_eq!(r.regions[0], Piece { addr: 0x915000, offset: 0, len: 0x58c10, mode: DL_NEED_RSP });
        assert_eq!(r.regions[1].offset, 0x58c10);
        let last = r.regions.last().unwrap();
        assert_eq!(last.addr, 0xe0270000);
        assert!(last.offset + last.len <= d.len());
        let r = parse_ram(&file(Chip::Mt7922.firmware().1)).unwrap();
        assert_eq!(r.regions.len(), 5);
        assert_eq!(r.start, Some(0x91b000));
        assert_eq!(r.regions[0].mode, DL_NEED_RSP | DL_ENCRYPT | DL_RESET_IV);
        assert!(parse_ram(&file(Chip::Mt7920.firmware().1)).unwrap().start.is_some());
    }

    #[test]
    fn messages() {
        let m = mcu_message(cmd::PATCH_SEM_CONTROL, 3, &SEM_GET.to_le_bytes());
        assert_eq!(m.len(), 68);
        assert_eq!(le32(&m, 0), 68 | (2 << 23) | (0x20 << 25));
        assert_eq!(le16(&m, 32), 36);
        assert_eq!((m[36], m[37], m[38], m[39], m[41], m[43]), (0x10, 0xa0, 3, 3, 0, 0));
        let m = mcu_message(cmd::CHANNEL_SWITCH, 5, &chan_info(36, false));
        assert_eq!(m.len(), 64 + 76);
        assert_eq!((m[36], m[38], m[41], m[43]), (0xed, 1, 0x08, 1));
        assert_eq!(m[64 + 10], 1);
        let m = mcu_message(cmd::STA_REC_UPDATE, 9, &[1, 2]);
        assert_eq!(m.len(), 50);
        assert_eq!((le16(&m, 32), le16(&m, 34), m[37], m[39], m[43]), (18, 3, 0xa0, 9, 7));
        assert_eq!(mcu_message(cmd::FW_SCATTER, 1, &[7; 10]), [7; 10]);
        assert_eq!(rx_filter().len(), 68);
        assert_eq!(chan_domain(&[1, 6, 36]).len(), 12 + 3 * 8);
    }

    #[test]
    fn responses() {
        let mut e = vec![0u8; 44];
        e[0..4].copy_from_slice(&(7u32 << 27).to_le_bytes());
        e[29] = 4;
        e[36] = 3;
        assert_eq!(packet_kind(&e), Packet::Event);
        assert_eq!(event(&e).unwrap().seq, 4);
        assert_eq!(response_status(cmd::STA_REC_UPDATE, &e), Some(Ok(())));
        assert_eq!(response_status(cmd::BSS_INFO_UPDATE, &e), None);
        e[40] = 1;
        assert_eq!(response_status(cmd::STA_REC_UPDATE, &e), Some(Err(1)));
        e[32] = SEM_TAKEN;
        assert_eq!(sem_status(&e), SEM_TAKEN);
        let mut f = e.clone();
        f[0..4].copy_from_slice(&((7u32 << 27) | (1 << 16)).to_le_bytes());
        assert_eq!(packet_kind(&f), Packet::Frame);
    }

    #[test]
    fn nic_capability() {
        let mut e = vec![0u8; EVENT_HDR];
        e.extend(Buf::default().u16(2).u16(0).u32(1).u32(4).u32(0).u32(7).u32(8).bytes(&[2, 0, 0, 0x11, 0x22, 0x33, 0, 0]).0);
        assert_eq!(nic_mac(&e), Some([2, 0, 0, 0x11, 0x22, 0x33]));
        assert_eq!(nic_mac(&e[..EVENT_HDR + 2]), None);
    }

    #[test]
    fn station_records() {
        let ap = [0, 1, 2, 3, 4, 5];
        let m = sta_rec(Some(&ap), &ap, 6, 0, true, STA_NONE, true);
        // header, basic, phy, ra, state, wtbl(+hdr) with 3 nested
        assert_eq!(m.len(), 8 + 20 + 12 + 16 + 12 + 12 + 20 + 12 + 8);
        assert_eq!(le16(&m, 2), 5);
        assert_eq!(m[1], WCID_PEER as u8);
        assert_eq!(le16(&m, 8 + 18), 3); // extra_info: version, new
        let w = 8 + 20 + 12 + 16 + 12;
        assert_eq!((le16(&m, w), le16(&m, w + 2)), (13, 12 + 40));
        assert_eq!(le16(&m, w + 6), 3);
        let v = sta_rec(None, &ap, 6, 1, true, STA_ASSOC, false);
        assert_eq!(v.len(), 8 + 12 + 40);
        assert_eq!((v[1], v[5]), (WCID_VIF as u8, 0xe));
        let off = sta_rec(Some(&ap), &ap, 6, 0, false, STA_NONE, false);
        assert_eq!(off.len(), 8 + 20 + 12);
        assert_eq!(off[8 + 8], 0);
        assert_eq!(bss_basic(&ap, 36, false).len(), 4 + 32 + 8);
        assert_eq!(bss_rlm(36).len(), 20);
        assert_eq!(dev_info(&ap, true).len(), 16);
    }

    #[test]
    fn transmit_words() {
        let mut f = vec![0u8; 30];
        f[0] = 0xb0; // authentication
        f[4] = 0x02;
        let mut t = [0u8; TXWI_LEN];
        txwi(&mut t, &f, 0x1234_0000, WCID_VIF, RATE_CCK_1M, 5);
        assert_eq!(le32(&t, 0), (30 + 32) | (0x10 << 25));
        assert_eq!(le32(&t, 4) & 0x3ff, 19);
        assert_eq!((le32(&t, 4) >> 11) & 0x1f, 12);
        assert_eq!(le32(&t, 8) & 0x3f, 0xb);
        assert_eq!(le16(&t, 32), 5 | 0x8000);
        assert_eq!(le32(&t, 40), 0x1234_0000);
        assert_eq!(le16(&t, 44), 30 | 0x8000);
        let mut d = vec![0u8; 40];
        d[0] = 0x88; // QoS data
        d[1] = 0x01;
        d[24] = 6;
        txwi(&mut t, &d, 0, WCID_PEER, RATE_OFDM_24M, 1);
        assert_eq!(le32(&t, 0) >> 25, 1);
        assert_eq!((le32(&t, 4) >> 11) & 0x1f, 13);
        assert_eq!((le32(&t, 4) >> 20) & 7, 6);
        assert_eq!(header_len(&d), 26);
    }

    #[test]
    fn tx_free_reports() {
        let r = Buf::default().u16(0).u16(3).u32(0).u32(1 << 31).u32(7 << 16).u32(9 << 16).0;
        assert_eq!(tx_free(&r), [7, 9]);
    }

    #[test]
    fn received_frames() {
        let mut d = vec![0u8; 24 + 8 + 40];
        let len = d.len() as u32;
        d[0..4].copy_from_slice(&(len | (2 << 27)).to_le_bytes());
        d[4..8].copy_from_slice(&(1u32 << 13).to_le_bytes());
        d[12..16].copy_from_slice(&(11u32 << 8).to_le_bytes());
        d[28] = 160; // RCPI 160: -30 dBm
        d[32] = 0x80; // beacon
        let f = rx_frame(&d).unwrap();
        assert_eq!((f.channel, f.rssi, f.data.len(), f.data[0]), (11, -30, 40, 0x80));
        d[4..8].copy_from_slice(&((1u32 << 13) | (1 << 27)).to_le_bytes());
        assert!(rx_frame(&d).is_none());
    }
}
