//! What the graphics engine of GCN 2 (GFX 7) starts differently from GCN 3's
//! (`gfx8`): its power manager loads nobody's firmware, so the driver writes
//! every microcode through the registers, and a few more registers want a
//! value. From Linux's `gfx_v7_0.c` and `cik_sdma.c` (MIT).

use alloc::format;
use alloc::string::String;

use crate::atom::Card;
use crate::gfx::field;
use crate::gfx8::{select, set, Island};
use crate::smu7::words;
use crate::{gc070 as x, payload, u32_at};

/// Writes a microcode into the memory of its processor, which must be halted.
/// `at` takes the address and in the end the version, `data` the words.
fn write(c: &mut impl Card, at: u32, data: u32, file: &[u8], name: &str) -> Result<(), String> {
    let bad = || format!("bad firmware: {name}");
    let (code, version) = (payload(file).ok_or_else(bad)?, u32_at(file, 16).ok_or_else(bad)?);
    c.write(at, 0);
    for w in words(code) {
        c.write(data, w);
    }
    c.write(at, version);
    Ok(())
}

/// The RLC's, once `gfx8::stop_rlc` has stopped it (`gfx_v7_0_rlc_resume`).
pub fn load_rlc(c: &mut impl Card, chip: Island, file: &[u8]) -> Result<(), String> {
    c.write(x::RLC_LB_CNTR_INIT, 0);
    c.write(x::RLC_LB_CNTR_MAX, 0x8000);
    select(c, None);
    c.write(x::RLC_LB_INIT_CU_MASK, u32::MAX);
    c.write(x::RLC_LB_PARAMS, 0x0060_0408);
    c.write(x::RLC_LB_CNTL, 0x8000_0004);
    c.write(x::RLC_MC_CNTL, 0);
    c.write(x::RLC_UCODE_CNTL, 0);
    write(c, x::RLC_GPM_UCODE_ADDR, x::RLC_GPM_UCODE_DATA, file, "rlc")?;
    set(c, x::RLC_LB_CNTL, &[(x::RLC_LB_CNTL__LOAD_BALANCE_ENABLE, 0)]);
    if chip == Island::Bonaire {
        c.write(x::RLC_DRIVER_CPDMA_STATUS, 0);
    }
    Ok(())
}

/// The three of the graphics ring, once `gfx8::halt` has halted them.
pub fn load_ring(c: &mut impl Card, pfp: &[u8], ce: &[u8], me: &[u8]) -> Result<(), String> {
    write(c, x::CP_PFP_UCODE_ADDR, x::CP_PFP_UCODE_DATA, pfp, "pfp")?;
    write(c, x::CP_CE_UCODE_ADDR, x::CP_CE_UCODE_DATA, ce, "ce")?;
    write(c, x::CP_ME_RAM_WADDR, x::CP_ME_RAM_DATA, me, "me")
}

/// The first copier's, once `gfx8::stop_sdma` has halted it.
pub fn load_sdma(c: &mut impl Card, file: &[u8]) -> Result<(), String> {
    write(c, x::SDMA0_UCODE_ADDR, x::SDMA0_UCODE_DATA, file, "sdma")
}

/// The rest of `gfx_v7_0_constants_init`, after `gfx8::constants`.
pub fn constants(c: &mut impl Card) {
    let pair = |a, x, b, y| field(field(0, a, x), b, y);
    c.write(x::CP_MEQ_THRESHOLDS, pair(x::CP_MEQ_THRESHOLDS__MEQ1_START, 0x30, x::CP_MEQ_THRESHOLDS__MEQ2_START, 0x60));
    c.write(x::SX_DEBUG_1, 0x20);
    c.write(x::TA_CNTL_AUX, 0x1_0000);
    c.write(x::SQ_CONFIG, 1);
    c.write(x::DB_DEBUG, 0);
    // Register, bits cleared, bits set.
    for (reg, clear, bits) in [
        (x::SPI_CONFIG_CNTL, 0, 0x0300_0000),
        (x::DB_DEBUG2, 0xf00f_ffff, 0x400),
        (x::DB_DEBUG3, 0x2_021c, 0x2_0200),
        (x::CB_HW_CONTROL, 0x1_0000, 0x1_8208),
    ] {
        let old = c.read(reg);
        c.write(reg, old & !clear | bits);
    }
    c.write(x::SPI_CONFIG_CNTL_1, field(0, x::SPI_CONFIG_CNTL_1__VTX_DONE_DELAY, 4));
    c.write(x::VGT_NUM_INSTANCES, 1);
    c.write(x::CP_PERFMON_CNTL, 0);
    c.write(x::SQ_CONFIG, 0);
    let v = pair(x::PA_SC_FORCE_EOV_MAX_CNTS__FORCE_EOV_MAX_CLK_CNT, 4095, x::PA_SC_FORCE_EOV_MAX_CNTS__FORCE_EOV_MAX_REZ_CNT, 255);
    c.write(x::PA_SC_FORCE_EOV_MAX_CNTS, v);
    // Vertex and texture caches; by themselves for the ES and the GS.
    c.write(x::VGT_CACHE_INVALIDATION, pair(x::VGT_CACHE_INVALIDATION__CACHE_INVALIDATION, 2, x::VGT_CACHE_INVALIDATION__AUTO_INVLD_EN, 3));
    c.write(x::VGT_GS_VERTEX_REUSE, 16);
    c.write(x::PA_SC_LINE_STIPPLE_STATE, 0);
    c.write(x::PA_CL_ENHANCE, pair(x::PA_CL_ENHANCE__CLIP_VTX_REORDER_ENA, 1, x::PA_CL_ENHANCE__NUM_CLIP_SEQ, 3));
    c.write(x::PA_SC_ENHANCE, x::PA_SC_ENHANCE__ENABLE_PA_SC_OUT_OF_ORDER);
    c.delay_us(50);
}

/// What `gfx8::start_ring` leaves to this chip (`gfx_v7_0_cp_gfx_resume`).
pub fn before_ring(c: &mut impl Card, chip: Island) {
    c.write(x::CP_SEM_WAIT_TIMER, 0);
    if chip != Island::Hawaii {
        c.write(x::CP_SEM_INCOMPLETE_TIMER_CNTL, 0);
    }
    c.write(x::SCRATCH_ADDR, 0);
    c.write(x::SCRATCH_UMSK, 0);
}

#[cfg(test)]
#[path = "gfx7_test.rs"]
mod tests;
