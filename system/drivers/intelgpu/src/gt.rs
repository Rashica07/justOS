//! Intel integrated graphics, the parts that need no hardware: which chip a
//! PCI id is, how the graphics control word in configuration space is read,
//! the global GTT entries, the engine commands the driver writes into a
//! ring, and the logical ring context (the memory image an engine loads
//! when the driver submits work through the execlists).
//!
//! The register numbers and layouts follow the public Intel Graphics
//! Programmer's Reference Manuals and the Linux i915 driver
//! (i915_pciids.h, intel_gt_regs.h, intel_engine_regs.h, intel_lrc.c,
//! intel_ggtt.c), MIT licensed; written again in Rust for justOS.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::vec::Vec;

/// A chip family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Skylake,
    Broxton,
    KabyLake,
    GeminiLake,
    CoffeeLake,
    CometLake,
    IceLake,
    ElkhartLake,
    TigerLake,
    RocketLake,
    AlderLakeS,
    AlderLakeP,
    AlderLakeN,
    RaptorLakeS,
    RaptorLakeP,
    MeteorLake,
    ArrowLake,
    LunarLake,
}

/// What the driver needs to know about a chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Platform {
    pub family: Family,
    /// The graphics IP version: 9, 11, 12, or 12.7 for Meteor Lake (as 127)
    /// and 20 for Lunar Lake.
    pub graphics: u32,
}

impl Platform {
    pub fn name(&self) -> &'static str {
        match self.family {
            Family::Skylake => "Skylake",
            Family::Broxton => "Apollo Lake",
            Family::KabyLake => "Kaby Lake",
            Family::GeminiLake => "Gemini Lake",
            Family::CoffeeLake => "Coffee Lake",
            Family::CometLake => "Comet Lake",
            Family::IceLake => "Ice Lake",
            Family::ElkhartLake => "Elkhart Lake / Jasper Lake",
            Family::TigerLake => "Tiger Lake",
            Family::RocketLake => "Rocket Lake",
            Family::AlderLakeS => "Alder Lake-S",
            Family::AlderLakeP => "Alder Lake-P",
            Family::AlderLakeN => "Alder Lake-N",
            Family::RaptorLakeS => "Raptor Lake-S",
            Family::RaptorLakeP => "Raptor Lake-P",
            Family::MeteorLake => "Meteor Lake",
            Family::ArrowLake => "Arrow Lake",
            Family::LunarLake => "Lunar Lake",
        }
    }

    /// The marketing name of the graphics.
    pub fn graphics_name(&self) -> &'static str {
        match self.graphics {
            9 => "Intel HD/UHD Graphics (Gen9)",
            11 => "Intel UHD/Iris Plus Graphics (Gen11)",
            12 => "Intel UHD/Iris Xe Graphics (Xe-LP)",
            127 => "Intel Arc Graphics (Xe-LPG)",
            _ => "Intel Arc Graphics (Xe2)",
        }
    }

    /// The Mesa drivers for this chip: OpenGL, Vulkan.
    pub fn mesa(&self) -> (&'static str, &'static str) {
        ("iris", "anv")
    }

    /// Whether the driver may submit work itself through the execlists;
    /// Meteor Lake and later only take work through the GuC firmware.
    pub fn execlists(&self) -> bool {
        self.graphics <= 12
    }

    /// The offsets of the first registers of the render engine's context
    /// image, which differ by generation.
    fn rcs_ring_regs(&self) -> &'static [u16] {
        match self.graphics {
            9 => &[0x244, 0x034, 0x030, 0x038, 0x03c, 0x168, 0x140, 0x110, 0x11c, 0x114, 0x118, 0x1c0, 0x1c4, 0x1c8],
            11 => &[0x244, 0x034, 0x030, 0x038, 0x03c, 0x168, 0x140, 0x110, 0x11c, 0x114, 0x118, 0x1c0, 0x1c4, 0x1c8, 0x180],
            _ => &[0x244, 0x034, 0x030, 0x038, 0x03c, 0x168, 0x140, 0x110, 0x1c0, 0x1c4, 0x1c8, 0x180, 0x2b4],
        }
    }
}

const fn p(family: Family, graphics: u32) -> Platform {
    Platform { family, graphics }
}

/// The chips, by PCI device id (vendor 8086).
pub const IDS: &[(u16, Platform)] = &{
    use Family::*;
    const SKL: Platform = p(Skylake, 9);
    const BXT: Platform = p(Broxton, 9);
    const KBL: Platform = p(KabyLake, 9);
    const GLK: Platform = p(GeminiLake, 9);
    const CFL: Platform = p(CoffeeLake, 9);
    const CML: Platform = p(CometLake, 9);
    const ICL: Platform = p(IceLake, 11);
    const EHL: Platform = p(ElkhartLake, 11);
    const TGL: Platform = p(TigerLake, 12);
    const RKL: Platform = p(RocketLake, 12);
    const ADLS: Platform = p(AlderLakeS, 12);
    const ADLP: Platform = p(AlderLakeP, 12);
    const ADLN: Platform = p(AlderLakeN, 12);
    const RPLS: Platform = p(RaptorLakeS, 12);
    const RPLP: Platform = p(RaptorLakeP, 12);
    const MTL: Platform = p(MeteorLake, 127);
    const ARL: Platform = p(ArrowLake, 127);
    const LNL: Platform = p(LunarLake, 20);
    [
        (0x1902, SKL), (0x1906, SKL), (0x190A, SKL), (0x190B, SKL), (0x190E, SKL), (0x1912, SKL), (0x1913, SKL),
        (0x1915, SKL), (0x1916, SKL), (0x1917, SKL), (0x191A, SKL), (0x191B, SKL), (0x191D, SKL), (0x191E, SKL),
        (0x1921, SKL), (0x1923, SKL), (0x1926, SKL), (0x1927, SKL), (0x192A, SKL), (0x192B, SKL), (0x192D, SKL),
        (0x1932, SKL), (0x193A, SKL), (0x193B, SKL), (0x193D, SKL),
        (0x0A84, BXT), (0x1A84, BXT), (0x1A85, BXT), (0x5A84, BXT), (0x5A85, BXT),
        (0x5902, KBL), (0x5906, KBL), (0x5908, KBL), (0x590A, KBL), (0x590B, KBL), (0x590E, KBL), (0x5912, KBL),
        (0x5913, KBL), (0x5915, KBL), (0x5916, KBL), (0x5917, KBL), (0x591A, KBL), (0x591B, KBL), (0x591C, KBL),
        (0x591D, KBL), (0x591E, KBL), (0x5921, KBL), (0x5923, KBL), (0x5926, KBL), (0x5927, KBL), (0x593B, KBL),
        (0x87C0, KBL), (0x87CA, CFL),
        (0x3184, GLK), (0x3185, GLK),
        (0x3E90, CFL), (0x3E91, CFL), (0x3E92, CFL), (0x3E93, CFL), (0x3E94, CFL), (0x3E96, CFL), (0x3E98, CFL),
        (0x3E99, CFL), (0x3E9A, CFL), (0x3E9B, CFL), (0x3E9C, CFL), (0x3EA0, CFL), (0x3EA1, CFL), (0x3EA2, CFL),
        (0x3EA3, CFL), (0x3EA4, CFL), (0x3EA5, CFL), (0x3EA6, CFL), (0x3EA7, CFL), (0x3EA8, CFL), (0x3EA9, CFL),
        (0x9B21, CML), (0x9B41, CML), (0x9BA2, CML), (0x9BA4, CML), (0x9BA5, CML), (0x9BA8, CML), (0x9BAA, CML),
        (0x9BAC, CML), (0x9BC2, CML), (0x9BC4, CML), (0x9BC5, CML), (0x9BC6, CML), (0x9BC8, CML), (0x9BCA, CML),
        (0x9BCC, CML), (0x9BE6, CML), (0x9BF6, CML),
        (0x8A50, ICL), (0x8A51, ICL), (0x8A52, ICL), (0x8A53, ICL), (0x8A54, ICL), (0x8A56, ICL), (0x8A57, ICL),
        (0x8A58, ICL), (0x8A59, ICL), (0x8A5A, ICL), (0x8A5B, ICL), (0x8A5C, ICL), (0x8A70, ICL), (0x8A71, ICL),
        (0x4541, EHL), (0x4551, EHL), (0x4555, EHL), (0x4557, EHL), (0x4570, EHL), (0x4571, EHL),
        (0x4E51, EHL), (0x4E55, EHL), (0x4E57, EHL), (0x4E61, EHL), (0x4E71, EHL),
        (0x9A40, TGL), (0x9A49, TGL), (0x9A59, TGL), (0x9A60, TGL), (0x9A68, TGL), (0x9A70, TGL), (0x9A78, TGL),
        (0x9AC0, TGL), (0x9AC9, TGL), (0x9AD9, TGL), (0x9AF8, TGL),
        (0x4C80, RKL), (0x4C8A, RKL), (0x4C8B, RKL), (0x4C8C, RKL), (0x4C90, RKL), (0x4C9A, RKL),
        (0x4680, ADLS), (0x4682, ADLS), (0x4688, ADLS), (0x468A, ADLS), (0x468B, ADLS), (0x4690, ADLS),
        (0x4692, ADLS), (0x4693, ADLS),
        (0x46A0, ADLP), (0x46A1, ADLP), (0x46A2, ADLP), (0x46A3, ADLP), (0x46A6, ADLP), (0x46A8, ADLP),
        (0x46AA, ADLP), (0x462A, ADLP), (0x4626, ADLP), (0x4628, ADLP), (0x46B0, ADLP), (0x46B1, ADLP),
        (0x46B2, ADLP), (0x46B3, ADLP), (0x46C0, ADLP), (0x46C1, ADLP), (0x46C2, ADLP), (0x46C3, ADLP),
        (0x46D0, ADLN), (0x46D1, ADLN), (0x46D2, ADLN), (0x46D3, ADLN), (0x46D4, ADLN),
        (0xA780, RPLS), (0xA781, RPLS), (0xA782, RPLS), (0xA783, RPLS), (0xA788, RPLS), (0xA789, RPLS),
        (0xA78A, RPLS), (0xA78B, RPLS),
        (0xA7A0, RPLP), (0xA7A1, RPLP), (0xA7A8, RPLP), (0xA7A9, RPLP), (0xA720, RPLP), (0xA721, RPLP),
        (0xA7AA, RPLP), (0xA7AB, RPLP), (0xA7AC, RPLP), (0xA7AD, RPLP),
        (0x7D40, MTL), (0x7D45, MTL), (0x7D55, MTL), (0x7D60, MTL), (0x7DD5, MTL),
        (0x7D41, ARL), (0x7D51, ARL), (0x7D67, ARL), (0x7DD1, ARL),
        (0x6420, LNL), (0x64A0, LNL), (0x64B0, LNL),
    ]
};

pub fn platform(device: u16) -> Option<Platform> {
    IDS.iter().find(|(id, _)| *id == device).map(|(_, p)| *p)
}

// ----------------------------------------------------------------------------
// Configuration space

/// The graphics control word (16 bits).
pub const GMCH_CTRL: u16 = 0x50;
/// Base of stolen memory: 32 bits before Gen11, 64 bits from Gen11 on.
pub const BDSM: u16 = 0x5C;
pub const BDSM_GEN11: u16 = 0xC0;

/// The size of the global GTT's page table (the "GTT stolen memory"),
/// from the graphics control word.
pub fn gsm_size(gmch_ctrl: u16) -> u64 {
    match (gmch_ctrl >> 6) & 3 {
        0 => 0,
        n => 1 << (20 + n),
    }
}

/// The size of the stolen memory the firmware gave the graphics.
pub fn stolen_size(gmch_ctrl: u16) -> u64 {
    let gms = (gmch_ctrl >> 8) as u64 & 0xFF;
    if gms < 0xF0 {
        gms * (32 << 20)
    } else {
        (gms - 0xF0 + 1) * (4 << 20)
    }
}

/// A global GTT entry mapping a page of system memory.
pub fn ggtt_pte(phys: u64) -> u64 {
    (phys & 0x7F_FFFF_F000) | 1
}

/// The physical page a global GTT entry maps, if it is present.
pub fn pte_page(pte: u64) -> Option<u64> {
    (pte & 1 != 0).then_some(pte & 0x7F_FFFF_F000)
}

// ----------------------------------------------------------------------------
// Registers (offsets in the first BAR)

pub mod reg {
    /// Base of the render engine's registers.
    pub const RCS_BASE: usize = 0x2000;
    pub const RING_TAIL: usize = 0x30;
    pub const RING_HEAD: usize = 0x34;
    pub const RING_START: usize = 0x38;
    pub const RING_CTL: usize = 0x3C;
    pub const RING_IPEHR: usize = 0x68;
    pub const RING_ACTHD: usize = 0x74;
    pub const RING_HWS_PGA: usize = 0x80;
    pub const RING_HWSTAM: usize = 0x98;
    pub const RING_MI_MODE: usize = 0x9C;
    pub const RING_RESET_CTL: usize = 0xD0;
    pub const RING_INSTDONE: usize = 0x6C;
    pub const RING_ELSP: usize = 0x230;
    pub const RING_EXECLIST_STATUS_LO: usize = 0x234;
    pub const RING_EXECLIST_STATUS_HI: usize = 0x238;
    pub const RING_CONTEXT_STATUS_PTR: usize = 0x3A0;
    pub const RING_MODE: usize = 0x29C;
    pub const RING_EXECLIST_SQ_LO: usize = 0x510;
    pub const RING_EXECLIST_SQ_HI: usize = 0x514;
    pub const RING_EXECLIST_CONTROL: usize = 0x550;
    pub const RING_TIMESTAMP: usize = 0x358;

    /// MI_MODE: the engine stops at the next command.
    pub const STOP_RING: u32 = 1 << 8;
    /// GFX_MODE before Gen11: execlists instead of the legacy ring.
    pub const GFX_RUN_LIST_ENABLE: u32 = 1 << 15;
    /// GFX_MODE from Gen11 on.
    pub const GEN11_GFX_DISABLE_LEGACY_MODE: u32 = 1 << 3;
    pub const RESET_CTL_REQUEST_RESET: u32 = 1 << 0;
    pub const RESET_CTL_READY_TO_RESET: u32 = 1 << 1;

    /// The GT's reset domains.
    pub const GDRST: usize = 0x941C;
    pub const GRDOM_RENDER: u32 = 1 << 1;

    pub const FORCEWAKE_RENDER: usize = 0xA278;
    pub const FORCEWAKE_ACK_RENDER: usize = 0x0D84;
    pub const FORCEWAKE_GT: usize = 0xA188;
    pub const FORCEWAKE_ACK_GT: usize = 0x13_0044;
    pub const FORCEWAKE_KERNEL: u32 = 1 << 0;

    /// Flushes the GPU's view of the global GTT after entries change.
    pub const GFX_FLSH_CNTL: usize = 0x10_1008;

    /// The frequencies the chip can run at, in units of 50 MHz.
    pub const RP_STATE_CAP: usize = 0x14_0000 + 0x5998;

    pub const GEN8_FUSE2: usize = 0x9120;
    pub const GEN11_EU_DISABLE: usize = 0x9134;
    pub const GEN11_GT_SLICE_ENABLE: usize = 0x9138;
    pub const GEN11_GT_SUBSLICE_DISABLE: usize = 0x913C;
    pub const GEN11_GT_VEBOX_VDBOX_DISABLE: usize = 0x9140;

    /// Display: per pipe, 0x1000 apart.
    pub const PIPESRC: usize = 0x6_001C;
    pub const TRANSCONF: usize = 0x7_0008;
    pub const PLANE_CTL: usize = 0x7_0180;
    pub const PLANE_STRIDE: usize = 0x7_0188;
    pub const PLANE_SIZE: usize = 0x7_0190;
    pub const PLANE_SURF: usize = 0x7_019C;
    pub const PIPE_STRIDE: usize = 0x1000;
}

/// A masked register write: the upper half says which bits change.
pub const fn masked_enable(bits: u32) -> u32 {
    bits << 16 | bits
}

pub const fn masked_disable(bits: u32) -> u32 {
    bits << 16
}

// ----------------------------------------------------------------------------
// Commands

pub const MI_NOOP: u32 = 0;
pub const MI_USER_INTERRUPT: u32 = 0x02 << 23;
pub const MI_BATCH_BUFFER_END: u32 = 0x0A << 23;
const MI_LOAD_REGISTER_IMM: u32 = 0x22 << 23;
const MI_LRI_FORCE_POSTED: u32 = 1 << 12;
const MI_LRI_LRM_CS_MMIO: u32 = 1 << 19;
const MI_STORE_DATA_IMM: u32 = 0x20 << 23;
const MI_USE_GGTT: u32 = 1 << 22;
const MI_STORE_REGISTER_MEM: u32 = 0x24 << 23;

/// Stores `value` at global GTT address `addr` (4-byte aligned).
pub fn store_dword(addr: u32, value: u32) -> [u32; 4] {
    [MI_STORE_DATA_IMM | MI_USE_GGTT | 2, addr, 0, value]
}

/// Stores register `reg` at global GTT address `addr`.
pub fn store_register(reg: u32, addr: u32) -> [u32; 4] {
    [MI_STORE_REGISTER_MEM | MI_USE_GGTT | 2, reg, addr, 0]
}

const MI_BATCH_BUFFER_START: u32 = 0x31 << 23;
/// MI_BATCH_BUFFER_START: the address is in the context's own page tables.
const MI_BB_PPGTT: u32 = 1 << 8;

/// Stores `value` at `addr` in the context's own page tables.
pub fn store_dword_ppgtt(addr: u64, value: u32) -> [u32; 4] {
    [MI_STORE_DATA_IMM | 2, addr as u32, (addr >> 32) as u32, value]
}

/// Runs the batch buffer at `addr` in the context's own page tables.
pub fn batch_start(addr: u64) -> [u32; 3] {
    [MI_BATCH_BUFFER_START | MI_BB_PPGTT | 1, addr as u32, (addr >> 32) as u32]
}

/// An entry of the per-process page tables (any level): present, writable.
pub fn ppgtt_entry(phys: u64) -> u64 {
    (phys & 0x7F_FFFF_F000) | 3
}

/// The four table indices (PML4, PDP, PD, PT) of a 48-bit address.
pub fn ppgtt_indices(addr: u64) -> [usize; 4] {
    [(addr >> 39) as usize & 511, (addr >> 30) as usize & 511, (addr >> 21) as usize & 511, (addr >> 12) as usize & 511]
}

// ----------------------------------------------------------------------------
// Contexts

/// Dwords of the register state, where the values the driver sets are.
pub mod ctx {
    pub const CONTEXT_CONTROL: usize = 0x03;
    pub const RING_HEAD: usize = 0x05;
    pub const RING_TAIL: usize = 0x07;
    pub const RING_START: usize = 0x09;
    pub const RING_CTL: usize = 0x0B;
    pub const BB_STATE: usize = 0x11;
    pub const TIMESTAMP: usize = 0x23;
    pub const PDP0_UDW: usize = 0x31;
    pub const PDP0_LDW: usize = 0x33;
}

/// The page of the context image the register state starts on; the first
/// is the per-process status page.
pub const LRC_STATE_PAGE: usize = 1;
/// Pages of a render engine context image (Gen12 needs 22 after the status
/// page; Gen9 and Gen11 fewer).
pub const LRC_PAGES: usize = 23;

const CTX_CTRL_ENGINE_CTX_RESTORE_INHIBIT: u32 = 1 << 0;
const CTX_CTRL_RS_CTX_ENABLE: u32 = 1 << 1;
const CTX_CTRL_ENGINE_CTX_SAVE_INHIBIT: u32 = 1 << 2;
const CTX_CTRL_INHIBIT_SYN_CTX_SWITCH: u32 = 1 << 3;
const RING_BB_PPGTT: u32 = 1 << 5;
const RING_VALID: u32 = 1;

/// The register state of a fresh render context: the ring context and the
/// page table pointers, laid out the way the engine saves them, with
/// everything else left to the engine (its restore is inhibited, so the
/// engine starts from its reset state).
pub fn lrc_state(plat: &Platform, ring: u32, ring_size: u32, tail: u32, pml4: u64) -> Vec<u32> {
    let mut s = Vec::new();
    let lri = |n: usize, posted: bool| {
        let mut h = MI_LOAD_REGISTER_IMM | (2 * n as u32 - 1);
        if posted {
            h |= MI_LRI_FORCE_POSTED;
        }
        if plat.graphics >= 11 {
            h |= MI_LRI_LRM_CS_MMIO;
        }
        h
    };
    let base = reg::RCS_BASE as u32;
    s.push(MI_NOOP);
    let regs = plat.rcs_ring_regs();
    s.push(lri(regs.len(), true));
    for &r in regs {
        s.push(base + r as u32);
        s.push(0);
    }
    // Padding up to the second block, which always starts at dword 0x21.
    while s.len() < 0x21 {
        s.push(MI_NOOP);
    }
    s.push(lri(9, true));
    for r in [0x3a8u32, 0x28c, 0x288, 0x284, 0x280, 0x27c, 0x278, 0x274, 0x270] {
        s.push(base + r);
        s.push(0);
    }
    s.push(if plat.graphics >= 11 { MI_BATCH_BUFFER_END | 1 } else { MI_BATCH_BUFFER_END });

    let mut ctl = masked_enable(CTX_CTRL_INHIBIT_SYN_CTX_SWITCH | CTX_CTRL_ENGINE_CTX_RESTORE_INHIBIT);
    if plat.graphics < 11 {
        ctl |= masked_disable(CTX_CTRL_ENGINE_CTX_SAVE_INHIBIT | CTX_CTRL_RS_CTX_ENABLE);
    }
    s[ctx::CONTEXT_CONTROL] = ctl;
    s[ctx::RING_HEAD] = 0;
    s[ctx::RING_TAIL] = tail;
    s[ctx::RING_START] = ring;
    s[ctx::RING_CTL] = ((ring_size - 4096) & 0x1F_F000) | RING_VALID;
    s[ctx::BB_STATE] = RING_BB_PPGTT;
    s[ctx::PDP0_UDW] = (pml4 >> 32) as u32;
    s[ctx::PDP0_LDW] = pml4 as u32;
    s
}

/// CONTEXT_CONTROL for the next submissions of a context the engine has
/// saved: it loads its state back.
pub fn context_control_restore(plat: &Platform) -> u32 {
    let mut ctl = masked_enable(CTX_CTRL_INHIBIT_SYN_CTX_SWITCH) | masked_disable(CTX_CTRL_ENGINE_CTX_RESTORE_INHIBIT);
    if plat.graphics < 11 {
        ctl |= masked_disable(CTX_CTRL_ENGINE_CTX_SAVE_INHIBIT | CTX_CTRL_RS_CTX_ENABLE);
    }
    ctl
}

/// The descriptor that submits a context: its image at global GTT address
/// `lrca`, with 4-level page tables, privileged (so it may use the global
/// GTT), with software id `id`.
pub fn descriptor(plat: &Platform, lrca: u32, id: u32) -> u64 {
    const VALID: u64 = 1;
    const ADDRESSING_64B: u64 = 3 << 3;
    const L3LLC_COHERENT: u64 = 1 << 5;
    const PRIVILEGE: u64 = 1 << 8;
    let low = VALID | ADDRESSING_64B | L3LLC_COHERENT | PRIVILEGE | (lrca as u64 & 0xFFFF_F000);
    if plat.graphics >= 11 {
        low | ((id as u64 & 0x7FF) << 37)
    } else {
        low | ((id as u64 & 0x1F_FFFF) << 32)
    }
}

/// The status page dword the engine writes its context switch events to,
/// and where it says how far it wrote.
pub fn csb_index(plat: &Platform) -> (usize, usize) {
    if plat.graphics >= 11 {
        (0x10, 0x2F)
    } else {
        (0x10, 0x1F)
    }
}

/// The units, subslices and frequencies, read from the fuses.
#[derive(Debug, PartialEq, Eq)]
pub struct Topology {
    pub slices: u32,
    pub subslices: u32,
    pub eus: u32,
}

/// Gen12: the enabled dual subslices and the disabled pairs of EUs.
pub fn topology_gen12(dss_enable: u32, eu_disable: u32) -> Topology {
    let dss = dss_enable.count_ones();
    let pairs = 8 - (eu_disable & 0xFF).count_ones();
    Topology { slices: 1, subslices: dss, eus: dss * pairs * 2 }
}

/// Gen11: one slice, subslices given as disabled, 8 EUs each.
pub fn topology_gen11(subslice_disable: u32, eu_disable: u32) -> Topology {
    let ss = 8 - (subslice_disable & 0xFF).count_ones();
    let eus = 8 - (eu_disable & 0xFF).count_ones();
    Topology { slices: 1, subslices: ss, eus: ss * eus }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ids() {
        assert_eq!(platform(0x9A49).unwrap().family, Family::TigerLake);
        assert_eq!(platform(0x46A6).unwrap().graphics, 12);
        assert_eq!(platform(0x3E92).unwrap().name(), "Coffee Lake");
        assert!(platform(0x7D55).is_some_and(|p| !p.execlists()));
        assert!(platform(0x1234).is_none());
        // No id twice.
        for (i, (a, _)) in IDS.iter().enumerate() {
            assert!(IDS[i + 1..].iter().all(|(b, _)| a != b), "{a:#x} twice");
        }
    }

    #[test]
    fn graphics_control_word() {
        // A typical Tiger Lake: GGMS 3 (8 MiB of entries), GMS 0x05 (160 MiB).
        let ctrl = 0x05C0;
        assert_eq!(gsm_size(ctrl), 8 << 20);
        assert_eq!(stolen_size(ctrl), 160 << 20);
        assert_eq!(stolen_size(0xF000), 4 << 20);
        assert_eq!(gsm_size(0), 0);
    }

    #[test]
    fn ptes() {
        assert_eq!(ggtt_pte(0x1234_5000), 0x1234_5001);
        assert_eq!(pte_page(0x1234_5003), Some(0x1234_5000));
        assert_eq!(pte_page(0x1234_5000), None);
    }

    #[test]
    fn commands() {
        assert_eq!(store_dword(0x100, 7), [0x1040_0002, 0x100, 0, 7]);
        assert_eq!(store_register(0x2358, 0x80), [0x1240_0002, 0x2358, 0x80, 0]);
        assert_eq!(masked_enable(1 << 3), 0x0008_0008);
    }

    #[test]
    fn context_image_layout() {
        for dev in [0x1912u16, 0x8A52, 0x9A49] {
            let plat = platform(dev).unwrap();
            let s = lrc_state(&plat, 0x10_0000, 4 * 4096, 0x40, 0xABCD_E000);
            // The ring registers sit where the engine expects them.
            assert_eq!(s[ctx::CONTEXT_CONTROL - 1], 0x2244);
            assert_eq!(s[ctx::RING_HEAD - 1], 0x2034);
            assert_eq!(s[ctx::RING_TAIL - 1], 0x2030);
            assert_eq!(s[ctx::RING_START - 1], 0x2038);
            assert_eq!(s[ctx::RING_CTL - 1], 0x203C);
            assert_eq!(s[ctx::BB_STATE - 1], 0x2110);
            assert_eq!(s[ctx::TIMESTAMP - 1], 0x23A8);
            assert_eq!(s[ctx::PDP0_UDW - 1], 0x2274);
            assert_eq!(s[ctx::PDP0_LDW - 1], 0x2270);
            assert_eq!(s[ctx::RING_CTL], 0x3001);
            assert_eq!(s[ctx::PDP0_LDW], 0xABCD_E000);
            assert_eq!(s[ctx::RING_TAIL], 0x40);
            // LRI headers: the count of registers.
            assert_eq!(s[1] & 0xFF, 2 * plat.rcs_ring_regs().len() as u32 - 1);
            assert_eq!(s[0x21] & 0xFF, 17);
            assert_eq!(s[0x21] >> 23, 0x22);
            assert_eq!(*s.last().unwrap() >> 23, 0x0A);
        }
    }

    #[test]
    fn descriptors() {
        let tgl = platform(0x9A49).unwrap();
        let d = descriptor(&tgl, 0x00FF_0000, 1);
        assert_eq!(d as u32, 0x00FF_0000 | 0x139);
        assert_eq!(d >> 37, 1);
        let skl = platform(0x1916).unwrap();
        assert_eq!(descriptor(&skl, 0x1000, 5) >> 32, 5);
    }

    #[test]
    fn ppgtt() {
        assert_eq!(ppgtt_indices(0x10000), [0, 0, 0, 16]);
        assert_eq!(ppgtt_indices(0x0000_8040_2010_3000), [256, 256, 256, 259]);
        assert_eq!(ppgtt_entry(0x5000), 0x5003);
        assert_eq!(batch_start(0x10000), [0x1880_0101, 0x10000, 0]);
        assert_eq!(store_dword_ppgtt(0x2_0000_0040, 9), [0x1000_0002, 0x40, 2, 9]);
    }

    #[test]
    fn topologies() {
        // Tiger Lake GT2: 6 dual subslices, 16 EUs each.
        assert_eq!(topology_gen12(0x3F, 0), Topology { slices: 1, subslices: 6, eus: 96 });
        assert_eq!(topology_gen11(0xF0, 0), Topology { slices: 1, subslices: 4, eus: 32 });
    }
}
