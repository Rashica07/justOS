//! A Kepler or first Maxwell card on paper: the registers and the memory
//! that the graphics engine's code uses, with the page tables, channels and
//! context processors followed the way the card would.

use crate::grctx;
use crate::mem::{Card, Pool, Ranges, PAGE};
use crate::regs::Regs;
use core::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::vec::Vec;

pub struct Fake {
    pub regs: RefCell<BTreeMap<u32, u32>>,
    pub ram: RefCell<BTreeMap<u64, u32>>,
    /// Every write to a register, in order.
    pub log: RefCell<Vec<(u32, u32)>>,
    pub now: Cell<u64>,
    /// The processors' data memories (hub, cluster).
    pub falcon: RefCell<[BTreeMap<u32, u32>; 2]>,
    pub code: RefCell<[Vec<u32>; 2]>,
    /// Channels on the runlist.
    pub list: RefCell<Vec<u32>>,
    /// Buffers of commands the card has taken: channel, address, bytes.
    pub ran: RefCell<Vec<(u32, u64, u32)>>,
    /// The engine never becomes idle, or never answers.
    pub stuck: Cell<bool>,
    /// The runlist hangs.
    pub deaf: Cell<bool>,
    pub context: Cell<u32>,
}

/// Where the engine reads the size of a context from.
const SIZE: u32 = 0x3_1234;

impl Fake {
    pub fn new(maxwell: bool) -> Fake {
        let fake = Fake {
            regs: Default::default(),
            ram: Default::default(),
            log: Default::default(),
            now: Cell::new(0),
            falcon: Default::default(),
            code: Default::default(),
            list: Default::default(),
            ran: Default::default(),
            stuck: Cell::new(false),
            deaf: Cell::new(false),
            context: Cell::new(SIZE & !3),
        };
        let set = |at, v| {
            fake.regs.borrow_mut().insert(at, v);
        };
        // Three clusters with 2, 1 and 2 units, four pixel units.
        set(0x40_9604, 0x0004_0003);
        for (i, n, a, b) in [(0u32, 2, 1, 2), (1, 1, 1, 0), (2, 2, 3, 0)] {
            set(0x50_2608 + i * 0x8000, n);
            set(0x50_0c30 + i * 0x8000, a);
            set(0x50_0c34 + i * 0x8000, if maxwell { b } else { 0 });
        }
        set(0x2_2438, 4);
        set(0x2_2554, 0b0010);
        set(0x2_1c14, 0b1000);
        set(0x200, 0x1100);
        set(0x10_0800, 3);
        set(0x12_0074, 2);
        // The table of units: graphics, then a copy engine.
        for (i, v) in [
            0x8000_0000 | 3,
            0x8000_0000 | 12 << 9 | 1 << 3 | 0x3c | 2,
            1,
            0x8000_0000 | 1 << 2 | 3,
            0x8000_0000 | 6 << 9 | 1 << 26 | 1 << 21 | 0x34 | 2,
            0x15 << 3 | 4 | 1,
            0x8000_0000 | 3 << 2 | 3,
            7 << 9 | 0x34 | 2,
        ]
        .into_iter()
        .enumerate()
        {
            set(0x2_2700 + i as u32 * 4, v);
        }
        fake
    }

    pub fn pool(&self) -> Pool {
        let mut ranges = Ranges::default();
        ranges.free(0x100, 0x1_0000);
        Pool { ranges, visible: 0x0800_0000 }
    }

    pub fn reg(&self, at: u32) -> u32 {
        self.regs.borrow().get(&at).copied().unwrap_or(0)
    }
    pub fn set(&self, at: u32, v: u32) {
        self.regs.borrow_mut().insert(at, v);
    }

    /// The address in memory of `va`, as the card finds it.
    pub fn walk(&self, inst: u64, va: u64) -> Option<u64> {
        let dir = self.vrd(inst + 0x200) as u64 | (self.vrd(inst + 0x204) as u64) << 32;
        let end = self.vrd(inst + 0x208) as u64 | (self.vrd(inst + 0x20c) as u64) << 32;
        if va > end {
            return None;
        }
        // 128 MiB in a table; the small pages' one is in the high word.
        // Video memory in large pages is in the low one.
        let large = self.vrd(dir + (va >> 27) * 8);
        if large & 1 != 0 {
            let low = self.vrd((((large & !0xf) as u64) << 8) + (va >> 17 & 0x3ff) * 8);
            return (low & 1 != 0).then(|| ((low >> 4) as u64) << 12 | va & 0x1_ffff);
        }
        let table = self.vrd(dir + (va >> 27) * 8 + 4);
        if table & 1 == 0 {
            return None;
        }
        let at = ((table >> 4 & 0x0fff_ffff) as u64) << 12;
        let low = self.vrd(at + (va >> 12 & 0x7fff) * 8);
        (low & 1 != 0).then(|| ((low >> 4) as u64) << 12 | va & (PAGE - 1))
    }

    fn doorbell(&self, id: u32) {
        let bound = self.reg(0x80_0000 + id * 8);
        let on = self.reg(0x80_0004 + id * 8) & 0x400 != 0;
        if bound >> 31 == 0 || !on || !self.list.borrow().contains(&id) || self.stuck.get() {
            return;
        }
        let inst = ((bound & 0x0fff_ffff) as u64) << 12;
        let user = self.vrd(inst + 8) as u64;
        let ring = self.vrd(inst + 0x48) as u64 | ((self.vrd(inst + 0x4c) & 0xff) as u64) << 32;
        let size = 1 << (self.vrd(inst + 0x4c) >> 16);
        let (mut get, put) = (self.vrd(user + 0x88), self.vrd(user + 0x8c));
        while get != put {
            let entry = self.walk(inst, ring + get as u64 * 8).expect("ring not mapped");
            let (low, high) = (self.vrd(entry), self.vrd(entry + 4));
            let (va, bytes) = (low as u64 | ((high & 0xff) as u64) << 32, high >> 8 & 0x7f_ffff);
            self.ran.borrow_mut().push((id, va, bytes));
            let word = |i: u64| self.vrd(self.walk(inst, va + i * 4).expect("commands not mapped"));
            if bytes == 60 {
                assert!([0xa0b5, 0xb0b5].contains(&word(1)));
                assert_eq!([word(0), word(2), word(9), word(13)], [0x2001_8000, 0x2006_8102, 0x2003_81c0, 0x2001_80c0]);
                assert_eq!([5, 6, 7, 10, 12, 14].map(word), [0x1000, 0x1000, 0x400, 0, 0x3_0004, 0x786]);
                let to = (word(3) as u64) << 32 | word(4) as u64;
                for at in (to..to + word(8) as u64 * PAGE).step_by(4) {
                    let at = self.walk(inst, at).expect("cleared memory not mapped");
                    self.ram.borrow_mut().remove(&at);
                }
            } else if (grctx::PRIVATE..grctx::PRIVATE_END).contains(&va) {
                let words: Vec<u32> = (0..5).map(word).collect();
                assert_eq!((words[0], words[4], bytes), (0x2004_0004, 2, 20));
                let to = (words[1] as u64) << 32 | words[2] as u64;
                assert_eq!(to % 16, 0);
                self.vwr(self.walk(inst, to).expect("fence page not mapped"), words[3]);
            }
            get = (get + 1) % size;
        }
        self.vwr(user + 0x88, get);
    }
}

impl Regs for Fake {
    fn rd(&self, at: u32) -> u32 {
        self.now.set(self.now.get() + 1);
        match at {
            0x40_060c if self.stuck.get() => 1,
            0x40_9804 => self.context.get(),
            0x10_0c80 => self.reg(at) | 0x0001_8000,
            0x204 => self.reg(at) & 7,
            0x40_91c4 | 0x41_a1c4 => {
                let i = (at >= 0x41_0000) as usize;
                let from = self.reg(at - 4);
                self.set(at - 4, from + (from >> 25 & 1) * 4);
                let from = from & 0xffff;
                self.falcon.borrow()[i].get(&from).copied().unwrap_or(0)
            }
            _ => self.reg(at),
        }
    }

    fn wr(&self, at: u32, v: u32) {
        self.log.borrow_mut().push((at, v));
        match at {
            // Status registers clear the bits written.
            0x2100 | 0x259c | 0x25a0 | 0x2a00 | 0x40_0100 | 0x40_0108 | 0x40_0118 | 0x40_9c20 => self.set(at, self.reg(at) & !v),
            0x40_91c4 | 0x41_a1c4 => {
                let i = (at >= 0x41_0000) as usize;
                let to = self.reg(at - 4);
                self.falcon.borrow_mut()[i].insert(to & 0xffff, v);
                self.set(at - 4, to + 4);
            }
            0x40_9184 | 0x41_a184 => self.code.borrow_mut()[(at >= 0x41_0000) as usize].push(v),
            _ if matches!(at & !0xe000, 0x4_0108 | 0x4_0148) => self.set(at, self.reg(at) & !v),
            0x2_0520..=0x2_0530 => self.set(at, v & !(1 << 31)),
            0x40_4170 => self.set(at, v & !0x10),
            0x40_9100 | 0x40_9504 if !self.stuck.get() => self.set(0x40_9800, 0x8000_0000),
            0x40_9840 => self.set(0x40_9800, 0),
            // The context goes to memory: every word its number.
            0x40_9000 if !self.stuck.get() => {
                let inst = ((self.reg(0x40_9500) & 0x0fff_ffff) as u64) << 12;
                let va = (self.vrd(inst + 0x210) & !0xf) as u64 | (self.vrd(inst + 0x214) as u64) << 32;
                for i in 0..self.context.get() as u64 / 4 {
                    self.vwr(self.walk(inst, va + i * 4).expect("context not mapped"), i as u32 + 100);
                }
            }
            0x2274 => {
                self.set(at, v);
                let list = ((self.reg(0x2270) & 0x0fff_ffff) as u64) << 12;
                let ids = (0..(v & 0xfffff) as u64).map(|i| self.vrd(list + i * 8)).collect();
                *self.list.borrow_mut() = ids;
                self.set(0x2284 + (v >> 20) * 8, if self.deaf.get() { 0x10_0000 } else { 0 });
            }
            0x10_0cbc => self.set(at, 0),
            _ => self.set(at, v),
        }
    }

    fn rd8(&self, _: u32) -> u8 {
        0
    }
    fn wr8(&self, _: u32, _: u8) {}
    fn delay_us(&self, us: u32) {
        self.now.set(self.now.get() + us.div_ceil(1000) as u64);
    }
    fn now_ms(&self) -> u64 {
        self.now.get()
    }
}

impl Card for Fake {
    fn vrd(&self, at: u64) -> u32 {
        self.ram.borrow().get(&at).copied().unwrap_or(0)
    }
    fn vwr(&self, at: u64, v: u32) {
        assert_eq!(at % 4, 0);
        self.ram.borrow_mut().insert(at, v);
        let users = (self.reg(0x2254) as u64 & 0x0fff_ffff) << 12;
        if users != 0 && (users..users + 0x1_0000).contains(&at) && at & 0x1ff == 0x8c {
            self.doorbell(((at - users) / 0x200) as u32);
        }
    }
}

mod tests {
    use super::*;
    use crate::fifo::{self, Event, Fifo};
    use crate::gr::{self, Gr};
    use crate::grctx::{self, Shared, PRIVATE};
    use crate::regs::Chip;
    use crate::vmm::{self, Space};

    struct Ready {
        fake: Fake,
        pool: Pool,
        gr: Gr,
        shared: Shared,
        image: Vec<u32>,
    }

    /// A card with its engine started and the first context saved.
    fn ready(chip: u16) -> Ready {
        let fake = Fake::new(chip >= 0x110);
        let mut pool = fake.pool();
        let model = gr::model(Chip(chip)).unwrap();
        assert!(gr::power_up(&fake, Chip(chip), model));
        gr::memory_side(&fake, model);
        let mut gr = Gr::new(&fake, &mut pool, model).unwrap();
        gr.init(&fake, &alloc::vec![alloc::vec![1; 11]; 5], || ()).unwrap();
        let shared = Shared::new(&fake, &mut pool, &gr).unwrap();
        let before = pool.ranges.available();
        let mut space = Space::new(&fake, &mut pool).unwrap();
        assert!(shared.map(&fake, &mut pool, &mut space));
        let inst = pool.take(&fake, PAGE).unwrap();
        vmm::join(&fake, inst, space.dir, vmm::END);
        let image = grctx::golden(&fake, &mut pool, &gr, &mut space, inst).unwrap();
        space.free(&mut pool);
        pool.give(inst, PAGE);
        assert_eq!(pool.ranges.available(), before);
        Ready { fake, pool, gr, shared, image }
    }

    #[test]
    fn every_model_reaches_its_first_context() {
        for chip in [0xe4, 0xe6, 0xe7, 0xf0, 0xf1, 0x106, 0x108, 0x117, 0x118] {
            let Ready { fake, gr, image, .. } = ready(chip);
            assert_eq!((gr.gpcs, gr.total, gr.rops), (3, 5, 4), "{chip:x}");
            assert_eq!(image.len() as u32, (SIZE & !3) / 4);
            assert_eq!(image[..2], [100, 101]);
            // Both processors have whole pages of code, tagged in order.
            for code in fake.code.borrow().iter() {
                assert!(!code.is_empty() && code.len() % 64 == 0);
            }
            // Three of the four caches are there.
            assert_eq!(fake.reg(if chip >= 0x110 { 0x17_e27c } else { 0x17_e8d8 }), 3);
            assert_eq!(fake.reg(0x40_5b00), 5 << 8 | 3);
            assert_eq!(fake.reg(0x40_5870), 0x212);
            assert_eq!(fake.reg(0x40_6028), 0x212);
            // Interrupts of the power unit are back on.
            assert_eq!(fake.reg(0x260), 1);
        }
        assert!(gr::model(Chip(0x120)).is_none());
        assert!(gr::model(Chip(0xc0)).is_none());
    }

    #[test]
    fn power_is_cycled_only_where_needed() {
        // The first Keplers say it in a fuse; the first Maxwell never needs it.
        for (chip, fuse, cycled) in [(0xe4u16, 0, false), (0xe4, 1, true), (0xf0, 0, true), (0x117, 1, false)] {
            let fake = Fake::new(chip >= 0x110);
            fake.set(0x2_141c, fuse);
            assert!(gr::power_up(&fake, Chip(chip), gr::model(Chip(chip)).unwrap()));
            assert_eq!(fake.log.borrow().iter().any(|w| w.0 == 0x200), cycled, "{chip:x}");
        }
        // The two spare pages are not one.
        let fake = ready(0xe4).fake;
        assert!(fake.reg(0x41_88b4) != 0 && fake.reg(0x41_88b4) != fake.reg(0x41_88b8));
    }

    #[test]
    fn units_go_around_the_clusters() {
        let r = ready(0xe4);
        // The two clusters with two units are first in line.
        assert_eq!(r.gr.tiles, [0, 2, 1, 0, 2]);
        assert_eq!(r.gr.row, 1);
        assert_eq!(r.gr.units, [(0, 0), (1, 0), (2, 0), (0, 1), (2, 1)]);
        // Banks count up within each cluster.
        assert_eq!(r.fake.reg(0x41_8980), 0x11000);
        assert_eq!(r.fake.reg(gr::gpc(1, 0x914)), 1 << 8 | 1);
        assert_eq!(r.fake.reg(gr::gpc(1, 0x918)), 0x80_0000 / 5 + 1);
        assert_eq!(r.fake.reg(gr::tpc(2, 1, 0x698)), 4);
        // 5 units: 20 fits in five bits, shifted by two.
        assert_eq!(r.fake.reg(0x41_bfd0), 5 << 8 | 1 | 20 << 16 | 2 << 21 | 12 << 24);
        assert_eq!(r.fake.reg(0x41_bfe4), 4 | 8 << 5 | 16 << 10 | 12 << 15 | 4 << 20 | 8 << 25);
        assert_eq!(r.fake.reg(0x41_bf00), 2 << 5 | 1 << 10 | 2 << 20 | 7 << 25);
        assert_eq!(r.fake.reg(0x41_bf00 + 20), 7 | 7 << 5);
    }

    #[test]
    fn vertices_and_pixels_share_the_units() {
        let r = ready(0xe4);
        // Cluster 1 has one unit, cluster 0 (mask 1) one, cluster 2 two.
        let all = 1 | 1 << 8 | 3 << 16;
        for i in 0..32 {
            let (a, b) = (r.fake.reg(0x40_6800 + i * 0x20), r.fake.reg(0x40_6c00 + i * 0x20));
            assert_eq!((a | b, a & b), (all, 0), "{i}");
        }
        // At first almost all are for one side, at the end for the other.
        assert_eq!(r.fake.reg(0x40_6800), 1);
        assert_eq!(r.fake.reg(0x40_6c00 + 31 * 0x20) & 1, 1);
    }

    #[test]
    fn a_context_is_listed_in_runs() {
        let r = ready(0xe4);
        let falcon = r.fake.falcon.borrow();
        let u = &crate::ucode::GK104;
        // The first word of the data tells where the list is.
        let from = u.hub_data[0].max(u.hub_data[1]);
        let listed: u32 = (from..).step_by(4).map_while(|at| falcon[0].get(&at)).map(|w| (w >> 26) + 1).sum();
        let wanted: u32 = crate::grtab::GK104.hub.iter().flat_map(|p| p.0).map(|&(_, count, ..)| count as u32).sum();
        assert_eq!(listed, wanted, "{listed} {wanted}");
        assert_eq!(falcon[0][&from] & 0x3ff_ffff, crate::grtab::GK104.hub[0].0[0].0);
        // The end is told in the word after.
        let end = falcon[0][&4];
        assert!(end > from && falcon[0].contains_key(&(end - 4)) && !falcon[0].contains_key(&end));
        // The clusters' processor has a list for each kind of unit.
        let g = &crate::grtab::GK104;
        let count = |p: crate::grtab::Pack| -> u32 { p.iter().flat_map(|p| p.0).map(|&(_, count, ..)| count as u32).sum() };
        for (slot, base, wanted) in
            [(0, 0x41_8000, count(g.gpc_0) + count(g.gpc_1)), (4, 0x41_9800, count(g.tpc)), (8, 0x41_be00, count(g.ppc))]
        {
            let (from, end) = (falcon[1][&slot], falcon[1][&(slot + 4)]);
            let words: Vec<u32> = (from..end).step_by(4).map(|at| falcon[1][&at]).collect();
            assert_eq!(words.iter().map(|w| (w >> 26) + 1).sum::<u32>(), wanted, "{base:x}");
        }
        assert_eq!(falcon[1][&falcon[1][&4]] & 0x3ff_ffff, g.tpc[0].0[0].0 - 0x41_9800);
    }

    #[test]
    fn channels_run_and_signal() {
        for (chip, maxwell, runlist) in [(0xe4, false, 0), (0x108, false, 1), (0x117, true, 0)] {
            let Ready { fake, mut pool, gr, shared, image } = ready(chip);
            let units = fifo::units(&fake);
            assert_eq!(units.len(), 3);
            assert_eq!((units[0].kind, units[0].runlist, units[0].reset), (0, Some(0), Some(12)));
            assert_eq!((units[1].kind, units[1].engine, units[1].runlist), (1, Some(1), Some(1)));
            assert_eq!(units[1].fault, Some(0x15));
            let mut fifo = Fifo::new(&fake, &mut pool, runlist, maxwell, chip >= 0x100).unwrap();
            let mut space = Space::new(&fake, &mut pool).unwrap();
            assert!(shared.map(&fake, &mut pool, &mut space));
            let size = (gr.size as u64).next_multiple_of(PAGE);
            for id in [3u32, 7] {
                let va = PRIVATE + id as u64 * 0x100_0000;
                let block = pool.take(&fake, fifo::BLOCK_BYTES).unwrap();
                let context = pool.take(&fake, size).unwrap();
                assert!(space.map(&fake, &mut pool, va, block, fifo::BLOCK_BYTES, true));
                assert!(space.map(&fake, &mut pool, va + 0x10_0000, context, size, true));
                vmm::join(&fake, block, space.dir, vmm::END);
                grctx::context(&fake, block, va + 0x10_0000);
                let list_va = va + fifo::PATCH_AT;
                grctx::fill(&fake, &gr, &image, context, block + fifo::PATCH_AT, list_va);
                let pairs = fake.vrd(context);
                assert!(pairs > 10 && (pairs as u64) < PAGE / 8);
                assert_eq!(fake.vrd(context + 4), (list_va >> 8) as u32);
                assert_eq!(fake.vrd(context + 8), 102);
                assert_eq!(fake.vrd(block + fifo::PATCH_AT + (pairs as u64 - 1) * 8 + 8), 0);
                assert!(space.commit(&fake));
                assert!(fifo.add(&fake, id, block, va));
                // Around the ring more than once.
                let mut ring = fifo.ring(id, block, va);
                for seq in 1..1500u32 {
                    assert!(ring.room(&fake, 4));
                    let pushes = [(0x40_0000_1000, 0x100), (0x7f_ffff_f000, 0x7f_fffc), (0x1000, 4)];
                    assert_eq!(ring.submit(&fake, &pushes), seq);
                    assert_eq!(ring.done(&fake), seq);
                }
                let ran = fake.ran.take();
                assert_eq!(ran.len(), 1499 * 4);
                assert_eq!(ran[0], (id, 0x40_0000_1000, 0x100));
                assert_eq!(ran[5], (id, 0x7f_ffff_f000, 0x7f_fffc));
            }
            assert_eq!(*fake.list.borrow(), [3, 7]);
            // The first Maxwell finds the channel by its instance block too.
            let list = (fake.reg(0x2270) as u64) << 12;
            let block = fake.reg(0x80_0038) & 0x0fff_ffff;
            assert_eq!(fake.vrd(list + 12), if maxwell { block } else { 0 });
            assert_eq!(fake.reg(0x2274), runlist << 20 | 2);
            assert_eq!(fake.reg(0x80_003c) >> 16 & 0xf, runlist);
            fake.log.take();
            assert!(fifo.remove(&fake, 3));
            // Told to stop, off the list, then taken off the engine.
            let log = fake.log.take();
            let at = |what: &dyn Fn(&(u32, u32)) -> bool| log.iter().position(what).unwrap();
            let stop = at(&|w| w.0 == 0x80_001c && w.1 & 0x800 != 0);
            assert!(stop < at(&|w| w.0 == 0x2274) && at(&|w| w.0 == 0x2274) < at(&|w| *w == (0x2634, 3)));
            assert_eq!(*fake.list.borrow(), [7]);
            assert_eq!(fake.reg(0x80_0018), 0);
        }
    }

    #[test]
    fn a_full_ring_is_seen() {
        let fake = Fake::new(false);
        let mut pool = fake.pool();
        let fifo = Fifo::new(&fake, &mut pool, 0, false, false).unwrap();
        let block = pool.take(&fake, fifo::BLOCK_BYTES).unwrap();
        let mut ring = fifo.ring(5, block, PRIVATE);
        assert!(ring.room(&fake, fifo::RING - 2));
        assert!(!ring.room(&fake, fifo::RING - 1));
        // The card has read past where the commands end: all but 5 are free.
        fake.vwr(fifo.user(5) + 0x88, 6);
        assert!(ring.room(&fake, 4) && !ring.room(&fake, 5));
        // As many jobs as there are fences on their way.
        ring.seq = fifo::SLOTS - 1;
        assert!(ring.room(&fake, 1));
        ring.seq += 1;
        assert!(!ring.room(&fake, 1));
        fake.vwr(block + fifo::FENCE_AT, 1);
        assert!(ring.room(&fake, 1));
    }

    #[test]
    fn a_dead_engine_is_told() {
        let fake = Fake::new(false);
        let mut pool = fake.pool();
        let model = gr::model(Chip(0xe4)).unwrap();
        let mut gr = Gr::new(&fake, &mut pool, model).unwrap();
        fake.stuck.set(true);
        assert!(gr.init(&fake, &[], || ()).is_err());
        fake.stuck.set(false);
        fake.context.set(0);
        assert!(gr.init(&fake, &[], || ()).is_err());
        // Registers of an engine without power.
        fake.set(0x40_9604, 0xbadf_1000);
        assert!(Gr::new(&fake, &mut pool, model).is_none());
        fake.deaf.set(true);
        let mut fifo = Fifo::new(&fake, &mut pool, 0, false, false).unwrap();
        let block = pool.take(&fake, fifo::BLOCK_BYTES).unwrap();
        assert!(!fifo.add(&fake, 0, block, PRIVATE));
    }

    #[test]
    fn what_the_card_reports_is_answered() {
        let Ready { fake, mut pool, gr, .. } = ready(0x117);
        let fifo = Fifo::new(&fake, &mut pool, 0, true, true).unwrap();
        let mut events = Vec::new();
        fifo.events(&fake, &mut events);
        assert!(events.is_empty());
        fake.set(0x2100, 1 << 8 | 1 << 28 | 1 << 29);
        fake.set(0x254c, 10);
        fake.set(0x259c, 1);
        for (i, v) in [0x123, 0x5000, 0x40, 0x182].into_iter().enumerate() {
            fake.set(0x2800 + i as u32 * 4, v);
        }
        fake.set(0x25a0, 2);
        fake.set(0x4_2108, 0x0080_0000);
        fifo.events(&fake, &mut events);
        assert_eq!(events.len(), 3);
        let Event::Fatal(text) = &events[1] else { panic!() };
        assert!(text.contains("no page") && text.contains("writing 0x4000005000") && text.contains("0x123000"));
        assert!(matches!(&events[0], Event::Fatal(_)));
        assert!(matches!(&events[2], Event::Note(_)));
        // The faults' own bits follow the units'.
        assert_eq!([0x2100, 0x259c, 0x25a0].map(|at| fake.reg(at)), [3 << 28, 0, 0]);
        assert_eq!(fake.reg(0x4_2108), 0);

        // A program asks to go on after its shaders' errors.
        let mut lines = Vec::new();
        fake.set(0x40_0100, 0x10);
        fake.set(0x40_0704, 1 << 16 | 0x1528);
        fake.set(0x40_0708, 1);
        fake.set(0x40_4204, 0xb0c0);
        gr.events(&fake, &mut lines);
        assert!(lines.is_empty());
        assert_eq!((fake.reg(0x41_9e44), fake.reg(0x40_0100)), (u32::MAX, 0));
        // Another method, and a trap in the second unit of cluster 2.
        fake.set(0x40_0100, 0x20_0010);
        fake.set(0x40_0704, 1 << 16 | 0x100);
        fake.set(0x40_0108, 0x0100_0000);
        fake.set(0x40_0118, 4);
        fake.set(gr::gpc(2, 0x2c90), 0x2_0000);
        fake.set(gr::tpc(2, 1, 0x508), 2);
        fake.set(gr::tpc(2, 1, 0x648), 0x55);
        gr.events(&fake, &mut lines);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines[3].contains("warp 0x55"));
        assert_eq!([0x40_0100, 0x40_0108, 0x40_0118].map(|at| fake.reg(at)), [0; 3]);
        assert_eq!(fake.reg(0x40_0500), 0x0001_0001);
    }

    #[test]
    fn programs_see_only_their_memory() {
        let fake = Fake::new(false);
        let mut pool = fake.pool();
        let start = pool.ranges.available();
        let mut space = Space::new(&fake, &mut pool).unwrap();
        let inst = pool.take(&fake, PAGE).unwrap();
        vmm::join(&fake, inst, space.dir, vmm::END);
        // Across two tables, 128 MiB each.
        let va = (1u64 << 38) + (1 << 27) - PAGE;
        assert!(space.map(&fake, &mut pool, va, 0x70_0000, 2 * PAGE, false));
        assert!(space.commit(&fake));
        assert_eq!(fake.walk(inst, va + 8), Some(0x70_0008));
        assert_eq!(fake.walk(inst, va + PAGE), Some(0x70_1000));
        assert_eq!(fake.walk(inst, va + 2 * PAGE), None);
        assert_eq!(fake.walk(inst, 0), None);
        space.clear(&fake, va / PAGE, 1);
        assert_eq!(fake.walk(inst, va), None);
        assert_eq!(fake.walk(inst, va + PAGE), Some(0x70_1000));
        // The last page there is, and the first there is not.
        assert!(space.reserve(&fake, &mut pool, vmm::END / PAGE - 1, 1));
        assert!(!space.reserve(&fake, &mut pool, vmm::END / PAGE, 1));
        space.free(&mut pool);
        pool.give(inst, PAGE);
        assert_eq!(pool.ranges.available(), start);
        // No memory left: said, not half done.
        pool.ranges = Ranges::default();
        assert!(Space::new(&fake, &mut pool).is_none());
    }

    #[test]
    fn page_entries() {
        use vmm::{entry, Place};
        assert_eq!(entry(Place::Video, 0x12_3456_7000, 0xfe, false), 0xfe0_1234_5671);
        assert_eq!(entry(Place::Video, 0x1000, 0, true), 0x13);
        let system = entry(Place::System, 0x1000, 0, false);
        assert_eq!((system & 0xff, system >> 32), (0x11, 5));
        assert_eq!(vmm::kind(0), Some(0));
        assert_eq!(vmm::kind(0xfe), Some(0xfe));
        assert_eq!(vmm::kind(0x100), None);
        assert_eq!(vmm::kind(0xff), None);
    }

    #[test]
    fn the_window_shows_memory_as_it_is() {
        let fake = Fake::new(false);
        let mut pool = fake.pool();
        let bytes = (1 << 28) + (1 << 17);
        let inst = vmm::window(&fake, &mut pool, bytes).unwrap();
        let dir = fake.vrd(inst + 0x200) as u64;
        assert_eq!(fake.vrd(inst + 0x208) as u64 + 1, bytes);
        for at in [0u64, 1 << 17, (1 << 28) - (1 << 17), 1 << 28] {
            let table = (fake.vrd(dir + (at >> 27) * 8) as u64 & !0xf) << 8;
            assert_eq!(fake.vrd(table + (at >> 17 & 0x3ff) * 8), (at >> 8) as u32 | 1);
        }
        assert!(vmm::open_window(&fake, inst, true));
        assert_eq!(fake.reg(0x1704), 0x8000_0000 | (inst >> 12) as u32);
        assert_eq!(fake.reg(0x10_0cb8) as u64, dir >> 8);

        // Read back, with small pages too, as a firmware could have it.
        for at in [0, (1 << 28) + 0x1_2344] {
            assert_eq!(vmm::shown(&fake, at), Some(at));
        }
        assert_eq!(vmm::shown(&fake, (1 << 28) + (1 << 17)), None);
        let mut space = vmm::Space::new(&fake, &mut pool).unwrap();
        assert!(space.map(&fake, &mut pool, 0x40_3000, 0x123_4000, PAGE, false));
        fake.set(0x1704, 0);
        assert_eq!(vmm::shown(&fake, 0x40_3010), None);
        vmm::join(&fake, inst, space.dir, vmm::END);
        fake.set(0x1704, 0x8000_0000 | (inst >> 12) as u32);
        assert_eq!(vmm::shown(&fake, 0x40_3010), Some(0x123_4010));
        assert_eq!(vmm::shown(&fake, 0x40_4000), None);
    }

    use crate::work::{self, Clear, Core, Done, Target, HANG_MS};
    use std::rc::Rc;
    use std::string::String;

    type Answers = Rc<RefCell<Vec<(u32, bool)>>>;
    struct Tell(Answers, u32);
    impl Done for Tell {
        fn done(self, ok: bool) {
            self.0.borrow_mut().push((self.1, ok));
        }
    }

    fn started(fake: &Fake, chip: u16) -> Result<(Core<'_, Fake, Tell>, Clear), String> {
        let model = gr::model(Chip(chip)).unwrap();
        work::start(fake, Chip(chip), model, fake.pool(), 1 << 32, &[], || ())
    }

    #[test]
    fn jobs_run_on_every_model() {
        for chip in [0xe4, 0xe7, 0xf0, 0x108, 0x117] {
            let fake = Fake::new(chip >= 0x110);
            let (mut core, mut clear) = started(&fake, chip).unwrap();
            assert_eq!(core.units(), work::Units { gpcs: 3, tpcs: 5, rops: 4 });
            // Graphics, channels and the copy engine beside them were reset.
            assert!(fake.log.borrow().iter().any(|w| *w == (0x200, 0)));
            assert_eq!(fake.reg(0x200) & 0x11c0, 0x1180);

            // Memory far beyond the window is emptied.
            let at = (1u64 << 32) - 2 * PAGE;
            for i in [0, PAGE - 4, PAGE, 2 * PAGE - 4] {
                fake.vwr(at + i, 7);
            }
            fake.vwr(at - 4, 7);
            assert!(clear.clear(&fake, at, 2 * PAGE));
            assert_eq!([at - 4, at, at + PAGE - 4, at + PAGE, at + 2 * PAGE - 4].map(|a| fake.vrd(a)), [7, 0, 0, 0, 0]);
            fake.ran.take();

            let said = Answers::default();
            assert!(core.open(0, 1) && core.open(5, 1) && core.open(6, 2));
            assert!(!core.open(0, 1) && !core.open(work::PROGRAMS, 1));
            assert_eq!(*fake.list.borrow(), [127, 0, 5, 6]);
            assert!(core.map(1, 0x10_0000, 2, &Target::Video(0x8000_0000), 0xfe));
            assert!(core.map(2, 0x10_0000, 2, &Target::System(&[0x5000, 0x9000]), 0));
            let inst = |id: u32| ((fake.reg(0x80_0000 + id * 8) & 0x0fff_ffff) as u64) << 12;
            assert_eq!(fake.walk(inst(0), 0x10_1004), Some(0x8000_1004));
            assert_eq!(fake.walk(inst(5), 0x10_1004), Some(0x8000_1004));
            assert_eq!(fake.walk(inst(6), 0x10_1004), Some(0x9004));
            core.run(0, &[(0x10_0000, 64), (0x10_1000, 8)], Tell(said.clone(), 1));
            core.run(6, &[(0x10_0000, 4)], Tell(said.clone(), 2));
            core.run(0, &[], Tell(said.clone(), 3));
            core.run(9, &[(0x10_0000, 4)], Tell(said.clone(), 4));
            assert!(core.busy());
            core.poll();
            assert!(!core.busy());
            assert_eq!(*said.borrow(), [(4, false), (1, true), (3, true), (2, true)]);
            let ran: Vec<_> = fake.ran.take().into_iter().filter(|r| r.1 < PRIVATE).collect();
            assert_eq!(ran, [(0, 0x10_0000, 64), (0, 0x10_1000, 8), (6, 0x10_0000, 4)]);

            // Taken away, then the whole space.
            assert!(core.map(1, 0x10_1000, 1, &Target::Nothing, 0));
            assert_eq!(fake.walk(inst(0), 0x10_1004), None);
            assert_eq!(fake.walk(inst(0), 0x10_0004), Some(0x8000_0004));
            core.close(5);
            assert_eq!(*fake.list.borrow(), [127, 0, 6]);
            core.destroy(1);
            core.destroy(2);
            assert_eq!(*fake.list.borrow(), [127]);
            assert_eq!(core.notes, [""; 0]);
        }
    }

    #[test]
    fn a_trial() {
        let model = gr::model(Chip(0x117)).unwrap();
        let words = work::trial(model, (0x12_3456_7000, 5), (0x1_0000_2000, 6));
        assert_eq!(words[..7], [0x2001_0000, 0xb097, 0x2004_06c0, 0x12, 0x3456_7000, 5, 0x1000_f010]);
        assert_eq!(words[7..13], [0x2001_8000, 0xb0b5, 0x2006_8102, 1, 0x2000, 0x1000]);
        assert_eq!((words[15], words[17]), (1, 6));
    }

    #[test]
    fn what_programs_may_map() {
        let fake = Fake::new(false);
        let (mut core, _clear) = started(&fake, 0xe4).unwrap();
        let mut try_at = |va, count, kind| core.map(1, va, count, &Target::Video(0), kind);
        assert!(try_at(0, 1, 0) && try_at(PRIVATE - PAGE, 1, 0));
        assert!(!try_at(0, 0, 0) && !try_at(1, 1, 0) && !try_at(PRIVATE, 1, 0) && !try_at(PRIVATE - PAGE, 2, 0));
        assert!(!try_at(grctx::PRIVATE_END - PAGE, 1, 0) && !try_at(vmm::END, 1, 0) && !try_at(0, u64::MAX, 0));
        assert!(!try_at(u64::MAX & !0xfff, 1, 0) && !try_at(0, 1, 0xff));
        assert!(!core.map(1, 0, 2, &Target::System(&[0]), 0));
    }

    #[test]
    fn a_hang_gives_up_every_job() {
        for how in 0..3 {
            let fake = Fake::new(false);
            let (mut core, mut clear) = started(&fake, 0xe4).unwrap();
            let said = Answers::default();
            assert!(core.open(0, 1) && core.open(1, 2));
            fake.stuck.set(true);
            core.run(0, &[(0x1000, 4)], Tell(said.clone(), 1));
            core.run(1, &[(0x1000, 4)], Tell(said.clone(), 2));
            core.poll();
            assert!(!core.lost() && said.borrow().is_empty());
            match how {
                // Taking memory away waits for the jobs, not forever.
                0 => assert!(!core.map(1, 0, 1, &Target::Nothing, 0) || core.lost()),
                1 => fake.set(0x2100, 1 << 8),
                _ => fake.now.set(fake.now.get() + HANG_MS + 1),
            }
            fake.set(0x254c, 10);
            core.poll();
            assert!(core.lost());
            assert_eq!(*said.borrow(), [(1, false), (2, false)]);
            assert_eq!((fake.reg(0x200) & 0x1100, fake.reg(0x2630) & 1), (0, 1));
            assert_eq!(core.notes.len(), 1);
            core.run(0, &[], Tell(said.clone(), 3));
            assert_eq!(said.borrow().last(), Some(&(3, false)));
            assert!(!core.open(2, 1) && !core.map(1, 0, 1, &Target::Video(0), 0));
            assert!(!clear.clear(&fake, 0x1000_0000, PAGE));
            core.destroy(1);
            core.destroy(2);
        }
    }

    #[test]
    fn a_full_channel_waits_for_the_card() {
        let fake = Fake::new(false);
        let (mut core, _clear) = started(&fake, 0xe4).unwrap();
        let said = Answers::default();
        assert!(core.open(0, 1));
        let pushes = vec![(0x1000, 4); 1024];
        for i in 0..20 {
            core.run(0, &pushes, Tell(said.clone(), i));
        }
        for i in 20..400 {
            core.run(0, &[], Tell(said.clone(), i));
        }
        core.poll();
        assert_eq!(*said.borrow(), (0..400).map(|i| (i, true)).collect::<Vec<_>>());
        // More than a ring could ever hold.
        core.run(0, &vec![(0x1000, 4); 4096], Tell(said.clone(), 400));
        assert_eq!(said.borrow().last(), Some(&(400, false)));
    }

    #[test]
    fn closed_channels_give_their_memory_back() {
        let fake = Fake::new(false);
        let (mut core, _clear) = started(&fake, 0xe4).unwrap();
        let free = core.pool.ranges.available();
        for i in 0..3 {
            assert!(core.open(3, i) && core.open(4, i) && core.map(i, 0x1000, 1, &Target::Video(0), 0));
            assert!(core.pool.ranges.available() < free);
            if i == 1 {
                core.close(4);
            }
            core.destroy(i);
            assert_eq!(core.pool.ranges.available(), free);
        }
        assert_eq!(core.notes, [""; 0]);
    }
}
