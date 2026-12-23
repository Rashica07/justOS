//! Channels, through which programs reach the graphics engine on Kepler and
//! the first Maxwell (nouveau's `nvkm/engine/fifo/gk104.c`, `gk208.c` and
//! `gm107.c`). All of them go on the graphics engine's runlist, which also
//! holds a copy engine.

use crate::gr::Model;
use crate::mem::{Card, Pool, PAGE};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Channels at most.
pub const CHANNELS: u32 = 128;
/// Entries in a channel's ring.
pub const RING: u32 = 4096;
/// Submissions a channel may have on the card.
pub const SLOTS: u32 = 128;
const USER_BYTES: u64 = 0x200;
/// Bytes of one submission's fence commands.
const FENCE_BYTES: u64 = 0x20;

/// Parts of a channel's block of memory.
const RING_AT: u64 = 0x1000;
const PUSH_AT: u64 = 0x9000;
pub const FENCE_AT: u64 = 0xa000;
pub const PATCH_AT: u64 = 0xb000;
pub const BLOCK_BYTES: u64 = 0xc000;

/// An engine in the card's table of units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    /// 0 graphics, 1 to 3 copy engines.
    pub kind: u32,
    pub engine: Option<u32>,
    pub runlist: Option<u32>,
    /// Its bit in the master enable register.
    pub reset: Option<u32>,
    pub fault: Option<u32>,
    /// Where its registers are, when the table tells.
    pub base: u32,
}

pub fn units<C: Card>(card: &C) -> Vec<Unit> {
    let mut all = Vec::new();
    let (mut unit, mut kind) = (Unit::default(), None);
    for i in 0..64 {
        let v = card.rd(0x2_2700 + i * 4);
        match v & 3 {
            1 => {
                unit.base = v & 0xff_f000;
                unit.fault = (v & 4 != 0).then_some(v >> 3 & 0x7f);
            }
            2 => {
                unit.engine = (v & 0x20 != 0).then_some(v >> 26 & 0xf);
                unit.runlist = (v & 0x10 != 0).then_some(v >> 21 & 0xf);
                unit.reset = (v & 4 != 0).then_some(v >> 9 & 0x1f);
            }
            3 => kind = Some(v >> 2 & 0x1fff_ffff),
            _ => {}
        }
        if v & 1 << 31 == 0 {
            if let Some(kind) = kind.take() {
                all.push(Unit { kind, ..unit });
            }
            unit = Unit::default();
        }
    }
    all
}

pub struct Fifo {
    /// The channels' doorbells.
    users: u64,
    lists: [u64; 2],
    current: usize,
    runlist: u32,
    pbdmas: u32,
    /// The first Maxwell names a channel by its instance block as well.
    maxwell: bool,
    pascal: bool,
    /// The later Kepler chips and Maxwell have a timeout more.
    timeout: bool,
    channels: Vec<Channel>,
}

struct Channel {
    id: u32,
    block: u64,
}

/// What the interrupt registers told.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// Worth a line in the log.
    Note(String),
    /// The graphics engine cannot go on.
    Fatal(String),
}

/// A channel's commands: who has it can hand them over, whatever else goes
/// on with the card.
pub struct Ring {
    user: u64,
    block: u64,
    va: u64,
    put: u32,
    /// Of the last job.
    pub seq: u32,
}

impl Ring {
    /// Whether there is room for a job of `count` buffers.
    pub fn room<C: Card>(&self, card: &C, count: u32) -> bool {
        let get = card.vrd(self.user + 0x88) % RING;
        RING - 1 - (self.put.wrapping_sub(get) % RING) > count && self.seq.wrapping_sub(self.done(card)) < SLOTS
    }

    /// The last job that has ended.
    pub fn done<C: Card>(&self, card: &C) -> u32 {
        card.vrd(self.block + FENCE_AT)
    }

    /// Writes the buffers of commands (address, bytes) and the fence after
    /// them to the ring, then rings the doorbell; gives the job's number.
    pub fn submit<C: Card>(&mut self, card: &C, pushes: &[(u64, u32)]) -> u32 {
        self.seq = self.seq.wrapping_add(1);
        let fence = self.va + FENCE_AT;
        let at = PUSH_AT + (self.seq % SLOTS) as u64 * FENCE_BYTES;
        // Host methods 0x10 to 0x1c: write the number once the engine is idle.
        for (i, word) in [0x2004_0004, (fence >> 32) as u32, fence as u32, self.seq, 2].into_iter().enumerate() {
            card.vwr(self.block + at + i as u64 * 4, word);
        }
        for &(address, bytes) in pushes.iter().chain([&(self.va + at, 20)]) {
            let entry = self.block + RING_AT + self.put as u64 * 8;
            card.vwr(entry, address as u32);
            card.vwr(entry + 4, (address >> 32) as u32 | bytes << 8);
            self.put = (self.put + 1) % RING;
        }
        card.flush();
        card.vwr(self.user + 0x8c, self.put);
        // Out of the processor's write buffers.
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.seq
    }
}

impl Fifo {
    pub fn new<C: Card>(card: &C, pool: &mut Pool, runlist: u32, model: &Model) -> Option<Fifo> {
        let users = pool.take(card, CHANNELS as u64 * USER_BYTES)?;
        let lists = [pool.take(card, PAGE)?, pool.take(card, PAGE)?];
        let pbdmas = if model.signed() {
            1u32.checked_shl(card.rd(0x2004) & 0xff).map_or(u32::MAX, |v| v - 1)
        } else {
            card.wr(0x204, u32::MAX);
            card.rd(0x204)
        };
        let (maxwell, timeout) = (model.maxwell, !model.first && !model.big);
        let fifo =
            Fifo { users, lists, current: 0, runlist, pbdmas, maxwell, pascal: model.pascal.is_some(), timeout, channels: Vec::new() };
        fifo.init(card);
        Some(fifo)
    }

    fn feeders(&self) -> impl Iterator<Item = u32> {
        let set = self.pbdmas;
        (0..32).filter(move |i| set & 1 << i != 0)
    }

    fn init<C: Card>(&self, card: &C) {
        card.wr(0x204, self.pbdmas);
        card.mask(0x2a04, 0xbfff_ffff, 0xbfff_ffff);
        for i in self.feeders() {
            let at = i * 0x2000;
            card.mask(0x4_013c + at, 0x1000_0100, 0);
            card.wr(0x4_0108 + at, u32::MAX);
            card.wr(0x4_010c + at, 0xffff_feff);
            card.wr(0x4_0148 + at, u32::MAX);
            card.wr(0x4_014c + at, u32::MAX);
            if self.timeout {
                card.wr(0x4_012c + at, 0xf4240);
            }
        }
        card.wr(0x2254, 0x1000_0000 | (self.users >> 12) as u32);
        card.wr(0x2100, u32::MAX);
        // Read by polling: the interrupts themselves stay off in PMC.
        card.wr(0x2140, 0x7fff_ffff);
        card.mask(0x2630, 1 << self.runlist, 0);
    }

    pub fn user(&self, id: u32) -> u64 {
        self.users + id as u64 * USER_BYTES
    }

    /// Puts a channel on the runlist. `block` is zeroed memory of
    /// [`BLOCK_BYTES`] mapped at `va` in the channel's address space, its
    /// first page the instance block with the address space already set.
    pub fn add<C: Card>(&mut self, card: &C, id: u32, block: u64, va: u64) -> bool {
        let user = self.user(id);
        for at in [0x40, 0x44, 0x48, 0x4c, 0x50, 0x58, 0x5c, 0x60, 0x88, 0x8c] {
            card.vwr(user + at, 0);
        }
        let ring = va + RING_AT;
        for (at, value) in [
            (0x08, user as u32),
            (0x0c, (user >> 32) as u32),
            (0x10, 0xface),
            (0x30, 0xffff_f902),
            (0x48, ring as u32),
            (0x4c, (ring >> 32) as u32 | RING.ilog2() << 16),
            (0x84, 0x2040_0000),
            (0x94, 0x3000_0fff),
            (0x9c, 0x100),
            (0xac, 0x1f),
            (0xb8, 0xf800_0000),
            (0xe4, 0),
            (0xe8, id),
            (0xf8, 0x1000_3080),
            (0xfc, 0x1000_0010),
        ] {
            card.vwr(block + at, value);
        }
        if !card.flush() {
            return false;
        }
        let at = 0x80_0000 + id * 8;
        card.mask(at + 4, 0xf_0000, self.runlist << 16);
        card.wr(at, 0x8000_0000 | (block >> 12) as u32);
        card.mask(at + 4, 0x400, 0x400);
        self.channels.push(Channel { id, block });
        self.update(card)
    }

    /// Takes a channel off the card: afterwards nothing uses its memory.
    pub fn remove<C: Card>(&mut self, card: &C, id: u32) -> bool {
        let at = 0x80_0000 + id * 8;
        card.mask(at + 4, 0x800, 0x800);
        self.channels.retain(|c| c.id != id);
        let updated = self.update(card);
        card.wr(0x2634, id);
        let away = card.wait(0x2634, 0x10_0000, 0, 2000);
        card.wr(at, 0);
        updated && away
    }

    /// Hands the list of channels to the card.
    fn update<C: Card>(&mut self, card: &C) -> bool {
        self.current ^= 1;
        let list = self.lists[self.current];
        for (at, c) in (list..).step_by(8).zip(&self.channels) {
            card.vwr(at, c.id);
            card.vwr(at + 4, if self.maxwell { (c.block >> 12) as u32 } else { 0 });
        }
        if !card.flush() {
            return false;
        }
        card.wr(0x2270, (list >> 12) as u32);
        card.wr(0x2274, self.runlist << 20 | self.channels.len() as u32);
        card.wait(0x2284 + self.runlist * 8, 0x10_0000, 0, 2000)
    }

    /// The commands' way into the channel added with the same place.
    pub fn ring(&self, id: u32, block: u64, va: u64) -> Ring {
        Ring { user: self.user(id), block, va, put: 0, seq: 0 }
    }

    /// Keeps every channel off the card for good.
    pub fn stop<C: Card>(&self, card: &C) {
        card.mask(0x2630, 1 << self.runlist, 1 << self.runlist);
    }

    /// Reads and answers what the card reports; the driver polls.
    pub fn events<C: Card>(&self, card: &C, out: &mut Vec<Event>) {
        let stat = card.rd(0x2100) & card.rd(0x2140);
        if stat == 0 {
            return;
        }
        if stat & 1 != 0 {
            out.push(Event::Note(format!("channel binding error {:#x}", card.rd(0x252c) & 0xff)));
        }
        if stat & 1 << 8 != 0 {
            let code = card.rd(0x254c) & 0xff;
            // 10: the engine did not let a channel go in time.
            let text = format!("scheduler error {code:#x}");
            out.push(if code == 10 { Event::Fatal(text) } else { Event::Note(text) });
        }
        if stat & 1 << 16 != 0 {
            let what = card.rd(0x256c);
            card.wr(0x256c, what);
            out.push(Event::Note(format!("channel switch error {what:#x}")));
        }
        if stat & 1 << 27 != 0 {
            out.push(Event::Note(format!("page fault lost, units {:#x}", card.rd(0x259c))));
        }
        if stat & 1 << 28 != 0 {
            let units = card.rd(0x259c);
            for u in (0..32).filter(|u| units & 1 << u != 0) {
                out.push(Event::Fatal(fault(card, u, self.pascal)));
                card.wr(0x259c, 1 << u);
            }
        }
        if stat & 1 << 29 != 0 {
            let which = card.rd(0x25a0);
            for i in (0..32).filter(|i| which & 1 << i != 0) {
                feeder(card, i, out);
                card.wr(0x25a0, 1 << i);
            }
        }
        if stat & 1 << 30 != 0 {
            card.wr(0x2a00, card.rd(0x2a00));
        }
        card.wr(0x2100, stat & !(1 << 28 | 1 << 29 | 1 << 30));
    }
}

/// One unit's page fault, in words.
fn fault<C: Card>(card: &C, unit: u32, pascal: bool) -> String {
    let at = 0x2800 + unit * 0x10;
    let [inst, low, high, what] = [0, 4, 8, 12].map(|i| card.rd(at + i));
    // Pascal has more reasons, kinds of access and clients.
    let (reasons, write, clients) = if pascal { (0x1f, what & 0x7_0000 == 0x1_0000, 0x7f) } else { (0xf, what & 0x80 != 0, 0x3f) };
    let reason = match what & reasons {
        0 => "no directory",
        1 => "no table",
        2 => "no page",
        3 => "beyond the end",
        6 => "read only",
        _ => "refused",
    };
    format!(
        "page fault ({reason}) {} {high:#x}{low:08x}, unit {unit}, client {:#x}, instance {:#x}",
        if write { "writing" } else { "reading" },
        what >> 8 & clients,
        (inst as u64) << 12
    )
}

/// What stopped one of the units that read the rings.
fn feeder<C: Card>(card: &C, i: u32, out: &mut Vec<Event>) {
    let at = i * 0x2000;
    let stat = card.rd(0x4_0108 + at) & card.rd(0x4_010c + at);
    if stat != 0 {
        let (method, data) = (card.rd(0x4_00c0 + at), card.rd(0x4_00c4 + at));
        let channel = card.rd(0x4_0120 + at) & 0xfff;
        let text = format!(
            "ring reader {i}: {stat:#x}, channel {channel}, part {}, method {:#x}, data {data:#x}",
            method >> 16 & 7,
            method & 0x3ffc
        );
        out.push(if stat & 0xc67f_e000 != 0 { Event::Fatal(text) } else { Event::Note(text) });
        card.wr(0x4_00c0 + at, 0x8060_0008);
        card.wr(0x4_0108 + at, stat);
    }
    let stat = card.rd(0x4_0148 + at) & card.rd(0x4_014c + at);
    if stat != 0 {
        out.push(Event::Note(format!("ring reader {i}: second status {stat:#x}")));
        card.wr(0x4_0148 + at, stat);
    }
}
