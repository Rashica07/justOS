//! Sleep on GM45 laptops, where the driver only keeps the firmware's
//! screen: `intel_gt::gm45` turns the mode off and writes it back; here are
//! the hooks, the global GTT's entries behind the framebuffer (their memory
//! survives, but the firmware may set it up again) and the brightness byte
//! in configuration space.

use crate::heads::Regs;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use intel_gt::gm45::{self, Saved};
use justdrv::{DeviceInfo, Mmio, Mutex, Pci, Status, E_IO, OK, RES_MEMORY};

/// The legacy brightness, a byte the firmware and the panel's PWM use.
const LBB: u16 = 0xF4;

struct Laptop {
    pci: Pci,
    regs: Regs,
    gtt: Mmio,
    entries: usize,
    asleep: Mutex<Option<Asleep>>,
}

struct Asleep {
    mode: Saved,
    gtt: Vec<u32>,
    brightness: u32,
}

/// Lets the computer sleep, if the mode on the screen can be brought back.
pub fn follow_sleep(dev: &DeviceInfo) {
    let (bar0, aperture) = (dev.resources[0], dev.resources[2]);
    if bar0.kind != RES_MEMORY || bar0.base == 0 || bar0.size < 2 * gm45::GTT || aperture.kind != RES_MEMORY {
        justdrv::warn!("intelgpu: no register BAR: the computer stays awake");
        return;
    }
    let entries = (aperture.size / 4096).min(gm45::GTT / 4) as usize;
    let maps = (Mmio::map(bar0.base, gm45::GTT as usize), Mmio::map(bar0.base + gm45::GTT, entries * 4));
    let (Some(regs), Some(gtt)) = maps else {
        justdrv::warn!("intelgpu: cannot map the registers: the computer stays awake");
        return;
    };
    let regs = Regs(regs);
    if let Err(e) = gm45::check(&regs) {
        justdrv::warn!("intelgpu: {e}: it would not come back after sleep, the computer stays awake");
        return;
    }
    justdrv::info!("intelgpu: the screen can be brought back after sleep: {:08x?}", gm45::save(&regs).summary());
    let l: &'static Laptop = Box::leak(Box::new(Laptop { pci: Pci(dev.id), regs, gtt, entries, asleep: Mutex::new(None) }));
    justdrv::power_hooks(dev.id, l as *const Laptop as *mut c_void, Some(suspend), resume);
}

unsafe extern "C" fn suspend(ctx: *mut c_void) -> Status {
    // SAFETY: ctx is the leaked Laptop.
    let l = unsafe { &*(ctx as *const Laptop) };
    if let Err(e) = gm45::check(&l.regs) {
        justdrv::warn!("intelgpu: {e}: it would not come back after sleep");
        return E_IO;
    }
    let mode = gm45::save(&l.regs);
    justdrv::info!("intelgpu: turning the screen off: {:08x?}", mode.summary());
    let gtt = (0..l.entries).map(|i| l.gtt.read32(i * 4)).collect();
    *l.asleep.lock() = Some(Asleep { mode, gtt, brightness: l.pci.read32(LBB) });
    if !gm45::off(&l.regs) {
        justdrv::warn!("intelgpu: the screen did not turn off in time");
    }
    OK
}

unsafe extern "C" fn resume(ctx: *mut c_void) -> Status {
    // SAFETY: ctx is the leaked Laptop.
    let l = unsafe { &*(ctx as *const Laptop) };
    let Some(a) = l.asleep.lock().take() else { return OK };
    let lit = gm45::lit(&l.regs);
    let mut changed = 0;
    for (i, &v) in a.gtt.iter().enumerate() {
        if l.gtt.read32(i * 4) != v {
            l.gtt.write32(i * 4, v);
            changed += 1;
        }
    }
    l.pci.write32(LBB, a.brightness);
    justdrv::info!(
        "intelgpu: awake, the firmware left the screen {}; {changed} GTT entries written back",
        if lit { "on" } else { "off" }
    );
    let r = gm45::restore(&l.regs, &a.mode);
    justdrv::info!("intelgpu: the screen now: {:08x?}", gm45::save(&l.regs).summary());
    match r {
        Ok(()) => OK,
        Err(e) => {
            justdrv::warn!("intelgpu: after sleep, {e}");
            E_IO
        }
    }
}
