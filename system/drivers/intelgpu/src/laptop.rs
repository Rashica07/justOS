//! Sleep on GM45 laptops, where the driver only keeps the firmware's
//! screen: `intel_gt::gm45` turns the mode off and writes it back; here are
//! the hooks, the global GTT's entries behind the framebuffer (their memory
//! survives, but the firmware may set it up again) and the brightness byte
//! in configuration space. The firmware offers no mode of the panel's own
//! shape: a picture as large as the panel is offered next to its own.

use crate::heads::Regs;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU8, Ordering};
use intel_gt::display::Io;
use intel_gt::gm45::{self, Panel, Saved};
use justdrv::{DeviceInfo, DisplayDesc, DisplayMode, Framebuffer, Mmio, Mutex, Pci, Status, E_INVAL, E_IO, OK, RES_MEMORY};

/// The legacy brightness, a byte the firmware and the panel's PWM use.
const LBB: u16 = 0xF4;
/// Backlight PWM control 2: bit 31 the PWM runs, bit 30 `LBB` scales it
/// (without it the byte does nothing).
const BLC_CTL2: usize = 0x61250;

struct Laptop {
    pci: Pci,
    regs: Regs,
    gtt: Mmio,
    entries: usize,
    asleep: Mutex<Option<Asleep>>,
    screen: Framebuffer,
    panel: Option<Panel>,
    /// The picture's memory and its bytes, for the largest of the modes.
    picture: Option<(*mut u8, usize)>,
    /// Last non-zero legacy backlight byte (`LBB`), for DPMS on/off restore.
    lbb_level: AtomicU8,
}

struct Asleep {
    mode: Saved,
    gtt: Vec<u32>,
    brightness: u32,
}

impl Laptop {
    /// Makes the whole picture black.
    fn blank(&self) {
        if let Some((start, bytes)) = self.picture {
            // SAFETY: mapped for that many bytes in `start`, never unmapped.
            unsafe { core::ptr::write_bytes(start, 0, bytes) };
        }
    }
}

/// Whether the global GTT's entries map `bytes` from `offset` on to memory
/// in one piece, as the firmware's framebuffer is.
fn one_piece(gtt: &Mmio, entries: usize, offset: u64, bytes: u64) -> bool {
    let (first, count) = ((offset / 4096) as usize, bytes.div_ceil(4096) as usize);
    if first + count > entries {
        return false;
    }
    let start = gtt.read32(first * 4);
    start & 1 != 0 && (0..count).all(|i| gtt.read32((first + i) * 4) == start.wrapping_add(i as u32 * 4096))
}

unsafe extern "C" fn modes(ctx: *mut c_void, out: *mut DisplayMode, max: usize) -> usize {
    // SAFETY: ctx is the leaked Laptop.
    let l = unsafe { &*(ctx as *const Laptop) };
    let own = DisplayMode { width: l.screen.width, height: l.screen.height };
    let list = l.panel.map(|p| DisplayMode { width: p.width, height: p.height }).into_iter().chain([own]);
    list.take(max).enumerate().map(|(i, m)| unsafe { out.add(i).write(m) }).count() // SAFETY: out holds max modes.
}

unsafe extern "C" fn set_mode(ctx: *mut c_void, mode: DisplayMode, out: *mut Framebuffer) -> Status {
    // SAFETY: ctx is the leaked Laptop.
    let l = unsafe { &*(ctx as *const Laptop) };
    let native = l.panel.filter(|p| (p.width, p.height) == (mode.width, mode.height));
    if native.is_none() && (mode.width, mode.height) != (l.screen.width, l.screen.height) {
        return E_INVAL;
    }
    if let Some(p) = l.panel.filter(|p| p.is_native(&l.regs) != native.is_some()) {
        let r = p.show(&l.regs, native.is_some(), || l.blank());
        justdrv::info!("intelgpu: {}x{}: {r:?}, the screen now: {:08x?}", mode.width, mode.height, gm45::save(&l.regs).summary());
        if r.is_err() {
            return E_IO;
        }
    }
    let fb = native.map_or(l.screen, |p| Framebuffer { width: p.width, height: p.height, pitch: p.pitch(), virt: 0, ..l.screen });
    // SAFETY: out is valid for the call.
    unsafe { *out = fb };
    OK
}

/// Waits until the panel is past rows `y` to `y + height`.
unsafe extern "C" fn wait(ctx: *mut c_void, y: u32, height: u32) {
    // SAFETY: ctx is the leaked Laptop.
    let l = unsafe { &*(ctx as *const Laptop) };
    let mut last = u32::MAX;
    loop {
        let left = gm45::beam_left(&l.regs, y, height);
        // Not going down: a new frame, or a pipe that stands still.
        if left == 0 || left >= last {
            return;
        }
        last = left;
        // Some 18 us a line: sleep over 2 ms, else look again soon.
        if left > 120 {
            justdrv::sleep_ms(1);
        } else {
            l.regs.us(50);
        }
    }
}

/// Registers the screen, and lets the computer sleep if the mode on it can
/// be brought back. False: the registers are not reached or show something
/// else, nothing was registered.
pub fn start(dev: &DeviceInfo, screen: Framebuffer, name: &str) -> bool {
    let (bar0, aperture) = (dev.resources[0], dev.resources[2]);
    let gtt_off = gm45::gtt_offset(dev.device);
    if bar0.kind != RES_MEMORY || bar0.base == 0 || bar0.size < 2 * gtt_off || aperture.kind != RES_MEMORY {
        justdrv::warn!("intelgpu: no register BAR: the computer stays awake");
        return false;
    }
    let entries = (aperture.size / 4096).min(gtt_off / 4) as usize;
    let maps = (Mmio::map(bar0.base, gtt_off as usize), Mmio::map(bar0.base + gtt_off, entries * 4));
    let (Some(regs), Some(gtt)) = maps else {
        justdrv::warn!("intelgpu: cannot map the registers: the computer stays awake");
        return false;
    };
    let regs = Regs(regs);
    if let Err(e) = gm45::check(&regs) {
        justdrv::warn!("intelgpu: {e}: it would not come back after sleep, the computer stays awake");
        return false;
    }
    justdrv::info!("intelgpu: the screen can be brought back after sleep: {:08x?}", gm45::save(&regs).summary());
    let panel = gm45::panel(&regs).filter(|p| {
        let bytes = u64::from(p.pitch()) * u64::from(p.height);
        let start = screen.phys - aperture.base;
        let whole = p.start() == start && start + bytes <= aperture.size && one_piece(&gtt, entries, start, bytes);
        justdrv::info!("intelgpu: the panel is {}x{}{}", p.width, p.height, if whole { "" } else { ", without memory for it" });
        whole
    });
    // Without a panel of another size the mode never changes.
    let picture = panel.and_then(|p| {
        let bytes = (p.pitch() * p.height).max(screen.pitch * screen.height) as usize;
        justdrv::map_framebuffer(screen.phys, bytes).map(|start| (start, bytes))
    });
    let pci = Pci(dev.id);
    let init_lbb = (pci.read32(LBB) & 0xFF) as u8;
    let l: &'static Laptop = Box::leak(Box::new(Laptop {
        pci,
        regs,
        gtt,
        entries,
        asleep: Mutex::new(None),
        screen,
        panel,
        picture,
        lbb_level: AtomicU8::new(if init_lbb > 0 { init_lbb } else { 0xFF }),
    }));
    let ctx = l as *const Laptop as *mut c_void;
    let desc: &'static DisplayDesc =
        Box::leak(Box::new(DisplayDesc { ctx, modes, set_mode, flush: None, name: justdrv::model_name(name) }));
    let n = justdrv::display_register(dev.id, desc);
    if n >= 0 {
        justdrv::display_wait(n as u32, ctx, wait);
        if init_lbb > 0 && l.regs.0.read32(BLC_CTL2) >> 30 == 0b11 {
            justdrv::display_power(n as u32, ctx, Some(set_power), Some(set_backlight));
        }
    }
    justdrv::power_hooks(dev.id, ctx, Some(suspend), resume);
    true
}

fn write_lbb(pci: &Pci, byte: u8) {
    let cur = pci.read32(LBB);
    pci.write32(LBB, (cur & !0xFF) | u32::from(byte));
}

unsafe extern "C" fn set_backlight(ctx: *mut c_void, percent: u8) -> Status {
    // SAFETY: ctx is the leaked Laptop.
    let l = unsafe { &*(ctx as *const Laptop) };
    let byte = if percent == 0 {
        0
    } else {
        let v = ((u32::from(percent.min(100)) * 255) / 100).max(8) as u8;
        l.lbb_level.store(v, Ordering::Relaxed);
        v
    };
    write_lbb(&l.pci, byte);
    OK
}

unsafe extern "C" fn set_power(ctx: *mut c_void, on: bool) -> Status {
    // SAFETY: ctx is the leaked Laptop.
    let l = unsafe { &*(ctx as *const Laptop) };
    let byte = if on { l.lbb_level.load(Ordering::Relaxed).max(8) } else { 0 };
    write_lbb(&l.pci, byte);
    OK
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
