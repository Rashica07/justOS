//! The kernel heap: an address-ordered free list with coalescing, growing on
//! demand into the heap region. Small blocks that are freed wait in a list
//! of their size and are given out again as they are: most allocations are
//! small, and they then take constant time instead of a walk of the list.
//! Each processor keeps a few such blocks of each size for itself and takes
//! the heap's lock only when it runs out or has too many.
//!
//! What a large picture or a closed program leaves free goes back to the
//! system ([`trim`], every few seconds): its pages are unmapped and the
//! addresses kept as a hole, which the heap fills again before it takes
//! new addresses.
//!
//! Every block start and size is a multiple of 16, so splitting a free block
//! never leaves a fragment too small to describe itself.

use super::{align_up, frame, paging, HEAP_BASE, HEAP_MAX, PAGE_SIZE};
use crate::arch::cpu;
use crate::arch::smp::{self, MAX_CPUS};
use crate::sync::IrqLock;
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ptr::null_mut;

const UNIT: usize = 16;
const GROW_MIN: u64 = 1 << 20;
/// Blocks up to this size go to the lists by size when freed.
const QUICK_MAX: usize = 1024;
const QUICK_LISTS: usize = QUICK_MAX / UNIT;
/// Blocks of each size a processor keeps for itself, at most; it hands half
/// of them to the heap when it has this many and gets more again.
const CPU_KEEP: u16 = 32;
/// The unmapped ranges the heap remembers, at most.
const HOLES: usize = 256;
/// Free ranges smaller than this stay mapped.
const TRIM_MIN: u64 = 128 << 10;
/// How much one step of [`trim`] unmaps, at most.
const TRIM_STEP: usize = 256;

struct FreeBlock {
    size: usize,
    next: *mut FreeBlock,
}

struct Heap {
    head: *mut FreeBlock,
    top: u64,
    /// Bytes mapped below `top`.
    mapped: u64,
    /// Ranges (start, end) below `top` that are not mapped.
    holes: [(u64, u64); HOLES],
    hole_count: usize,
    /// Freed blocks of 16, 32, ... QUICK_MAX bytes (linked by `next`).
    quick: [*mut FreeBlock; QUICK_LISTS],
}

// SAFETY: only reached through the lock.
unsafe impl Send for Heap {}

static HEAP: IrqLock<Heap> = IrqLock::new(Heap {
    head: null_mut(),
    top: HEAP_BASE,
    mapped: 0,
    holes: [(0, 0); HOLES],
    hole_count: 0,
    quick: [null_mut(); QUICK_LISTS],
});

/// A processor's own small blocks, by size. Only that processor touches
/// it, with interrupts off.
struct CpuCache {
    lists: [*mut FreeBlock; QUICK_LISTS],
    counts: [u16; QUICK_LISTS],
    /// Bytes allocated on this processor minus bytes freed on it.
    used: isize,
}

struct PerCpu(UnsafeCell<CpuCache>);

// SAFETY: each processor only reaches its own entry (see `this_cache`).
unsafe impl Sync for PerCpu {}

static CPU_CACHES: [PerCpu; MAX_CPUS] =
    [const { PerCpu(UnsafeCell::new(CpuCache { lists: [null_mut(); QUICK_LISTS], counts: [0; QUICK_LISTS], used: 0 })) }; MAX_CPUS];

/// This processor's cache.
///
/// # Safety
/// Interrupts must be off until the reference is dropped (so nothing else
/// runs on this processor meanwhile), and no other reference to it may live.
unsafe fn this_cache() -> &'static mut CpuCache {
    // SAFETY: as the caller promises.
    unsafe { &mut *CPU_CACHES[smp::this_cpu()].0.get() }
}

/// Pushes a free block of list `class` onto `list`.
///
/// # Safety
/// `b` must be a free block of `(class + 1) * UNIT` bytes.
unsafe fn push(list: &mut *mut FreeBlock, b: *mut u8, class: usize) {
    let b = b as *mut FreeBlock;
    // SAFETY: as the caller promises (blocks are at least 16 bytes).
    unsafe { b.write(FreeBlock { size: (class + 1) * UNIT, next: *list }) };
    *list = b;
}

/// Pops a block off `list`, or null.
fn pop(list: &mut *mut FreeBlock) -> *mut u8 {
    let b = *list;
    if !b.is_null() {
        // SAFETY: the lists only link freed blocks.
        *list = unsafe { (*b).next };
    }
    b as *mut u8
}

impl Heap {
    /// Inserts a free range, merging it with its neighbours.
    ///
    /// # Safety
    /// The range must be unused heap memory.
    unsafe fn insert(&mut self, addr: usize, size: usize) {
        let mut prev: *mut FreeBlock = null_mut();
        let mut cur = self.head;
        // SAFETY: the list only links valid free blocks.
        unsafe {
            while !cur.is_null() && (cur as usize) < addr {
                prev = cur;
                cur = (*cur).next;
            }
            let block = addr as *mut FreeBlock;
            block.write(FreeBlock { size, next: cur });
            if !cur.is_null() && addr + size == cur as usize {
                (*block).size += (*cur).size;
                (*block).next = (*cur).next;
            }
            if prev.is_null() {
                self.head = block;
            } else if prev as usize + (*prev).size == addr {
                (*prev).size += (*block).size;
                (*prev).next = (*block).next;
            } else {
                (*prev).next = block;
            }
        }
    }

    fn take(&mut self, size: usize, align: usize) -> *mut u8 {
        let mut prev: *mut FreeBlock = null_mut();
        let mut cur = self.head;
        // SAFETY: the list only links valid free blocks.
        unsafe {
            while !cur.is_null() {
                let start = cur as usize;
                let end = start + (*cur).size;
                let aligned = align_up(start as u64, align as u64) as usize;
                if aligned + size <= end {
                    let next = (*cur).next;
                    // Unlink, then give back the front and back remainders.
                    if prev.is_null() {
                        self.head = next;
                    } else {
                        (*prev).next = next;
                    }
                    if aligned > start {
                        self.insert(start, aligned - start);
                    }
                    if aligned + size < end {
                        self.insert(aligned + size, end - aligned - size);
                    }
                    return aligned as *mut u8;
                }
                prev = cur;
                cur = (*cur).next;
            }
        }
        null_mut()
    }

    /// Gives every block in the lists by size (the heap's and this
    /// processor's) back to the address-ordered list, merging what can be
    /// merged: when memory runs short.
    fn drain_quick(&mut self, mine: &mut CpuCache) {
        for i in 0..QUICK_LISTS {
            let lists = [core::mem::replace(&mut self.quick[i], null_mut()), core::mem::replace(&mut mine.lists[i], null_mut())];
            for mut b in lists {
                while !b.is_null() {
                    // SAFETY: the lists only link freed blocks of this size.
                    unsafe {
                        let next = (*b).next;
                        self.insert(b as usize, (i + 1) * UNIT);
                        b = next;
                    }
                }
            }
            mine.counts[i] = 0;
        }
    }

    /// Maps more memory: in the smallest hole it fits in, else past the end.
    fn grow(&mut self, at_least: usize) -> bool {
        let bytes = align_up((at_least as u64).max(GROW_MIN), PAGE_SIZE);
        let hole = (0..self.hole_count).filter(|&i| self.holes[i].1 - self.holes[i].0 >= bytes).min_by_key(|&i| self.holes[i].1 - self.holes[i].0);
        if hole.is_none() && self.top.checked_add(bytes).is_none_or(|end| end > HEAP_BASE + HEAP_MAX) {
            return false;
        }
        let start = hole.map_or(self.top, |i| self.holes[i].0);
        let mut at = start;
        while at < start + bytes {
            let Some(phys) = frame::alloc() else { break };
            if paging::map(at, phys, paging::WRITE).is_none() {
                frame::free(phys);
                break;
            }
            at += PAGE_SIZE;
        }
        match hole {
            Some(i) if at == self.holes[i].1 => self.remove_hole(i),
            Some(i) => self.holes[i].0 = at,
            None => self.top = at,
        }
        self.mapped += at - start;
        if at > start {
            // SAFETY: freshly mapped heap memory.
            unsafe { self.insert(start as usize, (at - start) as usize) };
        }
        at == start + bytes
    }

    fn remove_hole(&mut self, i: usize) {
        self.hole_count -= 1;
        self.holes[i] = self.holes[self.hole_count];
    }

    /// Remembers an unmapped range, joined with the holes it touches.
    /// There must be room for one more.
    fn add_hole(&mut self, mut start: u64, mut end: u64) {
        let mut i = 0;
        while i < self.hole_count {
            let (s, e) = self.holes[i];
            if e == start || s == end {
                start = start.min(s);
                end = end.max(e);
                self.remove_hole(i);
            } else {
                i += 1;
            }
        }
        self.holes[self.hole_count] = (start, end);
        self.hole_count += 1;
    }

    /// Bytes in the address-ordered list.
    fn free_bytes(&self) -> u64 {
        let mut n = 0;
        let mut cur = self.head;
        while !cur.is_null() {
            // SAFETY: the list only links valid free blocks.
            unsafe {
                n += (*cur).size as u64;
                cur = (*cur).next;
            }
        }
        n
    }

    /// Takes whole pages, `TRIM_STEP` at most, out of the last free block
    /// that holds `TRIM_MIN` of them. The caller unmaps them.
    fn take_pages(&mut self) -> Option<(u64, u64)> {
        let mut found = (null_mut::<FreeBlock>(), null_mut::<FreeBlock>());
        let (mut prev, mut cur) = (null_mut::<FreeBlock>(), self.head);
        // SAFETY: the list only links valid free blocks; what stays of the
        // block found is linked again.
        unsafe {
            while !cur.is_null() {
                let (first, last) = pages_in(cur as u64, (*cur).size as u64);
                if last.saturating_sub(first) >= TRIM_MIN {
                    found = (prev, cur);
                }
                prev = cur;
                cur = (*cur).next;
            }
            let (prev, block) = found;
            if block.is_null() {
                return None;
            }
            let (start, size) = (block as u64, (*block).size as u64);
            let (first, last) = pages_in(start, size);
            let first = first.max(last.saturating_sub(TRIM_STEP as u64 * PAGE_SIZE));
            if first > start {
                (*block).size = (first - start) as usize;
            } else if prev.is_null() {
                self.head = (*block).next;
            } else {
                (*prev).next = (*block).next;
            }
            if start + size > last {
                self.insert(last as usize, (start + size - last) as usize);
            }
            self.mapped -= last - first;
            Some((first, last))
        }
    }

    /// An allocation the processor's cache could not serve. A small one
    /// first takes up to half a cache's worth from the heap's list of its
    /// size.
    fn alloc(&mut self, mine: &mut CpuCache, size: usize, align: usize) -> *mut u8 {
        if align == UNIT && size <= QUICK_MAX {
            let class = size / UNIT - 1;
            let p = pop(&mut self.quick[class]);
            if !p.is_null() {
                while mine.counts[class] < CPU_KEEP / 2 {
                    let b = pop(&mut self.quick[class]);
                    if b.is_null() {
                        break;
                    }
                    // SAFETY: a free block of this size.
                    unsafe { push(&mut mine.lists[class], b, class) };
                    mine.counts[class] += 1;
                }
                return p;
            }
        }
        let p = self.take(size, align);
        if !p.is_null() {
            return p;
        }
        if !self.grow(size + align) {
            self.drain_quick(mine);
        }
        self.take(size, align)
    }
}

/// The whole pages inside a block, as (start, end); the end may come first
/// when there are none.
fn pages_in(start: u64, size: u64) -> (u64, u64) {
    (align_up(start, PAGE_SIZE), super::align_down(start + size, PAGE_SIZE))
}

/// Gives the system the pages of large free ranges until about `keep` bytes
/// of the heap are free. Returns the bytes given back. One thread at a time.
pub fn trim(keep: u64) -> u64 {
    let mut given = 0;
    let mut frames = [0u64; TRIM_STEP];
    let mut spare = HEAP.lock().free_bytes().saturating_sub(keep);
    while spare >= TRIM_MIN {
        let (start, end) = {
            let mut heap = HEAP.lock();
            if heap.hole_count == HOLES {
                break;
            }
            let Some(range) = heap.take_pages() else { break };
            range
        };
        // Nobody else reaches these pages now. The other processors must
        // forget them before the frames are used again, which waits for
        // them: not with the heap's lock held.
        let mut n = 0;
        for virt in (start..end).step_by(PAGE_SIZE as usize) {
            if let Some(phys) = paging::unmap(virt) {
                frames[n] = phys;
                n += 1;
            }
        }
        crate::arch::smp::shootdown();
        for &phys in &frames[..n] {
            frame::free(phys);
        }
        HEAP.lock().add_hole(start, end);
        given += end - start;
        spare = spare.saturating_sub(end - start);
    }
    given
}

pub struct KernelAllocator;

// SAFETY: blocks are disjoint, aligned and at least the requested size.
unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let size = align_up(layout.size().max(1) as u64, UNIT as u64) as usize;
        let align = layout.align().max(UNIT);
        let irq = cpu::irq_save();
        // SAFETY: interrupts are off until the end; no other reference.
        let mine = unsafe { this_cache() };
        let mut p = null_mut();
        if align == UNIT && size <= QUICK_MAX {
            let class = size / UNIT - 1;
            p = pop(&mut mine.lists[class]);
            if !p.is_null() {
                mine.counts[class] -= 1;
            }
        }
        if p.is_null() {
            p = HEAP.lock().alloc(mine, size, align);
        }
        if !p.is_null() {
            mine.used += size as isize;
        }
        cpu::irq_restore(irq);
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let size = align_up(layout.size().max(1) as u64, UNIT as u64) as usize;
        let irq = cpu::irq_save();
        // SAFETY: interrupts are off until the end; no other reference.
        let mine = unsafe { this_cache() };
        mine.used -= size as isize;
        if size <= QUICK_MAX {
            let class = size / UNIT - 1;
            if mine.counts[class] >= CPU_KEEP {
                // Too many: half go to the heap's list.
                let mut heap = HEAP.lock();
                while mine.counts[class] > CPU_KEEP / 2 {
                    let b = pop(&mut mine.lists[class]);
                    // SAFETY: a free block of this size.
                    unsafe { push(&mut heap.quick[class], b, class) };
                    mine.counts[class] -= 1;
                }
            }
            // SAFETY: the block came from alloc with this size.
            unsafe { push(&mut mine.lists[class], ptr, class) };
            mine.counts[class] += 1;
        } else {
            // SAFETY: the block came from alloc with this layout.
            unsafe { HEAP.lock().insert(ptr as usize, size) };
        }
        cpu::irq_restore(irq);
    }
}

#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator;

pub fn init() {
    HEAP.lock().grow(4 << 20);
}

/// (bytes in use, bytes mapped)
pub fn stats() -> (usize, usize) {
    let used: isize = CPU_CACHES
        .iter()
        // SAFETY: a plain read of another processor's counter (it may be a
        // little out of date).
        .map(|c| unsafe { core::ptr::read_volatile(&(*c.0.get()).used) })
        .sum();
    (used.max(0) as usize, HEAP.lock().mapped as usize)
}
