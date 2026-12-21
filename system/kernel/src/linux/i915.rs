//! /dev/dri/renderD129: an Intel GPU as Linux's i915 DRM driver shows it
//! to programs, for Mesa's iris (OpenGL) and anv (Vulkan) drivers.
//!
//! A program allocates buffers of the computer's memory (GEM objects),
//! maps them, places them itself at addresses of its GPU address space
//! (softpin) and hands the GPU batches of commands that use them
//! (EXECBUFFER2). The work is synchronized with DRM sync objects (binary
//! and timeline), sync_file descriptors and waits on buffers.
//!
//! What runs the batches is a [`Backend`]: the Intel graphics driver on a
//! real computer, or (for tests) one that runs nothing and reports every
//! batch done at once, with a made-up Tiger Lake device; Mesa itself skips
//! the work with INTEL_NO_HW in that case. Everything a program sees of the
//! device (its id, the engines, the topology of its execution units, the
//! clocks) comes from the backend's [`Info`].
//!
//! The layouts follow Linux's include/uapi/drm/i915_drm.h and drm.h (MIT
//! licensed), as Mesa 26 uses them.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

use super::drm::{Bo, Fence};
use super::fd::{self, Desc, Kind};
use super::{err, user_bytes, user_bytes_mut};
use crate::sync::{IrqLock, Mutex};
use crate::task::WaitQueue;

/// The render node's device numbers (226:129, as glibc packs them).
pub const RDEV: u64 = 0xe281;
pub const NODE: &str = "/dev/dri/renderD129";
pub const MINOR: u32 = 129;

/// The largest buffer, and number of buffers in one batch.
const MAX_BUFFER: u64 = 4 << 30;
const MAX_OBJECTS: usize = 1 << 16;

// ----------------------------------------------------------------------------
// The device

/// What a program learns of the device.
pub struct Info {
    /// PCI ids and place.
    pub device: u16,
    pub revision: u8,
    pub subsystem_vendor: u16,
    pub subsystem: u16,
    pub location: u32,
    /// The command streamer's timestamp frequency, in Hz.
    pub timestamp_hz: u64,
    /// The topology query's answer (drm_i915_query_topology_info).
    pub topology: Vec<u8>,
    /// Execution units and subslices in all.
    pub eu_total: u32,
    pub subslice_total: u32,
    pub slice_mask: u32,
    pub subslice_mask: u32,
    /// The size of the computer's memory the GPU may use.
    pub memory: u64,
    /// Whether the GPU shares the processor's last-level cache.
    pub llc: bool,
}

/// What runs the work.
pub trait Backend: Send + Sync {
    /// A new GPU address space; its number.
    fn vm_create(&self) -> Result<u32, i64>;
    fn vm_destroy(&self, vm: u32);
    /// Runs a batch in address space `vm`: the buffers it uses, each at its
    /// GPU address (and whether the batch writes it), the batch being
    /// `objects[batch]` from byte `start` on. `done` is signaled once the
    /// GPU finished; the call returns as soon as the work is queued.
    fn submit(&self, vm: u32, engine: u32, objects: &[(Arc<Bo>, u64, bool)], batch: usize, start: u32, len: u32, done: Arc<Fence>) -> Result<(), i64>;
    /// A register a program may read (the render engine's timestamp).
    fn reg_read(&self, offset: u64) -> Option<u64>;
}

pub struct Device {
    pub info: Info,
    pub backend: Box<dyn Backend>,
}

static DEVICE: IrqLock<Option<Arc<Device>>> = IrqLock::new(None);

/// Shows `dev` to programs as /dev/dri/renderD129 (the first one only).
pub fn register(dev: Device) -> bool {
    let mut d = DEVICE.lock();
    if d.is_some() {
        return false;
    }
    *d = Some(Arc::new(dev));
    true
}

pub fn device() -> Option<Arc<Device>> {
    DEVICE.lock().clone()
}

/// Woken whenever a fence of this device is signaled or a sync object
/// changes, for those waiting on several at once.
static CHANGED: WaitQueue = WaitQueue::new();

/// Signals `f` and wakes those waiting on sync objects.
pub fn signal(f: &Fence) {
    f.signal();
    CHANGED.notify_all();
}

// ----------------------------------------------------------------------------
// The test device: runs nothing

/// Tiger Lake GT2's topology: one slice of 6 dual subslices of 16
/// execution units each.
/// The topology query's answer: the slices in `slice_mask`, each with the
/// subslices in `subslice_mask`, each with `eus` EUs.
fn topology(slice_mask: u32, subslice_mask: u32, eus: u32) -> Vec<u8> {
    let slices = (32 - slice_mask.leading_zeros()).max(1) as u16;
    let subslices = (32 - subslice_mask.leading_zeros()).max(1) as u16;
    let eus = eus.clamp(1, 64) as u16;
    let ss_stride = subslices.div_ceil(8);
    let eu_stride = eus.div_ceil(8);
    let ss_offset = slices.div_ceil(8);
    let eu_offset = ss_offset + slices * ss_stride;
    let mut v = Vec::new();
    for x in [0, slices, subslices, eus, ss_offset, ss_stride, eu_offset, eu_stride] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&slice_mask.to_le_bytes()[..ss_offset as usize]);
    for _ in 0..slices {
        v.extend_from_slice(&subslice_mask.to_le_bytes()[..ss_stride as usize]);
    }
    let eu_mask = if eus >= 64 { u64::MAX } else { (1u64 << eus) - 1 };
    for _ in 0..slices * subslices {
        v.extend_from_slice(&eu_mask.to_le_bytes()[..eu_stride as usize]);
    }
    v
}

fn memory() -> u64 {
    crate::mem::frame::stats().0.saturating_mul(4096).min(8 << 30).max(1 << 30)
}

// ----------------------------------------------------------------------------
// A driver's GPU

struct Driver {
    desc: &'static justdk::I915Desc,
}

/// A batch the driver runs: its fence, and the buffers kept until it is done.
struct Job {
    done: Arc<Fence>,
    _objects: Vec<Arc<Bo>>,
}

unsafe extern "C" fn job_done(cookie: *mut core::ffi::c_void, answer: u32) {
    // SAFETY: the cookie is the Job `submit` leaked, given back once.
    let job = unsafe { Box::from_raw(cookie as *mut Job) };
    if answer != 0 {
        crate::warn!("i915", "a batch hung; the render engine was reset");
    }
    signal(&job.done);
}

impl Backend for Driver {
    fn vm_create(&self) -> Result<u32, i64> {
        // SAFETY: the driver's call with its context.
        let r = unsafe { (self.desc.vm_create)(self.desc.ctx) };
        if r <= 0 {
            Err(-err::ENOMEM)
        } else {
            Ok(r as u32)
        }
    }

    fn vm_destroy(&self, vm: u32) {
        // SAFETY: as above.
        unsafe { (self.desc.vm_destroy)(self.desc.ctx, vm) }
    }

    fn submit(&self, vm: u32, engine: u32, objects: &[(Arc<Bo>, u64, bool)], batch: usize, start: u32, len: u32, done: Arc<Fence>) -> Result<(), i64> {
        if objects.iter().any(|(bo, _, _)| !bo.is_system()) {
            return Err(-err::EINVAL);
        }
        let list: Vec<justdk::I915Object> = objects
            .iter()
            .map(|(bo, addr, write)| justdk::I915Object {
                addr: addr & ((1 << 48) - 1),
                pages: bo.frames().as_ptr(),
                count: bo.frames().len(),
                key: bo.id() as u64,
                flags: *write as u32,
                _pad: 0,
            })
            .collect();
        let at = (objects[batch].1 & ((1 << 48) - 1)) + start as u64;
        let job = Box::into_raw(Box::new(Job { done, _objects: objects.iter().map(|o| o.0.clone()).collect() }));
        // SAFETY: the list and its pages live for the call; the buffers until
        // job_done, which gets the job back.
        let r = unsafe {
            (self.desc.submit)(self.desc.ctx, vm, engine, list.as_ptr(), list.len(), at, len as u64, job_done, job as *mut core::ffi::c_void)
        };
        if r < 0 {
            // SAFETY: the driver refused it, so it will not call job_done.
            drop(unsafe { Box::from_raw(job) });
            return Err(-err::EIO);
        }
        Ok(())
    }

    fn reg_read(&self, offset: u64) -> Option<u64> {
        let mut v = 0u64;
        // SAFETY: as above; v lives for the call.
        let r = unsafe { (self.desc.reg_read)(self.desc.ctx, offset, &mut v) };
        (r >= 0).then_some(v)
    }
}

/// An Intel graphics driver offers its GPU (`i915_register`).
pub fn register_driver(dev: &justdk::DeviceInfo, desc: &'static justdk::I915Desc) -> bool {
    let subslices = desc.subslice_mask.count_ones() * desc.slice_mask.count_ones().max(1);
    let info = Info {
        device: dev.device,
        revision: dev.revision,
        subsystem_vendor: dev.subsystem_vendor,
        subsystem: dev.subsystem,
        location: dev.location,
        timestamp_hz: desc.timestamp_hz,
        topology: topology(desc.slice_mask, desc.subslice_mask, desc.eu_per_subslice),
        eu_total: subslices * desc.eu_per_subslice,
        subslice_total: subslices,
        slice_mask: desc.slice_mask,
        subslice_mask: desc.subslice_mask,
        memory: memory(),
        llc: desc.llc != 0,
    };
    crate::info!("i915", "Intel GPU {:04x} for programs at {NODE}: {} EUs, timestamp {} Hz", dev.device, info.eu_total, info.timestamp_hz);
    register(Device { info, backend: Box::new(Driver { desc }) })
}

struct NoHardware {
    next_vm: AtomicU32,
}

impl Backend for NoHardware {
    fn vm_create(&self) -> Result<u32, i64> {
        Ok(self.next_vm.fetch_add(1, Ordering::Relaxed))
    }

    fn vm_destroy(&self, _: u32) {}

    fn submit(&self, _: u32, _: u32, _: &[(Arc<Bo>, u64, bool)], _: usize, _: u32, _: u32, done: Arc<Fence>) -> Result<(), i64> {
        signal(&done);
        Ok(())
    }

    fn reg_read(&self, _: u64) -> Option<u64> {
        // The timestamp at 19.2 MHz.
        Some(crate::time::uptime_ns() / 1000 * 192 / 10000)
    }
}

/// Registers the test device: a Tiger Lake GPU (8086:9a49) that runs
/// nothing. For trying Mesa's Intel drivers without the hardware.
pub fn register_test_device() -> bool {
    let info = Info {
        device: 0x9a49,
        revision: 1,
        subsystem_vendor: 0x8086,
        subsystem: 0x2212,
        // Bus 0xfe, so as not to look like any real device.
        location: 0xfe00,
        timestamp_hz: 19_200_000,
        topology: topology(1, 0x3f, 16),
        eu_total: 96,
        subslice_total: 6,
        slice_mask: 1,
        subslice_mask: 0x3f,
        memory: memory(),
        llc: true,
    };
    register(Device { info, backend: Box::new(NoHardware { next_vm: AtomicU32::new(1) }) })
}

// ----------------------------------------------------------------------------
// Sync objects

/// A sync object: the fences of its timeline points, in order (a binary
/// one has at most one, at point 0).
#[derive(Default, Clone)]
struct Syncobj {
    points: Vec<(u64, Arc<Fence>)>,
}

impl Syncobj {
    fn replace(&mut self, f: Arc<Fence>) {
        self.points.clear();
        self.points.push((0, f));
    }

    fn add(&mut self, point: u64, f: Arc<Fence>) {
        if point == 0 {
            return self.replace(f);
        }
        // Points already done before this one need not be kept.
        let done = self.points.iter().take_while(|p| p.1.ready()).count();
        if done > 1 {
            self.points.drain(..done - 1);
        }
        self.points.push((point, f));
    }

    fn fence(&self) -> Option<Arc<Fence>> {
        self.points.last().map(|p| p.1.clone())
    }

    /// The last point reached (all before it done too).
    fn value(&self) -> u64 {
        let mut v = 0;
        for (p, f) in &self.points {
            if !f.ready() {
                break;
            }
            v = *p;
        }
        v
    }

    fn last_submitted(&self) -> u64 {
        self.points.last().map_or(0, |p| p.0)
    }

    /// The fence that reaching `point` waits for (None: not submitted yet).
    fn fence_for(&self, point: u64) -> Option<Arc<Fence>> {
        if point == 0 {
            return self.fence();
        }
        self.points.iter().find(|p| p.0 >= point).map(|p| p.1.clone())
    }
}

// ----------------------------------------------------------------------------
// A DRM file

struct Ctx {
    vm: u32,
}

#[derive(Default)]
struct State {
    handles: BTreeMap<u32, Arc<Bo>>,
    next: u32,
    syncobjs: BTreeMap<u32, Syncobj>,
    next_sync: u32,
    /// Contexts and the address spaces they use (file numbers to the
    /// backend's).
    ctxs: BTreeMap<u32, Ctx>,
    next_ctx: u32,
    vms: BTreeMap<u32, u32>,
    next_vm: u32,
    /// The last work that used each buffer (by handle).
    busy: BTreeMap<u32, Arc<Fence>>,
    /// Tiling the program set (handle to mode and stride).
    tiling: BTreeMap<u32, (u32, u32)>,
}

impl State {
    fn add(&mut self, bo: Arc<Bo>) -> u32 {
        if let Some((&h, _)) = self.handles.iter().find(|(_, b)| Arc::ptr_eq(b, &bo)) {
            return h;
        }
        self.next += 1;
        self.handles.insert(self.next, bo);
        self.next
    }

    fn bo(&self, handle: u32) -> Result<Arc<Bo>, i64> {
        self.handles.get(&handle).cloned().ok_or(-err::ENOENT)
    }

    fn sync(&mut self, handle: u32) -> Result<&mut Syncobj, i64> {
        self.syncobjs.get_mut(&handle).ok_or(-err::ENOENT)
    }
}

pub struct I915 {
    dev: Arc<Device>,
    st: Mutex<State>,
}

impl Drop for I915 {
    fn drop(&mut self) {
        let st = self.st.lock();
        for &vm in st.vms.values() {
            self.dev.backend.vm_destroy(vm);
        }
    }
}

/// Opens the node: a new file with its default context (0) and address
/// space (1).
pub fn open() -> Option<Kind> {
    let dev = device()?;
    let vm = dev.backend.vm_create().ok()?;
    let mut st = State { next_ctx: 1, next_vm: 2, next_sync: 1, ..State::default() };
    st.vms.insert(1, vm);
    st.ctxs.insert(0, Ctx { vm: 1 });
    Some(Kind::I915(Arc::new(I915 { dev, st: Mutex::new(st) })))
}

static NEXT_BO: AtomicU32 = AtomicU32::new(1);

/// An ioctl's argument, copied in and (for those that answer) out.
struct Arg {
    buf: [u8; 256],
}

impl Arg {
    fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.buf[at..at + 4].try_into().unwrap_or([0; 4]))
    }

    fn u64(&self, at: usize) -> u64 {
        u64::from_le_bytes(self.buf[at..at + 8].try_into().unwrap_or([0; 8]))
    }

    fn set32(&mut self, at: usize, v: u32) {
        self.buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn set64(&mut self, at: usize, v: u64) {
        self.buf[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }
}

fn read32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap_or([0; 4]))
}

fn read64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap_or([0; 8]))
}

/// A copy of `n` bytes of the program's at `ptr`.
fn copy_in(ptr: u64, n: usize) -> Result<Vec<u8>, i64> {
    if n == 0 {
        return Ok(Vec::new());
    }
    Ok(user_bytes(ptr, n as u64)?.to_vec())
}

fn copy_out(ptr: u64, data: &[u8]) -> Result<(), i64> {
    if data.is_empty() {
        return Ok(());
    }
    user_bytes_mut(ptr, data.len() as u64)?.copy_from_slice(data);
    Ok(())
}

pub fn ioctl(f: &I915, req: u64, arg: u64) -> i64 {
    let (dir, size, kind, nr) = (req >> 30, ((req >> 16) & 0x3fff) as usize, (req >> 8) & 0xff, req & 0xff);
    if kind != 0x64 || size > 256 {
        return -err::ENOTTY;
    }
    let mut a = Arg { buf: [0; 256] };
    if dir & 1 != 0 && size > 0 {
        match user_bytes(arg, size as u64) {
            Ok(b) => a.buf[..size].copy_from_slice(b),
            Err(e) => return e,
        }
    }
    let r = match nr {
        0x00 => version(&mut a),
        0x09 => gem_close(f, &a),
        0x0c => get_cap(&mut a),
        0x2d => prime_export(f, &mut a),
        0x2e => prime_import(f, &mut a),
        0xbf => syncobj_create(f, &mut a),
        0xc0 => f.st.lock().syncobjs.remove(&a.u32(0)).map_or(-err::EINVAL, |_| 0),
        0xc1 => syncobj_export(f, &mut a),
        0xc2 => syncobj_import(f, &mut a),
        0xc3 => syncobj_wait(f, &mut a, false),
        0xc4 => syncobj_reset(f, &a),
        0xc5 => syncobj_signal(f, &a, false),
        0xca => syncobj_wait(f, &mut a, true),
        0xcb => syncobj_query(f, &a),
        0xcc => syncobj_transfer(f, &a),
        0xcd => syncobj_signal(f, &a, true),
        // i915's own, from DRM_COMMAND_BASE (0x40).
        0x46 => getparam(f, &a),
        0x57 => busy(f, &mut a),
        0x58 => 0,
        0x5b => gem_create(f, &mut a),
        // SET_DOMAIN: the memory is the computer's, kept coherent.
        0x5f => f.st.lock().bo(a.u32(0)).map_or_else(|e| e, |_| 0),
        0x61 => set_tiling(f, &mut a),
        0x62 => get_tiling(f, &mut a),
        0x63 => aperture(f, &mut a),
        0x64 => mmap_offset(f, &mut a),
        0x66 => madvise(f, &mut a),
        0x69 => execbuffer(f, &mut a),
        0x6c => gem_wait(f, &mut a),
        0x6d => context_create(f, &mut a),
        0x6e => context_destroy(f, &a),
        0x6f => f.st.lock().bo(a.u32(0)).map_or_else(|e| e, |_| 0),
        0x70 => f.st.lock().bo(a.u32(0)).map_or_else(|e| e, |_| {
            a.set32(4, 1);
            0
        }),
        0x71 => reg_read(f, &mut a),
        0x72 => reset_stats(f, &mut a),
        0x73 => userptr(f, &mut a),
        0x74 => context_getparam(f, &mut a),
        0x75 => context_setparam(f, &a),
        0x79 => query(f, &a),
        0x7a => vm_create(f, &mut a),
        0x7b => vm_destroy(f, &a),
        0x7c => gem_create(f, &mut a),
        _ => -err::EINVAL,
    };
    // What a driver asked that failed, to see what Mesa misses (waits
    // that time out and busy buffers are no faults).
    if r < 0 && r != -err::ETIME && r != -err::EBUSY && r != -err::EINTR && r != -err::EAGAIN {
        crate::debug!("i915", "{}: ioctl 0x{nr:02x} (size {size}) failed: {r}", crate::user::current_name());
    }
    if r >= 0 && dir & 2 != 0 && size > 0 {
        match user_bytes_mut(arg, size as u64) {
            Ok(b) => b.copy_from_slice(&a.buf[..size]),
            Err(e) => return e,
        }
    }
    r
}

fn version(a: &mut Arg) -> i64 {
    a.set32(0, 1);
    a.set32(4, 6);
    a.set32(8, 0);
    for (at, s) in [(16, "i915"), (32, "20201103"), (48, "Intel Graphics")] {
        let (cap, ptr) = (a.u64(at), a.u64(at + 8));
        let n = (cap as usize).min(s.len());
        if ptr != 0 && n > 0 {
            if let Err(e) = copy_out(ptr, &s.as_bytes()[..n]) {
                return e;
            }
        }
        a.set64(at, s.len() as u64);
    }
    0
}

fn get_cap(a: &mut Arg) -> i64 {
    const CAP_PRIME: u64 = 5;
    const CAP_SYNCOBJ: u64 = 0x13;
    const CAP_SYNCOBJ_TIMELINE: u64 = 0x14;
    let v = match a.u64(0) {
        CAP_PRIME => 3,
        CAP_SYNCOBJ | CAP_SYNCOBJ_TIMELINE => 1,
        1..=0x15 => 0,
        _ => return -err::EINVAL,
    };
    a.set64(8, v);
    0
}

fn getparam(f: &I915, a: &Arg) -> i64 {
    let i = &f.dev.info;
    let v: i32 = match a.u32(0) {
        // CHIPSET_ID, REVISION.
        4 => i.device as i32,
        32 => i.revision as i32,
        // GEM, EXECBUF2, RELAXED_FENCING, RELAXED_DELTA, GEN7_SOL_RESET,
        // WAIT_TIMEOUT, EXEC_NO_RELOC, EXEC_HANDLE_LUT, EXEC_SOFTPIN,
        // EXEC_ASYNC, EXEC_FENCE, EXEC_CAPTURE, EXEC_BATCH_FIRST,
        // EXEC_FENCE_ARRAY, CONTEXT_ISOLATION, EXEC_SUBMIT_FENCE,
        // EXEC_TIMELINE_FENCES.
        5 | 9 | 12 | 15 | 16 | 19 | 25 | 26 | 37 | 43 | 44 | 45 | 48 | 49 | 50 | 53 | 55 => 1,
        // HAS_LLC.
        17 => i.llc as i32,
        // Full per-process GTT.
        18 => 3,
        // MMAP_VERSION; MMAP_GTT_VERSION (4: MMAP_OFFSET).
        30 => 1,
        40 => 4,
        33 => i.subslice_total as i32,
        34 => i.eu_total as i32,
        46 => i.slice_mask as i32,
        47 => i.subslice_mask as i32,
        51 => i.timestamp_hz as i32,
        // HAS_SCHEDULER: priorities and preemption are not offered.
        41 => 0,
        // HAS_GPU_RESET, MMAP_GTT_COHERENT, USERPTR_PROBE, PERF_REVISION.
        35 | 52 | 56 | 54 => 0,
        // PXP_STATUS: no protected content.
        58 => return -err::ENODEV,
        _ => return -err::EINVAL,
    };
    match copy_out(a.u64(8), &v.to_le_bytes()) {
        Ok(()) => 0,
        Err(e) => e,
    }
}

fn gem_create(f: &I915, a: &mut Arg) -> i64 {
    // {size, handle, flags (CREATE_EXT), extensions}: memory regions and
    // the PAT index are all the computer's memory here.
    let size = a.u64(0);
    if size == 0 || size > MAX_BUFFER {
        return -err::EINVAL;
    }
    let Some(bo) = Bo::system(NEXT_BO.fetch_add(1, Ordering::Relaxed), size) else { return -err::ENOMEM };
    a.set64(0, bo.size());
    let h = f.st.lock().add(Arc::new(bo));
    a.set32(8, h);
    0
}

/// USERPTR {user_ptr, user_size, flags, handle}: a buffer of the
/// program's own pages (anv imports a Wayland shm buffer so, for
/// VK_EXT_external_memory_host). The pages are made present (and its own,
/// for writing) now and kept while the buffer lives.
fn userptr(f: &I915, a: &mut Arg) -> i64 {
    const READ_ONLY: u32 = 1;
    const PROBE: u32 = 2;
    let (ptr, size, flags) = (a.u64(0), a.u64(8), a.u32(16));
    if flags & !(READ_ONLY | PROBE) != 0 {
        return -err::EINVAL;
    }
    if ptr % 4096 != 0 || size % 4096 != 0 || size == 0 || size > MAX_BUFFER {
        return -err::EINVAL;
    }
    if ptr.checked_add(size).is_none_or(|e| e > crate::user::USER_TOP) {
        return -err::EFAULT;
    }
    let write = flags & READ_ONLY == 0;
    let cr3 = crate::arch::cpu::read_cr3();
    let mut pages = Vec::new();
    if pages.try_reserve_exact((size / 4096) as usize).is_err() {
        return -err::ENOMEM;
    }
    let mut p = ptr;
    while p < ptr + size {
        let entry = crate::mem::paging::entry_in(cr3, p);
        let ready = entry.is_some_and(|e| e & crate::mem::paging::USER != 0 && (!write || e & crate::mem::paging::WRITE != 0));
        if !ready && !super::mm::fault(p, write) {
            return -err::EFAULT;
        }
        match crate::mem::paging::translate_in(cr3, p) {
            Some(phys) => pages.push(phys & !0xfff),
            None => return -err::EFAULT,
        }
        p += 4096;
    }
    let bo = Bo::user(NEXT_BO.fetch_add(1, Ordering::Relaxed), pages);
    let h = f.st.lock().add(Arc::new(bo));
    a.set32(20, h);
    0
}

fn gem_close(f: &I915, a: &Arg) -> i64 {
    let h = a.u32(0);
    let mut st = f.st.lock();
    st.busy.remove(&h);
    st.tiling.remove(&h);
    st.handles.remove(&h).map_or(-err::EINVAL, |_| 0)
}

/// The offset to mmap a buffer at: its number, in the high half.
fn mmap_offset(f: &I915, a: &mut Arg) -> i64 {
    match f.st.lock().bo(a.u32(0)) {
        Ok(bo) => {
            a.set64(8, (bo.id() as u64) << 32);
            0
        }
        Err(e) => e,
    }
}

/// A mapping of the file at `off`: the buffer and where in it it starts.
pub fn mmap_target(f: &I915, off: u64, len: u64) -> Result<(Arc<Bo>, u64), i64> {
    let id = (off >> 32) as u32;
    let inner = off & 0xffff_ffff;
    let bo = f.st.lock().handles.values().find(|b| b.id() == id).cloned().ok_or(-err::EINVAL)?;
    if inner.checked_add(len).is_none_or(|e| e > bo.size()) {
        return Err(-err::EINVAL);
    }
    Ok((bo, inner))
}

fn set_tiling(f: &I915, a: &mut Arg) -> i64 {
    let (h, mode, stride) = (a.u32(0), a.u32(4), a.u32(8));
    let mut st = f.st.lock();
    if let Err(e) = st.bo(h) {
        return e;
    }
    st.tiling.insert(h, (mode, stride));
    // No bit-6 swizzling.
    a.set32(12, 0);
    0
}

fn get_tiling(f: &I915, a: &mut Arg) -> i64 {
    let st = f.st.lock();
    if let Err(e) = st.bo(a.u32(0)) {
        return e;
    }
    let (mode, _) = st.tiling.get(&a.u32(0)).copied().unwrap_or((0, 0));
    a.set32(4, mode);
    a.set32(8, 0);
    a.set32(12, 0);
    0
}

fn aperture(f: &I915, a: &mut Arg) -> i64 {
    a.set64(0, f.dev.info.memory);
    a.set64(8, f.dev.info.memory);
    0
}

fn madvise(f: &I915, a: &mut Arg) -> i64 {
    if let Err(e) = f.st.lock().bo(a.u32(0)) {
        return e;
    }
    // Buffers are never taken back: all still there.
    a.set32(8, 1);
    0
}

fn busy(f: &I915, a: &mut Arg) -> i64 {
    let st = f.st.lock();
    if let Err(e) = st.bo(a.u32(0)) {
        return e;
    }
    let b = st.busy.get(&a.u32(0)).is_some_and(|f| !f.ready());
    // The engines using it: the render engine (class 0) in both halves.
    a.set32(4, if b { 1 | 1 << 16 } else { 0 });
    0
}

/// Waits until `ready`, or the uptime reaches `until_ns`. Whether ready.
fn wait_until(until_ns: u64, mut ready: impl FnMut() -> bool) -> bool {
    loop {
        if ready() {
            return true;
        }
        let now = crate::time::uptime_ns();
        if now >= until_ns {
            return false;
        }
        let ms = ((until_ns - now) / 1_000_000).clamp(1, 10);
        CHANGED.wait_for_timeout(ms, || ready().then_some(()));
    }
}

fn gem_wait(f: &I915, a: &mut Arg) -> i64 {
    let (h, timeout) = (a.u32(0), a.u64(8) as i64);
    let fence = {
        let st = f.st.lock();
        if let Err(e) = st.bo(h) {
            return e;
        }
        st.busy.get(&h).cloned()
    };
    let Some(fence) = fence else { return 0 };
    let start = crate::time::uptime_ns();
    let until = if timeout < 0 { u64::MAX } else { start.saturating_add(timeout as u64) };
    let ok = wait_until(until, || fence.ready());
    if timeout >= 0 {
        let spent = crate::time::uptime_ns() - start;
        a.set64(8, (timeout as u64).saturating_sub(spent));
    }
    if ok {
        f.st.lock().busy.remove(&h);
        0
    } else {
        -err::ETIME
    }
}

fn reg_read(f: &I915, a: &mut Arg) -> i64 {
    // The render engine's timestamp (0x2358), read as 64 bits (| 1).
    match a.u64(0) & !1 {
        0x2358 => match f.dev.backend.reg_read(0x2358) {
            Some(v) => {
                a.set64(8, v);
                0
            }
            None => -err::EINVAL,
        },
        _ => -err::EINVAL,
    }
}

fn reset_stats(f: &I915, a: &mut Arg) -> i64 {
    if !f.st.lock().ctxs.contains_key(&a.u32(0)) {
        return -err::ENOENT;
    }
    a.set32(8, 0);
    a.set32(12, 0);
    a.set32(16, 0);
    0
}

// --- Contexts and address spaces

fn vm_create(f: &I915, a: &mut Arg) -> i64 {
    // {extensions, flags, vm_id}
    if a.u32(8) != 0 {
        return -err::EINVAL;
    }
    let vm = match f.dev.backend.vm_create() {
        Ok(v) => v,
        Err(e) => return e,
    };
    let mut st = f.st.lock();
    let id = st.next_vm;
    st.next_vm += 1;
    st.vms.insert(id, vm);
    a.set32(12, id);
    0
}

fn vm_destroy(f: &I915, a: &Arg) -> i64 {
    let id = a.u32(12);
    let mut st = f.st.lock();
    if st.ctxs.values().any(|c| c.vm == id) {
        // Still used by a context: let go with the file.
        return 0;
    }
    match st.vms.remove(&id) {
        Some(vm) => {
            f.dev.backend.vm_destroy(vm);
            0
        }
        None => -err::ENOENT,
    }
}

fn set_ctx_param(st: &mut State, ctx: &mut Ctx, param: u64, value: u64) -> i64 {
    const VM: u64 = 0x9;
    match param {
        VM => {
            if !st.vms.contains_key(&(value as u32)) {
                return -err::ENOENT;
            }
            ctx.vm = value as u32;
            0
        }
        // Ban period, zero map, error capture, bannable, recoverable,
        // the engines' map, persistence, ring size, low latency: taken.
        0x1 | 0x2 | 0x4 | 0x5 | 0x8 | 0xa | 0xb | 0xc | 0xe => 0,
        // PRIORITY: only the normal one (no scheduler).
        0x6 => {
            if value as i64 > 0 {
                -err::EPERM
            } else {
                0
            }
        }
        // PROTECTED_CONTENT.
        0xd => {
            if value != 0 {
                -err::ENODEV
            } else {
                0
            }
        }
        _ => -err::EINVAL,
    }
}

fn context_create(f: &I915, a: &mut Arg) -> i64 {
    const USE_EXTENSIONS: u32 = 1;
    let (flags, mut ext) = (a.u32(4), a.u64(8));
    let mut st = f.st.lock();
    // Its own address space, unless an extension names one.
    let mut ctx = Ctx { vm: 0 };
    if flags & USE_EXTENSIONS != 0 {
        let mut n = 0;
        while ext != 0 {
            n += 1;
            if n > 64 {
                return -err::E2BIG;
            }
            // {next, name, flags, rsvd[4]}, then the setparam's
            // drm_i915_gem_context_param {ctx_id, size, param, value}.
            let b = match copy_in(ext, 56) {
                Ok(b) => b,
                Err(e) => return e,
            };
            if read32(&b, 8) != 0 {
                return -err::EINVAL;
            }
            let r = set_ctx_param(&mut st, &mut ctx, read64(&b, 40), read64(&b, 48));
            if r < 0 {
                return r;
            }
            ext = read64(&b, 0);
        }
    }
    if ctx.vm == 0 {
        let vm = match f.dev.backend.vm_create() {
            Ok(v) => v,
            Err(e) => return e,
        };
        ctx.vm = st.next_vm;
        st.next_vm += 1;
        st.vms.insert(ctx.vm, vm);
    }
    let id = st.next_ctx;
    st.next_ctx += 1;
    st.ctxs.insert(id, ctx);
    a.set32(0, id);
    0
}

fn context_destroy(f: &I915, a: &Arg) -> i64 {
    let id = a.u32(0);
    if id == 0 {
        return -err::ENOENT;
    }
    f.st.lock().ctxs.remove(&id).map_or(-err::ENOENT, |_| 0)
}

fn context_getparam(f: &I915, a: &mut Arg) -> i64 {
    let (id, param) = (a.u32(0), a.u64(8));
    let st = f.st.lock();
    let Some(ctx) = st.ctxs.get(&id) else { return -err::ENOENT };
    let v = match param {
        // GTT_SIZE: 48 bits of address space.
        0x3 => 1 << 48,
        0x9 => ctx.vm as u64,
        0x5 | 0x8 | 0xb => 1,
        0x1 | 0x2 | 0x4 | 0x6 | 0xd | 0xe => 0,
        _ => return -err::EINVAL,
    };
    a.set32(4, 0);
    a.set64(16, v);
    0
}

fn context_setparam(f: &I915, a: &Arg) -> i64 {
    let (id, param, value) = (a.u32(0), a.u64(8), a.u64(16));
    let mut st = f.st.lock();
    let Some(mut ctx) = st.ctxs.remove(&id) else { return -err::ENOENT };
    let r = set_ctx_param(&mut st, &mut ctx, param, value);
    st.ctxs.insert(id, ctx);
    r
}

// --- Queries

fn query(f: &I915, a: &Arg) -> i64 {
    let (n, flags, items) = (a.u32(0) as usize, a.u32(4), a.u64(8));
    if flags != 0 || n > 64 {
        return -err::EINVAL;
    }
    for k in 0..n {
        let at = items + k as u64 * 24;
        let mut it = match copy_in(at, 24) {
            Ok(b) => b,
            Err(e) => return e,
        };
        let (id, length, data) = (read64(&it, 0), read32(&it, 8) as i32, read64(&it, 16));
        let answer = match id {
            // TOPOLOGY_INFO, GEOMETRY_SUBSLICES.
            1 | 6 => Some(f.dev.info.topology.clone()),
            // ENGINE_INFO: the render engine (class 0) and the copy
            // engine (class 1) look alike to a program; only render is
            // offered.
            2 => {
                let mut v = vec![0u8; 16 + 56];
                v[0..4].copy_from_slice(&1u32.to_le_bytes());
                Some(v)
            }
            // MEMORY_REGIONS: the computer's memory.
            4 => {
                let mut v = vec![0u8; 16 + 88];
                v[0..4].copy_from_slice(&1u32.to_le_bytes());
                let mem = f.dev.info.memory;
                v[24..32].copy_from_slice(&mem.to_le_bytes());
                v[32..40].copy_from_slice(&mem.to_le_bytes());
                Some(v)
            }
            _ => None,
        };
        let len: i32 = match answer {
            None => -err::EINVAL as i32,
            Some(v) if length == 0 => v.len() as i32,
            Some(v) if (length as usize) < v.len() => -err::EINVAL as i32,
            Some(v) => {
                if let Err(e) = copy_out(data, &v) {
                    return e;
                }
                v.len() as i32
            }
        };
        it[8..12].copy_from_slice(&len.to_le_bytes());
        if let Err(e) = copy_out(at, &it) {
            return e;
        }
    }
    0
}

// --- Buffers between processes

fn prime_export(f: &I915, a: &mut Arg) -> i64 {
    const DRM_CLOEXEC: u32 = 0o2000000;
    let bo = match f.st.lock().bo(a.u32(0)) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let flags = a.u32(4);
    let n = fd::install(Desc::new(Kind::DmaBuf(bo), flags & 3), flags & DRM_CLOEXEC != 0);
    if n < 0 {
        return n;
    }
    a.set32(8, n as u32);
    0
}

fn prime_import(f: &I915, a: &mut Arg) -> i64 {
    let Some(d) = fd::get(a.u32(8) as i32) else { return -err::EBADF };
    let Kind::DmaBuf(bo) = &d.kind else { return -err::EINVAL };
    if !bo.is_system() {
        return -err::EINVAL;
    }
    let handle = f.st.lock().add(bo.clone());
    a.set32(0, handle);
    0
}

// --- Sync objects

fn syncobj_create(f: &I915, a: &mut Arg) -> i64 {
    const SIGNALED: u32 = 1;
    let flags = a.u32(4);
    let mut s = Syncobj::default();
    if flags & SIGNALED != 0 {
        s.replace(Fence::done());
    }
    let mut st = f.st.lock();
    let h = st.next_sync;
    st.next_sync += 1;
    st.syncobjs.insert(h, s);
    a.set32(0, h);
    0
}

/// HANDLE_TO_FD: only as a sync_file (EXPORT_SYNC_FILE).
fn syncobj_export(f: &I915, a: &mut Arg) -> i64 {
    const EXPORT_SYNC_FILE: u32 = 1;
    const DRM_CLOEXEC: u32 = 0o2000000;
    let (h, flags) = (a.u32(0), a.u32(4));
    if flags & EXPORT_SYNC_FILE == 0 {
        return -err::EINVAL;
    }
    let fence = match f.st.lock().sync(h) {
        Ok(s) => s.fence(),
        Err(e) => return e,
    };
    let Some(fence) = fence else { return -err::EINVAL };
    let n = fd::install(Desc::new(Kind::Fence(fence), 0), flags & DRM_CLOEXEC != 0);
    if n < 0 {
        return n;
    }
    a.set32(8, n as u32);
    0
}

/// FD_TO_HANDLE: only a sync_file into a sync object (IMPORT_SYNC_FILE).
fn syncobj_import(f: &I915, a: &mut Arg) -> i64 {
    const IMPORT_SYNC_FILE: u32 = 1;
    let (h, flags, n) = (a.u32(0), a.u32(4), a.u32(8) as i32);
    if flags & IMPORT_SYNC_FILE == 0 {
        return -err::EINVAL;
    }
    let Some(d) = fd::get(n) else { return -err::EBADF };
    let Kind::Fence(fence) = &d.kind else { return -err::EINVAL };
    match f.st.lock().sync(h) {
        Ok(s) => {
            s.replace(fence.clone());
            CHANGED.notify_all();
            0
        }
        Err(e) => e,
    }
}

/// The handles (and points) of an array argument.
fn handles(ptr: u64, points: u64, n: usize) -> Result<Vec<(u32, u64)>, i64> {
    if n > 4096 {
        return Err(-err::EINVAL);
    }
    let h = copy_in(ptr, n * 4)?;
    let p = if points != 0 { copy_in(points, n * 8)? } else { vec![0; n * 8] };
    Ok((0..n).map(|i| (read32(&h, i * 4), read64(&p, i * 8))).collect())
}

fn syncobj_wait(f: &I915, a: &mut Arg, timeline: bool) -> i64 {
    const WAIT_ALL: u32 = 1;
    const WAIT_FOR_SUBMIT: u32 = 2;
    const WAIT_AVAILABLE: u32 = 4;
    // {handles, timeout_nsec, count, flags, first_signaled, pad,
    // deadline} or, for timelines, {handles, points, timeout_nsec, count,
    // flags, first_signaled, pad, deadline}.
    let (ptr, points, timeout, n, flags, first) =
        if timeline { (a.u64(0), a.u64(8), a.u64(16) as i64, a.u32(24) as usize, a.u32(28), 32) } else { (a.u64(0), 0, a.u64(8) as i64, a.u32(16) as usize, a.u32(20), 24) };
    let list = match handles(ptr, points, n) {
        Ok(l) => l,
        Err(e) => return e,
    };
    if n == 0 {
        return -err::EINVAL;
    }
    // Each one: done (Some(true)), not yet (Some(false)), or missing a
    // fence it may not wait for (None).
    let state = |i: usize| -> Option<bool> {
        let st = f.st.lock();
        let s = st.syncobjs.get(&list[i].0)?;
        let point = list[i].1;
        if flags & WAIT_AVAILABLE != 0 {
            let ok = if point == 0 { s.fence().is_some() } else { s.last_submitted() >= point };
            return Some(ok);
        }
        match s.fence_for(point) {
            Some(fence) => Some(if point == 0 { fence.ready() } else { s.value() >= point }),
            None if flags & WAIT_FOR_SUBMIT != 0 => Some(false),
            None => None,
        }
    };
    for i in 0..n {
        if !f.st.lock().syncobjs.contains_key(&list[i].0) {
            return -err::ENOENT;
        }
    }
    let until = if timeout <= 0 { 0 } else { timeout as u64 };
    let mut bad = false;
    let mut which = 0u32;
    let ok = wait_until(until, || {
        let mut all = true;
        for i in 0..n {
            match state(i) {
                Some(true) => {
                    if flags & WAIT_ALL == 0 {
                        which = i as u32;
                        return true;
                    }
                }
                Some(false) => all = false,
                None => {
                    bad = true;
                    return true;
                }
            }
        }
        all
    });
    if bad {
        return -err::EINVAL;
    }
    if !ok {
        return -err::ETIME;
    }
    a.set32(first, which);
    0
}

fn syncobj_reset(f: &I915, a: &Arg) -> i64 {
    let list = match handles(a.u64(0), 0, a.u32(8) as usize) {
        Ok(l) => l,
        Err(e) => return e,
    };
    let mut st = f.st.lock();
    for (h, _) in list {
        match st.sync(h) {
            Ok(s) => s.points.clear(),
            Err(e) => return e,
        }
    }
    0
}

fn syncobj_signal(f: &I915, a: &Arg, timeline: bool) -> i64 {
    let (ptr, points, n) = if timeline { (a.u64(0), a.u64(8), a.u32(16)) } else { (a.u64(0), 0, a.u32(8)) };
    let list = match handles(ptr, points, n as usize) {
        Ok(l) => l,
        Err(e) => return e,
    };
    let mut st = f.st.lock();
    for (h, p) in list {
        match st.sync(h) {
            Ok(s) => s.add(p, Fence::done()),
            Err(e) => return e,
        }
    }
    drop(st);
    CHANGED.notify_all();
    0
}

fn syncobj_query(f: &I915, a: &Arg) -> i64 {
    const LAST_SUBMITTED: u32 = 1;
    let (ptr, points, n, flags) = (a.u64(0), a.u64(8), a.u32(16) as usize, a.u32(20));
    let list = match handles(ptr, 0, n) {
        Ok(l) => l,
        Err(e) => return e,
    };
    let mut out = Vec::with_capacity(n * 8);
    {
        let st = f.st.lock();
        for (h, _) in &list {
            let Some(s) = st.syncobjs.get(h) else { return -err::ENOENT };
            let v = if flags & LAST_SUBMITTED != 0 { s.last_submitted() } else { s.value() };
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    match copy_out(points, &out) {
        Ok(()) => 0,
        Err(e) => e,
    }
}

fn syncobj_transfer(f: &I915, a: &Arg) -> i64 {
    // {src_handle, dst_handle, src_point, dst_point, flags, pad}
    let (src, dst, sp, dp) = (a.u32(0), a.u32(4), a.u64(8), a.u64(16));
    let mut st = f.st.lock();
    let fence = match st.sync(src) {
        Ok(s) => s.fence_for(sp),
        Err(e) => return e,
    };
    let Some(fence) = fence else { return -err::EINVAL };
    match st.sync(dst) {
        Ok(d) => d.add(dp, fence),
        Err(e) => return e,
    }
    drop(st);
    CHANGED.notify_all();
    0
}

// --- Running batches

fn execbuffer(f: &I915, a: &mut Arg) -> i64 {
    const RING_MASK: u64 = 0x3f;
    const FENCE_IN: u64 = 1 << 16;
    const FENCE_OUT: u64 = 1 << 17;
    const BATCH_FIRST: u64 = 1 << 18;
    const FENCE_ARRAY: u64 = 1 << 19;
    const FENCE_SUBMIT: u64 = 1 << 20;
    const USE_EXTENSIONS: u64 = 1 << 21;
    const OBJ_WRITE: u64 = 1 << 2;
    const OBJ_PINNED: u64 = 1 << 4;
    const FENCE_WAIT: u32 = 1;
    const FENCE_SIGNAL: u32 = 2;
    // {buffers_ptr, buffer_count, batch_start_offset, batch_len, DR1, DR4,
    // num_cliprects, cliprects_ptr, flags, rsvd1 (context), rsvd2 (fences)}
    let (objs_ptr, count, start, len) = (a.u64(0), a.u32(8) as usize, a.u32(12), a.u32(16));
    let (ncliprects, cliprects, flags, ctx_id, rsvd2) = (a.u32(28) as usize, a.u64(32), a.u64(40), a.u64(48) as u32, a.u64(56));
    if count == 0 || count > MAX_OBJECTS || flags & FENCE_SUBMIT != 0 || flags & RING_MASK > 1 {
        return -err::EINVAL;
    }
    let raw = match copy_in(objs_ptr, count * 56) {
        Ok(b) => b,
        Err(e) => return e,
    };
    // The fences: (sync object, point, wait or signal).
    let mut fences: Vec<(u32, u64, u32)> = Vec::new();
    if flags & FENCE_ARRAY != 0 {
        if ncliprects > 4096 {
            return -err::EINVAL;
        }
        let b = match copy_in(cliprects, ncliprects * 8) {
            Ok(b) => b,
            Err(e) => return e,
        };
        fences.extend((0..ncliprects).map(|i| (read32(&b, i * 8), 0, read32(&b, i * 8 + 4))));
    } else if flags & USE_EXTENSIONS != 0 {
        let mut ext = cliprects;
        let mut k = 0;
        while ext != 0 {
            k += 1;
            if k > 16 {
                return -err::E2BIG;
            }
            // TIMELINE_FENCES: {base (24), fence_count, handles_ptr,
            // values_ptr}.
            let b = match copy_in(ext, 48) {
                Ok(b) => b,
                Err(e) => return e,
            };
            if read32(&b, 8) != 0 {
                return -err::EINVAL;
            }
            let (n, hp, vp) = (read64(&b, 24) as usize, read64(&b, 32), read64(&b, 40));
            if n > 4096 {
                return -err::EINVAL;
            }
            let (h, v) = match (copy_in(hp, n * 8), copy_in(vp, n * 8)) {
                (Ok(h), Ok(v)) => (h, v),
                (Err(e), _) | (_, Err(e)) => return e,
            };
            fences.extend((0..n).map(|i| (read32(&h, i * 8), read64(&v, i * 8), read32(&h, i * 8 + 4))));
            ext = read64(&b, 0);
        }
    }
    let (vm, objects) = {
        let st = f.st.lock();
        let Some(ctx) = st.ctxs.get(&ctx_id) else { return -err::ENOENT };
        let Some(&vm) = st.vms.get(&ctx.vm) else { return -err::ENOENT };
        let mut objects = Vec::with_capacity(count);
        for i in 0..count {
            let o = &raw[i * 56..];
            // {handle, relocation_count, relocs_ptr, alignment, offset,
            // flags, rsvd1, rsvd2}: every buffer placed by the program.
            let (h, offset, of) = (read32(o, 0), read64(o, 24), read64(o, 32));
            if of & OBJ_PINNED == 0 || read32(o, 4) != 0 {
                return -err::EINVAL;
            }
            match st.bo(h) {
                Ok(bo) => objects.push((h, bo, offset, of & OBJ_WRITE != 0)),
                Err(e) => return e,
            }
        }
        for &(h, _, wait) in &fences {
            if !st.syncobjs.contains_key(&h) {
                return -err::ENOENT;
            }
            let _ = wait;
        }
        (vm, objects)
    };
    let batch = if flags & BATCH_FIRST != 0 { 0 } else { count - 1 };
    if start as u64 + len as u64 > objects[batch].1.size() || start % 8 != 0 {
        return -err::EINVAL;
    }
    // Waits first: the work runs after what it waits for.
    let mut waits: Vec<Arc<Fence>> = Vec::new();
    if flags & FENCE_IN != 0 {
        let Some(d) = fd::get(rsvd2 as u32 as i32) else { return -err::EBADF };
        let Kind::Fence(fence) = &d.kind else { return -err::EINVAL };
        waits.push(fence.clone());
    }
    for &(h, point, fl) in &fences {
        if fl & FENCE_WAIT == 0 {
            continue;
        }
        // A point not submitted yet is waited for (Vulkan's queue thread
        // submits in order; another process may still be submitting).
        let mut fence = None;
        let found = wait_until(crate::time::uptime_ns() + 10_000_000_000, || {
            fence = f.st.lock().syncobjs.get(&h).and_then(|s| s.fence_for(point));
            fence.is_some()
        });
        match fence {
            Some(fe) if found => waits.push(fe),
            _ => return -err::EINVAL,
        }
    }
    for w in &waits {
        wait_until(u64::MAX, || w.ready());
    }
    let done = Fence::new();
    let list: Vec<(Arc<Bo>, u64, bool)> = objects.iter().map(|o| (o.1.clone(), o.2, o.3)).collect();
    if let Err(e) = f.dev.backend.submit(vm, (flags & RING_MASK) as u32, &list, batch, start, len, done.clone()) {
        return e;
    }
    {
        let mut st = f.st.lock();
        for o in &objects {
            st.busy.insert(o.0, done.clone());
        }
        for &(h, point, fl) in &fences {
            if fl & FENCE_SIGNAL != 0 {
                if let Some(s) = st.syncobjs.get_mut(&h) {
                    s.add(point, done.clone());
                }
            }
        }
    }
    CHANGED.notify_all();
    if flags & FENCE_OUT != 0 {
        let n = fd::install(Desc::new(Kind::Fence(done), 0), true);
        if n < 0 {
            return n;
        }
        a.set64(56, (rsvd2 & 0xffff_ffff) | (n as u64) << 32);
    }
    0
}

// ----------------------------------------------------------------------------
// The device as files (with drm.rs's)

/// The text a sysfs file of the device holds.
pub fn sys_file(name: &str) -> Option<String> {
    let d = device()?;
    let i = &d.info;
    let loc = i.location;
    let slot = alloc::format!("0000:{:02x}:{:02x}.{}", loc >> 8, (loc >> 3) & 0x1f, loc & 7);
    Some(match name {
        "uevent" => alloc::format!(
            "DRIVER=i915\nPCI_CLASS=30000\nPCI_ID=8086:{:04X}\nPCI_SUBSYS_ID={:04X}:{:04X}\nPCI_SLOT_NAME={}\nMODALIAS=pci:v00008086d{:08X}sv{:08X}sd{:08X}bc03sc00i00\n",
            i.device, i.subsystem_vendor, i.subsystem, slot, i.device, i.subsystem_vendor, i.subsystem
        ),
        "vendor" => String::from("0x8086\n"),
        "device" => alloc::format!("0x{:04x}\n", i.device),
        "subsystem_vendor" => alloc::format!("0x{:04x}\n", i.subsystem_vendor),
        "subsystem_device" => alloc::format!("0x{:04x}\n", i.subsystem),
        "revision" => alloc::format!("0x{:02x}\n", i.revision),
        "class" => String::from("0x030000\n"),
        _ => return None,
    })
}
