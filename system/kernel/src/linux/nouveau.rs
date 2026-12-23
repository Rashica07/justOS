//! /dev/dri/renderD131: an NVIDIA GPU as Linux's nouveau DRM driver shows it
//! to programs, for Mesa's nvc0 (OpenGL) and NVK (Vulkan) drivers.
//!
//! A program makes channels, on which the GPU runs buffers of commands in
//! order. There are two ways to use them. OpenGL's: buffers get their
//! address when they are made (GEM_NEW) and each submission (GEM_PUSHBUF)
//! lists those it uses, which CPU_PREP then waits for. Vulkan's, chosen
//! with VM_INIT: the program places buffers itself (VM_BIND) and submits
//! addresses (EXEC), with DRM sync objects to wait for and signal.
//!
//! What runs the work is an NVIDIA graphics driver
//! ([`justdk::NouveauDesc`]), or, for tests, [`register_test_device`]'s,
//! which runs nothing. Work and changes of the address space go to it in one
//! queue: what was given before is done before.
//!
//! The layouts follow Linux's include/uapi/drm/nouveau_drm.h and nouveau's
//! include/nvif (MIT licensed), as Mesa 25 uses them.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU64, Ordering};

use justdk::{AmdgpuMap, GpuDone, NouveauDesc, NouveauPush, Status};

use super::drm::{Bo, Fence};
use super::drm_core::{self, copy_in, next_bo, read32, read64, wait_until, Arg, PciIds, Shared, CHANGED};
use super::drm_vm::{system_share, Calls, Gpu, Range, Ranges, PAGE};
use super::err;
use super::fd::Kind;
use crate::sync::{IrqLock, Mutex};

/// Its device numbers and path (Linux's third render node is 130).
pub const RDEV: u64 = 0xe283;
pub const NODE: &str = "/dev/dri/renderD131";
pub const MINOR: u32 = 131;

const DOMAIN_VRAM: u32 = 1 << 1;
const DOMAIN_GART: u32 = 1 << 2;
const DOMAIN_MAPPABLE: u32 = 1 << 3;
const DOMAIN_NO_SHARE: u32 = 1 << 5;

/// The most buffers of commands a submission has.
const MAX_PUSHES: usize = 1024;
/// Where the addresses given to buffers start.
const VA_START: u64 = 1 << 38;
/// Pages with a kind (tiled) start at a multiple of the large page's size.
const LARGE_PAGE: u64 = 128 << 10;

// ----------------------------------------------------------------------------
// The device

pub struct Device {
    pub ids: PciIds,
    desc: &'static NouveauDesc,
    gpu: Arc<Gpu>,
}

static DEVICE: IrqLock<Option<Arc<Device>>> = IrqLock::new(None);

pub fn device() -> Option<Arc<Device>> {
    DEVICE.lock().clone()
}

fn register(ids: PciIds, desc: &'static NouveauDesc) -> bool {
    let mut d = DEVICE.lock();
    if d.is_some() {
        return false;
    }
    *d = Some(Arc::new(Device {
        ids,
        desc,
        gpu: Gpu::new(
            "nouveau",
            Calls {
                ctx: desc.ctx,
                visible_phys: desc.visible_phys,
                mem_alloc: desc.mem_alloc,
                mem_free: desc.mem_free,
                vm_map: desc.vm_map,
            },
        ),
    }));
    true
}

/// An NVIDIA graphics driver offers its GPU (`nouveau_register`).
pub fn register_driver(dev: &justdk::DeviceInfo, desc: &'static NouveauDesc) -> bool {
    let ids = PciIds {
        driver: "nouveau",
        vendor: dev.vendor,
        device: dev.device,
        subsystem_vendor: dev.subsystem_vendor,
        subsystem: dev.subsystem,
        revision: dev.revision,
        location: dev.location,
    };
    let ok = register(ids, desc);
    if ok {
        crate::info!("nouveau", "NVIDIA GPU {:04x} for programs at {NODE}: {} MiB of video memory", dev.device, desc.vram_size >> 20);
    }
    ok
}

/// What the driver knows of a buffer, whichever process uses it.
#[derive(Default)]
pub struct Extra {
    /// The last submission that listed it.
    last: Option<Arc<Fence>>,
    /// Where it was asked to be: one or more domains (0: of another device).
    domains: u32,
    /// How its pages are laid out (0: in a line), and the program's word on
    /// the size of a tile.
    kind: u32,
    tile_mode: u32,
}

/// The classes of the engines of a graphics chip: 2D, copies from the
/// commands, 3D, compute and copies.
fn classes(chipset: u32) -> [u32; 5] {
    match chipset {
        ..0xf0 => [0x902d, 0xa040, 0xa097, 0xa0c0, 0xa0b5],
        0xf0..0x100 => [0x902d, 0xa140, 0xa197, 0xa1c0, 0xa0b5],
        0x100..0x110 => [0x902d, 0xa140, 0xa297, 0xa1c0, 0xa0b5],
        0x110..0x120 => [0x902d, 0xa140, 0xb097, 0xb0c0, 0xb0b5],
        0x120..0x130 => [0x902d, 0xa140, 0xb197, 0xb1c0, 0xb0b5],
        0x130 => [0x902d, 0xa140, 0xc097, 0xc0c0, 0xc0b5],
        _ => [0x902d, 0xa140, 0xc197, 0xc1c0, 0xc1b5],
    }
}

// ----------------------------------------------------------------------------
// The test device: runs nothing

mod test {
    use super::*;

    static NEXT: AtomicU64 = AtomicU64::new(1);
    static NEXT_BYTE: AtomicU64 = AtomicU64::new(0);

    unsafe extern "C" fn vm_create(_: *mut c_void) -> Status {
        NEXT.fetch_add(1, Ordering::Relaxed) as Status
    }

    unsafe extern "C" fn vm_destroy(_: *mut c_void, _: u32) {}

    /// There is no memory a program could map.
    unsafe extern "C" fn mem_alloc(_: *mut c_void, bytes: u64, align: u64, visible: bool, offset: *mut u64) -> Status {
        if visible {
            return justdk::E_NOMEM;
        }
        let at = NEXT_BYTE.fetch_add(bytes + align, Ordering::Relaxed).next_multiple_of(align);
        // SAFETY: the caller's word.
        unsafe { *offset = at };
        justdk::OK
    }

    unsafe extern "C" fn mem_free(_: *mut c_void, _: u64, _: u64) {}

    unsafe extern "C" fn vm_map(_: *mut c_void, _: *const AmdgpuMap, done: GpuDone, cookie: *mut c_void) -> Status {
        // SAFETY: as the driver's thread would.
        unsafe { done(cookie, 0) };
        justdk::OK
    }

    unsafe extern "C" fn channel_create(_: *mut c_void, _: u32) -> Status {
        NEXT.fetch_add(1, Ordering::Relaxed) as Status
    }

    unsafe extern "C" fn channel_destroy(_: *mut c_void, _: u32) {}

    unsafe extern "C" fn submit(_: *mut c_void, _: u32, _: *const NouveauPush, _: usize, done: GpuDone, cookie: *mut c_void) -> Status {
        // SAFETY: as above.
        unsafe { done(cookie, 0) };
        justdk::OK
    }

    unsafe extern "C" fn clock(_: *mut c_void) -> u64 {
        crate::time::uptime_ns()
    }

    pub static DESC: NouveauDesc = NouveauDesc {
        ctx: core::ptr::null_mut(),
        pci_device: 0x1180,
        pci_revision: 0xa1,
        chipset: 0xe4,
        gpcs: 4,
        tpcs: 8,
        rops: 4,
        va_end: 1 << 40,
        private_start: 0xff_0000_0000,
        private_end: 0x100_0000_0000,
        vram_size: 2 << 30,
        visible_size: 256 << 20,
        visible_phys: 0,
        vm_create,
        vm_destroy,
        mem_alloc,
        mem_free,
        vm_map,
        channel_create,
        channel_destroy,
        submit,
        clock,
    };
}

/// Registers the test device: a GK104 GPU (GTX 680, 10de:1180) that runs
/// nothing. For trying Mesa's NVIDIA drivers without the hardware.
pub fn register_test_device() -> bool {
    let ids = PciIds {
        driver: "nouveau",
        vendor: 0x10de,
        device: 0x1180,
        subsystem_vendor: 0x10de,
        subsystem: 0x097a,
        revision: 0xa1,
        // Bus 0xfc, so as not to look like any real device.
        location: 0xfc00,
    };
    register(ids, &test::DESC)
}

// ----------------------------------------------------------------------------
// A DRM file

#[derive(Default)]
struct State {
    /// The driver's numbers of its channels.
    channels: BTreeSet<u32>,
    ranges: Ranges,
    /// The first page of the buffers the kernel placed, by their number.
    placed: BTreeMap<u32, u64>,
    /// The program places its buffers itself (VM_INIT). Settled by the
    /// first buffer or channel.
    own: Option<bool>,
    /// The last work submitted.
    last: Option<Arc<Fence>>,
}

pub struct Nouveau {
    dev: Arc<Device>,
    vm: u32,
    /// Locked after `st` where both are.
    pub objs: Shared,
    st: Mutex<State>,
}

impl Nouveau {
    /// Gives a new buffer of the file its handle and, unless the program
    /// places buffers itself, its address.
    fn add(&self, bo: Arc<Bo>, align: u64) -> Result<u32, i64> {
        let mut st = self.st.lock();
        if !*st.own.get_or_insert(false) && !st.placed.contains_key(&bo.id()) {
            let kind = bo.nv.lock().kind;
            let align = align.max(if kind != 0 { LARGE_PAGE } else { PAGE }) / PAGE;
            let pages = bo.size() / PAGE;
            let first = st.ranges.free(VA_START / PAGE, self.dev.desc.private_start / PAGE, pages, align).ok_or(-err::ENOMEM)?;
            self.dev.gpu.map_buffer(self.vm, (first, first + pages), Some(&bo), 0, kind)?;
            st.placed.insert(bo.id(), first);
            st.ranges.0.insert(first, Range { pages, bo: Some(bo.clone()), at: 0 });
        }
        Ok(self.objs.add(bo))
    }

    /// Closes a handle. Where the kernel placed the buffer, it goes away
    /// from there once the work given is done; where the program did, its
    /// mappings keep it until they go.
    fn close(&self, handle: u32) -> Result<i64, i64> {
        let mut st = self.st.lock();
        let bo = self.objs.st.lock().handles.remove(&handle).ok_or(-err::EINVAL)?;
        if let Some(first) = st.placed.remove(&bo.id()) {
            let parts = st.ranges.take(first, first + bo.size() / PAGE);
            self.dev.gpu.unmap(self.vm, parts)?;
        }
        Ok(0)
    }

    /// The GPU address of a buffer the kernel placed (0: it did not).
    fn address(&self, bo: &Bo) -> u64 {
        self.st.lock().placed.get(&bo.id()).map_or(0, |p| p * PAGE)
    }
}

impl Drop for Nouveau {
    fn drop(&mut self) {
        let st = &mut *self.st.lock();
        let d = self.dev.desc;
        for &c in &st.channels {
            // SAFETY: the driver's call with its context.
            unsafe { (d.channel_destroy)(d.ctx, c) }
        }
        let _ = self.dev.gpu.unmap(self.vm, st.ranges.take(0, u64::MAX));
        // SAFETY: as above.
        unsafe { (d.vm_destroy)(d.ctx, self.vm) }
    }
}

/// Opens the node: a new file with its address space.
pub fn open() -> Option<Kind> {
    let dev = device()?;
    // SAFETY: the driver's call with its context.
    let vm = unsafe { (dev.desc.vm_create)(dev.desc.ctx) };
    if vm <= 0 {
        return None;
    }
    Some(Kind::Nouveau(Arc::new(Nouveau { dev, vm: vm as u32, objs: Shared::default(), st: Mutex::new(State::default()) })))
}

pub fn ioctl(f: &Nouveau, req: u64, arg: u64) -> i64 {
    drm_core::ioctl("nouveau", req, arg, |nr, a| {
        let r = match nr {
            0x00 => Ok(drm_core::version(a, (1, 4), "nouveau", "20120801", "nVidia Riva/TNT/GeForce/Quadro/Tesla/Tegra K1+")),
            0x09 => f.close(a.u32(0)),
            0x2e => prime_import(f, a),
            // nouveau's own, from DRM_COMMAND_BASE (0x40).
            0x40 => getparam(f, a),
            0x42 => channel_alloc(f, a),
            0x43 => channel_free(f, a.u32(0)),
            0x47 => nvif(f, a),
            0x50 => vm_init(f, a),
            0x51 => vm_bind(f, a),
            0x52 => exec(f, a),
            0x80 => gem_new(f, a),
            0x81 => pushbuf(f, a),
            0x82 => cpu_prep(f, a),
            // CPU_FINI: nothing was reserved.
            0x83 => Ok(0),
            0x84 => f.objs.bo(a.u32(0)).map(|bo| {
                gem_info(f, a, a.u32(0), &bo);
                0
            }),
            _ => Ok(drm_core::common(&f.objs, nr, a)),
        };
        r.unwrap_or_else(|e| e)
    })
}

/// GETPARAM {param, value}.
fn getparam(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    let d = f.dev.desc;
    let v = match a.u64(0) {
        3 => f.dev.ids.vendor as u64,
        4 => f.dev.ids.device as u64,
        // BUS_TYPE: PCI Express.
        5 => 2,
        8 => d.vram_size,
        // AGP_SIZE: what of the computer's memory the GPU reaches.
        9 => system_share(),
        11 => d.chipset as u64,
        // VM_VRAM_BASE: only the first chips with address spaces have one.
        12 => 0,
        // GRAPH_UNITS: GPCs, TPCs and ROPs.
        13 => d.gpcs as u64 | (d.tpcs as u64) << 8 | (d.rops as u64) << 32,
        // SAFETY: the driver's call with its context.
        14 => unsafe { (d.clock)(d.ctx) },
        // HAS_BO_USAGE, HAS_PAGEFLIP, HAS_VMA_TILEMODE.
        15 | 16 | 20 => 1,
        17 => MAX_PUSHES as u64,
        18 => d.visible_size,
        19 => f.dev.gpu.used.load(Ordering::Relaxed),
        _ => return Err(-err::EINVAL),
    };
    a.set64(8, v);
    Ok(0)
}

/// NVIF {version, type, owner, route, token, object}: nouveau's interface
/// to the objects of the hardware. Mesa asks it what the GPU is and which
/// classes its engines have; the objects it makes need nothing here.
fn nvif(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    const SCLASS: u8 = 1;
    const NEW: u8 = 2;
    const DEL: u8 = 3;
    const MTHD: u8 = 4;
    const DEVICE_INFO: u8 = 0;
    const DATA: usize = 24;
    let d = f.dev.desc;
    if a.buf[0] != 0 {
        return Err(-err::ENOSYS);
    }
    match a.buf[1] {
        0 | NEW | DEL => {}
        SCLASS => {
            // {version, count}, then {class, least and greatest version}.
            let room = a.buf[DATA + 1] as usize;
            let list = classes(d.chipset);
            for (i, &c) in list.iter().enumerate().take(room.min(list.len())) {
                a.set32(DATA + 8 + i * 8, c);
                // Any version.
                a.set32(DATA + 12 + i * 8, 0xffff_ffff);
            }
            a.buf[DATA + 1] = list.len() as u8;
        }
        MTHD if a.buf[DATA + 1] == DEVICE_INFO => {
            let at = DATA + 8;
            let family = match d.chipset {
                ..0x110 => 8,
                0x110..0x130 => 9,
                _ => 10,
            };
            a.buf[at..at + 104].fill(0);
            // PCI Express.
            a.buf[at + 1] = 3;
            a.buf[at + 2..at + 4].copy_from_slice(&(d.chipset as u16).to_le_bytes());
            a.buf[at + 4] = d.pci_revision as u8;
            a.buf[at + 5] = family;
            a.set64(at + 8, d.vram_size);
            a.set64(at + 16, d.vram_size);
            let name = alloc::format!("NV{:X}", d.chipset);
            a.buf[at + 24..at + 24 + name.len()].copy_from_slice(name.as_bytes());
            a.buf[at + 40..at + 40 + name.len()].copy_from_slice(name.as_bytes());
        }
        _ => return Err(-err::EINVAL),
    }
    Ok(0)
}

// --- Channels

/// CHANNEL_ALLOC {engine flag, engine, channel, domains of buffers of
/// commands, notifier, subchannels, their count}.
fn channel_alloc(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    const GRAPHICS: u32 = 1;
    const COPY: u32 = 0x30;
    // The video engines are not offered. Copies alone run on the graphics
    // engine's channels as well.
    if a.u32(0) == u32::MAX && !matches!(a.u32(4), 0 | GRAPHICS | COPY) {
        return Err(-err::ENOSYS);
    }
    let d = f.dev.desc;
    let mut st = f.st.lock();
    // SAFETY: the driver's call with its context.
    let c = unsafe { (d.channel_create)(d.ctx, f.vm) };
    if c <= 0 {
        return Err(if c == justdk::E_NOMEM { -err::ENOMEM } else { -err::ENODEV });
    }
    st.own.get_or_insert(false);
    st.channels.insert(c as u32);
    a.buf[8..88].fill(0);
    a.set32(8, c as u32);
    a.set32(12, DOMAIN_VRAM | DOMAIN_GART);
    Ok(0)
}

fn channel_free(f: &Nouveau, channel: u32) -> Result<i64, i64> {
    if !f.st.lock().channels.remove(&channel) {
        return Err(-err::ENOENT);
    }
    // SAFETY: the driver's call with its context.
    unsafe { (f.dev.desc.channel_destroy)(f.dev.desc.ctx, channel) };
    Ok(0)
}

/// Queues buffers of commands on a channel of the file.
fn submit(f: &Nouveau, channel: u32, pushes: &[NouveauPush]) -> Result<Arc<Fence>, i64> {
    if f.dev.gpu.is_lost() {
        return Err(-err::ENODEV);
    }
    let d = f.dev.desc;
    let mut st = f.st.lock();
    if !st.channels.contains(&channel) {
        return Err(-err::ENOENT);
    }
    // The buffers stay while the address space has them, and changes of it
    // wait for this job.
    // SAFETY: the list lives for the call.
    let done = f
        .dev
        .gpu
        .give(Vec::new(), None, |done, cookie| unsafe { (d.submit)(d.ctx, channel, pushes.as_ptr(), pushes.len(), done, cookie) })?;
    st.last = Some(done.clone());
    Ok(done)
}

// --- Buffers

/// Fills {handle, domain, size, offset, map_handle, tile_mode, tile_flags}.
fn gem_info(f: &Nouveau, a: &mut Arg, handle: u32, bo: &Bo) {
    let address = f.address(bo);
    let nv = bo.nv.lock();
    let domain = match nv.domains {
        DOMAIN_VRAM | DOMAIN_GART => nv.domains,
        _ if bo.is_video() => DOMAIN_VRAM,
        _ => DOMAIN_GART,
    };
    a.set32(0, handle);
    a.set32(4, domain);
    a.set64(8, bo.size());
    a.set64(16, address);
    a.set64(24, (bo.id() as u64) << 32);
    a.set32(32, nv.tile_mode);
    a.set32(36, nv.kind << 8);
}

/// GEM_NEW {info: as gem_info; channel_hint, align}.
fn gem_new(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    let (domains, size, tile_mode, flags, align) = (a.u32(4), a.u64(8), a.u32(32), a.u32(36), a.u32(44));
    let d = f.dev.desc;
    if size == 0 || size > d.vram_size.max(system_share()) || align > 1 << 30 {
        return Err(-err::EINVAL);
    }
    if domains & DOMAIN_NO_SHARE != 0 && f.st.lock().own != Some(true) {
        return Err(-err::EINVAL);
    }
    let size = size.next_multiple_of(PAGE);
    let kind = flags >> 8 & 0xff;
    let align = (align as u64).next_power_of_two().max(if kind != 0 { LARGE_PAGE } else { PAGE });
    // What does not fit in video memory goes in the computer's.
    let video = if domains & DOMAIN_VRAM != 0 { f.dev.gpu.video(size, align, domains & DOMAIN_MAPPABLE != 0) } else { None };
    let bo = match video {
        Some(v) => Bo::video(next_bo(), size, v),
        None => Bo::system(next_bo(), size).ok_or(-err::ENOMEM)?,
    };
    *bo.nv.lock() = Extra { last: None, domains: domains & (DOMAIN_VRAM | DOMAIN_GART), kind, tile_mode };
    let bo = Arc::new(bo);
    let handle = f.add(bo.clone(), align)?;
    gem_info(f, a, handle, &bo);
    Ok(0)
}

/// PRIME_FD_TO_HANDLE {handle, flags, fd}.
fn prime_import(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    let r = drm_core::prime_import(&f.objs, a, |bo| f.dev.gpu.reaches(bo));
    if r == 0 {
        let handle = a.u32(0);
        let bo = f.objs.bo(handle)?;
        if let Err(e) = f.add(bo, PAGE) {
            f.objs.st.lock().handles.remove(&handle);
            return Err(e);
        }
    }
    Ok(r)
}

/// CPU_PREP {handle, flags}: waits until the GPU is through with a buffer.
fn cpu_prep(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    const NO_WAIT: u32 = 1;
    let bo = f.objs.bo(a.u32(0))?;
    let last = bo.nv.lock().last.clone();
    // Where the program places its buffers nothing says which ones its work
    // used: all of it is waited for.
    let work = {
        let st = f.st.lock();
        st.last.clone().filter(|_| st.own == Some(true))
    };
    let end = if a.u32(4) & NO_WAIT != 0 { 0 } else { crate::time::uptime_ns() + 30_000_000_000 };
    let idle = wait_until(end, || last.iter().chain(&work).all(|l| l.ready()));
    if idle {
        Ok(0)
    } else {
        Err(-err::EBUSY)
    }
}

/// GEM_PUSHBUF {channel, buffer count and list, relocation count, push
/// count, relocations, pushes, two words to end with, free memory}.
fn pushbuf(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    const SYNC: u64 = 1;
    let (channel, nr_buffers, nr_relocs, nr_push) = (a.u32(0), a.u32(4) as usize, a.u32(16) as usize, a.u32(20) as usize);
    if f.st.lock().own == Some(true) {
        return Err(-err::ENOSYS);
    }
    // Buffers keep their addresses, so there is nothing to relocate: the
    // drivers of these GPUs never ask it.
    if nr_buffers > 1024 || nr_push > 512 || nr_relocs != 0 {
        return Err(-err::EINVAL);
    }
    let sync = a.u64(48) & SYNC != 0;
    let mut buffers = Vec::with_capacity(nr_buffers);
    for b in copy_in(a.u64(8), nr_buffers * 40)?.chunks_exact(40) {
        // {user_priv, handle, read, write and valid domains, presumed}.
        buffers.push(f.objs.bo(read32(b, 8))?);
    }
    let mut pushes = Vec::with_capacity(nr_push);
    for p in copy_in(a.u64(32), nr_push * 24)?.chunks_exact(24) {
        // {buffer in the list, pad, offset, length}.
        let bo = buffers.get(read32(p, 0) as usize).ok_or(-err::EINVAL)?;
        let base = f.address(bo);
        let addr = base.checked_add(read64(p, 8)).filter(|_| base != 0).ok_or(-err::EINVAL)?;
        let bytes = u32::try_from(read64(p, 16)).map_err(|_| -err::EINVAL)?;
        push(&mut pushes, addr, bytes);
    }
    let done = submit(f, channel, &pushes)?;
    for bo in &buffers {
        bo.nv.lock().last = Some(done.clone());
    }
    if sync {
        wait_until(u64::MAX, || done.ready());
    }
    // The chips made since 2010 need no words after the commands.
    a.set64(40, 0);
    let used = f.dev.gpu.used.load(Ordering::Relaxed);
    a.set64(48, f.dev.desc.vram_size.saturating_sub(used));
    a.set64(56, system_share());
    Ok(0)
}

/// Lists commands, unless there are none (bit 23 is no part of the length:
/// it says not to read them ahead).
fn push(list: &mut Vec<NouveauPush>, addr: u64, bytes: u32) {
    if bytes & !NO_PREFETCH != 0 {
        list.push(NouveauPush { addr, bytes, _pad: 0 });
    }
}

const NO_PREFETCH: u32 = 1 << 23;

// --- Address spaces the program manages

/// VM_INIT {start, size}: the addresses it leaves to the kernel.
fn vm_init(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    let (start, size) = (a.u64(0), a.u64(8));
    let d = f.dev.desc;
    let mut st = f.st.lock();
    match st.own {
        None => {}
        Some(false) => return Err(-err::ENOSYS),
        Some(true) => return Err(-err::EINVAL),
    }
    // The driver's own part has to be in it.
    if start.checked_add(size).is_none_or(|e| start > d.private_start || e < d.private_end) {
        crate::warn!("nouveau", "a program leaves the driver {start:#x}, {size:#x} bytes: not where it needs them");
        return Err(-err::EINVAL);
    }
    st.own = Some(true);
    Ok(0)
}

/// The sync objects of an array of {flags, handle, timeline point}.
fn syncs(ptr: u64, count: u32) -> Result<Vec<(u32, u64)>, i64> {
    const TIMELINE: u32 = 1;
    if count > 4096 {
        return Err(-err::EINVAL);
    }
    let point = |s: &[u8]| if read32(s, 0) & 0xf == TIMELINE { read64(s, 8) } else { 0 };
    Ok(copy_in(ptr, count as usize * 16)?.chunks_exact(16).map(|s| (read32(s, 4), point(s))).collect())
}

/// Waits for sync objects of the file; those to signal must be there.
fn wait_for(f: &Nouveau, waits: Vec<(u32, u64)>, signals: &[(u32, u64)]) -> Result<(), i64> {
    {
        let objs = f.objs.st.lock();
        if waits.iter().chain(signals).any(|(h, _)| !objs.syncobjs.contains_key(h)) {
            return Err(-err::ENOENT);
        }
    }
    for (h, point) in waits {
        let w = f.objs.fence_to_wait(h, point).ok_or(-err::EINVAL)?;
        f.dev.gpu.wait_foreign(&w);
    }
    Ok(())
}

fn signal_with(f: &Nouveau, signals: Vec<(u32, u64)>, done: &Arc<Fence>) {
    let mut objs = f.objs.st.lock();
    for (h, point) in signals {
        if let Some(s) = objs.syncobjs.get_mut(&h) {
            s.add(point, done.clone());
        }
    }
    drop(objs);
    CHANGED.notify_all();
}

struct Bind {
    first: u64,
    end: u64,
    bo: Option<Arc<Bo>>,
    at: u64,
    kind: u32,
}

/// VM_BIND {op count, flags, wait and signal counts, waits, signals, ops}.
fn vm_bind(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    const RUN_ASYNC: u32 = 1;
    const MAP: u32 = 0;
    const UNMAP: u32 = 1;
    let (count, flags, nr_wait, nr_signal) = (a.u32(0), a.u32(4), a.u32(8), a.u32(12));
    if f.st.lock().own != Some(true) {
        return Err(-err::ENOSYS);
    }
    if count > 4096 || flags & RUN_ASYNC == 0 && nr_wait | nr_signal != 0 {
        return Err(-err::EINVAL);
    }
    let waits = syncs(a.u64(16), nr_wait)?;
    let signals = syncs(a.u64(24), nr_signal)?;
    let mut binds = Vec::new();
    for o in copy_in(a.u64(32), count as usize * 40)?.chunks_exact(40) {
        // {op, flags, handle, pad, address, offset, range}.
        let (op, flags, handle, va, offset, range) =
            (read32(o, 0), read32(o, 4), read32(o, 8), read64(o, 16), read64(o, 24), read64(o, 32));
        let end = va.checked_add(range).filter(|&e| e <= f.dev.desc.va_end).ok_or(-err::EINVAL)?;
        if (va | range | offset) % PAGE != 0 || range == 0 {
            return Err(-err::EINVAL);
        }
        if va < f.dev.desc.private_end && end > f.dev.desc.private_start {
            return Err(-err::EINVAL);
        }
        let bo = match op {
            // Sparse memory (bit 8) is not offered.
            MAP if flags & !0xff == 0 => {
                let bo = f.objs.bo(handle)?;
                if offset.checked_add(range).is_none_or(|e| e > bo.size()) {
                    return Err(-err::EINVAL);
                }
                Some(bo)
            }
            UNMAP => None,
            _ => return Err(-err::EINVAL),
        };
        binds.push(Bind { first: va / PAGE, end: end / PAGE, bo, at: offset / PAGE, kind: flags & 0xff });
    }
    wait_for(f, waits, &signals)?;
    let mut done = None;
    {
        let mut st = f.st.lock();
        for b in binds {
            let parts = st.ranges.take(b.first, b.end);
            done = f.dev.gpu.unmap(f.vm, parts)?.or(done);
            if b.bo.is_some() {
                done = Some(f.dev.gpu.map_buffer(f.vm, (b.first, b.end), b.bo.as_ref(), b.at, b.kind)?);
                st.ranges.0.insert(b.first, Range { pages: b.end - b.first, bo: b.bo, at: b.at });
            }
        }
    }
    signal_with(f, signals, &done.unwrap_or_else(Fence::done));
    Ok(0)
}

/// EXEC {channel, push, wait and signal counts, waits, signals, pushes}.
fn exec(f: &Nouveau, a: &mut Arg) -> Result<i64, i64> {
    const PUSH_NO_PREFETCH: u32 = 1;
    let (channel, count) = (a.u32(0), a.u32(4) as usize);
    if f.st.lock().own != Some(true) {
        return Err(-err::ENOSYS);
    }
    if count > MAX_PUSHES {
        return Err(-err::EINVAL);
    }
    let waits = syncs(a.u64(16), a.u32(8))?;
    let signals = syncs(a.u64(24), a.u32(12))?;
    let mut pushes = Vec::with_capacity(count);
    for p in copy_in(a.u64(32), count * 16)?.chunks_exact(16) {
        // {address, bytes, flags}.
        let (addr, bytes, flags) = (read64(p, 0), read32(p, 8), read32(p, 12));
        if bytes & NO_PREFETCH != 0 {
            return Err(-err::EINVAL);
        }
        push(&mut pushes, addr, bytes | if flags & PUSH_NO_PREFETCH != 0 { NO_PREFETCH } else { 0 });
    }
    wait_for(f, waits, &signals)?;
    let done = submit(f, channel, &pushes)?;
    signal_with(f, signals, &done);
    Ok(0)
}
