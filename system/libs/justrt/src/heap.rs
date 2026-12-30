//! The program heap: free lists by size class over memory from the MAP system
//! call, so allocating and freeing take the same short time however many
//! blocks there are.

use crate::sys;
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ptr::{copy_nonoverlapping, null_mut};

/// Every block is aligned to this.
const UNIT: usize = 16;
/// Sizes up to this one step by `UNIT`; above it, four steps per doubling.
const FINE: usize = 512;
/// Larger requests are mapped on their own and given back when freed.
const LARGEST: usize = 128 * 1024;
/// How much is mapped at a time to cut small blocks from.
const CHUNK: usize = 256 * 1024;
const PAGE: usize = 4096;
const CLASSES: usize = FINE / UNIT + 4 * (LARGEST / FINE).trailing_zeros() as usize;

struct FreeBlock {
    next: *mut FreeBlock,
}

struct State {
    free: [*mut FreeBlock; CLASSES],
    /// The part of the last chunk no block was cut from yet.
    at: usize,
    end: usize,
}

struct Heap(UnsafeCell<State>);

// SAFETY: programs have a single thread.
unsafe impl Sync for Heap {}

static HEAP: Heap = Heap(UnsafeCell::new(State { free: [null_mut(); CLASSES], at: 0, end: 0 }));

fn align_up(v: usize, a: usize) -> usize {
    (v + a - 1) & !(a - 1)
}

/// The class of a request of `size` bytes, `1..=LARGEST`.
fn class_of(size: usize) -> usize {
    if size <= FINE {
        return size.div_ceil(UNIT) - 1;
    }
    // `size` is in (2^high, 2^(high + 1)], cut in four steps.
    let high = (size - 1).ilog2() as usize;
    let step = (size - 1 - (1 << high)) >> (high - 2);
    FINE / UNIT + (high - FINE.ilog2() as usize) * 4 + step
}

/// The size of the blocks of a class.
fn class_size(class: usize) -> usize {
    if class < FINE / UNIT {
        return (class + 1) * UNIT;
    }
    let over = class - FINE / UNIT;
    let base = FINE << (over / 4);
    base + base / 4 * (over % 4 + 1)
}

fn map(bytes: usize) -> Option<usize> {
    // MAP takes a length and returns fresh zeroed pages.
    sys::check(sys::call(sys::MAP, bytes as u64, 0, 0, 0, 0)).ok().map(|at| at as usize)
}

impl State {
    unsafe fn push(&mut self, class: usize, at: usize) {
        let block = at as *mut FreeBlock;
        // SAFETY: the block is unused and at least `UNIT` bytes, aligned to it.
        unsafe { block.write(FreeBlock { next: self.free[class] }) };
        self.free[class] = block;
    }

    unsafe fn alloc_class(&mut self, class: usize) -> *mut u8 {
        let block = self.free[class];
        if !block.is_null() {
            // SAFETY: the list only links free blocks of this class.
            self.free[class] = unsafe { (*block).next };
            return block.cast();
        }
        let size = class_size(class);
        if self.end - self.at < size {
            // What is left of the old chunk becomes smaller free blocks.
            while self.end - self.at >= UNIT {
                let left = (self.end - self.at).min(LARGEST);
                let mut fits = class_of(left);
                if class_size(fits) > left {
                    fits -= 1;
                }
                // SAFETY: the block lies in the unused part of the chunk.
                unsafe { self.push(fits, self.at) };
                self.at += class_size(fits);
            }
            let Some(at) = map(CHUNK) else { return null_mut() };
            (self.at, self.end) = (at, at + CHUNK);
        }
        let at = self.at;
        self.at += size;
        at as *mut u8
    }
}

/// Whether a layout is served by the size classes rather than by its own pages.
fn classed(layout: Layout) -> bool {
    layout.size() <= LARGEST && layout.align() <= UNIT
}

struct Allocator;

// SAFETY: hands out disjoint, aligned blocks of at least the asked size.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if classed(layout) {
            // SAFETY: single-threaded access to the heap.
            return unsafe { (*HEAP.0.get()).alloc_class(class_of(layout.size().max(1))) };
        }
        let align = layout.align().max(PAGE);
        let bytes = align_up(layout.size().max(1), PAGE) + (align - PAGE);
        map(bytes).map_or(null_mut(), |at| align_up(at, align) as *mut u8)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if classed(layout) {
            // SAFETY: the block came from `alloc` with this layout.
            unsafe { (*HEAP.0.get()).push(class_of(layout.size().max(1)), ptr as usize) };
        } else {
            let bytes = align_up(layout.size().max(1), PAGE);
            // These pages were mapped for this block alone.
            sys::call(sys::UNMAP, ptr as u64, bytes as u64, 0, 0, 0);
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the caller keeps `new_size` valid for this alignment.
        let new = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        let stays = match (classed(layout), classed(new)) {
            (true, true) => class_of(layout.size().max(1)) == class_of(new_size.max(1)),
            (false, false) => align_up(layout.size().max(1), PAGE) == align_up(new_size.max(1), PAGE),
            _ => false,
        };
        if stays {
            return ptr;
        }
        // SAFETY: both blocks are valid for the bytes copied and do not overlap.
        unsafe {
            let out = self.alloc(new);
            if !out.is_null() {
                copy_nonoverlapping(ptr, out, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
            out
        }
    }
}

#[global_allocator]
static ALLOCATOR: Allocator = Allocator;
