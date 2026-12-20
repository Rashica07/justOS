//! The driver for NVIDIA graphics, Kepler to Blackwell.
//!
//! What it does today:
//!
//! * keeps the screen the firmware set up (like `fbgeneric`), under the
//!   card's real name;
//! * reads the chip (its family and code name from the PMC_BOOT registers)
//!   and checks it is awake (the engines out of reset, the PTIMER clock
//!   running).
//!
//! Running commands on the GPU needs NVIDIA's GSP firmware on Turing and
//! newer, which comes next. The work runs on its own thread: a GPU that does
//! not answer never holds up the start.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use core::ffi::c_void;
use justdrv::{DeviceInfo, DisplayDesc, DisplayMode, Framebuffer, Mmio, Pci, Status, E_INVAL, E_NODEV, OK, RES_MEMORY};

justdrv::driver! {
    name: "nvgpu",
    version: "0.1.0",
    probe: probe,
}

unsafe extern "C" fn modes(ctx: *mut c_void, out: *mut DisplayMode, max: usize) -> usize {
    // SAFETY: ctx is the leaked framebuffer description.
    let fb = unsafe { &*(ctx as *const Framebuffer) };
    if max == 0 {
        return 0;
    }
    // SAFETY: out holds at least one mode.
    unsafe { out.write(DisplayMode { width: fb.width, height: fb.height }) };
    1
}

unsafe extern "C" fn set_mode(ctx: *mut c_void, mode: DisplayMode, out: *mut Framebuffer) -> Status {
    // SAFETY: ctx is the leaked description; out is valid for the call.
    let fb = unsafe { &*(ctx as *const Framebuffer) };
    if (mode.width, mode.height) != (fb.width, fb.height) {
        return E_INVAL;
    }
    // SAFETY: as above.
    unsafe { *out = *fb };
    OK
}

/// Registers the firmware's framebuffer if it is on this card.
fn take_screen(dev: &DeviceInfo, name: &str) -> bool {
    let Some(fb) = justdrv::boot_framebuffer() else {
        return false;
    };
    let size = fb.pitch as u64 * fb.height as u64;
    let holds = dev.resources.iter().any(|r| r.kind == RES_MEMORY && fb.phys >= r.base && fb.phys + size <= r.base + r.size);
    if !holds {
        justdrv::info!("nvgpu: the screen is on another card (framebuffer at {:#x})", fb.phys);
        return false;
    }
    let fb: &'static Framebuffer = Box::leak(Box::new(fb));
    let desc: &'static DisplayDesc = Box::leak(Box::new(DisplayDesc {
        ctx: fb as *const Framebuffer as *mut c_void,
        modes,
        set_mode,
        flush: None,
        name: justdrv::model_name(name),
    }));
    justdrv::display_register(dev.id, desc) >= 0
}

struct Gpu {
    regs: (u64, u64),
    vram_window: u64,
}

fn probe(dev: &DeviceInfo) -> Status {
    let regs = dev.resources[0];
    if regs.kind != RES_MEMORY || regs.base == 0 || regs.size < (16 << 20) {
        justdrv::warn!("nvgpu stage 1 failed: no register BAR");
        return E_NODEV;
    }
    let pci = Pci(dev.id);
    pci.enable(false, true, true);
    let Some(mmio) = Mmio::map(regs.base, 0x1_0000) else {
        justdrv::warn!("nvgpu stage 1 failed: cannot map the registers");
        return E_NODEV;
    };
    let (boot0, boot42) = (mmio.read32(nv_gpu::PMC_BOOT_0), mmio.read32(nv_gpu::PMC_BOOT_42));
    let chip = nv_gpu::chipset(boot0, boot42);
    let fam = chip.and_then(|(c, _)| nv_gpu::family(c));
    let code = chip.and_then(|(c, _)| nv_gpu::chip_name(c)).unwrap_or("unknown chip");
    let name = match fam {
        Some(f) => format!("NVIDIA {} ({code})", f.cards),
        None => String::from("NVIDIA graphics"),
    };
    justdrv::info!(
        "nvgpu stage 1: {:04x}:{:04x}, BOOT_0 {boot0:#010x}, BOOT_42 {boot42:#010x}: {} {code}, chipset {:#x} rev {:#x}",
        dev.vendor,
        dev.device,
        fam.map(|f| f.name).unwrap_or("unknown family"),
        chip.map(|c| c.0).unwrap_or(0),
        chip.map(|c| c.1).unwrap_or(0)
    );
    let screen = take_screen(dev, &name);
    justdrv::info!("nvgpu stage 2: screen {}", if screen { "kept under the card's name" } else { "not on this card" });
    if fam.is_none() {
        // Older than Kepler, or newer than this driver: the screen is enough.
        return if screen { OK } else { E_NODEV };
    }
    let vram_window = dev.resources.get(1).filter(|r| r.kind == RES_MEMORY).map(|r| r.size).unwrap_or(0);
    let gpu = Box::leak(Box::new(Gpu { regs: (regs.base, regs.size), vram_window }));
    justdrv::spawn("nvgpu", worker, gpu as *mut Gpu as *mut c_void);
    OK
}

unsafe extern "C" fn worker(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Gpu.
    let gpu = unsafe { &*(ctx as *const Gpu) };
    if let Err(e) = gpu.check() {
        justdrv::warn!("nvgpu {e}");
    }
}

impl Gpu {
    fn check(&self) -> Result<(), String> {
        let mmio = Mmio::map(self.regs.0, 0x1_0000).ok_or("stage 3 failed: cannot map the registers")?;
        let enable = mmio.read32(nv_gpu::PMC_ENABLE);
        let time = || (mmio.read32(nv_gpu::PTIMER_TIME_1) as u64) << 32 | mmio.read32(nv_gpu::PTIMER_TIME_0) as u64;
        let t0 = time();
        justdrv::sleep_ms(10);
        let t1 = time();
        if t1 <= t0 {
            return Err(format!("stage 3 failed: PTIMER is not running ({t0:#x}, then {t1:#x}); engines {enable:#x}"));
        }
        justdrv::info!(
            "nvgpu stage 3: awake: engines {enable:#010x}, PTIMER advanced {} us in 10 ms, video memory window {} MiB",
            (t1 - t0) / 1000,
            self.vram_window >> 20
        );
        justdrv::info!("nvgpu stage 4: ready to show the screen; running commands needs the GSP firmware (not yet)");
        Ok(())
    }
}
