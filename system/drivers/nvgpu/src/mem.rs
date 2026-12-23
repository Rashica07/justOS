//! Video memory for the graphics engine: how the driver reaches it and who
//! owns which part.

use crate::regs::Regs;
use alloc::collections::BTreeMap;

pub const PAGE: u64 = 0x1000;

/// The registers plus the part of video memory the processor sees.
pub trait Card: Regs {
    fn vrd(&self, at: u64) -> u32;
    fn vwr(&self, at: u64, value: u32);

    fn vwr64(&self, at: u64, value: u64) {
        self.vwr(at, value as u32);
        self.vwr(at + 4, (value >> 32) as u32);
    }
    fn vfill(&self, at: u64, bytes: u64, value: u32) {
        for i in (0..bytes).step_by(4) {
            self.vwr(at + i, value);
        }
    }
    /// Makes the card see what was written.
    fn flush(&self) -> bool {
        self.wr(0x7_0000, 1);
        self.wait(0x7_0000, 2, 0, 2000)
    }
}

/// Free pages of video memory, as `start -> length`.
#[derive(Default)]
pub struct Ranges {
    free: BTreeMap<u64, u64>,
}

impl Ranges {
    /// Gives `[at, at + n)` to the allocator, joining its neighbours.
    pub fn free(&mut self, at: u64, n: u64) {
        if n == 0 {
            return;
        }
        let (mut at, mut n) = (at, n);
        let before = self.free.range(..at).next_back().map(|(&p, &len)| (p, len));
        if let Some((p, len)) = before.filter(|(p, len)| p + len == at) {
            self.free.remove(&p);
            at = p;
            n += len;
        }
        if let Some(len) = self.free.remove(&(at + n)) {
            n += len;
        }
        self.free.insert(at, n);
    }

    /// `n` pages at a multiple of `align`, ending at or below `end`; from the
    /// top of memory when `high`.
    pub fn alloc(&mut self, n: u64, align: u64, end: u64, high: bool) -> Option<u64> {
        let fit = |(&p, &len): (&u64, &u64)| {
            let stop = (p + len).min(end);
            let at = if high { stop.checked_sub(n)? / align * align } else { p.next_multiple_of(align) };
            (at >= p && at + n <= stop).then_some((p, len, at))
        };
        let (p, len, at) = if high { self.free.iter().rev().find_map(fit) } else { self.free.iter().find_map(fit) }?;
        self.free.remove(&p);
        if at > p {
            self.free.insert(p, at - p);
        }
        if at + n < p + len {
            self.free.insert(at + n, p + len - at - n);
        }
        Some(at)
    }

    pub fn available(&self) -> u64 {
        self.free.values().sum()
    }
}

/// The driver's own memory: always in the part the processor sees.
pub struct Pool {
    pub ranges: Ranges,
    /// Bytes from the start of video memory the processor sees.
    pub visible: u64,
}

impl Pool {
    /// Zeroed memory of `bytes`, rounded up to pages.
    pub fn take<C: Card>(&mut self, card: &C, bytes: u64) -> Option<u64> {
        let pages = bytes.div_ceil(PAGE);
        let at = self.ranges.alloc(pages, 1, self.visible / PAGE, true)? * PAGE;
        card.vfill(at, pages * PAGE, 0);
        Some(at)
    }
    pub fn give(&mut self, at: u64, bytes: u64) {
        self.ranges.free(at / PAGE, bytes.div_ceil(PAGE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        let mut r = Ranges::default();
        r.free(16, 100);
        assert_eq!(r.alloc(4, 32, 1000, false), Some(32));
        assert_eq!(r.alloc(4, 1, 1000, true), Some(112));
        assert_eq!(r.alloc(10, 8, 64, true), Some(48));
        assert_eq!(r.available(), 82);
        assert_eq!(r.alloc(60, 1, 1000, false), None);
        r.free(32, 4);
        r.free(112, 4);
        r.free(48, 10);
        r.free(5, 0);
        assert_eq!(r.alloc(100, 1, 116, false), Some(16));
        assert_eq!(r.available(), 0);
    }
}
