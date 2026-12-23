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

/// Video memory shared out between the driver and programs.
pub struct Shares {
    /// Where the driver's own part starts.
    pub own: u64,
    /// The programs' free pages, and how many bytes they are in all and in
    /// the part the processor sees.
    pub ranges: Ranges,
    pub size: u64,
    pub visible: u64,
}

/// Shares out memory up to `end`, of which the processor sees `window`
/// bytes: `own` for the driver, nothing of the `busy` parts (which may
/// overlap), the rest for programs.
pub fn share(end: u64, window: u64, own: u64, busy: &[(u64, u64)]) -> Option<Shares> {
    let mut busy: alloc::vec::Vec<_> = busy.iter().map(|&(at, n)| (at / PAGE, (at + n).div_ceil(PAGE))).collect();
    busy.push((end / PAGE, u64::MAX));
    busy.sort_unstable();
    let edge = window.min(end) / PAGE;
    let (mut seen, mut rest) = (Ranges::default(), Ranges::default());
    let mut at = 0;
    for (from, to) in busy {
        if from > at {
            let middle = edge.clamp(at, from);
            seen.free(at, middle - at);
            rest.free(middle, from - middle);
        }
        at = at.max(to);
    }
    let place = seen.alloc(own.div_ceil(PAGE), 1, edge, true)?;
    let visible = seen.available() * PAGE;
    let size = visible + rest.available() * PAGE;
    for (at, n) in rest.free {
        seen.free(at, n);
    }
    Some(Shares { own: place * PAGE, ranges: seen, size, visible })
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

    #[test]
    fn shares() {
        const M: u64 = 1 << 20;
        let busy = [(40 * M, 30 * M), (0, 16 * M), (50 * M, 5 * M), (120 * M, 16 * M + 1), (500 * M, 12 * M)];
        let mut s = share(512 * M, 256 * M, 32 * M, &busy).unwrap();
        assert_eq!(s.own, 224 * M);
        assert_eq!(s.visible, (24 + 50 + 88) * M - PAGE);
        assert_eq!(s.size, s.visible + 244 * M);
        assert_eq!(s.ranges.available() * PAGE, s.size);
        assert_eq!(s.ranges.alloc(1, 1, u64::MAX, false), Some(16 * M / PAGE));
        assert_eq!(s.ranges.alloc(244 * M / PAGE, 1, u64::MAX, true), Some(256 * M / PAGE));
        // The processor sees it all; or not enough of it.
        let s = share(64 * M, 256 * M, 32 * M, &[]).unwrap();
        assert_eq!((s.own, s.visible, s.size), (32 * M, 32 * M, 32 * M));
        assert!(share(512 * M, 256 * M, 130 * M, &busy).is_none());
    }
}
