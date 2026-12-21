//! More than one monitor, on the pipes the firmware lit.
//!
//! The driver does not set modes yet (no PLL, no link training), but when
//! the firmware lit several monitors (often the laptop's panel and an
//! external one, showing the same picture), each pipe keeps its mode and
//! only its plane moves: one framebuffer in memory, mapped in the global
//! GTT, and each plane shows its rectangle of it (PLANE_OFFSET), side by
//! side or mirrored. Pipes left out go dark; a one-monitor mode puts back
//! what the firmware had.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, Ordering};
use intel_gt::{reg, LitPipe};
use justdrv::{DisplayHead, DisplayMode, DisplayOutput, Dma, Framebuffer, Mmio, Mutex, Status, E_INVAL, E_NOMEM, OK, OUTPUT_CONNECTED};

/// The global GTT window for the shared framebuffer: three 2560 x 1440
/// monitors side by side fit.
pub const WINDOW: u64 = 64 << 20;

/// A plane's registers as the firmware left them.
#[derive(Clone, Copy)]
struct Saved {
    ctl: u32,
    stride: u32,
    pos: u32,
    offset: u32,
    size: u32,
    surf: u32,
}

pub struct Heads {
    mmio: Mmio,
    gtt: Mmio,
    entries: u64,
    pipes: Vec<LitPipe>,
    saved: Vec<Saved>,
    window: u64,
    /// The framebuffer the planes show, once `set_heads` made one.
    memory: Mutex<Option<Dma>>,
}

static HEADS: AtomicPtr<Heads> = AtomicPtr::new(core::ptr::null_mut());

fn plane(pipe: usize, r: usize) -> usize {
    r + pipe * reg::PIPE_STRIDE
}

impl Heads {
    fn set_pte(&self, index: u64, v: u64) {
        if index < self.entries {
            // SAFETY: inside the mapped GTT; entries are written whole.
            unsafe { core::ptr::write_volatile((self.gtt.base() as *mut u64).add(index as usize), v) }
        }
    }

    /// Puts every plane back as the firmware had it.
    fn restore(&self) {
        let m = &self.mmio;
        for (p, s) in self.pipes.iter().zip(&self.saved) {
            m.write32(plane(p.pipe, reg::PLANE_CTL), s.ctl);
            m.write32(plane(p.pipe, reg::PLANE_STRIDE), s.stride);
            m.write32(plane(p.pipe, reg::PLANE_POS), s.pos);
            m.write32(plane(p.pipe, reg::PLANE_OFFSET), s.offset);
            m.write32(plane(p.pipe, reg::PLANE_SIZE), s.size);
            m.write32(plane(p.pipe, reg::PLANE_SURF), s.surf);
        }
    }

    fn set(&self, size: DisplayMode, list: &[DisplayHead], fb: &mut Framebuffer) -> Status {
        let (w, h) = (size.width, size.height);
        let heads: Vec<(u32, u32, u32, u32, u32)> = list.iter().map(|d| (d.output, d.x, d.y, d.width, d.height)).collect();
        if list.iter().any(|d| d.y.checked_add(d.height).is_none_or(|b| b > h)) {
            return E_INVAL;
        }
        let Some(planes) = intel_gt::plan_planes(&self.pipes, w, self.window, &heads) else { return E_INVAL };
        let bytes = (w as u64 * h as u64 * 4).next_multiple_of(4096);
        if bytes == 0 || bytes > WINDOW {
            return E_INVAL;
        }
        let Some(mem) = Dma::new(bytes as usize) else { return E_NOMEM };
        mem.as_mut_slice().fill(0);
        crate::flush(mem.as_ptr(), mem.len());
        let mut memory = self.memory.lock();
        for i in 0..bytes / 4096 {
            self.set_pte(self.window / 4096 + i, intel_gt::ggtt_pte(mem.phys() + i * 4096));
        }
        // The GPU sees the new entries only after a flush.
        // SAFETY: inside the mapped GTT.
        let _ = unsafe { core::ptr::read_volatile((self.gtt.base() as *const u64).add(self.entries as usize - 1)) };
        let m = &self.mmio;
        m.write32(reg::GFX_FLSH_CNTL, 1);
        for (p, s) in self.pipes.iter().zip(&self.saved) {
            match planes.iter().find(|q| q.pipe == p.pipe) {
                Some(q) => {
                    // Linear (tiling bits 12:10 clear), the firmware's format.
                    m.write32(plane(p.pipe, reg::PLANE_CTL), (s.ctl & !(7 << 10)) | reg::PLANE_ENABLE);
                    m.write32(plane(p.pipe, reg::PLANE_STRIDE), q.stride);
                    m.write32(plane(p.pipe, reg::PLANE_POS), 0);
                    m.write32(plane(p.pipe, reg::PLANE_OFFSET), q.offset);
                    m.write32(plane(p.pipe, reg::PLANE_SIZE), q.size);
                    // The surface last: it arms the update at the next frame.
                    m.write32(plane(p.pipe, reg::PLANE_SURF), q.surf);
                }
                None => {
                    m.write32(plane(p.pipe, reg::PLANE_CTL), s.ctl & !reg::PLANE_ENABLE);
                    m.write32(plane(p.pipe, reg::PLANE_SURF), s.surf);
                }
            }
        }
        // The kernel maps it write-combining: the display reads memory
        // without snooping the processor's caches.
        *fb = Framebuffer { phys: mem.phys(), virt: 0, width: w, height: h, pitch: w * 4, red: 16, green: 8, blue: 0, _pad: 0 };
        // The old framebuffer goes once the planes have moved on.
        justdrv::sleep_ms(40);
        *memory = Some(mem);
        justdrv::info!("intelgpu: {}x{} on {} of {} lit pipes", w, h, planes.len(), self.pipes.len());
        OK
    }
}

unsafe extern "C" fn outputs(ctx: *mut c_void, out: *mut DisplayOutput, max: usize) -> usize {
    // SAFETY: ctx is the leaked Heads; out holds max outputs.
    let hs = unsafe { &*(ctx as *const Heads) };
    for (i, p) in hs.pipes.iter().take(max).enumerate() {
        // SAFETY: as above, i < max.
        unsafe { out.add(i).write(DisplayOutput { width: p.width, height: p.height, flags: OUTPUT_CONNECTED, _pad: 0 }) };
    }
    hs.pipes.len()
}

unsafe extern "C" fn set_heads(ctx: *mut c_void, size: DisplayMode, heads: *const DisplayHead, count: usize, fb: *mut Framebuffer) -> Status {
    if heads.is_null() || fb.is_null() || count == 0 || count > 4 {
        return E_INVAL;
    }
    // SAFETY: ctx is the leaked Heads; heads holds count heads and fb is
    // valid for the call.
    let (hs, list, fb) = unsafe { (&*(ctx as *const Heads), core::slice::from_raw_parts(heads, count), &mut *fb) };
    hs.set(size, list, fb)
}

/// A one-monitor mode on the firmware's screen: the planes go back to it.
pub fn back_to_firmware() {
    let p = HEADS.load(Ordering::Acquire);
    if !p.is_null() {
        // SAFETY: HEADS holds a leaked Heads or null.
        let hs = unsafe { &*p };
        let _memory = hs.memory.lock();
        hs.restore();
    }
}

/// Offers the lit `pipes` to the kernel as the outputs of `display`, with
/// the shared framebuffer at global GTT `window`.
pub fn offer(display: u32, mmio: Mmio, gtt: Mmio, entries: u64, pipes: Vec<LitPipe>, window: u64) {
    let saved = pipes
        .iter()
        .map(|p| Saved {
            ctl: mmio.read32(plane(p.pipe, reg::PLANE_CTL)),
            stride: mmio.read32(plane(p.pipe, reg::PLANE_STRIDE)),
            pos: mmio.read32(plane(p.pipe, reg::PLANE_POS)),
            offset: mmio.read32(plane(p.pipe, reg::PLANE_OFFSET)),
            size: mmio.read32(plane(p.pipe, reg::PLANE_SIZE)),
            surf: mmio.read32(plane(p.pipe, reg::PLANE_SURF)),
        })
        .collect();
    let n = pipes.len();
    let hs: &'static Heads = Box::leak(Box::new(Heads { mmio, gtt, entries, pipes, saved, window, memory: Mutex::new(None) }));
    let ctx = hs as *const Heads as *mut c_void;
    HEADS.store(ctx as *mut Heads, Ordering::Release);
    if justdrv::display_heads(display, ctx, outputs, set_heads) >= 0 {
        justdrv::info!("intelgpu: {n} monitors lit by the firmware, offered as outputs (framebuffer window at GTT {window:#x})");
        justdrv::display_changed(display);
    }
}
