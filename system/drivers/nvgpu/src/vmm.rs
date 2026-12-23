//! Address spaces of the graphics engine (Fermi to Maxwell, nouveau's
//! `nvkm/subdev/mmu/vmmgf100.c` and `vmmgk104.c`): a directory of 8192
//! entries, 128 MiB each, that point to tables of 4 KiB or 128 KiB pages.
//! Pascal has a format of its own but still takes this one, which nouveau
//! used for it at first and still does when asked (`GP100MmuLayout`).

use crate::mem::{Card, Pool, PAGE};
use alloc::collections::BTreeMap;

const DIR_BYTES: u64 = 0x1_0000;
/// Pages of 4 KiB in one table.
const SMALL: u64 = 1 << 15;
const SMALL_BYTES: u64 = SMALL * 8;
/// Pages of 128 KiB in one table.
const LARGE: u64 = 1 << 10;
const LARGE_SHIFT: u32 = 17;
/// Addresses have 40 bits.
pub const END: u64 = 1 << 40;

/// Page kinds without compression: what the hardware gets for each kind a
/// program asks for, since no compression tags are handed out; 0xff is not
/// a kind (`gf100_mmu_kind`).
#[rustfmt::skip]
const KINDS: [u8; 256] = [
    0x00, 0x01, 0x01, 0x01, 0x01, 0x01, 0xff, 0x01, 0x01, 0x01, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0x11, 0xff, 0xff, 0xff, 0xff, 0xff, 0x11, 0x11, 0x11, 0x11, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x26, 0x27, 0x28, 0x29, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x26, 0x27, 0x28, 0x29, 0x26, 0x27,
    0x28, 0x29, 0xff, 0xff, 0xff, 0xff, 0x46, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0x46, 0x46, 0x46, 0x46, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7b, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7b, 0x7b, 0x7b, 0x7b, 0xff, 0x8b, 0x8c, 0x8d, 0x8e, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0x8b, 0x8c, 0x8d, 0x8e, 0xa7, 0xa8, 0xa9, 0xaa, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xa7,
    0xa8, 0xa9, 0xaa, 0xc3, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe, 0xfe, 0xc3, 0xc3,
    0xc3, 0xc3, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe, 0xff, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xfe,
    0xfe, 0xff, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xff, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xfe, 0xfe, 0xff,
    0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xff, 0xfd, 0xfe, 0xff,
];

/// The kind to map for the one asked for. The second Maxwell and Pascal
/// have two more (`gm200_mmu_kind`).
pub fn kind(asked: u32, signed: bool) -> Option<u8> {
    if signed && matches!(asked, 0x2a | 0x2b) {
        return Some(asked as u8);
    }
    KINDS.get(asked as usize).copied().filter(|&k| k != 0xff)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Video,
    /// The computer's memory, kept coherent with the processor's caches.
    System,
}

const VALID: u64 = 1;
const PRIVATE: u64 = 1 << 1;

pub fn entry(place: Place, address: u64, kind: u8, private: bool) -> u64 {
    let place = match place {
        Place::Video => 0,
        Place::System => 1 << 32 | 2 << 33,
    };
    address >> 8 | VALID | if private { PRIVATE } else { 0 } | place | (kind as u64) << 36
}

/// Forgets the cached translations of the directory at `dir`; `window` when
/// the processor's window uses it.
pub fn invalidate<C: Card>(card: &C, dir: u64, window: bool) -> bool {
    let free = card.now_ms();
    while card.rd(0x10_0c80) & 0x00ff_0000 == 0 {
        if card.now_ms().saturating_sub(free) > 2000 {
            return false;
        }
        card.delay_us(1);
    }
    card.wr(0x10_0cb8, ((dir >> 12) << 4) as u32);
    card.wr(0x10_0cbc, 0x8000_0001 | if window { 4 } else { 0 });
    card.wait(0x10_0c80, 0x8000, 0x8000, 2000)
}

/// Makes the instance block at `inst` use the directory at `dir`.
pub fn join<C: Card>(card: &C, inst: u64, dir: u64, end: u64) {
    card.vwr64(inst + 0x200, dir);
    card.vwr64(inst + 0x208, end - 1);
}

pub struct Space {
    pub dir: u64,
    /// Tables of small pages, by directory entry.
    tables: BTreeMap<u64, u64>,
}

impl Space {
    pub fn new<C: Card>(card: &C, pool: &mut Pool) -> Option<Space> {
        Some(Space { dir: pool.take(card, DIR_BYTES)?, tables: BTreeMap::new() })
    }

    /// Makes sure that the tables for `count` pages from page `first` exist.
    pub fn reserve<C: Card>(&mut self, card: &C, pool: &mut Pool, first: u64, count: u64) -> bool {
        if count == 0 || first.checked_add(count).is_none_or(|end| end > END / PAGE) {
            return false;
        }
        for i in first / SMALL..=(first + count - 1) / SMALL {
            if self.tables.contains_key(&i) {
                continue;
            }
            let Some(at) = pool.take(card, SMALL_BYTES) else { return false };
            self.tables.insert(i, at);
            // The small pages' table is the high half of the entry.
            card.vwr64(self.dir + i * 8, at << 24 | 1 << 32);
        }
        true
    }

    /// Writes the entries of pages from `first`; their tables exist. The
    /// caller flushes and invalidates.
    pub fn write<C: Card>(&self, card: &C, first: u64, entries: impl Iterator<Item = u64>) {
        for (page, value) in (first..).zip(entries) {
            if let Some(table) = self.tables.get(&(page / SMALL)) {
                card.vwr64(table + page % SMALL * 8, value);
            }
        }
    }

    /// `reserve` and `write` for memory in one piece.
    pub fn map<C: Card>(&mut self, card: &C, pool: &mut Pool, va: u64, at: u64, bytes: u64, private: bool) -> bool {
        let count = bytes.div_ceil(PAGE);
        if !self.reserve(card, pool, va / PAGE, count) {
            return false;
        }
        self.write(card, va / PAGE, (0..count).map(|i| entry(Place::Video, at + i * PAGE, 0, private)));
        true
    }

    pub fn clear<C: Card>(&self, card: &C, first: u64, count: u64) {
        self.write(card, first, (0..count).map(|_| 0));
    }

    /// Makes the changes count.
    pub fn commit<C: Card>(&self, card: &C) -> bool {
        card.flush() && invalidate(card, self.dir, false)
    }

    pub fn free(self, pool: &mut Pool) {
        for at in self.tables.values() {
            pool.give(*at, SMALL_BYTES);
        }
        pool.give(self.dir, DIR_BYTES);
    }
}

/// An address space with video memory at its own addresses, in large pages.
pub fn identity<C: Card>(card: &C, pool: &mut Pool, bytes: u64) -> Option<Space> {
    let dir = pool.take(card, DIR_BYTES)?;
    for i in 0..bytes.div_ceil(LARGE << LARGE_SHIFT) {
        let table = pool.take(card, LARGE * 8)?;
        for j in 0..LARGE {
            let at = (i * LARGE + j) << LARGE_SHIFT;
            if at < bytes {
                card.vwr64(table + j * 8, entry(Place::Video, at, 0, false));
            }
        }
        // The large pages' table is the low half of the entry.
        card.vwr64(dir + i * 8, table >> 8 | 1);
    }
    Some(Space { dir, tables: BTreeMap::new() })
}

/// The processor's window with every address in it equal to the one in video
/// memory. The channels' doorbells need the window to go through a
/// directory; the picture on the screen stays where it is. Gives the
/// instance block's place; [`open_window`] turns it on.
pub fn window<C: Card>(card: &C, pool: &mut Pool, bytes: u64) -> Option<u64> {
    let inst = pool.take(card, PAGE)?;
    let dir = identity(card, pool, bytes)?.dir;
    join(card, inst, dir, bytes);
    (card.flush() && invalidate(card, dir, true)).then_some(inst)
}

/// What a window that goes through page tables shows at `va`, if that is
/// video memory.
pub fn shown<C: Card>(card: &C, va: u64) -> Option<u64> {
    let window = card.rd(0x1704);
    let read = |at: u64| card.vrd(at) as u64 | (card.vrd(at + 4) as u64) << 32;
    if window & 0xb000_0000 != 0x8000_0000 {
        return None;
    }
    let dir = read(((window & 0x0fff_ffff) as u64) << 12 | 0x200) & 0xff_ffff_f000;
    let small = card.rd(0x10_0c80) & 1;
    let (reach, large) = (27 - small, 17 - small);
    let tables = read(dir + (va >> reach) * 8);
    let within = va & ((1 << reach) - 1);
    // The small pages' table is in the high half, the large ones' in the low.
    for (table, shift) in [(tables >> 32, 12), (tables & 0xffff_ffff, large)] {
        let entry = if table & 3 == 1 { read((table >> 4 << 12) + (within >> shift) * 8) } else { 0 };
        if entry & 1 != 0 {
            return (entry >> 33 & 3 == 0).then_some(((entry & 0xffff_fff0) << 8) + (within & ((1 << shift) - 1)));
        }
    }
    None
}

pub fn open_window<C: Card>(card: &C, inst: u64, maxwell: bool) -> bool {
    card.wr(0x1704, 0x8000_0000 | (inst >> 12) as u32);
    if maxwell {
        card.wait(0x1710, 3, 0, 2000)
    } else {
        card.flush() && card.flush()
    }
}
