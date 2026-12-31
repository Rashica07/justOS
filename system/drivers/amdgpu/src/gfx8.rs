//! The GCN 3 and 4 graphics engine (GFX 8): R9 285 and 380, R9 Fury, RX 400
//! and 500, and the A-series processors of 2015 and 2016; and GCN 2's (GFX 7):
//! R7 260, R9 290 and 390, and the A-series of 2013 and 2014. What GCN 1
//! (GFX 6) does its own way is in `gfx6`, and called from here. The registers
//! have no discovery table: they are the same on all of them, by absolute
//! number (`gc080`), but for a few of GCN 2 (`gc070`). What to write, and in
//! which order, follows Linux's `gfx_v8_0.c`, `gmc_v8_0.c`, `sdma_v3_0.c` and
//! their `v7_0` (MIT).

use alloc::vec::Vec;

use crate::atom::{Atom, Card};
use crate::gfx::{
    field, get, pkt3, GcInfo, Pm4, CLEAR_STATE, CONTEXT_CONTROL, CONTEXT_REG_START, PFP_SYNC_ME, PREAMBLE_CNTL, SET_CONTEXT_REG,
    WAIT_REG_MEM,
};
use crate::{gc060 as y, gc070 as x, gc080 as g, gfx6, gfx7};
use crate::{hi, lo};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Island {
    Tahiti,
    Pitcairn,
    Verde,
    Oland,
    Tonga,
    Fiji,
    Polaris10,
    Polaris11,
    Polaris12,
    VegaM,
    Carrizo,
    Stoney,
    Bonaire,
    Hawaii,
    Kaveri,
    /// The Kaveri with the smaller graphics core.
    Spooky,
    Kabini,
    Mullins,
}

/// The GPU's address space is 64 GiB, in 2^15 blocks of 2 MiB.
pub const VA_END: u64 = 1 << 36;
/// 4 KiB pages of its first-level table.
pub const ROOT_PAGES: u64 = 64;

const MC_FUS_DRAM0_BANK_ADDR_MAPPING: u32 = 0xa11;
const MC_FUS_DRAM1_BANK_ADDR_MAPPING: u32 = 0xa12;
/// VM_L2_CNTL4's twelve VMC_TAP bits.
const VMC_TAPS: u32 = 0x3ffc0;
const MTYPE_NC: u32 = 1;
const MTYPE_UC: u32 = 3;
const UNALIGNED: u32 = 3;
const SURFACE_SYNC: u32 = 0x43;
/// In a tiling mode, the bytes after which a tile is split.
const TILE_SPLIT: u32 = 0x3800;
/// The northbridge's way around the page tables (its bit 0).
const CHUB_CONTROL: u32 = 0x619;
const EVENT_WRITE: u32 = 0x46;
const EVENT_WRITE_EOP: u32 = 0x47;

pub fn island(device: u16) -> Option<Island> {
    Some(match device {
        0x6780 | 0x6784 | 0x6788 | 0x678a | 0x6790..=0x6792 | 0x6798..=0x679b | 0x679e | 0x679f => Island::Tahiti,
        0x6800..=0x6802 | 0x6806 | 0x6808..=0x6811 | 0x6816..=0x6819 => Island::Pitcairn,
        0x6820..=0x6831 | 0x6835 | 0x6837..=0x6839 | 0x683b | 0x683d | 0x683f => Island::Verde,
        0x6600..=0x6608 | 0x6610 | 0x6611 | 0x6613 | 0x6617 | 0x6620 | 0x6621 | 0x6623 | 0x6631 => Island::Oland,
        0x6920 | 0x6921 | 0x6928 | 0x6929 | 0x692b | 0x692f | 0x6930 | 0x6938 | 0x6939 => Island::Tonga,
        0x7300 | 0x730f => Island::Fiji,
        0x67c0..=0x67df | 0x6fdf => Island::Polaris10,
        0x694c | 0x694e | 0x694f => Island::VegaM,
        0x67e0..=0x67ff => Island::Polaris11,
        0x6980..=0x699f => Island::Polaris12,
        0x9870..=0x9877 => Island::Carrizo,
        0x98e4 => Island::Stoney,
        0x6640 | 0x6641 | 0x6646 | 0x6647 | 0x6649 | 0x6650 | 0x6651 | 0x6658 | 0x665c | 0x665d | 0x665f => Island::Bonaire,
        0x67a0..=0x67a2 | 0x67a8..=0x67aa | 0x67b0 | 0x67b1 | 0x67b8..=0x67ba | 0x67be => Island::Hawaii,
        0x1312 | 0x1316 | 0x1317 => Island::Spooky,
        0x1304..=0x1307 | 0x1309..=0x1311 | 0x1313 | 0x1315 | 0x1318 | 0x131b..=0x131d => Island::Kaveri,
        0x9830..=0x983f => Island::Kabini,
        0x9850..=0x985f => Island::Mullins,
        _ => return None,
    })
}

type Tiling = &'static [(u32, u32)];

impl Island {
    /// Part of a processor.
    pub fn inside(self) -> bool {
        matches!(self, Island::Carrizo | Island::Stoney | Island::Kaveri | Island::Spooky | Island::Kabini | Island::Mullins)
    }

    /// GCN 1 (GFX 6), which has most of its own way in `gfx6`.
    pub fn gcn1(self) -> bool {
        matches!(self, Island::Tahiti | Island::Pitcairn | Island::Verde | Island::Oland)
    }

    /// GCN 2 (GFX 7), whose firmware the driver loads itself.
    pub fn gcn2(self) -> bool {
        use Island::*;
        matches!(self, Bonaire | Hawaii | Kaveri | Spooky | Kabini | Mullins)
    }

    /// The versions of its graphics engine.
    pub fn version(self) -> (u32, u32) {
        match self {
            Island::Kaveri | Island::Spooky => (7, 1),
            Island::Bonaire | Island::Kabini | Island::Mullins => (7, 2),
            Island::Hawaii => (7, 3),
            _ if self.gcn1() => (6, 0),
            _ => (8, 0),
        }
    }

    /// The number AMD's libraries know the chip by.
    pub fn external_revision(self, revision: u32) -> u32 {
        revision
            + match self {
                // Its third stepping is number 6, whatever it says.
                Island::Tahiti => return [1, 5].get(revision as usize).copied().unwrap_or(6),
                Island::Pitcairn => 20,
                Island::Verde => 40,
                Island::Oland => 60,
                Island::Tonga => 0x14,
                Island::Fiji => 0x3c,
                Island::Polaris10 => 0x50,
                Island::Polaris11 => 0x5a,
                Island::Polaris12 => 0x64,
                Island::VegaM => 0x6e,
                Island::Carrizo => 1,
                Island::Stoney => 0x61,
                Island::Bonaire => 0x14,
                Island::Hawaii => 0x28,
                Island::Kaveri => 1,
                Island::Spooky => 0x41,
                Island::Kabini if revision == 2 => 0x83,
                Island::Kabini => 0x81,
                Island::Mullins => 0xa1,
            }
    }

    /// The names of its firmware start with this.
    pub fn fw_name(self) -> &'static str {
        match self {
            Island::Tahiti => "tahiti",
            Island::Pitcairn => "pitcairn",
            Island::Verde => "verde",
            Island::Oland => "oland",
            Island::Tonga => "tonga",
            Island::Fiji => "fiji",
            Island::Polaris10 => "polaris10",
            Island::Polaris11 => "polaris11",
            Island::Polaris12 => "polaris12",
            Island::VegaM => "vegam",
            Island::Carrizo => "carrizo",
            Island::Stoney => "stoney",
            Island::Bonaire => "bonaire",
            Island::Hawaii => "hawaii",
            Island::Kaveri | Island::Spooky => "kaveri",
            Island::Kabini => "kabini",
            Island::Mullins => "mullins",
        }
    }

    pub fn code_name(self) -> &'static str {
        match self {
            Island::Tahiti => "Tahiti",
            Island::Pitcairn => "Pitcairn",
            Island::Verde => "Cape Verde",
            Island::Oland => "Oland",
            Island::Tonga => "Tonga",
            Island::Fiji => "Fiji",
            Island::Polaris10 => "Polaris 10",
            Island::Polaris11 => "Polaris 11",
            Island::Polaris12 => "Polaris 12",
            Island::VegaM => "Vega M",
            Island::Carrizo => "Carrizo",
            Island::Stoney => "Stoney Ridge",
            Island::Bonaire => "Bonaire",
            Island::Hawaii => "Hawaii",
            Island::Kaveri | Island::Spooky => "Kaveri",
            Island::Kabini => "Kabini",
            Island::Mullins => "Mullins",
        }
    }

    pub fn cards(self) -> &'static str {
        match self {
            Island::Tahiti => "Radeon HD 7900/R9 280",
            Island::Pitcairn => "Radeon HD 7800/R9 270",
            Island::Verde => "Radeon HD 7700/R7 250X",
            Island::Oland => "Radeon R7 240/250",
            Island::Tonga => "Radeon R9 285/380",
            Island::Fiji => "Radeon R9 Fury/Nano",
            Island::Polaris10 => "Radeon RX 470/480/570/580",
            Island::Polaris11 => "Radeon RX 460/560",
            Island::Polaris12 => "Radeon RX 540/550",
            Island::VegaM => "Radeon RX Vega M",
            Island::Carrizo => "Radeon R5/R7 of the A-series",
            Island::Stoney => "Radeon R2 to R5 of the A-series",
            Island::Bonaire => "Radeon HD 7790/R7 260",
            Island::Hawaii => "Radeon R9 290/390",
            Island::Kaveri | Island::Spooky => "Radeon R4 to R7 of the A-series",
            Island::Kabini => "Radeon HD 8000/R3 of the A-series",
            Island::Mullins => "Radeon R2 to R6 of the A-series",
        }
    }

    /// Nothing is written over the values the power-on left, but these:
    /// clocks and memory first, the engine and its copier once their firmware
    /// is in.
    pub fn golden_early(self) -> [&'static [g::Golden]; 2] {
        match self {
            Island::Tahiti => [y::TAHITI, &[]],
            Island::Pitcairn => [y::PITCAIRN, &[]],
            Island::Verde => [y::VERDE, &[]],
            Island::Oland => [y::OLAND, &[]],
            Island::Tonga => [g::TONGA_CLOCKS, g::TONGA_MEMORY],
            Island::Fiji => [g::FIJI_CLOCKS, g::FIJI_MEMORY],
            Island::Polaris10 => [&[], g::POLARIS10_MEMORY],
            Island::Polaris11 | Island::Polaris12 | Island::VegaM => [&[], g::POLARIS11_MEMORY],
            Island::Carrizo => [g::CARRIZO_CLOCKS, g::CARRIZO_MEMORY],
            Island::Stoney => [g::STONEY_CLOCKS, g::STONEY_MEMORY],
            Island::Bonaire => [x::BONAIRE_CLOCKS, x::BONAIRE_ENGINE],
            Island::Hawaii => [x::HAWAII_CLOCKS, x::HAWAII_ENGINE],
            Island::Kaveri | Island::Spooky => [x::KAVERI_CLOCKS, x::KAVERI_ENGINE],
            Island::Kabini => [x::KABINI_CLOCKS, x::KABINI_ENGINE],
            Island::Mullins => [x::KABINI_CLOCKS, x::MULLINS_ENGINE],
        }
    }

    pub fn golden_engine(self) -> [&'static [g::Golden]; 2] {
        match self {
            Island::Tonga => [g::TONGA_ENGINE, g::TONGA_SDMA],
            Island::Fiji => [g::FIJI_ENGINE, g::FIJI_SDMA],
            Island::Polaris10 => [g::POLARIS10_ENGINE, g::POLARIS10_SDMA],
            Island::Polaris11 | Island::Polaris12 => [g::POLARIS11_ENGINE, g::POLARIS11_SDMA],
            Island::VegaM => [g::VEGAM_ENGINE, g::POLARIS11_SDMA],
            Island::Carrizo => [g::CARRIZO_ENGINE, g::CARRIZO_SDMA],
            Island::Stoney => [g::STONEY_ENGINE, g::STONEY_SDMA],
            // GCN 1 and 2 have them all in the first lists.
            _ => [&[], &[]],
        }
    }

    pub(crate) fn tiling(self) -> Tiling {
        match self {
            Island::Tahiti | Island::Pitcairn => y::TAHITI_TILING,
            Island::Verde => y::VERDE_TILING,
            Island::Oland => y::OLAND_TILING,
            Island::Tonga | Island::Polaris10 => g::TONGA_TILING,
            Island::Fiji | Island::VegaM => g::FIJI_TILING,
            Island::Polaris11 | Island::Polaris12 => g::POLARIS11_TILING,
            Island::Carrizo | Island::Stoney => g::CARRIZO_TILING,
            Island::Bonaire => x::BONAIRE_TILING,
            Island::Hawaii => x::HAWAII_TILING,
            Island::Kaveri | Island::Spooky | Island::Kabini | Island::Mullins => x::KAVERI_TILING,
        }
    }

    /// The tiling modes that split their tiles at a row of the memory.
    pub(crate) fn split_by_row(self) -> &'static [u32] {
        match self {
            Island::Oland => y::OLAND_BY_ROW,
            _ if self.gcn1() => y::BY_ROW,
            Island::Hawaii => x::HAWAII_BY_ROW,
            _ if self.gcn2() => x::BY_ROW,
            _ => &[],
        }
    }

    /// PA_SC_RASTER_CONFIG and _1: which render backend draws which tile.
    pub(crate) fn raster(self) -> [u32; 2] {
        match self {
            // GCN 1 has only the first.
            Island::Tahiti | Island::Pitcairn => [y::TAHITI_RASTER, 0],
            Island::Verde => [y::VERDE_RASTER, 0],
            Island::Oland => [y::OLAND_RASTER, 0],
            Island::Tonga | Island::Polaris10 => [0x1600_0012, 0x2a],
            Island::Fiji | Island::VegaM | Island::Hawaii => [0x3a00_161a, 0x2e],
            Island::Polaris11 | Island::Polaris12 | Island::Bonaire => [0x1600_0012, 0],
            Island::Carrizo | Island::Kaveri | Island::Spooky => [2, 0],
            Island::Stoney | Island::Kabini | Island::Mullins => [0, 0],
        }
    }

    /// The engine's shape; Polaris has it in its video BIOS (`bios`).
    pub fn info(self, bios: Option<&Atom>) -> Option<GcInfo> {
        // Engines, compute units and backends in each, texture caches.
        let (se, cu_per_sa, rb_per_se, gl2c) = match self {
            Island::Tahiti => (2, 8, 4, 12),
            Island::Pitcairn => (2, 5, 4, 8),
            Island::Verde => (1, 5, 4, 4),
            Island::Oland => (1, 6, 2, 4),
            Island::Tonga => (4, 8, 2, 8),
            Island::Fiji => (4, 16, 4, 16),
            Island::Carrizo => (1, 8, 2, 2),
            Island::Stoney => (1, 3, 1, 2),
            Island::Bonaire => (2, 7, 2, 4),
            Island::Hawaii => (4, 11, 4, 16),
            Island::Kaveri | Island::Spooky => (1, 8, 2, 4),
            Island::Kabini | Island::Mullins => (1, 2, 1, 2),
            Island::Polaris10 | Island::Polaris11 | Island::Polaris12 | Island::VegaM => {
                let a = bios?;
                let (at, 2, 1..) = a.table(14)? else { return None };
                let b = |i: usize| a.u8(at + i).map(u32::from);
                // One array in each engine is all these ever have.
                let sane = (1..=4).contains(&b(6)?) && (1..=16).contains(&b(8)?) && b(9)? == 1 && matches!(b(10)?, 1 | 2 | 4);
                if !sane || !(1..=16).contains(&b(11)?) {
                    return None;
                }
                (b(6)?, b(8)?, b(10)?, b(11)?)
            }
        };
        let gs_threads = if matches!(self, Island::Stoney | Island::Oland) || self.gcn2() && self.inside() { 16 } else { 32 };
        Some(GcInfo {
            se,
            sa_per_se: if self.gcn1() && self != Island::Oland { 2 } else { 1 },
            cu_per_sa,
            rb_per_se,
            gl2c,
            gprs: 256,
            gs_threads,
            wave_size: 64,
            waves_per_simd: 10,
            ..Default::default()
        })
    }

    /// GB_ADDR_CONFIG, with the size of the memory's rows.
    pub(crate) fn addr_config(self, c: &mut impl Card) -> u32 {
        let base = match self {
            Island::Tahiti | Island::Pitcairn => field(0x1201_1003, y::GB_ADDR_CONFIG__NUM_SHADER_ENGINES, 1),
            Island::Verde | Island::Oland => field(0x1201_0002, y::GB_ADDR_CONFIG__NUM_SHADER_ENGINES, 0),
            Island::Polaris11 | Island::Polaris12 => 0x2201_1002,
            Island::Carrizo | Island::Stoney => 0x2201_0001,
            Island::Hawaii => 0x1201_1003,
            _ if self.gcn2() => 0x1201_0001,
            _ => 0x2201_1003,
        };
        let row = if self.inside() {
            let maps = [c.read(MC_FUS_DRAM0_BANK_ADDR_MAPPING), c.read(MC_FUS_DRAM1_BANK_ADDR_MAPPING)];
            // 8 GiB modules have rows of 2 KiB.
            u32::from(maps.iter().any(|m| m & 0xf == 11 || m >> 4 & 0xf == 11))
        } else {
            get(c.read(g::MC_ARB_RAMCFG), g::MC_ARB_RAMCFG__NOOFCOLS).min(2)
        };
        field(base, g::GB_ADDR_CONFIG__ROW_SIZE, row)
    }
}

/// The golden values: unlike later chips', not masked themselves.
pub fn golden(c: &mut impl Card, list: &[g::Golden]) {
    for &(reg, mask, v) in list {
        let v = if mask == u32::MAX { v } else { c.read(reg) & !mask | v };
        c.write(reg, v);
    }
}

pub(crate) fn set(c: &mut impl Card, reg: u32, fields: &[(u32, u32)]) {
    let old = c.read(reg);
    c.write(reg, fields.iter().fold(old, |v, &(mask, f)| field(v, mask, f)));
}

pub(crate) fn poll<C: Card>(c: &mut C, ms: u64, mut done: impl FnMut(&mut C) -> bool) -> bool {
    let end = c.now_ms() + ms;
    loop {
        if done(c) {
            return true;
        }
        if c.now_ms() >= end {
            return false;
        }
        c.delay_us(10);
    }
}

/// Which engine's and array's registers are seen (`None`: all of them).
pub fn select(c: &mut impl Card, engine: Option<u32>) {
    let all = g::GRBM_GFX_INDEX__INSTANCE_BROADCAST_WRITES;
    c.write(
        g::GRBM_GFX_INDEX,
        match engine {
            Some(se) => field(all, g::GRBM_GFX_INDEX__SE_INDEX, se),
            None => all | g::GRBM_GFX_INDEX__SE_BROADCAST_WRITES | g::GRBM_GFX_INDEX__SH_BROADCAST_WRITES,
        },
    );
}

fn select_vm(c: &mut impl Card, vmid: u32) {
    c.write(g::SRBM_GFX_CNTL, field(0, g::SRBM_GFX_CNTL__VMID, vmid));
}

// ---------------------------------------------------------------------------
// Memory
// ---------------------------------------------------------------------------

/// What the memory controller needs to know. Addresses are the controller's.
pub struct Memory {
    /// Video memory: first byte and one past the last.
    pub vram: (u64, u64),
    /// A page for what goes nowhere.
    pub scratch: u64,
}

fn memory_idle(c: &mut impl Card, chip: Island) -> bool {
    let busy = g::SRBM_STATUS__MCB_BUSY
        | g::SRBM_STATUS__MCB_NON_DISPLAY_BUSY
        | g::SRBM_STATUS__MCC_BUSY
        | g::SRBM_STATUS__MCD_BUSY
        | g::SRBM_STATUS__VMC_BUSY
        | if chip.gcn1() || chip.gcn2() { 0 } else { g::SRBM_STATUS__VMC1_BUSY };
    poll(c, 100, |c| c.read(g::SRBM_STATUS) & busy == 0)
}

/// `gmc_v8_0_mc_program`: where the video memory is; nothing else is reached
/// without a page table.
pub fn memory(c: &mut impl Card, chip: Island, m: &Memory) {
    for i in 0..32 {
        for j in 0..5 {
            c.write(0xb05 + 6 * i + j, 0);
        }
    }
    c.write(g::HDP_REG_COHERENCY_FLUSH_CNTL, 0);
    memory_idle(c, chip);
    set(c, g::VGA_HDP_CONTROL, &[(g::VGA_HDP_CONTROL__VGA_MEMORY_DISABLE, 1)]);
    set(c, g::VGA_RENDER_CONTROL, &[(g::VGA_RENDER_CONTROL__VGA_VSTATUS_CNTL, 0)]);
    c.write(g::MC_VM_SYSTEM_APERTURE_LOW_ADDR, (m.vram.0 >> 12) as u32);
    c.write(g::MC_VM_SYSTEM_APERTURE_HIGH_ADDR, ((m.vram.1 - 1) >> 12) as u32);
    c.write(g::MC_VM_SYSTEM_APERTURE_DEFAULT_ADDR, (m.scratch >> 12) as u32);
    // An empty AGP window.
    c.write(g::MC_VM_AGP_BASE, 0);
    c.write(g::MC_VM_AGP_TOP, 0);
    c.write(g::MC_VM_AGP_BOT, 0x3ff_ffff);
    memory_idle(c, chip);
    if chip.gcn1() {
        return;
    }
    c.write(g::BIF_FB_EN, g::BIF_FB_EN__FB_READ_EN | g::BIF_FB_EN__FB_WRITE_EN);
    set(c, g::HDP_MISC_CNTL, &[(g::HDP_MISC_CNTL__FLUSH_INVALIDATE_CACHE, 0)]);
    let v = c.read(g::HDP_HOST_PATH_CNTL);
    c.write(g::HDP_HOST_PATH_CNTL, v);
}

/// The register with the root of a page table.
pub fn root_register(vmid: u32) -> u32 {
    if vmid < 8 {
        g::VM_CONTEXT0_PAGE_TABLE_BASE_ADDR + vmid
    } else {
        g::VM_CONTEXT8_PAGE_TABLE_BASE_ADDR + vmid - 8
    }
}

/// `gmc_v8_0_gart_enable`: the page tables, with nothing in any of them.
/// Contexts 1 to 15 share all but the root, 2^15 entries of 2 MiB.
pub fn page_tables(c: &mut impl Card, chip: Island, m: &Memory) {
    let scratch = (m.scratch >> 12) as u32;
    set(
        c,
        g::MC_VM_MX_L1_TLB_CNTL,
        &[
            (g::MC_VM_MX_L1_TLB_CNTL__ENABLE_L1_TLB, 1),
            (g::MC_VM_MX_L1_TLB_CNTL__ENABLE_L1_FRAGMENT_PROCESSING, 1),
            (g::MC_VM_MX_L1_TLB_CNTL__SYSTEM_ACCESS_MODE, 3),
            (g::MC_VM_MX_L1_TLB_CNTL__ENABLE_ADVANCED_DRIVER_MODEL, 1),
            (g::MC_VM_MX_L1_TLB_CNTL__SYSTEM_APERTURE_UNMAPPED_ACCESS, 0),
        ],
    );
    set(
        c,
        g::VM_L2_CNTL,
        &[
            (g::VM_L2_CNTL__ENABLE_L2_CACHE, 1),
            (g::VM_L2_CNTL__ENABLE_L2_FRAGMENT_PROCESSING, 1),
            (g::VM_L2_CNTL__ENABLE_L2_PTE_CACHE_LRU_UPDATE_BY_WRITE, 1),
            (g::VM_L2_CNTL__ENABLE_L2_PDE0_CACHE_LRU_UPDATE_BY_WRITE, 1),
            (g::VM_L2_CNTL__EFFECTIVE_L2_QUEUE_SIZE, 7),
            (g::VM_L2_CNTL__CONTEXT1_IDENTITY_ACCESS_MODE, 1),
        ],
    );
    if chip.gcn1() {
        set(c, g::MC_VM_MX_L1_TLB_CNTL, &[(y::MC_VM_MX_L1_TLB_CNTL__ECO_BITS, 0xa)]);
    } else {
        set(c, g::VM_L2_CNTL, &[(g::VM_L2_CNTL__ENABLE_DEFAULT_PAGE_OUT_TO_SYSTEM_MEMORY, 1)]);
    }
    set(c, g::VM_L2_CNTL2, &[(g::VM_L2_CNTL2__INVALIDATE_ALL_L1_TLBS, 1), (g::VM_L2_CNTL2__INVALIDATE_L2_CACHE, 1)]);
    set(
        c,
        g::VM_L2_CNTL3,
        &[
            (g::VM_L2_CNTL3__L2_CACHE_BIGK_ASSOCIATIVITY, 1),
            (g::VM_L2_CNTL3__BANK_SELECT, 9),
            (g::VM_L2_CNTL3__L2_CACHE_BIGK_FRAGMENT_SIZE, 9),
        ],
    );
    let newer = !chip.gcn1() && !chip.gcn2();
    if newer {
        set(c, g::VM_L2_CNTL4, &[(VMC_TAPS, 0)]);
    }
    // Context 0, the driver's: it only uses the video memory, by its address,
    // so its table covers a page nobody touches.
    c.write(g::VM_CONTEXT0_PAGE_TABLE_START_ADDR, 0);
    c.write(g::VM_CONTEXT0_PAGE_TABLE_END_ADDR, 0);
    c.write(g::VM_CONTEXT0_PAGE_TABLE_BASE_ADDR, scratch);
    c.write(g::VM_CONTEXT0_PROTECTION_FAULT_DEFAULT_ADDR, scratch);
    c.write(g::VM_CONTEXT0_CNTL2, 0);
    set(
        c,
        g::VM_CONTEXT0_CNTL,
        &[
            (g::VM_CONTEXT0_CNTL__ENABLE_CONTEXT, 1),
            (g::VM_CONTEXT0_CNTL__PAGE_TABLE_DEPTH, 0),
            (g::VM_CONTEXT0_CNTL__RANGE_PROTECTION_FAULT_ENABLE_DEFAULT, 1),
        ],
    );
    c.write(g::VM_L2_CONTEXT1_IDENTITY_APERTURE_LOW_ADDR, 0);
    c.write(g::VM_L2_CONTEXT1_IDENTITY_APERTURE_HIGH_ADDR, 0);
    c.write(g::VM_L2_CONTEXT_IDENTITY_PHYSICAL_OFFSET, 0);
    c.write(g::VM_CONTEXT1_PAGE_TABLE_START_ADDR, 0);
    c.write(g::VM_CONTEXT1_PAGE_TABLE_END_ADDR, (VA_END >> 12) as u32 - 1);
    for vmid in 1..16 {
        c.write(root_register(vmid), scratch);
    }
    c.write(g::VM_CONTEXT1_PROTECTION_FAULT_DEFAULT_ADDR, scratch);
    c.write(g::VM_CONTEXT1_CNTL2, 4);
    set(
        c,
        g::VM_CONTEXT1_CNTL,
        &[
            (g::VM_CONTEXT1_CNTL__ENABLE_CONTEXT, 1),
            (g::VM_CONTEXT1_CNTL__PAGE_TABLE_DEPTH, 1),
            (g::VM_CONTEXT1_CNTL__RANGE_PROTECTION_FAULT_ENABLE_DEFAULT, 1),
            (g::VM_CONTEXT1_CNTL__DUMMY_PAGE_PROTECTION_FAULT_ENABLE_DEFAULT, 1),
            (g::VM_CONTEXT1_CNTL__PDE0_PROTECTION_FAULT_ENABLE_DEFAULT, 1),
            (g::VM_CONTEXT1_CNTL__VALID_PROTECTION_FAULT_ENABLE_DEFAULT, 1),
            (g::VM_CONTEXT1_CNTL__READ_PROTECTION_FAULT_ENABLE_DEFAULT, 1),
            (g::VM_CONTEXT1_CNTL__WRITE_PROTECTION_FAULT_ENABLE_DEFAULT, 1),
            (g::VM_CONTEXT1_CNTL__PAGE_TABLE_BLOCK_SIZE, 0),
        ],
    );
    if newer {
        set(c, g::VM_CONTEXT1_CNTL, &[(g::VM_CONTEXT1_CNTL__EXECUTE_PROTECTION_FAULT_ENABLE_DEFAULT, 1)]);
    }
    if matches!(chip, Island::Kaveri | Island::Spooky) {
        set(c, CHUB_CONTROL, &[(1, 0)]);
    }
    invalidate(c, 1);
}

/// Forgets the pages the contexts in `mask` have cached.
pub fn invalidate(c: &mut impl Card, mask: u32) {
    c.write(g::VM_INVALIDATE_REQUEST, mask);
    let _ = c.read(g::VM_INVALIDATE_REQUEST);
}

/// `gmc_v8_0_set_prt`: what has no page reads as zero and forgets what is
/// written, in every context, instead of faulting. This chip has no bit for it
/// in the page tables.
pub fn sparse(c: &mut impl Card, chip: Island) {
    let on = [
        g::VM_PRT_CNTL__CB_DISABLE_READ_FAULT_ON_UNMAPPED_ACCESS,
        g::VM_PRT_CNTL__CB_DISABLE_WRITE_FAULT_ON_UNMAPPED_ACCESS,
        g::VM_PRT_CNTL__TC_DISABLE_READ_FAULT_ON_UNMAPPED_ACCESS,
        g::VM_PRT_CNTL__TC_DISABLE_WRITE_FAULT_ON_UNMAPPED_ACCESS,
        g::VM_PRT_CNTL__L2_CACHE_STORE_INVALID_ENTRIES,
        g::VM_PRT_CNTL__L1_TLB_STORE_INVALID_ENTRIES,
        g::VM_PRT_CNTL__MASK_PDE0_FAULT,
    ];
    if chip.gcn1() {
        // Reads and writes have one bit together.
        let on = [
            y::VM_PRT_CNTL__CB_DISABLE_FAULT_ON_UNMAPPED_ACCESS,
            y::VM_PRT_CNTL__TC_DISABLE_FAULT_ON_UNMAPPED_ACCESS,
            y::VM_PRT_CNTL__L2_CACHE_STORE_INVALID_ENTRIES,
            y::VM_PRT_CNTL__L1_TLB_STORE_INVALID_ENTRIES,
        ];
        set(c, g::VM_PRT_CNTL, &on.map(|m| (m, 1)));
    } else {
        set(c, g::VM_PRT_CNTL, &on.map(|m| (m, 1)));
    }
    // The first 2 MiB and the last always fault.
    let guard = 0x20_0000 >> 12;
    for i in 0..4 {
        c.write(g::VM_PRT_APERTURE0_LOW_ADDR + i, guard);
        c.write(g::VM_PRT_APERTURE0_HIGH_ADDR + i, (VA_END >> 12) as u32 - guard);
    }
}

/// The last access to a page that was not there: (address, context, client,
/// it was a write, which protections). Clears it.
pub fn fault(c: &mut impl Card, chip: Island) -> Option<(u64, u32, [u8; 4], bool, u32)> {
    let status = c.read(g::VM_CONTEXT1_PROTECTION_FAULT_STATUS);
    if status == 0 || status == u32::MAX {
        return None;
    }
    let at = u64::from(c.read(g::VM_CONTEXT1_PROTECTION_FAULT_ADDR)) << 12;
    // GCN 1 has no name for it.
    let client = if chip.gcn1() { *b"?   " } else { c.read(g::VM_CONTEXT1_PROTECTION_FAULT_MCCLIENT).to_be_bytes() };
    let old = c.read(g::VM_CONTEXT1_CNTL2);
    c.write(g::VM_CONTEXT1_CNTL2, old | 1);
    let f = |m| get(status, m);
    Some((
        at,
        f(g::VM_CONTEXT1_PROTECTION_FAULT_STATUS__VMID),
        client,
        f(g::VM_CONTEXT1_PROTECTION_FAULT_STATUS__MEMORY_CLIENT_RW) != 0,
        f(g::VM_CONTEXT1_PROTECTION_FAULT_STATUS__PROTECTIONS),
    ))
}

// ---------------------------------------------------------------------------
// The engine
// ---------------------------------------------------------------------------

/// What the engine turned out to be made of, for the driver and for Mesa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// Working compute units, a bit each: array `n` of engine `e` is at
    /// `4 * e + n`.
    pub units: [u32; 16],
    /// Working render backends, a bit each, engine after engine.
    pub backends: u32,
    pub addr_config: u32,
    pub ramcfg: u32,
    /// CC_RB_BACKEND_DISABLE, PA_SC_RASTER_CONFIG and _1 of each engine.
    pub raster: [[u32; 3]; 4],
    /// GB_TILE_MODE0 to 31 and GB_MACROTILE_MODE0 to 15.
    pub tiles: [u32; 32],
    pub macrotiles: [u32; 16],
}

/// The raster configuration of each engine when some render backends are
/// missing: their tiles go to the ones left (`gfx_v8_0_write_harvested_raster_configs`).
pub fn harvested(full: [u32; 2], info: &GcInfo, backends: u32) -> Vec<[u32; 2]> {
    let (engines, total) = (info.se, info.se * info.rb_per_se);
    let per_packer = (total / engines / info.sa_per_se).min(2);
    let per_engine = info.rb_per_se;
    let have = |first: u32, n: u32| backends >> first & ((1 << n) - 1);
    // Of a pair, 3 leaves the first out and 0 the second.
    let map = |a: u32, b: u32| (a == 0 || b == 0).then_some(if a == 0 { 3 } else { 0 });
    let put = |v: &mut u32, mask: u32, m: Option<u32>| {
        if let Some(m) = m {
            *v = field(*v, mask, m);
        }
    };
    let se = |i: u32| have(i * per_engine, per_engine);
    let mut second = full[1];
    if engines > 2 {
        put(&mut second, g::PA_SC_RASTER_CONFIG_1__SE_PAIR_MAP, map(se(0) | se(1), se(2) | se(3)));
    }
    let engine = |i: u32| {
        let (mut v, at, pair) = (full[0], i * per_engine, i / 2 * 2);
        if engines > 1 {
            put(&mut v, g::PA_SC_RASTER_CONFIG__SE_MAP, map(se(pair), se(pair + 1)));
        }
        if per_engine > 2 {
            put(&mut v, g::PA_SC_RASTER_CONFIG__PKR_MAP, map(have(at, per_packer), have(at + per_packer, per_packer)));
        }
        if per_engine >= 2 {
            put(&mut v, g::PA_SC_RASTER_CONFIG__RB_MAP_PKR0, map(have(at, 1), have(at + 1, 1)));
            if per_engine > 2 {
                put(&mut v, g::PA_SC_RASTER_CONFIG__RB_MAP_PKR1, map(have(at + per_packer, 1), have(at + per_packer + 1, 1)));
            }
        }
        [v, second]
    };
    (0..engines).map(engine).collect()
}

/// `gfx_v8_0_constants_init`: tiling, the render backends, what each context
/// may do with memory, the rasterizer's queues.
pub fn constants(c: &mut impl Card, chip: Island, info: &GcInfo) -> Shape {
    if chip.gcn1() {
        return gfx6::constants(c, chip, info);
    }
    set(c, g::GRBM_CNTL, &[(g::GRBM_CNTL__READ_TIMEOUT, 0xff)]);
    let addr_config = chip.addr_config(c);
    let gcn2 = chip.gcn2();
    let dmif = if gcn2 { x::DMIF_ADDR_CALC } else { g::DMIF_ADDR_CALC };
    for reg in [g::GB_ADDR_CONFIG, g::HDP_ADDR_CONFIG, dmif] {
        c.write(reg, addr_config);
    }
    let mut s = Shape {
        units: [0; 16],
        backends: 0,
        addr_config,
        ramcfg: c.read(g::MC_ARB_RAMCFG),
        raster: [[0; 3]; 4],
        tiles: [0; 32],
        macrotiles: [0; 16],
    };
    let row = get(addr_config, g::GB_ADDR_CONFIG__ROW_SIZE);
    for &(reg, v) in chip.tiling() {
        let v = if chip.split_by_row().contains(&reg) { field(v, TILE_SPLIT, 4 + row) } else { v };
        c.write(reg, v);
        if reg >= g::GB_MACROTILE_MODE0 {
            s.macrotiles[(reg - g::GB_MACROTILE_MODE0) as usize] = v;
        } else {
            s.tiles[(reg - g::GB_TILE_MODE0) as usize] = v;
        }
    }
    for se in 0..info.se {
        select(c, Some(se));
        let off = c.read(g::CC_RB_BACKEND_DISABLE);
        let all = get(off | c.read(g::GC_USER_RB_BACKEND_DISABLE), g::CC_RB_BACKEND_DISABLE__BACKEND_DISABLE);
        s.backends |= (!all & ((1 << info.rb_per_se) - 1)) << (se * info.rb_per_se);
        s.raster[se as usize][0] = off;
        let off = c.read(g::CC_GC_SHADER_ARRAY_CONFIG) | c.read(g::GC_USER_SHADER_ARRAY_CONFIG);
        s.units[se as usize * 4] = !get(off, g::CC_GC_SHADER_ARRAY_CONFIG__INACTIVE_CUS) & ((1 << info.cu_per_sa) - 1);
    }
    select(c, None);
    let full = chip.raster();
    if s.backends == 0 || s.backends.count_ones() == info.se * info.rb_per_se {
        c.write(g::PA_SC_RASTER_CONFIG, full[0]);
        c.write(g::PA_SC_RASTER_CONFIG_1, full[1]);
        s.raster.iter_mut().take(info.se as usize).for_each(|r| (r[1], r[2]) = (full[0], full[1]));
    } else {
        for (se, v) in harvested(full, info, s.backends).into_iter().enumerate() {
            select(c, Some(se as u32));
            c.write(g::PA_SC_RASTER_CONFIG, v[0]);
            c.write(g::PA_SC_RASTER_CONFIG_1, v[1]);
            (s.raster[se][1], s.raster[se][2]) = (v[0], v[1]);
        }
        select(c, None);
    }
    set(
        c,
        g::SH_STATIC_MEM_CONFIG,
        &[
            (g::SH_STATIC_MEM_CONFIG__SWIZZLE_ENABLE, 1),
            (g::SH_STATIC_MEM_CONFIG__ELEMENT_SIZE, 1),
            (g::SH_STATIC_MEM_CONFIG__INDEX_STRIDE, 3),
        ],
    );
    for vmid in 0..16 {
        select_vm(c, vmid);
        let kind = if vmid == 0 && !gcn2 { MTYPE_UC } else { MTYPE_NC };
        let bases = if vmid == 0 { 0 } else { 0x2000 };
        let (default, ape1, alignment) = if gcn2 {
            (x::SH_MEM_CONFIG__DEFAULT_MTYPE, x::SH_MEM_CONFIG__APE1_MTYPE, x::SH_MEM_CONFIG__ALIGNMENT_MODE)
        } else {
            (g::SH_MEM_CONFIG__DEFAULT_MTYPE, g::SH_MEM_CONFIG__APE1_MTYPE, g::SH_MEM_CONFIG__ALIGNMENT_MODE)
        };
        let v = field(field(0, default, kind), ape1, MTYPE_UC);
        c.write(g::SH_MEM_CONFIG, field(v, alignment, UNALIGNED));
        c.write(g::SH_MEM_BASES, bases);
        c.write(g::SH_MEM_APE1_BASE, 1);
        c.write(g::SH_MEM_APE1_LIMIT, 0);
    }
    select_vm(c, 0);
    // Only context 0 has any of the shared memory on the chip.
    for vmid in 1..16 {
        c.write(g::GDS_VMID0_BASE + 2 * vmid, 0);
        c.write(g::GDS_VMID0_SIZE + 2 * vmid, 0);
        c.write(g::GDS_GWS_VMID0 + vmid, 0);
        c.write(g::GDS_OA_VMID0 + vmid, 0);
    }
    c.write(
        g::PA_SC_FIFO_SIZE,
        [
            (g::PA_SC_FIFO_SIZE__SC_FRONTEND_PRIM_FIFO_SIZE, 0x20),
            (g::PA_SC_FIFO_SIZE__SC_BACKEND_PRIM_FIFO_SIZE, 0x100),
            (g::PA_SC_FIFO_SIZE__SC_HIZ_TILE_FIFO_SIZE, 0x30),
            (g::PA_SC_FIFO_SIZE__SC_EARLYZ_TILE_FIFO_SIZE, 0x130),
        ]
        .iter()
        .fold(0, |v, &(m, f)| field(v, m, f)),
    );
    let ts = [
        g::SPI_ARB_PRIORITY__PIPE_ORDER_TS0,
        g::SPI_ARB_PRIORITY__PIPE_ORDER_TS1,
        g::SPI_ARB_PRIORITY__PIPE_ORDER_TS2,
        g::SPI_ARB_PRIORITY__PIPE_ORDER_TS3,
    ];
    set(c, g::SPI_ARB_PRIORITY, &ts.map(|m| (m, 2)));
    if gcn2 {
        gfx7::constants(c);
    }
    s
}

/// Stops the RLC, the small processor that looks after the others, and resets
/// it: its firmware goes in next.
pub fn stop_rlc(c: &mut impl Card, chip: Island, info: &GcInfo) {
    if chip.gcn1() {
        return gfx6::stop_rlc(c);
    }
    let gcn2 = chip.gcn2();
    if gcn2 {
        c.write(x::RLC_CNTL, 0);
    } else {
        set(c, g::RLC_CNTL, &[(g::RLC_CNTL__RLC_ENABLE_F32, 0)]);
    }
    set(c, g::CP_INT_CNTL_RING0, &[(g::CP_INT_CNTL_RING0__CNTX_BUSY_INT_ENABLE, 0), (g::CP_INT_CNTL_RING0__CNTX_EMPTY_INT_ENABLE, 0)]);
    if !gcn2 {
        set(c, g::CP_INT_CNTL_RING0, &[(g::CP_INT_CNTL_RING0__CMP_BUSY_INT_ENABLE, 0), (g::CP_INT_CNTL_RING0__GFX_IDLE_INT_ENABLE, 0)]);
    }
    let (units, others) = if gcn2 {
        (x::RLC_SERDES_CU_MASTER_BUSY, x::RLC_SERDES_NONCU_MASTER_BUSY)
    } else {
        (g::RLC_SERDES_CU_MASTER_BUSY, g::RLC_SERDES_NONCU_MASTER_BUSY)
    };
    for se in 0..info.se {
        select(c, Some(se));
        poll(c, 100, |c| c.read(units) == 0);
    }
    select(c, None);
    let busy = g::RLC_SERDES_NONCU_MASTER_BUSY__SE_MASTER_BUSY
        | g::RLC_SERDES_NONCU_MASTER_BUSY__GC_MASTER_BUSY
        | if gcn2 {
            x::RLC_SERDES_NONCU_MASTER_BUSY__TC0_MASTER_BUSY | x::RLC_SERDES_NONCU_MASTER_BUSY__TC1_MASTER_BUSY
        } else {
            g::RLC_SERDES_NONCU_MASTER_BUSY__TC0_MASTER_BUSY | g::RLC_SERDES_NONCU_MASTER_BUSY__TC1_MASTER_BUSY
        };
    poll(c, 100, |c| c.read(others) & busy == 0);
    if gcn2 {
        set(c, x::RLC_CGCG_CGLS_CTRL, &[(x::RLC_CGCG_CGLS_CTRL__CGCG_EN, 0), (x::RLC_CGCG_CGLS_CTRL__CGLS_EN, 0)]);
    }
    for on in [1, 0] {
        set(c, g::GRBM_SOFT_RESET, &[(g::GRBM_SOFT_RESET__SOFT_RESET_RLC, on)]);
        c.delay_us(50);
    }
}

pub fn start_rlc(c: &mut impl Card, chip: Island) {
    if chip.gcn1() {
        return gfx6::start_rlc(c);
    }
    if chip.gcn2() {
        c.write(x::RLC_CNTL, g::RLC_CNTL__RLC_ENABLE_F32);
    } else {
        set(c, g::RLC_CNTL, &[(g::RLC_CNTL__RLC_ENABLE_F32, 1)]);
    }
    c.delay_us(50);
}

const HALTS: u32 = g::CP_ME_CNTL__ME_HALT | g::CP_ME_CNTL__PFP_HALT | g::CP_ME_CNTL__CE_HALT;

/// Halts the command processors, graphics and compute.
pub fn halt(c: &mut impl Card, chip: Island) {
    if chip.gcn1() {
        return gfx6::halt(c);
    }
    let old = c.read(g::CP_ME_CNTL);
    c.write(g::CP_ME_CNTL, old | HALTS);
    c.write(g::CP_MEC_CNTL, g::CP_MEC_CNTL__MEC_ME1_HALT | g::CP_MEC_CNTL__MEC_ME2_HALT);
    c.delay_us(50);
}

/// A ring: where it is, its size in dwords, and where the chip writes how far
/// it has read and could read how far to go.
pub struct Ring {
    pub at: u64,
    pub dwords: u32,
    pub rptr: u64,
    pub wptr: u64,
}

/// `gfx_v8_0_cp_gfx_resume`: the graphics ring, empty, and its processors
/// started.
pub fn start_ring(c: &mut impl Card, chip: Island, ring: &Ring) {
    if chip.gcn1() {
        return gfx6::start_ring(c, ring);
    }
    let gcn2 = chip.gcn2();
    if gcn2 {
        gfx7::before_ring(c, chip);
    }
    c.write(g::CP_RB_WPTR_DELAY, 0);
    c.write(g::CP_RB_VMID, 0);
    let size = (ring.dwords / 2).ilog2();
    let v = field(0, g::CP_RB0_CNTL__RB_BUFSZ, size);
    let v = if gcn2 {
        // The read pointer is written out every page.
        field(v, g::CP_RB0_CNTL__RB_BLKSZ, 9)
    } else {
        let more = [(g::CP_RB0_CNTL__RB_BLKSZ, size - 2), (g::CP_RB0_CNTL__MTYPE, 3), (g::CP_RB0_CNTL__MIN_IB_AVAILSZ, 1)];
        more.iter().fold(v, |v, &(m, f)| field(v, m, f))
    };
    c.write(g::CP_RB0_CNTL, v);
    c.write(g::CP_RB0_CNTL, v | g::CP_RB0_CNTL__RB_RPTR_WR_ENA);
    c.write(g::CP_RB0_WPTR, 0);
    c.write(g::CP_RB0_RPTR_ADDR, lo(ring.rptr));
    c.write(g::CP_RB0_RPTR_ADDR_HI, hi(ring.rptr) & 0xff);
    c.write(g::CP_RB_WPTR_POLL_ADDR_LO, lo(ring.wptr));
    c.write(g::CP_RB_WPTR_POLL_ADDR_HI, hi(ring.wptr));
    c.delay_us(1000);
    c.write(g::CP_RB0_CNTL, v);
    c.write(g::CP_RB0_BASE, lo(ring.at >> 8));
    c.write(g::CP_RB0_BASE_HI, hi(ring.at >> 8));
    if !gcn2 {
        set(c, g::CP_RB_DOORBELL_CONTROL, &[(g::CP_RB_DOORBELL_CONTROL__DOORBELL_EN, 0)]);
    }
    if !chip.inside() && !gcn2 {
        c.write(CP_RB_DOORBELL_RANGE_LOWER, 0);
        c.write(CP_RB_DOORBELL_RANGE_UPPER, 0x7f_fffc);
    }
    c.write(g::CP_MAX_CONTEXT, 7);
    c.write(g::CP_ENDIAN_SWAP, 0);
    c.write(g::CP_DEVICE_ID, 1);
    let old = c.read(g::CP_ME_CNTL);
    c.write(g::CP_ME_CNTL, old & !HALTS);
    c.delay_us(50);
}
const CP_RB_DOORBELL_RANGE_LOWER: u32 = 0x305a;
const CP_RB_DOORBELL_RANGE_UPPER: u32 = 0x305b;

/// `sdma_v3_0_gfx_resume`: the first copier's ring, empty, and its processor
/// started.
pub fn start_sdma(c: &mut impl Card, chip: Island, ring: &Ring, addr_config: u32) {
    if chip.gcn1() {
        return gfx6::start_dma(c, ring);
    }
    let gcn2 = chip.gcn2();
    let switch = |c: &mut _, on| {
        set(c, g::SDMA0_CNTL, &[(g::SDMA0_CNTL__AUTO_CTXSW_ENABLE, on)]);
        if !gcn2 {
            set(c, g::SDMA0_CNTL, &[(g::SDMA0_CNTL__ATC_L1_ENABLE, 1)]);
        }
    };
    switch(c, 0);
    stop_sdma(c, chip);
    for vmid in 0..16 {
        select_vm(c, vmid);
        c.write(g::SDMA0_GFX_VIRTUAL_ADDR, 0);
        c.write(g::SDMA0_GFX_APE1_CNTL, 0);
    }
    select_vm(c, 0);
    c.write(g::SDMA0_TILING_CONFIG, addr_config & 0x70);
    c.write(g::SDMA0_SEM_WAIT_FAIL_TIMER_CNTL, 0);
    if gcn2 {
        c.write(x::SDMA0_SEM_INCOMPLETE_TIMER_CNTL, 0);
    }
    let old = if gcn2 { 0 } else { c.read(g::SDMA0_GFX_RB_CNTL) };
    let v = field(old, g::SDMA0_GFX_RB_CNTL__RB_SIZE, ring.dwords.ilog2());
    c.write(g::SDMA0_GFX_RB_CNTL, v);
    for reg in [g::SDMA0_GFX_RB_RPTR, g::SDMA0_GFX_RB_WPTR, g::SDMA0_GFX_IB_RPTR, g::SDMA0_GFX_IB_OFFSET] {
        c.write(reg, 0);
    }
    c.write(g::SDMA0_GFX_RB_RPTR_ADDR_HI, hi(ring.rptr));
    c.write(g::SDMA0_GFX_RB_RPTR_ADDR_LO, lo(ring.rptr) & !3);
    let v = field(v, g::SDMA0_GFX_RB_CNTL__RPTR_WRITEBACK_ENABLE, 1);
    c.write(g::SDMA0_GFX_RB_BASE, lo(ring.at >> 8));
    c.write(g::SDMA0_GFX_RB_BASE_HI, hi(ring.at >> 8));
    if !gcn2 {
        set(c, g::SDMA0_GFX_DOORBELL, &[(g::SDMA0_GFX_DOORBELL__ENABLE, 0)]);
        c.write(SDMA0_GFX_RB_WPTR_POLL_ADDR_LO, lo(ring.wptr));
        c.write(SDMA0_GFX_RB_WPTR_POLL_ADDR_HI, hi(ring.wptr));
        set(c, g::SDMA0_GFX_RB_WPTR_POLL_CNTL, &[(1, 0)]);
    }
    c.write(g::SDMA0_GFX_RB_CNTL, field(v, g::SDMA0_GFX_RB_CNTL__RB_ENABLE, 1));
    set(c, g::SDMA0_GFX_IB_CNTL, &[(g::SDMA0_GFX_IB_CNTL__IB_ENABLE, 1)]);
    set(c, g::SDMA0_F32_CNTL, &[(g::SDMA0_F32_CNTL__HALT, 0)]);
    switch(c, 1);
}
const SDMA0_GFX_RB_WPTR_POLL_ADDR_HI: u32 = 0x3486;
const SDMA0_GFX_RB_WPTR_POLL_ADDR_LO: u32 = 0x3487;

pub fn stop_sdma(c: &mut impl Card, chip: Island) {
    if chip.gcn1() {
        return gfx6::stop_dma(c);
    }
    set(c, g::SDMA0_GFX_RB_CNTL, &[(g::SDMA0_GFX_RB_CNTL__RB_ENABLE, 0)]);
    set(c, g::SDMA0_GFX_IB_CNTL, &[(g::SDMA0_GFX_IB_CNTL__IB_ENABLE, 0)]);
    set(c, g::SDMA0_F32_CNTL, &[(g::SDMA0_F32_CNTL__HALT, 1)]);
}

/// The counter behind the timestamps.
pub fn clock(c: &mut impl Card, chip: Island) -> u64 {
    if chip.gcn1() {
        return gfx6::clock(c);
    }
    let (capture, low, high) = if chip.gcn2() {
        (x::RLC_CAPTURE_GPU_CLOCK_COUNT, x::RLC_GPU_CLOCK_COUNT_LSB, x::RLC_GPU_CLOCK_COUNT_MSB)
    } else {
        (g::RLC_CAPTURE_GPU_CLOCK_COUNT, g::RLC_GPU_CLOCK_COUNT_LSB, g::RLC_GPU_CLOCK_COUNT_MSB)
    };
    c.write(capture, 1);
    u64::from(c.read(low)) | u64::from(c.read(high)) << 32
}

// ---------------------------------------------------------------------------
// Packets
// ---------------------------------------------------------------------------

/// The copier's packets: writes `v`, and zeroes `bytes`. Counts are the counts,
/// not one less as on later chips.
pub fn sdma_write(chip: Island, at: u64, v: u32) -> [u32; 5] {
    if chip.gcn1() {
        return gfx6::dma_write(at, v);
    }
    [2, lo(at), hi(at), 1, v]
}
pub fn sdma_zero(chip: Island, at: u64, bytes: u32) -> [u32; 5] {
    if chip.gcn1() {
        return gfx6::dma_zero(at, bytes);
    }
    [0xb, lo(at), hi(at), 0, bytes]
}
/// The most one of them zeroes.
pub fn sdma_fill_max(chip: Island) -> u32 {
    if chip.gcn1() {
        gfx6::DMA_FILL_MAX
    } else {
        0x3f_f000
    }
}
/// What rounds up the copier's ring and does nothing.
pub fn sdma_nop(chip: Island) -> u32 {
    if chip.gcn1() {
        gfx6::DMA_NOP
    } else {
        0
    }
}
/// The register with the copier's write pointer.
pub fn sdma_wptr(chip: Island) -> u32 {
    if chip.gcn1() {
        y::DMA_RB_WPTR
    } else {
        g::SDMA0_GFX_RB_WPTR
    }
}

const TCL1: u32 = 1 << 22;
const TC: u32 = 1 << 23;
const TC_WB: u32 = 1 << 18;
const SH_KCACHE: u32 = 1 << 27;
const SH_ICACHE: u32 = 1 << 29;

impl Pm4 {
    /// What a context starts from, with the rasterizer's configuration.
    pub fn clear_state8(&mut self, chip: Island) {
        if chip.gcn1() {
            self.initialize6();
        }
        self.pkt(PREAMBLE_CNTL, &[2 << 28]);
        self.pkt(CONTEXT_CONTROL, &[0x8000_0000, 0x8000_0000]);
        let state = match chip.version().0 {
            6 => y::CLEAR_STATE,
            7 => x::CLEAR_STATE,
            _ => g::CLEAR_STATE,
        };
        for (reg, values) in state {
            self.0.push(pkt3(SET_CONTEXT_REG, values.len() as u32));
            self.0.push(reg - CONTEXT_REG_START);
            self.0.extend_from_slice(values);
        }
        let [a, b] = chip.raster();
        let raster = [g::PA_SC_RASTER_CONFIG - CONTEXT_REG_START, a, b];
        self.pkt(SET_CONTEXT_REG, if chip.gcn1() { &raster[..2] } else { &raster });
        self.pkt(PREAMBLE_CNTL, &[3 << 28]);
        self.pkt(CLEAR_STATE, &[0]);
        if chip.gcn1() || chip.gcn2() {
            // How many vertices are used again, and how many let go at once.
            self.pkt(SET_CONTEXT_REG, &[0x316, 0xe, 0x10]);
        }
    }

    /// Gives context `vmid` its page tables and waits until the old ones are
    /// forgotten, by the front end too.
    pub fn vm_flush8(&mut self, chip: Island, vmid: u32, root: u64) {
        if chip.gcn1() {
            return self.vm_flush6(vmid, root);
        }
        self.write_reg(root_register(vmid), (root >> 12) as u32);
        self.write_reg(g::VM_INVALIDATE_REQUEST, 1 << vmid);
        self.pkt(WAIT_REG_MEM, &[0, g::VM_INVALIDATE_REQUEST, 0, 0, 0, 0x20]);
        self.pkt(PFP_SYNC_ME, &[0]);
        self.switch_buffer();
        self.switch_buffer();
    }

    /// What the processor wrote into video memory is there to be read.
    pub fn hdp_flush8(&mut self, chip: Island) {
        if chip.gcn1() {
            return self.hdp_flush6();
        }
        let done = g::GPU_HDP_FLUSH_DONE__CP0;
        self.pkt(WAIT_REG_MEM, &[1 << 6 | 3 | 1 << 8, g::GPU_HDP_FLUSH_REQ, g::GPU_HDP_FLUSH_DONE, done, done, 0x20]);
    }

    /// The vertices of the previous context are through.
    pub fn vgt_flush8(&mut self) {
        self.pkt(EVENT_WRITE, &[0xf | 4 << 8]);
        self.pkt(EVENT_WRITE, &[0x24]);
    }

    pub fn mem_sync8(&mut self, chip: Island) {
        // The last cache of GCN 1 and 2 holds nothing the memory does not.
        let written = if chip.gcn1() || chip.gcn2() { 0 } else { TC_WB };
        self.pkt(SURFACE_SYNC, &[TCL1 | TC | written | SH_KCACHE | SH_ICACHE, u32::MAX, 0, 0xa]);
    }

    /// Writes `v` once everything before is drawn and out of the caches. The
    /// chip may forget the caches of the first of these events: there are two.
    pub fn fence8(&mut self, chip: Island, at: u64, v: u32) {
        if chip.gcn1() {
            return self.fence6(at, v);
        }
        let written = if chip.gcn2() { 0 } else { 1 << 15 };
        let caches = written | 1 << 16 | 1 << 17;
        for v in [v.wrapping_sub(1), v] {
            self.pkt(EVENT_WRITE_EOP, &[caches | 0x14 | 5 << 8, lo(at) & !3, hi(at) & 0xffff | 1 << 29, v, 0]);
        }
    }
}

#[cfg(test)]
#[path = "gfx8_test.rs"]
pub(crate) mod tests;
