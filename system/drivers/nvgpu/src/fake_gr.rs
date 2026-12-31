//! A Kepler or Maxwell card on paper: the registers and the memory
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
    /// The card only takes NVIDIA's signed programs.
    pub signed: Cell<bool>,
    /// The part of memory the checking program closed.
    pub closed: Cell<Option<(u64, u64)>>,
    /// Data given to the power management processor.
    pub given: RefCell<Vec<u32>>,
    /// The checking program closes another part than it was told.
    pub astray: Cell<bool>,
    /// Signed programs that ran.
    pub checks: Cell<u32>,
    /// A processor of its own loads the others.
    pub split: Cell<bool>,
    /// The video BIOS closed memory for protected films.
    pub films: Cell<bool>,
    /// Memories of the processors for signed programs, by port.
    pub small: RefCell<BTreeMap<(u32, u32), u32>>,
    /// Where the loading processor has its queues.
    pub queues: Cell<u32>,
    /// What the loading processor holds: nothing, its program, or the
    /// program running.
    pub second: Cell<u32>,
    /// Commands it took, and the result it gives.
    pub orders: RefCell<Vec<(u8, u32)>>,
    pub refuse: Cell<u32>,
}

const SEC2: u32 = 0x8_7000;
const VIDEO: u32 = 0x8_4000;
const POWER: u32 = 0x10_a000;
/// Sizes of its queues: three commands and an answer fit.
const ORDERS: u32 = 64;
const ANSWERS: u32 = 72;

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
            signed: Cell::new(false),
            closed: Cell::new(None),
            given: Default::default(),
            astray: Cell::new(false),
            checks: Cell::new(0),
            split: Cell::new(false),
            films: Cell::new(false),
            small: Default::default(),
            queues: Cell::new(0x100_0000),
            second: Cell::new(0),
            orders: Default::default(),
            refuse: Cell::new(0),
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

    /// A second Maxwell with the same units.
    pub fn signed() -> Fake {
        let fake = Fake::new(true);
        fake.signed.set(true);
        fake.set(0x12_006c, 4);
        fake.set(0x10_0804, 0x1234);
        fake.set(0x2004, 3);
        fake.set(0x10_a108, 0xc0);
        fake.set(0x10_0ccc, 0);
        fake
    }

    /// A Pascal with the same units; from GP102 a second processor loads
    /// the programs.
    pub fn pascal(chip: u16) -> Fake {
        let fake = Fake::signed();
        if chip >= 0x137 {
            // The small ones have two clusters at most.
            fake.set(0x40_9604, 0x0004_0002);
        }
        if chip > 0x130 {
            fake.split.set(true);
            fake.films.set(true);
            for base in [SEC2, POWER] {
                fake.set(base + 0x108, 0xc0);
            }
            let table = [
                0x8000_0000 | 7 << 9 | 0x34 | 2,
                0x26 << 3 | 1,
                0x8000_0000 | 0xd << 2 | 3,
                0x8000_0000 | 14 << 9 | 4 | 2,
                SEC2 | 1,
                0x8000_0000 | 0x10 << 2 | 3,
                0x8000_0000 | 15 << 9 | 4 | 2,
                VIDEO | 1,
            ];
            for (i, v) in table.into_iter().enumerate() {
                fake.set(0x2_271c + i as u32 * 4, v);
            }
        }
        fake
    }

    /// Loads the context-switching processor `i` from the headers at `start`.
    fn context(&self, start: u64, i: usize) {
        let (header, signature) = if self.split.get() { (24, 192) } else { (20, 76) };
        let info = start + self.vrd(start + i as u64 * header + 4) as u64;
        let l = |j: u64| self.vrd(info + signature + j * 4);
        let image = start + l(0) as u64;
        let words = |at: u64, n: u32| (at..at + n as u64).step_by(4).map(|at| self.vrd(at)).collect::<Vec<_>>();
        // The loader and what it is told to load.
        assert_eq!(l(3), l(7));
        assert_eq!(l(4) & 0xff, 0);
        let list = words(start + l(5) as u64, 256);
        let at = list[9] as u64 | (list[10] as u64) << 32;
        assert_eq!((at, list[12]), (image + l(3) as u64, l(8)));
        assert_eq!((list[16] as u64, list[18]), (image + l(9) as u64, l(10)));
        assert_eq!(l(1), l(3) + l(8));
        assert_eq!(l(9), l(1));
        // The clusters' one is loaded with the driver's rights.
        assert_eq!((l(6), l(11)), (256, i as u32 * 8));
        self.code.borrow_mut()[i] = words(at, list[12]);
        let words = words(list[16] as u64, list[18]);
        self.falcon.borrow_mut()[i] = (0..).step_by(4).zip(words).collect();
        self.set([0x40_9100, 0x41_a100][i], 0x40);
    }

    /// What the program on the second processor is and how it is loaded.
    fn own(&self, start: u64) {
        let info = start + self.vrd(start + 2 * 24 + 4) as u64;
        let l = |j: u64| self.vrd(info + 192 + j * 4);
        let desc = std::fs::read(format!(
            "{}/../../../rootfs/system/firmware/nvidia/gp102/sec2/desc-1.bin",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let d = |i: usize| u32::from_le_bytes(desc[i * 4..i * 4 + 4].try_into().unwrap());
        let image = start + l(0) as u64;
        assert_eq!((l(4), l(6), l(11)), (d(22), 256, 0));
        let list: Vec<u32> = (0..21).map(|i| self.vrd(start + l(5) as u64 + i * 4)).collect();
        let app = image + d(24) as u64;
        assert_eq!([8, 10, 11, 12, 13, 14, 15, 17, 18, 19, 20].map(|i| list[i]), [6, 0, d(29), d(30), 0, 0, d(27), 0, d(32), 1, 0x100_0000]);
        assert_eq!((list[9] as u64, list[16] as u64), (app, app + d(31) as u64));
        assert_eq!((l(7), l(8), l(9), l(10)), (d(24) + d(29), d(30), d(24) + d(31), d(32)));
        // Loader and code, then the data up to the end, in whole pages.
        assert_eq!((l(1) % 256, l(2) % 256), (0, 0));
        assert!(l(1) <= l(9) && l(1) + l(2) == 0x200 + d(25));
    }

    /// The word at `at` of the second processor's memory, as it sees it.
    fn small(&self, at: u32) -> (u32, u32) {
        if at >= 0x100_0000 { (SEC2 + 0xac0, at - 0x100_0000) } else { (SEC2 + 0x1c0, at) }
    }
    fn small_rd(&self, at: u32) -> u32 {
        self.small.borrow().get(&self.small(at)).copied().unwrap_or(0xdead_dead)
    }
    fn small_wr(&self, at: u32, words: &[u32]) {
        for (i, v) in words.iter().enumerate() {
            self.small.borrow_mut().insert(self.small(at + i as u32 * 4), *v);
        }
    }

    /// The loading program starts and tells of its queues.
    fn greet(&self) {
        let orders = self.queues.get();
        let answers = orders + ORDERS;
        self.second.set(2);
        self.small_wr(answers, &[1 | 24 << 8, 2 << 8, orders, ORDERS | 2 << 16, answers, ANSWERS | 1 << 24]);
        for (at, v) in [(0xa10, orders), (0xa14, orders), (0xa30, answers + 24), (0xa34, answers), (8, 0x40)] {
            self.set(SEC2 + at, v);
        }
    }

    /// The loading program works on what is in its queue.
    fn obey(&self) {
        if self.deaf.get() {
            return;
        }
        let start = self.queues.get();
        let (put, mut get) = (self.reg(SEC2 + 0xa10), self.reg(SEC2 + 0xa14));
        assert!((start..start + ORDERS).contains(&put) && put % 4 == 0);
        while get != put {
            let first = self.small_rd(get).to_le_bytes();
            if first[0] == 0 {
                assert_eq!(first, [0, 4, 0, 0]);
                get = start;
                continue;
            }
            let id = if first[1] == 16 { self.small_rd(get + 12) } else { 0 };
            get += first[1].next_multiple_of(4) as u32;
            assert!(get <= start + ORDERS);
            self.orders.borrow_mut().push((first[0], id));
            match first[0] {
                6 => {
                    self.second.set(0);
                    self.set(SEC2 + 0x100, 0x10);
                }
                8 => {
                    assert_eq!((first[1], first[2]), (16, 3));
                    let (closed, _) = self.closed.get().unwrap();
                    self.context(closed, id as usize - 2);
                    let answers = start + ORDERS;
                    let mut at = self.reg(SEC2 + 0xa30);
                    // Messages of another unit and to another command come
                    // before the answer.
                    for (unit, number, result) in [(5, first[3], 9), (8, first[3] ^ 1, 9), (8, first[3], self.refuse.get())] {
                        if at + 16 > answers + ANSWERS {
                            at = answers;
                        }
                        self.small_wr(at, &[unit | 16 << 8 | (number as u32) << 24, 0, result, id]);
                        at += 16;
                    }
                    self.set(SEC2 + 0xa30, at);
                }
                _ => panic!("unknown command {first:x?}"),
            }
        }
        self.set(SEC2 + 0xa14, get);
    }

    /// Runs what was loaded on one of Pascal's processors.
    fn run(&self, base: u32) {
        self.set(base + 0x40, 0);
        match base {
            VIDEO => {
                let file = std::fs::read(format!(
                    "{}/../../../rootfs/system/firmware/nvidia/gp102/nvdec/scrubber.bin",
                    env!("CARGO_MANIFEST_DIR")
                ))
                .unwrap();
                let w = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
                let data: Vec<u32> = (0..64).map(|i| w(w(16) as usize + 0xc00 + i * 4)).collect();
                // The signature is put in at the start of the data.
                let given = self.given.borrow();
                assert!(data[..4] == [0; 4] && given[..4].iter().all(|&v| v != 0));
                assert_eq!(given[4..], data[4..]);
                assert_eq!(self.reg(base + 0x624) & 0x80, 0x80);
                assert!(self.reg(0x200) & 1 << 15 != 0);
                self.films.set(self.astray.get());
            }
            SEC2 if self.second.get() == 1 => self.greet(),
            SEC2 => {
                assert!(self.reg(0x200) & 1 << 14 != 0);
                self.check(base);
                self.second.set(1);
                self.set(base + 0x100, 0x50);
            }
            _ => {
                assert!(self.closed.get().is_some() && self.second.get() == 0);
                self.check(base);
            }
        }
    }

    /// What the loader on a processor for signed programs and the signed
    /// program after it do.
    fn check(&self, base: u32) {
        let split = self.split.get();
        let given = self.given.borrow();
        assert_eq!(given.len(), if split { 21 } else { 19 });
        assert_eq!(self.reg(base + if split { 0xdc } else { 0x20c }) >> 12 & 7, 0);
        assert_eq!(self.reg(base + 0xe10), if base == POWER { 6 } else { 0 });
        let inst = ((self.reg(base + if base == POWER { 0x480 } else { 0x54 }) & 0x0fff_ffff) as u64) << 12;
        let wide = |i: usize| given[i] as u64 | (given[i + 1] as u64) << 32;
        let (code, data) = (wide(9), wide(16));
        assert_eq!((given[8], given[11], given[15]), (1, 0, 0));
        // All of it must be mapped.
        for at in (code..code + (given[13] + given[14]) as u64).chain(data..data + given[18] as u64).step_by(4) {
            self.walk(inst, at).expect("signed program not mapped");
        }
        let word = |at: u64| self.vrd(self.walk(inst, at).unwrap());
        self.set(base + 0x40, 0);
        self.checks.set(self.checks.get() + 1);
        let at = data + if split { 0x210 } else { 0x200 };
        if if split { base == POWER } else { word(at + 0x10) == 0 } {
            self.closed.set(None);
            return;
        }
        assert_eq!([0, 0xc, 0x18, 0x1c, 0x20, 0x24].map(|i| word(at + i)), [1, 2, 1, 0xf, 0xc, 2]);
        let (start, end) = ((word(at + 0x10) as u64) << 8, (word(at + 0x14) as u64) << 8);
        assert_eq!((start % 0x4_0000, end % 0x4_0000), (0, 0));
        self.closed.set(Some((start, end + if self.astray.get() { 0x4_0000 } else { 0 })));
        if split {
            // The contents come from the copy.
            let from = (word(at + 0x28) as u64) << 8;
            assert_eq!(from + end - start, start);
            for i in (0..end - start).step_by(4) {
                self.vwr(start + i, self.vrd(from + i));
            }
            assert_eq!(self.vrd(start + 72), u32::MAX);
            for (i, id) in [2, 3, 7].into_iter().enumerate() {
                let header = start + i as u64 * 24;
                assert_eq!([0, 8, 12, 20].map(|j| self.vrd(header + j)), [id, 7, (id != 7) as u32, 1]);
                let info = start + self.vrd(header + 4) as u64;
                assert_eq!(self.vrd(header + 16), self.vrd(info + 80));
            }
            self.own(start);
            return;
        }
        assert_eq!(self.vrd(start + 40), u32::MAX);
        for (i, id) in [(0, 2), (1, 3)] {
            let header = start + i as u64 * 20;
            assert_eq!([0, 8, 16].map(|j| self.vrd(header + j)), [id, 0, 1]);
            self.context(start, i);
        }
    }

    /// The context goes to memory: every word its number.
    fn save(&self) {
        let inst = ((self.reg(0x40_9500) & 0x0fff_ffff) as u64) << 12;
        let va = (self.vrd(inst + 0x210) & !0xf) as u64 | (self.vrd(inst + 0x214) as u64) << 32;
        for i in 0..self.context.get() as u64 / 4 {
            self.vwr(self.walk(inst, va + i * 4).expect("context not mapped"), i as u32 + 100);
        }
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
                assert!([0xa0b5, 0xb0b5, 0xc0b5, 0xc1b5].contains(&word(1)));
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
            0x10_0cd4 => {
                let (start, end) = self.closed.get().unwrap_or((0, 0));
                match self.reg(at) {
                    2 => (start >> 8) as u32 | 2,
                    3 => (end.saturating_sub(0x2_0000) >> 8) as u32 | 3,
                    v => v,
                }
            }
            0x10_0cd0 => self.reg(at) & 0xf | (self.films.get() as u32) << 4,
            _ if self.split.get() && matches!(at, 0x8_71c4 | 0x8_7ac4) => {
                let from = self.reg(at - 4);
                self.set(at - 4, from + (from >> 25 & 1) * 4);
                self.small.borrow().get(&(at - 4, from & 0xffff)).copied().unwrap_or(0xdead_dead)
            }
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
            _ if self.split.get() && [SEC2, VIDEO, POWER].contains(&(at & !0xfff)) => {
                let (base, reg) = (at & !0xfff, at & 0xfff);
                match reg {
                    4 => self.set(base + 8, self.reg(base + 8) & !v),
                    0x54 | 0x480 => {
                        self.set(at, v);
                        self.set(base + 0xdc, 5 << 12);
                        self.set(base + 8, self.reg(base + 8) | 8);
                    }
                    0x58 if v & 2 != 0 => self.set(base + 0xdc, 0),
                    0x3c0 if v & 1 != 0 => {
                        self.set(at, v);
                        self.set(base + 0x100, 0);
                        if base == SEC2 {
                            self.second.set(0);
                        }
                    }
                    0x1c0 => {
                        self.set(at, v);
                        if v == 1 << 24 {
                            self.given.borrow_mut().clear();
                        }
                    }
                    0x1c4 | 0xac4 => {
                        let to = self.reg(at - 4);
                        assert_eq!(to >> 24, 1);
                        self.set(at - 4, to + 4);
                        self.small.borrow_mut().insert((at - 4, to & 0xffff), v);
                        if reg == 0x1c4 {
                            self.given.borrow_mut().push(v);
                        }
                    }
                    0x100 | 0x130 if v == 2 => {
                        // From then on only the other register starts it.
                        assert_eq!(self.reg(base + 0x100) & 0x40 != 0, reg == 0x130);
                        self.set(base + 0x100, 0x10);
                        if !self.deaf.get() {
                            self.run(base);
                        }
                    }
                    0xa10 if base == SEC2 => {
                        self.set(at, v);
                        self.obey();
                    }
                    _ => self.set(at, v),
                }
            }
            0x10_a480 => {
                self.set(at, v);
                self.set(0x10_a20c, 5 << 12);
            }
            0x10_a058 if v & 2 != 0 => self.set(0x10_a20c, 0),
            0x10_a1c0 => self.given.borrow_mut().clear(),
            0x10_a1c4 => self.given.borrow_mut().push(v),
            0x10_a100 if v == 2 => {
                self.set(at, 0x10);
                if !self.deaf.get() {
                    self.check(POWER);
                }
            }
            // The switch processor waits for the clusters' one.
            0x41_a130 if self.signed.get() => self.set(at, v),
            0x40_9130 if self.signed.get() => self.set(0x40_9800, (self.reg(0x41_a130) == 2 && self.closed.get().is_some()) as u32),
            0x40_9504 if self.signed.get() => {
                let answer = match v {
                    0x10 => self.context.get(),
                    3 => {
                        let inst = ((self.reg(0x40_9500) & 0x0fff_ffff) as u64) << 12;
                        let va = (self.vrd(inst + 0x210) & !0xf) as u64 | (self.vrd(inst + 0x214) as u64) << 32;
                        assert!(self.walk(inst, va).is_some());
                        0x10
                    }
                    9 => {
                        self.save();
                        self.set(0x40_9b00, 0x8000_0000 | self.reg(0x40_9b00));
                        1
                    }
                    0x21 => 0,
                    _ => panic!("unknown command {v:#x}"),
                };
                self.set(0x40_9800, self.reg(0x40_9800) | answer);
            }
            0x40_9100 | 0x40_9504 if !self.stuck.get() => self.set(0x40_9800, 0x8000_0000),
            0x40_9840 => self.set(0x40_9800, 0),
            0x40_9000 if !self.stuck.get() => self.save(),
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
    use crate::acr::{Acr, Files};
    use crate::fifo::{self, Event, Fifo};
    use crate::gr::{self, Gr};
    use crate::grctx::{self, Shared, PRIVATE};
    use crate::regs::Chip;
    use crate::sec2::Sec2;
    use alloc::string::ToString;
    use crate::vmm::{self, Space};

    struct Ready {
        fake: Fake,
        pool: Pool,
        gr: Gr,
        shared: Shared,
        image: Vec<u32>,
    }

    const SIGNED: [u16; 3] = [0x120, 0x124, 0x126];
    const PASCAL: [u16; 6] = [0x130, 0x132, 0x134, 0x136, 0x137, 0x138];

    fn card(chip: u16) -> Fake {
        if chip >= 0x130 {
            Fake::pascal(chip)
        } else if chip >= 0x120 {
            Fake::signed()
        } else {
            Fake::new(chip >= 0x110)
        }
    }

    /// The files the system ships.
    fn shipped(file: &str) -> Option<Vec<u8>> {
        std::fs::read(format!("{}/../../../rootfs/system/firmware/{file}", env!("CARGO_MANIFEST_DIR"))).ok()
    }

    /// A card with its engine started and the first context saved.
    fn ready(chip: u16) -> Ready {
        let fake = card(chip);
        let mut pool = fake.pool();
        let model = gr::model(Chip(chip)).unwrap();
        assert!(gr::power_up(&fake, Chip(chip), model));
        gr::memory_side(&fake, model);
        let mut gr = Gr::new(&fake, &mut pool, model).unwrap();
        if let Some(files) = Files::new(Chip(chip), shipped) {
            gr.firmware = Some((Acr::new(&fake, &mut pool, &files).unwrap(), files));
        }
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
        for chip in [0xe4, 0xe6, 0xe7, 0xf0, 0xf1, 0x106, 0x108, 0x117, 0x118].into_iter().chain(SIGNED).chain(PASCAL) {
            let Ready { fake, gr, image, .. } = ready(chip);
            let small = chip >= 0x137;
            assert_eq!((gr.gpcs, gr.total, gr.rops), if small { (2, 3, 4) } else { (3, 5, 4) }, "{chip:x}");
            assert_eq!(image.len() as u32, (SIZE & !3) / 4);
            assert_eq!(image[..2], [100, 101]);
            // Both processors have whole pages of code, tagged in order.
            for code in fake.code.borrow().iter() {
                assert!(!code.is_empty() && code.len() % 64 == 0);
            }
            assert_eq!(fake.closed.get().is_some(), chip >= 0x120);
            // Three of the four caches are there.
            if chip < 0x120 {
                assert_eq!(fake.reg(if chip >= 0x110 { 0x17_e27c } else { 0x17_e8d8 }), 3);
            }
            assert_eq!(fake.reg(0x40_5b00), if small { 3 << 8 | 2 } else { 5 << 8 | 3 });
            if chip < 0x120 {
                assert_eq!(fake.reg(0x40_5870), 0x212);
                assert_eq!(fake.reg(0x40_6028), 0x212);
            }
            // Interrupts of the power unit are back on.
            assert_eq!(fake.reg(0x260), 1);
        }
        assert!(gr::model(Chip(0x162)).is_none());
        assert!(gr::model(Chip(0xc0)).is_none());
    }

    #[test]
    fn the_signed_programs_are_what_the_processors_get() {
        for (chip, own) in SIGNED.into_iter().zip(["gm200", "gm204", "gm206"]) {
            let Ready { fake, image, .. } = ready(chip);
            for (i, name) in ["fecs", "gpccs"].into_iter().enumerate() {
                let bytes = shipped(&format!("nvidia/{own}/gr/{name}_data.bin")).unwrap();
                let falcon = fake.falcon.borrow();
                for (at, b) in bytes.iter().enumerate() {
                    assert_eq!((falcon[i][&(at as u32 & !3)] >> (at % 4 * 8)) as u8, *b, "{name} {at:x}");
                }
                let bytes = shipped(&format!("nvidia/gm200/gr/{name}_inst.bin")).unwrap();
                let code = fake.code.borrow();
                assert_eq!(code[i].len() * 4, bytes.len().next_multiple_of(256));
                assert!(bytes.iter().enumerate().all(|(at, b)| (code[i][at / 4] >> (at % 4 * 8)) as u8 == *b));
            }
            // Units by place, places by unit, all units there and the ones
            // that a group has more than the smallest one.
            assert_eq!([0x40_5b60, 0x40_5b64].map(|at| fake.reg(at)), [0x0120_1000, 0x21]);
            assert_eq!([0x40_5ba0, 0x40_5ba4, 0x40_5ba8].map(|at| fake.reg(at)), [0x0300, 1, 0x0402]);
            assert_eq!(fake.reg(0x40_41c4), 0x313);
            assert_eq!([fake.reg(0x40_64d0), fake.reg(0x40_64d4)], [0x1_0000, 0]);
            assert_eq!(fake.reg(0x40_9b00) >> 31, 0);
            assert_eq!(image[..2], [100, 101]);
            // Interrupts of the engine are on, nothing it knows of is left out.
            assert_eq!(fake.reg(0x40_9c24), 0xe_0000);
            assert_eq!([0x41_833c, 0x41_8e4c].map(|at| fake.reg(at)), [0x1234, 0x7000_0000]);
            // A switch that takes too long is told, and the methods that
            // the first context starts from are all NVIDIA's.
            let log = fake.log.borrow();
            assert!(log.windows(3).any(|w| w == [(0x40_9800, 0), (0x40_9500, 0x7fff_ffff), (0x40_9504, 0x21)]));
            let methods = shipped("nvidia/gm200/gr/sw_method_init.bin").unwrap();
            let word = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
            let wanted: Vec<_> = methods.chunks_exact(8).map(|c| (word(&c[..4]), word(&c[4..]))).collect();
            let mut value = 0;
            let mut sent = Vec::new();
            for &(at, v) in log.iter() {
                match at {
                    0x40_448c => value = v,
                    0x40_4488 => sent.push((v & 0x7fff_ffff, value)),
                    _ => {}
                }
            }
            assert!(wanted.len() > 100 && sent.windows(wanted.len()).any(|w| w == wanted));
        }
    }

    #[test]
    fn boards_of_developers_have_their_own_signature() {
        let file = shipped("nvidia/gm200/acr/ucode_load.bin").unwrap();
        let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let header = word(12);
        let which = if word(0) == 0x10de { word(word(header + 20)) } else { word(header + 20) };
        let signature = |i: usize| (0..4).map(|j| word(word(header + i * 4) + which + j * 4) as u32).collect::<Vec<_>>();
        let (developers, all) = (signature(0), signature(2));
        assert_ne!(developers, all);
        for (mode, there, not) in [(0, &all, &developers), (0x10_0000, &developers, &all)] {
            let fake = Fake::signed();
            fake.set(0x10_ac08, mode);
            Acr::new(&fake, &mut fake.pool(), &Files::new(Chip(0x120), shipped).unwrap()).unwrap();
            let ram: Vec<u32> = fake.ram.borrow().values().copied().collect();
            assert!(ram.windows(4).any(|w| w == there) && !ram.windows(4).any(|w| w == not));
        }
        // Pascal's other two processors tell it in registers of their own.
        let signs = |at: u32, mode: u32| {
            let fake = Fake::pascal(0x134);
            fake.set(at, mode);
            Acr::new(&fake, &mut fake.pool(), &Files::new(Chip(0x134), shipped).unwrap()).unwrap();
            let ram: Vec<u32> = fake.ram.borrow().values().copied().collect();
            let video = fake.log.borrow().iter().filter(|w| w.0 == VIDEO + 0x1c4).map(|w| w.1).collect::<Vec<_>>();
            (ram, video)
        };
        let usual = signs(VIDEO + 0xd00, 0);
        let video = signs(VIDEO + 0xd00, 0x10_0000);
        assert!(video.0 == usual.0 && video.1 != usual.1);
        let second = signs(SEC2 + 0x408, 0x10_0000);
        assert!(second.0 != usual.0 && second.1 == usual.1);
    }

    #[test]
    fn a_context_for_signed_programs() {
        let Ready { fake, mut pool, gr, shared, image } = ready(0x124);
        let mut space = Space::new(&fake, &mut pool).unwrap();
        assert!(shared.map(&fake, &mut pool, &mut space));
        let (context, list) = (pool.take(&fake, 0x10_0000).unwrap(), pool.take(&fake, PAGE).unwrap());
        grctx::fill(&fake, &gr, &image, context, list, 0x12_3456_7000);
        let pairs = fake.vrd(context + 0x10);
        assert!(pairs > 10 && (pairs as u64) < PAGE / 8);
        assert_eq!([0x14, 0x18, 0x1c, 0x20, 0x28, 0x2c, 0xf4, 0xf8].map(|i| fake.vrd(context + i)), [0x3456_7000, 0x12, 1, 0, 0, 0, 0, 0]);
        assert_eq!([0, 4, 0x30, 0xf0].map(|i| fake.vrd(context + i)), [100, 101, 112, 160]);
        assert_eq!(fake.vrd(context + image.len() as u64 * 4 - 4), 100 + image.len() as u32 - 1);
        assert_ne!(fake.vrd(list + (pairs as u64 - 1) * 8), 0);
        assert_eq!(fake.vrd(list + pairs as u64 * 8), 0);
    }

    #[test]
    fn what_goes_wrong_with_signed_programs_is_told() {
        // Any missing file, and files of a chip that nobody knows.
        for missing in ["bl.bin", "ucode_unload.bin", "fecs_sig.bin", "gpccs_inst.bin", "sw_ctx.bin", "sw_method_init.bin"] {
            let read = |file: &str| if file.ends_with(missing) { None } else { shipped(file) };
            assert!(Files::new(Chip(0x126), read).is_none(), "{missing}");
        }
        assert!(Files::new(Chip(0x162), shipped).is_none());
        for (chip, own) in SIGNED.into_iter().zip(["gm200", "gm200", "gm206"]) {
            let files = Files::new(Chip(chip), shipped).unwrap();
            assert_eq!(Some(files.check), shipped(&format!("nvidia/{own}/acr/ucode_load.bin")));
            assert_eq!(Some(files.open), shipped(&format!("nvidia/{own}/acr/ucode_unload.bin")));
        }
        let start = |chip: u16, fake: &Fake, change: &dyn Fn(&mut Files)| {
            let mut files = Files::new(Chip(chip), shipped).unwrap();
            change(&mut files);
            work::start::<_, Tell>(fake, Chip(chip), gr::model(Chip(chip)).unwrap(), fake.pool(), 1 << 32, Some(files), &[], || ()).err()
        };
        assert_eq!(start(0x120, &Fake::signed(), &|_| ()), None);
        // Files cut short are no reason to stop the kernel.
        let cut: [&dyn Fn(&mut Files); 7] = [
            &|f| f.check.truncate(0x100),
            &|f| f.check.truncate(10),
            &|f| f.open.truncate(0x300),
            &|f| f.check_loader.truncate(20),
            &|f| f.hub.loader.truncate(30),
            &|f| f.cluster.signature.truncate(75),
            &|f| f.check[0] ^= 1,
        ];
        for (i, change) in cut.into_iter().enumerate() {
            assert!(start(0x120, &Fake::signed(), change).unwrap().contains("not as expected"), "{i}");
        }
        // The program never ends, or the memory it closes is another one.
        let fake = Fake::signed();
        fake.deaf.set(true);
        assert!(start(0x120, &fake, &|_| ()).unwrap().contains("signed program fails"));
        let fake = Fake::signed();
        fake.astray.set(true);
        assert!(start(0x120, &fake, &|_| ()).unwrap().contains("not protected"));
        assert!(work::start::<_, Tell>(
            &Fake::signed(),
            Chip(0x120),
            gr::model(Chip(0x120)).unwrap(),
            fake.pool(),
            1 << 32,
            None,
            &[],
            || ()
        )
        .is_err());
    }

    #[test]
    fn closed_memory_is_opened_before_it_is_written_again() {
        let fake = Fake::signed();
        let mut pool = fake.pool();
        let files = Files::new(Chip(0x120), shipped).unwrap();
        let mut acr = Acr::new(&fake, &mut pool, &files).unwrap();
        assert_eq!(fake.closed.get(), None);
        acr.load(&fake).unwrap();
        let closed = fake.closed.get().unwrap();
        fake.checks.set(0);
        acr.load(&fake).unwrap();
        assert_eq!((fake.closed.get(), fake.checks.get()), (Some(closed), 2));
        acr.release(&fake);
        assert_eq!((fake.closed.get(), fake.checks.get()), (None, 3));
        acr.release(&fake);
        assert_eq!(fake.checks.get(), 3);
    }

    #[test]
    fn every_chip_takes_its_own_files() {
        // The links of linux-firmware's WHENCE: own code, data and first
        // state, loaders of the graphics engine, checking programs.
        for (chip, loader, code, data, mmio, bundles, check, second) in [
            (0x130, "gm200", "gp100", "gp100", "gp100", "gp100", "gp100", false),
            (0x132, "gm200", "gp102", "gp102", "gp102", "gp102", "gp102", true),
            (0x134, "gm200", "gp104", "gp104", "gp102", "gp102", "gp102", true),
            (0x136, "gm200", "gp102", "gp106", "gp102", "gp102", "gp102", true),
            (0x137, "gp107", "gp107", "gp107", "gp107", "gp102", "gp102", true),
            (0x138, "gp108", "gp108", "gp108", "gp108", "gp108", "gp102", true),
        ] {
            let read = RefCell::new(Vec::new());
            let files = Files::new(Chip(chip), |file| {
                read.borrow_mut().push(file.to_string());
                shipped(file)
            });
            let files = files.unwrap();
            assert_eq!(files.second.is_some(), second);
            let mut wanted = Vec::new();
            for name in ["fecs", "gpccs"] {
                for (own, what) in [(loader, "bl"), (code, "inst"), (data, "data"), (data, "sig")] {
                    wanted.push(format!("nvidia/{own}/gr/{name}_{what}.bin"));
                }
            }
            wanted.extend(["nonctx", "ctx"].map(|w| format!("nvidia/{mmio}/gr/sw_{w}.bin")));
            wanted.extend(["bundle", "method"].map(|w| format!("nvidia/{bundles}/gr/sw_{w}_init.bin")));
            wanted.extend(["bl", "ucode_load", "ucode_unload"].map(|w| format!("nvidia/{check}/acr/{w}.bin")));
            if second {
                wanted.extend(["acr/unload_bl", "sec2/image-1", "sec2/desc-1", "sec2/sig-1", "nvdec/scrubber"].map(|w| format!("nvidia/gp102/{w}.bin")));
            } else {
                wanted.push("nvidia/gp100/acr/bl.bin".to_string());
            }
            wanted.sort();
            let mut read = read.into_inner();
            read.sort();
            assert_eq!(read, wanted, "{chip:x}");
        }
        for missing in ["unload_bl.bin", "image-1.bin", "desc-1.bin", "sig-1.bin", "scrubber.bin"] {
            let read = |file: &str| if file.ends_with(missing) { None } else { shipped(file) };
            assert!(Files::new(Chip(0x134), read).is_none(), "{missing}");
        }
    }

    #[test]
    fn a_second_processor_loads_the_programs() {
        let code = |chip: &str, name: &str| shipped(&format!("nvidia/{chip}/gr/{name}_inst.bin")).unwrap();
        for (chip, own, queues) in [(0x132, "gp102", 0x100_0000), (0x134, "gp104", 0x2000), (0x138, "gp108", 0x100_0400)] {
            let fake = Fake::pascal(chip);
            fake.queues.set(queues);
            let mut pool = fake.pool();
            let files = Files::new(Chip(chip), shipped).unwrap();
            let mut acr = Acr::new(&fake, &mut pool, &files).unwrap();
            // The memory for films is open again, by the video decoder.
            assert!(!fake.films.get());
            assert!(fake.log.borrow().iter().any(|w| *w == (VIDEO + 0x100, 2)));
            // Its code lies where its tag says, the second part marked.
            let to = |base: u32, reg: u32| -> Vec<u32> { fake.log.borrow().iter().filter(|w| w.0 == base + reg).map(|w| w.1).collect() };
            let places = to(VIDEO, 0x180);
            assert_eq!([places[0] >> 24, places[1] >> 24, places.len() as u32], [1, 0x11, 2]);
            let log: Vec<_> = fake.log.borrow().iter().filter(|w| w.0 == VIDEO + 0x180 || w.0 == VIDEO + 0x188).copied().collect();
            for two in log.windows(2).filter(|two| two[0].0 == VIDEO + 0x180) {
                assert_eq!(two[1], (VIDEO + 0x188, (two[0].1 & 0xff_ffff) >> 8));
            }
            acr.load(&fake).unwrap();
            // The boot code of SEC2 and PMU goes to the end of their memory.
            for base in [POWER, SEC2] {
                assert!(base == POWER || !to(base, 0x180).is_empty());
                for place in to(base, 0x180) {
                    let size = (fake.reg(base + 0x108) & 0x1ff) << 8;
                    assert!(place >> 24 == 1 && place & 0xff_ffff != 0 && place & 0xff_ffff < size, "{place:x} {size:x}");
                }
            }
            assert_eq!(*fake.orders.borrow(), [(8, 2), (8, 3)]);
            for (i, name) in ["fecs", "gpccs"].into_iter().enumerate() {
                let bytes = code(own, name);
                assert!(bytes.iter().enumerate().all(|(at, b)| (fake.code.borrow()[i][at / 4] >> (at % 4 * 8)) as u8 == *b));
            }
            // Again: its program ends before the memory is opened.
            let closed = fake.closed.get().unwrap();
            fake.orders.take();
            fake.checks.set(0);
            acr.load(&fake).unwrap();
            assert_eq!(*fake.orders.borrow(), [(6, 0), (8, 2), (8, 3)]);
            assert_eq!((fake.closed.get(), fake.checks.get()), (Some(closed), 2));
            acr.release(&fake);
            assert_eq!((fake.closed.get(), fake.second.get()), (None, 0));
            // Nothing to open when the BIOS closed nothing.
            let fake = Fake::pascal(chip);
            fake.films.set(false);
            Acr::new(&fake, &mut fake.pool(), &files).unwrap();
            assert!(!fake.log.borrow().iter().any(|w| w.0 == VIDEO + 0x100));
        }
    }

    #[test]
    fn queues_go_around() {
        for queues in [0x100_0000, 0x2000] {
            let fake = Fake::pascal(0x134);
            fake.queues.set(queues);
            let files = Files::new(Chip(0x134), shipped).unwrap();
            let mut acr = Acr::new(&fake, &mut fake.pool(), &files).unwrap();
            acr.load(&fake).unwrap();
            fake.orders.take();
            // Its program starts from the beginning.
            fake.second.set(1);
            fake.set(SEC2 + 0x100, 0x50);
            let mut second = Sec2::start(&fake, SEC2).unwrap();
            for i in 0..40 {
                second.load(&fake, 2 + i % 2).unwrap();
            }
            assert_eq!(fake.orders.borrow().len(), 40);
            fake.refuse.set(0x1f);
            assert!(second.load(&fake, 2).unwrap_err().contains("refuses"));
            fake.refuse.set(0);
            second.load(&fake, 2).unwrap();
            // A command waits while it would reach what is not read yet.
            fake.deaf.set(true);
            for (put, get, room) in [(48, 32, true), (48, 16, false), (24, 44, true), (24, 40, false), (44, 20, true), (0, 0, true)] {
                fake.set(SEC2 + 0xa10, queues + put);
                fake.set(SEC2 + 0xa14, queues + get);
                let words = if room { "does not answer" } else { "takes no" };
                assert!(second.load(&fake, 2).unwrap_err().contains(words), "{put} {get}");
                assert_eq!(fake.reg(SEC2 + 0xa10) != queues + put, room);
            }
            fake.deaf.set(false);
            (fake.set(SEC2 + 0xa10, queues), fake.set(SEC2 + 0xa14, queues));
            second.stop(&fake);
            assert_eq!(fake.second.get(), 0);
        }
    }

    #[test]
    fn what_goes_wrong_on_pascal_is_told() {
        let start = |chip: u16, fake: &Fake, change: &dyn Fn(&mut Files)| {
            let mut files = Files::new(Chip(chip), shipped).unwrap();
            change(&mut files);
            work::start::<_, Tell>(fake, Chip(chip), gr::model(Chip(chip)).unwrap(), fake.pool(), 1 << 32, Some(files), &[], || ()).err()
        };
        assert_eq!(start(0x134, &Fake::pascal(0x134), &|_| ()), None);
        let cut: [&dyn Fn(&mut Files); 8] = [
            &|f| f.second.as_mut().unwrap().scrubber.truncate(0x200),
            &|f| f.second.as_mut().unwrap().scrubber[0] ^= 1,
            &|f| f.second.as_mut().unwrap().image.truncate(0x1000),
            &|f| f.second.as_mut().unwrap().desc.truncate(0x40),
            &|f| f.second.as_mut().unwrap().desc[24 * 4 + 3] = 0xff,
            &|f| f.second.as_mut().unwrap().signature.truncate(76),
            &|f| f.open_loader.truncate(20),
            &|f| f.hub.signature.truncate(76),
        ];
        for (i, change) in cut.into_iter().enumerate() {
            assert!(start(0x134, &Fake::pascal(0x134), change).unwrap().contains("not as expected"), "{i}");
        }
        let failed = |change: &dyn Fn(&Fake)| {
            let fake = Fake::pascal(0x134);
            change(&fake);
            start(0x134, &fake, &|_| ()).unwrap()
        };
        assert!(failed(&|f| f.deaf.set(true)).contains("films stays closed"));
        assert!(failed(&|f| {
            f.films.set(false);
            f.deaf.set(true)
        })
        .contains("signed program fails"));
        // The decoder's program ends, and leaves the memory closed.
        assert!(failed(&|f| f.astray.set(true)).contains("films stays closed"));
        assert!(failed(&|f| {
            f.films.set(false);
            f.astray.set(true)
        })
        .contains("not protected"));
        assert!(failed(&|f| f.refuse.set(1)).contains("refuses"));
        // A table without the two processors.
        assert!(failed(&|f| f.set(0x2_2724, 0)).contains("no "));
    }

    #[test]
    fn faults_of_pascal_are_read_in_their_own_way() {
        let Ready { fake, mut pool, .. } = ready(0x136);
        let fifo = Fifo::new(&fake, &mut pool, 0, gr::model(Chip(0x136)).unwrap()).unwrap();
        for (what, words) in [
            (0x0001_4202u32, ["no page", "writing", "client 0x42"]),
            (0x0000_4212, ["refused", "reading", "client 0x42"]),
            (0x0002_0186, ["read only", "reading", "client 0x1,"]),
        ] {
            fake.set(0x2100, 1 << 28);
            fake.set(0x259c, 1);
            fake.set(0x280c, what);
            let mut events = Vec::new();
            fifo.events(&fake, &mut events);
            let Event::Fatal(text) = &events[0] else { panic!() };
            assert!(words.iter().all(|w| text.contains(w)), "{text}");
        }
    }

    #[test]
    fn the_first_pascal_has_its_memory_unit_twice() {
        for (chip, twice) in [(0x130, true), (0x132, false), (0x120, false)] {
            let fake = ready(chip).fake;
            for i in [0x80, 0xc4, 0xc8, 0xcc] {
                let there = fake.log.borrow().iter().any(|w| w.0 == 0x1f_ac00 + i);
                assert_eq!(there, twice, "{chip:x} {i:x}");
                assert!(!twice || fake.reg(0x1f_ac00 + i) == fake.rd(0x10_0c00 + i));
            }
        }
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
        for (chip, maxwell, runlist) in [(0xe4, false, 0), (0x108, false, 1), (0x117, true, 0), (0x124, true, 0), (0x130, true, 0), (0x134, true, 0)] {
            let Ready { fake, mut pool, gr, shared, image } = ready(chip);
            let units = fifo::units(&fake);
            assert_eq!(units.len(), if chip > 0x130 { 5 } else { 3 });
            assert_eq!((units[0].kind, units[0].runlist, units[0].reset), (0, Some(0), Some(12)));
            assert_eq!((units[1].kind, units[1].engine, units[1].runlist), (1, Some(1), Some(1)));
            assert_eq!((units[1].fault, units[1].base), (Some(0x15), 0));
            let mut fifo = Fifo::new(&fake, &mut pool, runlist, gr::model(Chip(chip)).unwrap()).unwrap();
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
                let signed = chip >= 0x120;
                let pairs = fake.vrd(context + if signed { 0x10 } else { 0 });
                assert!(pairs > 10 && (pairs as u64) < PAGE / 8);
                if !signed {
                    assert_eq!(fake.vrd(context + 4), (list_va >> 8) as u32);
                    assert_eq!(fake.vrd(context + 8), 102);
                }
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
        let fifo = Fifo::new(&fake, &mut pool, 0, gr::model(Chip(0xe4)).unwrap()).unwrap();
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
        let mut fifo = Fifo::new(&fake, &mut pool, 0, gr::model(Chip(0xe4)).unwrap()).unwrap();
        let block = pool.take(&fake, fifo::BLOCK_BYTES).unwrap();
        assert!(!fifo.add(&fake, 0, block, PRIVATE));
    }

    #[test]
    fn what_the_card_reports_is_answered() {
        let Ready { fake, mut pool, gr, .. } = ready(0x117);
        let fifo = Fifo::new(&fake, &mut pool, 0, gr::model(Chip(0x117)).unwrap()).unwrap();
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
        assert_eq!(vmm::kind(0, false), Some(0));
        assert_eq!(vmm::kind(0xfe, false), Some(0xfe));
        assert_eq!(vmm::kind(0x100, true), None);
        assert_eq!(vmm::kind(0xff, true), None);
        assert_eq!([0x2a, 0x2b].map(|k| vmm::kind(k, true)), [Some(0x2a), Some(0x2b)]);
        assert!([0x2a, 0x2b].iter().all(|&k| vmm::kind(k, false) != Some(k as u8)));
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
        work::start(fake, Chip(chip), model, fake.pool(), 1 << 32, Files::new(Chip(chip), shipped), &[], || ())
    }

    #[test]
    fn jobs_run_on_every_model() {
        for chip in [0xe4, 0xe7, 0xf0, 0x108, 0x117].into_iter().chain(SIGNED).chain(PASCAL) {
            let fake = card(chip);
            let (mut core, mut clear) = started(&fake, chip).unwrap();
            assert_eq!(core.units(), if chip >= 0x137 {
                work::Units { gpcs: 2, tpcs: 3, rops: 4 }
            } else {
                work::Units { gpcs: 3, tpcs: 5, rops: 4 }
            });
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
