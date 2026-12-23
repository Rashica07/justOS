//! GCN 1 to 4 (Radeon HD 7700 to 7900, R7 240 to 360, R9 270 to 390 and Fury,
//! RX 400 and 500, the Ryzens' predecessors): brings up what the graphics
//! engine needs, in the order of Linux's `vi.c`, `cik.c` and `si.c`. No PSP:
//! the driver hands the firmware to the memory controller and to the power
//! manager itself, on GCN 1 and 2 (`gfx6.rs`, `gfx7.rs`) to every engine.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use amd_gpu::atom::{self, Atom};
use amd_gpu::gfx8::{self, Island};
use amd_gpu::{gc060, gc080, gfx6, gfx7, smu7, Chip};
use justdrv::{Mmio, Pci};

use crate::{engine, heads, Card, Regs, Shared, Vram, AREA, IMAGES, SCRATCH, SDMA_RING, SDMA_WB, SHARED};

/// The registers, for the code shared with the tests.
pub struct Raw<'a>(pub &'a Regs);

impl atom::Card for Raw<'_> {
    fn read(&mut self, reg: u32) -> u32 {
        self.0.rd(reg)
    }
    fn write(&mut self, reg: u32, v: u32) {
        self.0.wr(reg, v);
    }
    fn delay_us(&mut self, us: u32) {
        heads::delay_us(us);
    }
    fn now_ms(&mut self) -> u64 {
        justdrv::time_ms()
    }
}

/// `r` is of the card, `mem` its video memory, whose first `start` bytes are
/// the display's.
pub fn bring_up(card: &Card, r: Regs, chip: Island, mem: u64, start: u64) -> Result<(), String> {
    let pci = Pci(card.device);
    let (device, revision) = (pci.read16(2) as u32, pci.read8(8) as u32);
    let load = |name: &str| justdrv::firmware(&format!("amdgpu/{name}.bin"));
    let need = |name: &str| load(name).ok_or_else(|| format!("stage 4 failed: no firmware amdgpu/{name}.bin"));

    // The driver's area: above the screen.
    if start + AREA > card.vram.1.min(mem) {
        return Err(format!("stage 4 failed: no room in the BAR 0 window ({} MiB)", card.vram.1 >> 20));
    }
    let v = r.rd(amd_gpu::OLDER_FB_LOCATION);
    let (first, end) = amd_gpu::fb_range(v & 0xffff, v >> 16);
    if end <= first {
        return Err(format!("stage 3 failed: the GPU's video memory is at {first:#x}..{end:#x}"));
    }
    let area = || -> Result<Vram, String> {
        Ok(Vram {
            mmio: Mmio::map(card.vram.0 + start, AREA as usize).ok_or("stage 4 failed: cannot map video memory")?,
            off: start,
            mc_base: first,
            pa_base: if chip.inside() { (r.rd(amd_gpu::OLDER_FB_OFFSET) as u64) << 22 } else { 0 },
        })
    };
    let vm = area()?;
    let bios = heads::video_bios(&r, card.device, card.location).and_then(|b| Atom::new(b.0).ok());
    let info = chip.info(bios.as_ref()).ok_or("stage 4 failed: the video BIOS does not tell the size of the graphics engine")?;

    let c = &mut Raw(&r);
    let clock_khz = smu7::clock_khz(c, chip, bios.as_ref());
    for list in chip.golden_early() {
        gfx8::golden(c, list);
    }
    // Stage 5: the memory controller and the page tables.
    vm.zero(0, IMAGES);
    let memory = gfx8::Memory { vram: (first, end), scratch: vm.mc(SCRATCH) };
    gfx8::memory(c, chip, &memory);
    if let Some(name) = smu7::memory_file(c, chip, device, revision) {
        smu7::load_memory(c, chip, &need(&name)?).map_err(|e| format!("stage 5 failed: {e}"))?;
    }
    gfx8::page_tables(c, chip, &memory);
    justdrv::info!("amdgpu stage 5: the memory controller runs; video memory at {first:#x}..{end:#x}");

    // Stage 7: the power manager, which loads the other engines' firmware;
    // on GCN 1 and 2 the driver does.
    let files = smu7::Files::open(chip, load).map_err(|e| format!("stage 4 failed: {e}"))?;
    gfx8::stop_rlc(c, chip, &info);
    if let Some(name) = smu7::smu_file(c, chip, device, revision) {
        smu7::start(c, chip, &need(&name)?).map_err(|e| format!("stage 6 failed: {e}"))?;
    }
    let failed = |e| format!("stage 7 failed: {e}");
    if chip.gcn1() {
        gfx8::stop_sdma(c, chip);
        gfx8::halt(c, chip);
        gfx6::load_rlc(c, &files.rlc).map_err(failed)?;
        gfx6::load_ring(c, &files.pfp, &files.ce, &files.me).map_err(failed)?;
        justdrv::info!("amdgpu stage 7: the firmware of {} is loaded", chip.code_name());
    } else if chip.gcn2() {
        gfx8::stop_sdma(c, chip);
        gfx8::halt(c, chip);
        gfx7::load_rlc(c, chip, &files.rlc).map_err(failed)?;
        gfx7::load_sdma(c, &files.sdma).map_err(failed)?;
        gfx7::load_ring(c, &files.pfp, &files.ce, &files.me).map_err(failed)?;
        justdrv::info!("amdgpu stage 7: the firmware of {} is loaded", chip.code_name());
    } else {
        let at = vm.mc(SHARED);
        let mmio = Mmio::map(card.regs.0, card.regs.1 as usize).ok_or("stage 7 failed: cannot map the registers")?;
        let second = Regs { mmio, size: r.size, ips: Vec::new(), flush: None, read_cache: false, chip: r.chip };
        smu7::load(c, &mut Shared { r: second, vm: area()? }, at, chip, &files).map_err(failed)?;
        justdrv::info!("amdgpu stage 7: the power manager loaded the firmware of {}", chip.code_name());
    }

    for list in chip.golden_engine() {
        gfx8::golden(c, list);
    }
    let shape = gfx8::constants(c, chip, &info);
    gfx8::start_rlc(c, chip);

    // Stage 8: the copier, with a write to video memory.
    const SEEN: u64 = SDMA_WB + 0x10;
    let ring = gfx8::Ring { at: vm.mc(SDMA_RING), dwords: 0x400, rptr: vm.mc(SDMA_WB), wptr: vm.mc(SDMA_WB + 8) };
    gfx8::start_sdma(c, chip, &ring, shape.addr_config);
    // Rounded up with what does nothing.
    let mut p = gfx8::sdma_write(chip, vm.mc(SEEN), 0xdead_beef).to_vec();
    p.resize(16, gfx8::sdma_nop(chip));
    vm.put32s(SDMA_RING, &p);
    let _ = vm.get32(SDMA_RING);
    r.hdp_flush();
    r.wr(gfx8::sdma_wptr(chip), 16 << 2);
    let seen = justdrv::wait_until(1000, || {
        r.hdp_invalidate();
        vm.get32(SEEN) == 0xdead_beef
    });
    if !seen {
        let status = if chip.gcn1() { gc060::DMA_STATUS_REG } else { gc080::SDMA0_STATUS_REG };
        return Err(format!("stage 8 failed: SDMA engine 0 wrote nothing (status {:#x})", r.rd(status)));
    }
    justdrv::info!("amdgpu stage 8: SDMA0 wrote 0xdeadbeef");

    let version = |b: &[u8]| amd_gpu::u32_at(b, 16).unwrap_or(0);
    let f = &files;
    engine::start(
        engine::Card {
            device: card.device,
            pci_device: device,
            pci_revision: revision,
            chip: Chip::Island(chip),
            window: card.vram,
            vram: mem,
            used: start + AREA,
            info,
            clock_khz,
            rs64: None,
            shape: Some(shape),
            firmware: [version(&f.me), version(&f.pfp), version(&f.ce), version(&f.mec), version(&f.rlc), version(&f.sdma)],
        },
        r,
        vm,
    )
}
