//! What the DRM drivers for GPUs with memory of their own (amdgpu.rs,
//! nouveau.rs) have in common: video memory, address spaces and the queue
//! of work given to the graphics driver.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use justdk::{AmdgpuAlloc, AmdgpuFree, AmdgpuMap, AmdgpuVmMap, GpuDone, Status};

use super::drm::{Bo, Fence};
use super::drm_core::{signal, wait_until};
use super::err;
use crate::sync::IrqLock;

pub const PAGE: u64 = 4096;

/// The calls of the graphics driver used here.
pub struct Calls {
    pub ctx: *mut c_void,
    /// Where the processor sees video memory.
    pub visible_phys: u64,
    pub mem_alloc: AmdgpuAlloc,
    pub mem_free: AmdgpuFree,
    pub vm_map: AmdgpuVmMap,
}

// SAFETY: the context belongs to the driver, whose calls are thread-safe.
unsafe impl Send for Calls {}
unsafe impl Sync for Calls {}

/// The computer's memory programs may use for a GPU: three quarters.
pub fn system_share() -> u64 {
    (crate::mem::frame::stats().1 / 4 * 3) & !(PAGE - 1)
}

pub struct Gpu {
    name: &'static str,
    calls: Calls,
    /// Bytes of video memory in use, and of the part programs map.
    pub used: AtomicU64,
    pub used_visible: AtomicU64,
    /// Work given to the driver and not yet done: what comes after it in
    /// the queue need not wait for it.
    pending: IrqLock<Vec<Arc<Fence>>>,
    /// The GPU hung: nothing runs any more.
    lost: AtomicBool,
}

/// A buffer's place in video memory.
pub struct Video {
    gpu: Arc<Gpu>,
    offset: u64,
    /// Whether the processor reaches it.
    visible: bool,
}

impl Video {
    /// The physical address of its byte `off`, for a program's mapping.
    pub fn phys(&self, off: u64) -> Option<u64> {
        self.visible.then_some(self.gpu.calls.visible_phys + self.offset + off)
    }

    pub fn free(&self, size: u64) {
        let g = &self.gpu;
        // SAFETY: the driver's call with its context; nothing uses the
        // memory any more (what the GPU has mapped keeps its buffer).
        unsafe { (g.calls.mem_free)(g.calls.ctx, self.offset, size) };
        g.used.fetch_sub(size, Ordering::Relaxed);
        if self.visible {
            g.used_visible.fetch_sub(size, Ordering::Relaxed);
        }
    }
}

/// A buffer the GPU writes a job's number in, at an offset.
pub type UserFence = (Arc<Bo>, u64, u64);

/// Work given to the driver: its fence, and what is kept until it is done.
struct Work {
    gpu: Arc<Gpu>,
    done: Arc<Fence>,
    /// Buffers a change took out of the address space.
    keep: Vec<Arc<Bo>>,
    user: Option<UserFence>,
}

unsafe extern "C" fn work_done(cookie: *mut c_void, answer: u32) {
    // SAFETY: the cookie is the Work `give` leaked, given back once.
    let mut w = unsafe { Box::from_raw(cookie as *mut Work) };
    if answer != 0 && !w.gpu.lost.swap(true, Ordering::AcqRel) {
        crate::warn!(w.gpu.name, "the GPU did not finish its work; it is not used any more");
    }
    if let Some((bo, off, seq)) = &w.user {
        if let Some((phys, _)) = bo.page(*off) {
            // SAFETY: an aligned word in a page the buffer owns (checked by
            // submit), written as the GPU would.
            unsafe { ((crate::mem::phys_to_virt(phys) + off % PAGE) as *mut u64).write_volatile(*seq) };
        }
    }
    w.gpu.pending.lock().retain(|f| !Arc::ptr_eq(f, &w.done));
    signal(&w.done);
    w.keep.clear();
}

impl Gpu {
    pub fn new(name: &'static str, calls: Calls) -> Arc<Gpu> {
        Arc::new(Gpu {
            name,
            calls,
            used: AtomicU64::new(0),
            used_visible: AtomicU64::new(0),
            pending: IrqLock::new(Vec::new()),
            lost: AtomicBool::new(false),
        })
    }

    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// Queues work with `call`, which passes the driver the callback and
    /// cookie; its fence.
    pub fn give(
        self: &Arc<Self>,
        keep: Vec<Arc<Bo>>,
        user: Option<UserFence>,
        call: impl FnOnce(GpuDone, *mut c_void) -> Status,
    ) -> Result<Arc<Fence>, i64> {
        let done = Fence::new();
        self.pending.lock().push(done.clone());
        let work = Box::into_raw(Box::new(Work { gpu: self.clone(), done: done.clone(), keep, user }));
        let r = call(work_done, work as *mut c_void);
        if r < 0 {
            self.pending.lock().retain(|f| !Arc::ptr_eq(f, &done));
            // SAFETY: the driver refused it, so it will not call work_done.
            drop(unsafe { Box::from_raw(work) });
            return Err(match r {
                justdk::E_NOMEM => -err::ENOMEM,
                justdk::E_INVAL => -err::EINVAL,
                _ => -err::EIO,
            });
        }
        Ok(done)
    }

    pub fn map(self: &Arc<Self>, map: AmdgpuMap, keep: Vec<Arc<Bo>>) -> Result<Arc<Fence>, i64> {
        // SAFETY: the map and its pages live for the call.
        self.give(keep, None, |done, cookie| unsafe { (self.calls.vm_map)(self.calls.ctx, &map, done, cookie) })
    }

    /// Maps the pages between two of address space `vm` to a buffer from
    /// its page `at` (None: sparse), with the driver's `flags`.
    pub fn map_buffer(
        self: &Arc<Self>,
        vm: u32,
        (first, end): (u64, u64),
        bo: Option<&Arc<Bo>>,
        at: u64,
        flags: u32,
    ) -> Result<Arc<Fence>, i64> {
        let mut map = AmdgpuMap {
            vm,
            kind: justdk::AMDGPU_MAP_SPARSE,
            addr: first * PAGE,
            count: end - first,
            pages: core::ptr::null(),
            video: 0,
            flags,
            _pad: 0,
        };
        if let Some(bo) = bo {
            if let Some(v) = bo.video_memory() {
                map.kind = justdk::AMDGPU_MAP_VIDEO;
                map.video = v.offset + at * PAGE;
            } else {
                map.kind = justdk::AMDGPU_MAP_SYSTEM;
                map.pages = bo.frames()[at as usize..].as_ptr();
            }
        }
        self.map(map, bo.into_iter().cloned().collect())
    }

    /// Takes ranges out of address space `vm`; the last change's fence.
    /// Their buffers are kept until the GPU is through with them.
    pub fn unmap(self: &Arc<Self>, vm: u32, parts: Vec<Part>) -> Result<Option<Arc<Fence>>, i64> {
        let mut last = None;
        for (first, end, bo) in parts {
            let map = AmdgpuMap {
                vm,
                kind: justdk::AMDGPU_MAP_NONE,
                addr: first * PAGE,
                count: end - first,
                pages: core::ptr::null(),
                video: 0,
                flags: 0,
                _pad: 0,
            };
            // Were the driver to refuse, the GPU could still reach the
            // buffer: better to lose its memory than to give it away.
            let spare = bo.clone();
            match self.map(map, bo.into_iter().collect()) {
                Ok(f) => last = Some(f),
                Err(e) => {
                    core::mem::forget(spare);
                    return Err(e);
                }
            }
        }
        Ok(last)
    }

    /// Waits for a fence, unless it is of work queued before what follows.
    pub fn wait_foreign(&self, f: &Arc<Fence>) {
        if !self.pending.lock().iter().any(|p| Arc::ptr_eq(p, f)) {
            wait_until(u64::MAX, || f.ready());
        }
    }

    /// `bytes` of video memory.
    pub fn video(self: &Arc<Self>, bytes: u64, align: u64, visible: bool) -> Option<Video> {
        let mut offset = 0;
        // SAFETY: the driver's call; offset lives for it.
        let r = unsafe { (self.calls.mem_alloc)(self.calls.ctx, bytes, align, visible, &mut offset) };
        if r < 0 {
            return None;
        }
        self.used.fetch_add(bytes, Ordering::Relaxed);
        if visible {
            self.used_visible.fetch_add(bytes, Ordering::Relaxed);
        }
        Some(Video { gpu: self.clone(), offset, visible })
    }

    /// Whether it can use a buffer of another process or device: one in the
    /// computer's memory or in its own.
    pub fn reaches(self: &Arc<Self>, bo: &Bo) -> bool {
        bo.is_system() || bo.video_memory().is_some_and(|v| Arc::ptr_eq(&v.gpu, self))
    }
}

/// A range of an address space, in pages.
pub struct Range {
    pub pages: u64,
    /// The buffer (None: sparse) and the page of it the range starts at.
    pub bo: Option<Arc<Bo>>,
    pub at: u64,
}

/// A part taken out of an address space: its first page, its end and what
/// was there.
pub type Part = (u64, u64, Option<Arc<Bo>>);

/// What is mapped, by first page.
#[derive(Default)]
pub struct Ranges(pub BTreeMap<u64, Range>);

impl Ranges {
    /// Where the last range that has pages between two ends.
    pub fn overlap(&self, first: u64, end: u64) -> Option<u64> {
        self.0.range(..end).next_back().map(|(s, r)| s + r.pages).filter(|&e| e > first)
    }

    /// `pages` free pages from a multiple of `align` between two pages.
    pub fn free(&self, mut first: u64, end: u64, pages: u64, align: u64) -> Option<u64> {
        loop {
            first = first.checked_next_multiple_of(align)?;
            let stop = first.checked_add(pages).filter(|&e| e <= end)?;
            match self.overlap(first, stop) {
                Some(e) => first = e,
                None => return Some(first),
            }
        }
    }

    /// Forgets what is mapped between two pages: the parts taken out, each
    /// with its buffer. Ranges that go beyond keep the rest.
    pub fn take(&mut self, first: u64, end: u64) -> Vec<Part> {
        let mut out = Vec::new();
        while let Some((&s, r)) = self.0.range(..end).next_back() {
            let e = s + r.pages;
            if e <= first {
                break;
            }
            let (bo, at) = (r.bo.clone(), r.at);
            self.0.remove(&s);
            if e > end {
                self.0.insert(end, Range { pages: e - end, bo: bo.clone(), at: at + (end - s) });
            }
            if s < first {
                self.0.insert(s, Range { pages: first - s, bo: bo.clone(), at });
            }
            out.push((s.max(first), e.min(end), bo));
        }
        out
    }
}
