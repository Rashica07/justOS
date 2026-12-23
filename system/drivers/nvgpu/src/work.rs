//! The graphics engine at work: address spaces, channels and jobs. One
//! thread owns a [`Core`]; [`Clear`] empties memory from any other.

use crate::acr::{Acr, Files};
use crate::fifo::{self, Event, Fifo, Ring, BLOCK_BYTES, CHANNELS, PATCH_AT};
use crate::gr::{self, Gr, Model};
use crate::grctx::{self, Shared, PRIVATE, PRIVATE_END};
use crate::mem::{Card, Pool, PAGE};
use crate::regs::Chip;
use crate::vmm::{self, Place, Space};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// No job of any channel ends for this long: the engine hangs.
pub const HANG_MS: u64 = 10_000;

/// Each channel's own part of its address space, by its number.
const PART: u64 = 16 << 20;
const CONTEXT: u64 = 0x10_0000;
/// The channel that clears memory, and its commands after its block.
const CLEARER: u32 = CHANNELS - 1;
/// How many channels programs can have.
pub const PROGRAMS: u32 = CLEARER;

/// Who is told how a job ended.
pub trait Done {
    fn done(self, ok: bool);
}

pub enum Target<'a> {
    /// The computer's memory: a physical address for each page.
    System(&'a [u64]),
    /// Video memory from an address.
    Video(u64),
    Nothing,
}

struct Job<D> {
    seq: u32,
    done: D,
}

struct Channel<D> {
    vm: u32,
    block: u64,
    context: u64,
    ring: Ring,
    jobs: VecDeque<Job<D>>,
}

pub struct Core<'a, C: Card, D: Done> {
    card: &'a C,
    pub(crate) pool: Pool,
    gr: Gr,
    fifo: Fifo,
    shared: Shared,
    /// What a channel's context starts with.
    image: Vec<u32>,
    spaces: BTreeMap<u32, Space>,
    channels: BTreeMap<u32, Channel<D>>,
    /// When a job last ended or started on an idle engine.
    since: u64,
    lost: bool,
    /// What the card reported, for the log.
    pub notes: Vec<String>,
}

/// The parts of the chip that programs ask about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Units {
    pub gpcs: u32,
    pub tpcs: u32,
    pub rops: u32,
}

/// A command: `count` values for the registers from `at` on, of the class on
/// a subchannel.
fn method(subchannel: u32, at: u32, count: u32) -> u32 {
    0x2000_0000 | count << 16 | subchannel << 13 | at >> 2
}

/// Fills `pages` pages from `to` with one value, by the copy engine.
fn fill(class: u32, to: u64, pages: u32, value: u32) -> [u32; 15] {
    const COPY: u32 = 4;
    [
        method(COPY, 0, 1),
        class,
        method(COPY, 0x408, 6),
        (to >> 32) as u32,
        to as u32,
        PAGE as u32,
        PAGE as u32,
        PAGE as u32 / 4,
        pages,
        method(COPY, 0x700, 3),
        value,
        0,
        // Each 32-bit pixel is the first constant.
        3 << 16 | 4,
        method(COPY, 0x300, 1),
        // Pixels remapped, many lines, plain layout, written out.
        1 << 10 | 1 << 9 | 1 << 8 | 1 << 7 | 1 << 2 | 2,
    ]
}

/// Commands like a program's: the 3D engine writes the first value at one
/// place, the copy engine fills the page at another with the second.
pub fn trial(model: &Model, first: (u64, u32), second: (u64, u32)) -> Vec<u32> {
    let mut words = alloc::vec![
        method(0, 0, 1),
        model.classes[2],
        // A short report once everything before is done.
        method(0, 0x1b00, 4),
        (first.0 >> 32) as u32,
        first.0 as u32,
        first.1,
        0x1000_f010,
    ];
    words.extend_from_slice(&fill(model.classes[4], second.0, 1, second.1));
    words
}

/// Empties video memory with a channel of its own.
pub struct Clear {
    ring: Ring,
    commands: u64,
    va: u64,
    class: u32,
}

impl Clear {
    /// Fills whole pages with zeros.
    pub fn clear<C: Card>(&mut self, card: &C, at: u64, bytes: u64) -> bool {
        const LINES: u64 = 1 << 18;
        for first in (0..bytes / PAGE).step_by(LINES as usize) {
            let to = at + first * PAGE;
            let lines = (bytes / PAGE - first).min(LINES) as u32;
            let words = fill(self.class, to, lines, 0);
            for (at, &w) in (self.commands..).step_by(4).zip(&words) {
                card.vwr(at, w);
            }
            let seq = self.ring.submit(card, &[(self.va, words.len() as u32 * 4)]);
            let start = card.now_ms();
            while self.ring.done(card) != seq {
                if card.now_ms().saturating_sub(start) > HANG_MS {
                    return false;
                }
                card.delay_us(5);
            }
        }
        true
    }
}

/// Starts the engine of a chip `gr::model` knows. `pool` is memory for the
/// driver, `vram` all there is.
pub fn start<'a, C: Card, D: Done>(
    card: &'a C,
    chip: Chip,
    model: &'static Model,
    mut pool: Pool,
    vram: u64,
    files: Option<Files>,
    voltage: &[Vec<u32>],
    script: impl FnOnce(),
) -> Result<(Core<'a, C, D>, Clear), String> {
    let units = fifo::units(card);
    let runlist = units.iter().find(|u| u.kind == 0).and_then(|u| u.runlist).ok_or("the card lists no graphics engine")?;
    // The channels, the graphics engine and the copy engines beside it.
    let copies = units.iter().filter(|u| (1..4).contains(&u.kind) && u.runlist == Some(runlist)).filter_map(|u| u.reset);
    let engines = copies.fold(0x1100, |all, bit| all | 1 << bit);
    card.mask(0x200, engines, 0);
    card.rd(0x200);
    card.mask(0x200, engines, engines);
    card.rd(0x200);
    if !gr::power_up(card, chip, model) {
        return Err(String::from("the engine's power does not come up"));
    }
    gr::memory_side(card, model);
    let mut gr = Gr::new(card, &mut pool, model).ok_or("the engine's units do not answer")?;
    if let Some(files) = files {
        gr.firmware = Some((Acr::new(card, &mut pool, &files)?, files));
    }
    gr.init(card, voltage, script)?;
    const FULL: &str = "no memory for the driver";
    let shared = Shared::new(card, &mut pool, &gr).ok_or(FULL)?;
    let fifo = Fifo::new(card, &mut pool, runlist, model).ok_or(FULL)?;

    // The driver's own channel sees all of video memory.
    let mut space = vmm::identity(card, &mut pool, vram).ok_or(FULL)?;
    if !shared.map(card, &mut pool, &mut space) {
        return Err(String::from(FULL));
    }
    let first = pool.take(card, PAGE).ok_or(FULL)?;
    vmm::join(card, first, space.dir, vmm::END);
    let image = grctx::golden(card, &mut pool, &gr, &mut space, first)?;
    pool.give(first, PAGE);

    let mut core = Core {
        card,
        pool,
        gr,
        fifo,
        shared,
        image,
        spaces: BTreeMap::new(),
        channels: BTreeMap::new(),
        since: 0,
        lost: false,
        notes: Vec::new(),
    };
    let (ring, ..) = core.place(CLEARER, &mut space).ok_or("the channel that clears memory does not start")?;
    let commands = core.pool.take(card, PAGE).ok_or(FULL)?;
    let va = part(CLEARER) + BLOCK_BYTES;
    if !space.map(card, &mut core.pool, va, commands, PAGE, true) || !space.commit(card) {
        return Err(String::from(FULL));
    }
    // Its tables stay for good.
    core.spaces.insert(u32::MAX, space);
    Ok((core, Clear { ring, commands, va, class: model.classes[4] }))
}

fn part(id: u32) -> u64 {
    PRIVATE + id as u64 * PART
}

/// Whether programs may map something at these pages.
pub fn allowed(va: u64, count: u64) -> bool {
    let end = count.checked_mul(PAGE).and_then(|n| va.checked_add(n));
    va % PAGE == 0 && count != 0 && end.is_some_and(|end| end <= vmm::END && (end <= PRIVATE || va >= PRIVATE_END))
}

impl<C: Card, D: Done> Core<'_, C, D> {
    pub fn units(&self) -> Units {
        Units { gpcs: self.gr.gpcs as u32, tpcs: self.gr.total, rops: self.gr.rops }
    }

    pub fn lost(&self) -> bool {
        self.lost
    }

    pub fn busy(&self) -> bool {
        self.channels.values().any(|c| !c.jobs.is_empty())
    }

    fn context_bytes(&self) -> u64 {
        (self.gr.size as u64).next_multiple_of(PAGE)
    }

    /// Makes channel `id` in an address space; gives its ring, block and
    /// context.
    fn place(&mut self, id: u32, space: &mut Space) -> Option<(Ring, u64, u64)> {
        let (card, bytes) = (self.card, self.context_bytes());
        let block = self.pool.take(card, BLOCK_BYTES)?;
        let Some(context) = self.pool.take(card, bytes) else {
            self.pool.give(block, BLOCK_BYTES);
            return None;
        };
        let va = part(id);
        let mapped = space.map(card, &mut self.pool, va, block, BLOCK_BYTES, true)
            && space.map(card, &mut self.pool, va + CONTEXT, context, bytes, true);
        if mapped {
            vmm::join(card, block, space.dir, vmm::END);
            grctx::context(card, block, va + CONTEXT);
            grctx::fill(card, &self.gr, &self.image, context, block + PATCH_AT, va + PATCH_AT);
        }
        if !mapped || !space.commit(card) {
            space.clear(card, va / PAGE, BLOCK_BYTES / PAGE);
            space.clear(card, (va + CONTEXT) / PAGE, bytes / PAGE);
            space.commit(card);
            self.pool.give(block, BLOCK_BYTES);
            self.pool.give(context, bytes);
            return None;
        }
        if !self.fifo.add(card, id, block, va) {
            // Its memory may still be used: it is not given back.
            self.stop("the card does not take a channel");
            return None;
        }
        Some((self.fifo.ring(id, block, va), block, context))
    }

    /// Opens channel `id` for a program.
    pub fn open(&mut self, id: u32, vm: u32) -> bool {
        if self.lost || id >= PROGRAMS || self.channels.contains_key(&id) || !self.space(vm) {
            return false;
        }
        let Some(mut space) = self.spaces.remove(&vm) else { return false };
        let made = self.place(id, &mut space);
        self.spaces.insert(vm, space);
        let Some((ring, block, context)) = made else { return false };
        self.channels.insert(id, Channel { vm, block, context, ring, jobs: VecDeque::new() });
        true
    }

    /// Closes a channel once its jobs have ended.
    pub fn close(&mut self, id: u32) {
        self.finish(id);
        let Some(c) = self.channels.remove(&id) else { return };
        if !self.lost && !self.fifo.remove(self.card, id) {
            self.stop("the card does not let a channel go");
        }
        let bytes = self.context_bytes();
        if let Some(space) = self.spaces.get(&c.vm) {
            space.clear(self.card, part(id) / PAGE, BLOCK_BYTES / PAGE);
            space.clear(self.card, (part(id) + CONTEXT) / PAGE, bytes / PAGE);
            space.commit(self.card);
        }
        self.pool.give(c.block, BLOCK_BYTES);
        self.pool.give(c.context, bytes);
    }

    /// Makes sure that an address space exists.
    fn space(&mut self, vm: u32) -> bool {
        if self.spaces.contains_key(&vm) {
            return true;
        }
        let Some(mut space) = Space::new(self.card, &mut self.pool) else { return false };
        if !self.shared.map(self.card, &mut self.pool, &mut space) {
            space.free(&mut self.pool);
            return false;
        }
        self.spaces.insert(vm, space);
        true
    }

    /// Forgets an address space, its channels first.
    pub fn destroy(&mut self, vm: u32) {
        let its: Vec<u32> = self.channels.iter().filter(|c| c.1.vm == vm).map(|c| *c.0).collect();
        for id in its {
            self.close(id);
        }
        if let Some(space) = self.spaces.remove(&vm) {
            space.free(&mut self.pool);
        }
    }

    /// Maps `count` pages from `va`. What is there is taken away only once
    /// the jobs before have ended.
    pub fn map(&mut self, vm: u32, va: u64, count: u64, to: &Target<'_>, kind: u32) -> bool {
        let (Some(kind), true) = (vmm::kind(kind, self.gr.model.signed()), allowed(va, count)) else { return false };
        if matches!(to, Target::System(p) if p.len() as u64 != count) || self.lost || !self.space(vm) {
            return false;
        }
        let (card, first) = (self.card, va / PAGE);
        if matches!(to, Target::Nothing) {
            let its: Vec<u32> = self.channels.iter().filter(|c| c.1.vm == vm).map(|c| *c.0).collect();
            its.into_iter().for_each(|id| self.finish(id));
        }
        let Some(space) = self.spaces.get_mut(&vm) else { return false };
        if matches!(to, Target::Nothing) {
            space.clear(card, first, count);
            return space.commit(card);
        }
        if !space.reserve(card, &mut self.pool, first, count) {
            self.notes.push(String::from("no video memory left for page tables"));
            return false;
        }
        match *to {
            Target::System(pages) => space.write(card, first, pages.iter().map(|&p| vmm::entry(Place::System, p, kind, false))),
            Target::Video(at) => space.write(card, first, (0..count).map(|i| vmm::entry(Place::Video, at + i * PAGE, kind, false))),
            Target::Nothing => {}
        }
        space.commit(card)
    }

    /// Hands buffers of commands to a channel; `done` is told the end.
    pub fn run(&mut self, id: u32, pushes: &[(u64, u32)], done: D) {
        let count = pushes.len() as u32;
        while !self.lost && count < fifo::RING / 2 {
            let Some(c) = self.channels.get(&id) else { break };
            if c.ring.room(self.card, count + 1) {
                break;
            }
            self.poll();
            self.card.delay_us(5);
        }
        let idle = !self.busy();
        match self.channels.get_mut(&id) {
            Some(c) if !self.lost && count < fifo::RING / 2 => {
                if idle {
                    self.since = self.card.now_ms();
                }
                let seq = c.ring.submit(self.card, pushes);
                c.jobs.push_back(Job { seq, done });
            }
            _ => done.done(false),
        }
    }

    /// Ends the jobs the card is done with and hears what it reports.
    pub fn poll(&mut self) {
        if self.lost {
            return;
        }
        let mut any = false;
        for c in self.channels.values_mut().filter(|c| !c.jobs.is_empty()) {
            let at = c.ring.done(self.card);
            while c.jobs.front().is_some_and(|j| at.wrapping_sub(j.seq) as i32 >= 0) {
                if let Some(j) = c.jobs.pop_front() {
                    j.done.done(true);
                }
                any = true;
            }
        }
        let mut events = Vec::new();
        self.fifo.events(self.card, &mut events);
        self.gr.events(self.card, &mut self.notes);
        let mut fatal = None;
        for e in events {
            match e {
                Event::Note(text) => self.notes.push(text),
                Event::Fatal(text) => fatal = fatal.or(Some(text)),
            }
        }
        let now = self.card.now_ms();
        if any {
            self.since = now;
        }
        if let Some(text) = fatal {
            self.stop(&text);
        } else if self.busy() && now.saturating_sub(self.since) > HANG_MS {
            self.stop("a job hangs");
        }
    }

    /// Waits for all the jobs of a channel.
    fn finish(&mut self, id: u32) {
        while self.channels.get(&id).is_some_and(|c| !c.jobs.is_empty()) {
            self.poll();
            self.card.delay_us(5);
        }
    }

    /// Something went wrong for good: switches the engine off, so that it
    /// leaves memory alone, and gives up its jobs.
    fn stop(&mut self, why: &str) {
        if core::mem::replace(&mut self.lost, true) {
            return;
        }
        self.notes.push(format!("{why}; the graphics engine is stopped until the next start"));
        self.fifo.stop(self.card);
        self.card.mask(0x200, 0x1100, 0);
        self.card.rd(0x200);
        for c in self.channels.values_mut() {
            for j in core::mem::take(&mut c.jobs) {
                j.done.done(false);
            }
        }
    }
}
