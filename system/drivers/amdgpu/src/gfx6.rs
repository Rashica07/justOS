//! The graphics engine of GCN 1 (GFX 6): Radeon HD 7700 to 7900, R9 270 and
//! 280, R7 240 and 250. The memory controller is the later ones' (`gfx8`), as
//! are most registers; the engine has two shader arrays in most of its shader
//! engines, no compute processor of its own, a copier without firmware, and
//! the driver writes the microcode through the registers. From Linux's
//! `gfx_v6_0.c`, `gmc_v6_0.c` and `si_dma.c` (MIT).

use alloc::format;
use alloc::string::String;

use crate::atom::Card;
use crate::gfx::{field, get, GcInfo, Pm4, WAIT_REG_MEM};
use crate::gfx8::{harvested, poll, set, Island, Ring, Shape};
use crate::smu7::words;
use crate::{gc060 as y, gc080 as g, payload};
use crate::{hi, lo};

/// In a tiling mode, the bytes after which a tile is split.
const TILE_SPLIT: u32 = 0x3800;
/// The bits of RLC_STAT, and those of an engine that is on and idle.
const RLC_STATES: u32 = 0xf;
const RLC_ON: u32 = 0x6;
/// The registers of the second copier follow the first's.
const DMA1: u32 = 0x200;
/// The copier's control bits.
const DMA_RB_ENABLE: u32 = 1;
const DMA_RPTR_WRITEBACK: u32 = 1 << 12;
const DMA_IB_ENABLE: u32 = 1;
const DMA_CMD_VMID_FORCE: u32 = 1 << 31;
const DMA_CTXEMPTY_INT: u32 = 1 << 28;
/// Does nothing: what rounds up the copier's ring.
pub const DMA_NOP: u32 = 0xf000_0000;
const CONFIG_REG_START: u32 = 0x2000;
const SET_CONFIG_REG: u32 = 0x68;
const SET_BASE: u32 = 0x11;
const ME_INITIALIZE: u32 = 0x44;
const SURFACE_SYNC: u32 = 0x43;
const EVENT_WRITE_EOP: u32 = 0x47;
const CONTEXT_CONTROL: u32 = 0x28;
const PFP_SYNC_ME: u32 = 0x42;

/// Which engine's and array's registers are seen.
fn select_array(c: &mut impl Card, se: u32, sh: u32) {
    let v = field(g::GRBM_GFX_INDEX__INSTANCE_BROADCAST_WRITES, y::GRBM_GFX_INDEX__SE_INDEX, se);
    c.write(y::GRBM_GFX_INDEX, field(v, y::GRBM_GFX_INDEX__SH_INDEX, sh));
}

/// All of them: the register is not where later chips have it.
fn select_all(c: &mut impl Card) {
    c.write(
        y::GRBM_GFX_INDEX,
        g::GRBM_GFX_INDEX__INSTANCE_BROADCAST_WRITES | y::GRBM_GFX_INDEX__SE_BROADCAST_WRITES | y::GRBM_GFX_INDEX__SH_BROADCAST_WRITES,
    );
}

// ---------------------------------------------------------------------------
// Firmware
// ---------------------------------------------------------------------------

/// Stops the RLC and resets it (`gfx_v6_0_rlc_stop`, `_reset`).
pub fn stop_rlc(c: &mut impl Card) {
    c.write(y::RLC_CNTL, 0);
    set(c, g::CP_INT_CNTL_RING0, &[(g::CP_INT_CNTL_RING0__CNTX_BUSY_INT_ENABLE, 0), (g::CP_INT_CNTL_RING0__CNTX_EMPTY_INT_ENABLE, 0)]);
    // Any register of the engine, to have it awake.
    let _ = c.read(g::PA_SC_RASTER_CONFIG);
    poll(c, 100, |c| c.read(y::RLC_STAT) & RLC_STATES == RLC_ON);
    for busy in [y::RLC_SERDES_MASTER_BUSY_0, y::RLC_SERDES_MASTER_BUSY_1] {
        poll(c, 100, |c| c.read(busy) == 0);
    }
    for on in [1, 0] {
        set(c, g::GRBM_SOFT_RESET, &[(g::GRBM_SOFT_RESET__SOFT_RESET_RLC, on)]);
        c.delay_us(50);
    }
}

/// The RLC's microcode, once it is stopped (`gfx_v6_0_rlc_resume`). Its saving
/// of the engine's state stays off.
pub fn load_rlc(c: &mut impl Card, file: &[u8]) -> Result<(), String> {
    let code = payload(file).ok_or_else(|| String::from("bad firmware: rlc"))?;
    for (reg, v) in [
        (y::RLC_RL_BASE, 0),
        (y::RLC_RL_SIZE, 0),
        (y::RLC_LB_CNTL, 0),
        (y::RLC_LB_CNTR_MAX, u32::MAX),
        (y::RLC_LB_CNTR_INIT, 0),
        (y::RLC_LB_INIT_CU_MASK, u32::MAX),
        (y::RLC_MC_CNTL, 0),
        (y::RLC_UCODE_CNTL, 0),
    ] {
        c.write(reg, v);
    }
    for (i, w) in words(code).enumerate() {
        c.write(y::RLC_UCODE_ADDR, i as u32);
        c.write(y::RLC_UCODE_DATA, w);
    }
    c.write(y::RLC_UCODE_ADDR, 0);
    set(c, y::RLC_LB_CNTL, &[(y::RLC_LB_CNTL__LOAD_BALANCE_ENABLE, 0)]);
    select_all(c);
    c.write(y::SPI_LB_CU_MASK, 0xff);
    Ok(())
}

pub fn start_rlc(c: &mut impl Card) {
    c.write(y::RLC_CNTL, g::RLC_CNTL__RLC_ENABLE_F32);
    c.delay_us(50);
}

const HALTS: u32 = g::CP_ME_CNTL__ME_HALT | g::CP_ME_CNTL__PFP_HALT | g::CP_ME_CNTL__CE_HALT;

pub fn halt(c: &mut impl Card) {
    c.write(g::CP_ME_CNTL, HALTS);
    c.write(y::SCRATCH_UMSK, 0);
    c.delay_us(50);
}

/// The three microcodes of the ring, once `halt` has halted them.
pub fn load_ring(c: &mut impl Card, pfp: &[u8], ce: &[u8], me: &[u8]) -> Result<(), String> {
    for (at, data, file, name) in [
        (y::CP_PFP_UCODE_ADDR, y::CP_PFP_UCODE_DATA, pfp, "pfp"),
        (y::CP_CE_UCODE_ADDR, y::CP_CE_UCODE_DATA, ce, "ce"),
        (y::CP_ME_RAM_WADDR, y::CP_ME_RAM_DATA, me, "me"),
    ] {
        let code = payload(file).ok_or_else(|| format!("bad firmware: {name}"))?;
        c.write(at, 0);
        for w in words(code) {
            c.write(data, w);
        }
    }
    for reg in [y::CP_PFP_UCODE_ADDR, y::CP_CE_UCODE_ADDR, y::CP_ME_RAM_WADDR, y::CP_ME_RAM_RADDR] {
        c.write(reg, 0);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The engine
// ---------------------------------------------------------------------------

/// `gfx_v6_0_constants_init`.
pub fn constants(c: &mut impl Card, chip: Island, info: &GcInfo) -> Shape {
    c.write(g::GRBM_CNTL, field(0, g::GRBM_CNTL__READ_TIMEOUT, 0xff));
    c.write(y::SRBM_INT_CNTL, 1);
    c.write(y::SRBM_INT_ACK, 1);
    c.write(g::BIF_FB_EN, g::BIF_FB_EN__FB_READ_EN | g::BIF_FB_EN__FB_WRITE_EN);
    let addr_config = chip.addr_config(c);
    for reg in
        [g::GB_ADDR_CONFIG, y::DMIF_ADDR_CONFIG, y::DMIF_ADDR_CALC, g::HDP_ADDR_CONFIG, y::DMA_TILING_CONFIG, y::DMA_TILING_CONFIG + DMA1]
    {
        c.write(reg, addr_config);
    }
    let mut s = Shape { addr_config, ramcfg: c.read(g::MC_ARB_RAMCFG), ..Default::default() };
    let row = get(addr_config, g::GB_ADDR_CONFIG__ROW_SIZE);
    for &(reg, v) in chip.tiling() {
        let v = if chip.split_by_row().contains(&reg) { field(v, TILE_SPLIT, 4 + row) } else { v };
        c.write(reg, v);
        s.tiles[(reg - g::GB_TILE_MODE0) as usize] = v;
    }

    let per_array = info.rb_per_se / info.sa_per_se;
    let arrays = || (0..info.se).flat_map(|se| (0..info.sa_per_se).map(move |sh| (se, sh)));
    for (se, sh) in arrays() {
        select_array(c, se, sh);
        let off = c.read(g::CC_RB_BACKEND_DISABLE);
        let all = get(off | c.read(g::GC_USER_RB_BACKEND_DISABLE), g::CC_RB_BACKEND_DISABLE__BACKEND_DISABLE);
        s.backends |= (!all & ((1 << per_array) - 1)) << ((se * info.sa_per_se + sh) * per_array);
        if sh == 0 {
            s.raster[se as usize][0] = off;
        }
        let off = c.read(g::CC_GC_SHADER_ARRAY_CONFIG) | c.read(g::GC_USER_SHADER_ARRAY_CONFIG);
        let units = !get(off, g::CC_GC_SHADER_ARRAY_CONFIG__INACTIVE_CUS) & ((1 << info.cu_per_sa) - 1);
        s.units[(se * 4 + sh) as usize] = units;
    }
    select_all(c);
    let full = chip.raster();
    if s.backends == 0 || s.backends.count_ones() == info.se * info.rb_per_se {
        c.write(g::PA_SC_RASTER_CONFIG, full[0]);
        s.raster.iter_mut().take(info.se as usize).for_each(|r| r[1] = full[0]);
    } else {
        for (se, v) in harvested(full, info, s.backends).into_iter().enumerate() {
            let all = g::GRBM_GFX_INDEX__INSTANCE_BROADCAST_WRITES | y::GRBM_GFX_INDEX__SH_BROADCAST_WRITES;
            c.write(y::GRBM_GFX_INDEX, field(all, y::GRBM_GFX_INDEX__SE_INDEX, se as u32));
            c.write(g::PA_SC_RASTER_CONFIG, v[0]);
            s.raster[se][1] = v[0];
        }
        select_all(c);
    }
    caches(c, info.gl2c);
    // Work of the third kind is kept off the first unit that works.
    for (se, sh) in arrays() {
        select_array(c, se, sh);
        if let Some(first) = first_tried(s.units[(se * 4 + sh) as usize]) {
            let v = c.read(y::SPI_STATIC_THREAD_MGMT_3);
            c.write(y::SPI_STATIC_THREAD_MGMT_3, v & !first);
        }
    }
    select_all(c);

    c.write(
        y::CP_QUEUE_THRESHOLDS,
        field(field(0, y::CP_QUEUE_THRESHOLDS__ROQ_IB1_START, 0x16), y::CP_QUEUE_THRESHOLDS__ROQ_IB2_START, 0x2b),
    );
    c.write(y::CP_MEQ_THRESHOLDS, field(field(0, y::CP_MEQ_THRESHOLDS__MEQ1_START, 0x30), y::CP_MEQ_THRESHOLDS__MEQ2_START, 0x60));
    let v = c.read(y::SX_DEBUG_1);
    c.write(y::SX_DEBUG_1, v);
    c.write(y::SPI_CONFIG_CNTL_1, field(0, y::SPI_CONFIG_CNTL_1__VTX_DONE_DELAY, 4));
    let back = if matches!(chip, Island::Tahiti | Island::Pitcairn) { 0x100 } else { 0x40 };
    c.write(
        g::PA_SC_FIFO_SIZE,
        [
            (g::PA_SC_FIFO_SIZE__SC_FRONTEND_PRIM_FIFO_SIZE, 0x20),
            (g::PA_SC_FIFO_SIZE__SC_BACKEND_PRIM_FIFO_SIZE, back),
            (g::PA_SC_FIFO_SIZE__SC_HIZ_TILE_FIFO_SIZE, 0x30),
            (g::PA_SC_FIFO_SIZE__SC_EARLYZ_TILE_FIFO_SIZE, 0x130),
        ]
        .iter()
        .fold(0, |v, &(m, f)| field(v, m, f)),
    );
    let eov = field(0, y::PA_SC_FORCE_EOV_MAX_CNTS__FORCE_EOV_MAX_CLK_CNT, 4095);
    let vgt = field(0, y::VGT_CACHE_INVALIDATION__CACHE_INVALIDATION, 2);
    for (reg, v) in [
        (y::VGT_NUM_INSTANCES, 1),
        (y::CP_PERFMON_CNTL, 0),
        (y::SQ_CONFIG, 0),
        (y::PA_SC_FORCE_EOV_MAX_CNTS, field(eov, y::PA_SC_FORCE_EOV_MAX_CNTS__FORCE_EOV_MAX_REZ_CNT, 255)),
        (y::VGT_CACHE_INVALIDATION, field(vgt, y::VGT_CACHE_INVALIDATION__AUTO_INVLD_EN, 3)),
        (y::VGT_GS_VERTEX_REUSE, 16),
        (y::PA_SC_LINE_STIPPLE_STATE, 0),
        (y::CB_PERFCOUNTER0_SELECT0, 0),
        (y::CB_PERFCOUNTER0_SELECT1, 0),
        (y::CB_PERFCOUNTER1_SELECT0, 0),
        (y::CB_PERFCOUNTER1_SELECT1, 0),
        (y::CB_PERFCOUNTER2_SELECT0, 0),
        (y::CB_PERFCOUNTER2_SELECT1, 0),
        (y::CB_PERFCOUNTER3_SELECT0, 0),
        (y::CB_PERFCOUNTER3_SELECT1, 0),
    ] {
        c.write(reg, v);
    }
    let v = c.read(g::HDP_HOST_PATH_CNTL);
    c.write(g::HDP_HOST_PATH_CNTL, v);
    c.write(y::PA_CL_ENHANCE, field(y::PA_CL_ENHANCE__CLIP_VTX_REORDER_ENA, y::PA_CL_ENHANCE__NUM_CLIP_SEQ, 3));
    c.delay_us(50);
    s
}

/// The unit `gfx_v6_0_setup_spi` takes: it steps by 1, 2, 3 and so on, so it
/// only ever tries units 0, 1, 3, 6, 10 and 15.
fn first_tried(units: u32) -> Option<u32> {
    [0, 1, 3, 6, 10, 15].iter().map(|k| 1 << k).find(|bit| units & bit != 0)
}

/// `gfx_v6_0_setup_tcc`: when some of the `count` texture caches are missing,
/// the addresses go around the ones left.
fn caches(c: &mut impl Card, count: u32) {
    let off = c.read(y::CGTS_TCC_DISABLE) | c.read(y::CGTS_USER_TCC_DISABLE);
    let off = get(off, y::CGTS_TCC_DISABLE__TCC_DISABLE) & ((1 << count) - 1);
    if off == 0 {
        return;
    }
    let order = u64::from(c.read(y::TCP_CHAN_STEER_HI)) << 32 | u64::from(c.read(y::TCP_CHAN_STEER_LO));
    let (mut left, mut new) = (0, 0u64);
    for i in 0..count {
        let cache = order >> (4 * i) & 0xf;
        if off >> cache & 1 == 0 {
            new |= cache << (4 * left);
            left += 1;
        }
    }
    if left == 0 {
        return;
    }
    set(c, y::TCP_ADDR_CONFIG, &[(y::TCP_ADDR_CONFIG__NUM_TCC_BANKS, left - 1)]);
    c.write(y::TCP_CHAN_STEER_HI, hi(new));
    c.write(y::TCP_CHAN_STEER_LO, lo(new));
}

/// `gfx_v6_0_cp_gfx_resume`: the graphics ring, empty, and its processors
/// started.
pub fn start_ring(c: &mut impl Card, ring: &Ring) {
    for reg in [y::CP_SEM_WAIT_TIMER, y::CP_SEM_INCOMPLETE_TIMER_CNTL, g::CP_RB_WPTR_DELAY, y::CP_DEBUG, y::SCRATCH_ADDR] {
        c.write(reg, 0);
    }
    // The read pointer is written out every page.
    let size = (ring.dwords / 2).ilog2();
    let v = field(field(0, g::CP_RB0_CNTL__RB_BUFSZ, size), g::CP_RB0_CNTL__RB_BLKSZ, 9);
    c.write(g::CP_RB0_CNTL, v);
    c.write(g::CP_RB0_CNTL, v | g::CP_RB0_CNTL__RB_RPTR_WR_ENA);
    c.write(g::CP_RB0_WPTR, 0);
    c.write(g::CP_RB0_RPTR_ADDR, lo(ring.rptr));
    c.write(g::CP_RB0_RPTR_ADDR_HI, hi(ring.rptr) & 0xff);
    c.write(y::SCRATCH_UMSK, 0);
    c.delay_us(1000);
    c.write(g::CP_RB0_CNTL, v);
    c.write(g::CP_RB0_BASE, lo(ring.at >> 8));
    c.write(g::CP_ME_CNTL, 0);
    c.delay_us(50);
}

/// The first copier's ring, empty (`si_dma_start`).
pub fn start_dma(c: &mut impl Card, ring: &Ring) {
    stop_dma(c);
    c.write(y::DMA_SEM_INCOMPLETE_TIMER_CNTL, 0);
    c.write(y::DMA_SEM_WAIT_FAIL_TIMER_CNTL, 0);
    let v = ring.dwords.ilog2() << 1;
    c.write(y::DMA_RB_CNTL, v);
    c.write(y::DMA_RB_RPTR, 0);
    c.write(y::DMA_RB_WPTR, 0);
    c.write(y::DMA_RB_RPTR_ADDR_LO, lo(ring.rptr));
    c.write(y::DMA_RB_RPTR_ADDR_HI, hi(ring.rptr) & 0xff);
    c.write(y::DMA_RB_BASE, lo(ring.at >> 8));
    c.write(y::DMA_IB_CNTL, DMA_IB_ENABLE | DMA_CMD_VMID_FORCE);
    let old = c.read(y::DMA_CNTL);
    c.write(y::DMA_CNTL, old & !DMA_CTXEMPTY_INT);
    c.write(y::DMA_RB_WPTR, 0);
    c.write(y::DMA_RB_CNTL, v | DMA_RPTR_WRITEBACK | DMA_RB_ENABLE);
}

pub fn stop_dma(c: &mut impl Card) {
    let old = c.read(y::DMA_RB_CNTL);
    c.write(y::DMA_RB_CNTL, old & !DMA_RB_ENABLE);
}

/// The counter behind the timestamps.
pub fn clock(c: &mut impl Card) -> u64 {
    c.write(y::RLC_CAPTURE_GPU_CLOCK_COUNT, 1);
    u64::from(c.read(y::RLC_GPU_CLOCK_COUNT_LSB)) | u64::from(c.read(y::RLC_GPU_CLOCK_COUNT_MSB)) << 32
}

// ---------------------------------------------------------------------------
// Packets
// ---------------------------------------------------------------------------

/// The copier's packets: writes `v`, and zeroes `bytes`.
pub fn dma_write(at: u64, v: u32) -> [u32; 5] {
    [0x2000_0001, lo(at), hi(at) & 0xff, v, DMA_NOP]
}
pub fn dma_zero(at: u64, bytes: u32) -> [u32; 5] {
    [0xd000_0000 | bytes / 4, lo(at), 0, (hi(at) & 0xff) << 16, DMA_NOP]
}
/// The most one of them zeroes: whole pages.
pub const DMA_FILL_MAX: u32 = 0xf_f000;

const TCL1: u32 = 1 << 22;
const TC: u32 = 1 << 23;
const SH_KCACHE: u32 = 1 << 27;
const SH_ICACHE: u32 = 1 << 29;

impl Pm4 {
    /// Writes a register of the CONFIG space (absolute dword).
    pub fn set_config(&mut self, reg: u32, v: u32) {
        self.pkt(SET_CONFIG_REG, &[reg - CONFIG_REG_START, v]);
    }

    /// The first packets a ring sees, before the clear state.
    pub(crate) fn initialize6(&mut self) {
        self.pkt(ME_INITIALIZE, &[1, 0, 7, 1 << 16, 0, 0]);
        self.pkt(SET_BASE, &[3, 0xc000, 0xe000]);
    }

    pub(crate) fn vm_flush6(&mut self, vmid: u32, root: u64) {
        self.write_reg(crate::gfx8::root_register(vmid), (root >> 12) as u32);
        self.write_reg(g::VM_INVALIDATE_REQUEST, 1 << vmid);
        self.pkt(WAIT_REG_MEM, &[0, g::VM_INVALIDATE_REQUEST, 0, 0, 0, 0x20]);
        self.pkt(PFP_SYNC_ME, &[0]);
    }

    pub(crate) fn hdp_flush6(&mut self) {
        self.write_reg(g::HDP_MEM_COHERENCY_FLUSH_CNTL, 1);
    }

    /// `switch`: another program than before draws, so its state is loaded.
    pub fn context_control6(&mut self, switch: bool) {
        let load = if switch { 1 | 0x0100_0000 | 0x1_0002 } else { 0 };
        self.pkt(CONTEXT_CONTROL, &[0x8000_0000 | load, 0]);
    }

    pub(crate) fn fence6(&mut self, at: u64, v: u32) {
        self.set_config(y::CP_COHER_CNTL2, 0);
        self.pkt(SURFACE_SYNC, &[TCL1 | TC | SH_KCACHE | SH_ICACHE, u32::MAX, 0, 0xa]);
        self.pkt(EVENT_WRITE_EOP, &[0x14 | 5 << 8, lo(at) & !3, hi(at) & 0xffff | 1 << 29, v, 0]);
    }
}

#[cfg(test)]
#[path = "gfx6_test.rs"]
mod tests;
