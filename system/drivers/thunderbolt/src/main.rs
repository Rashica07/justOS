//! Thunderbolt and USB4 host interface.
//!
//! The controller only moves the control packets, through a pair of rings;
//! what is said in them is the connection manager's (`thunderbolt_cm`). A
//! thread of its own runs it: taking over a dock takes a while, and nobody
//! waits for it.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{fence, AtomicBool, AtomicU32, Ordering};
use justdrv::{DeviceInfo, Dma, IrqLock, Mmio, Pci, Status, BUS_PCI, E_IO, E_NODEV, E_TIMEOUT, OK, RES_MEMORY};
use thunderbolt_cm::{packet, Link, Manager};

justdrv::driver! {
    name: "thunderbolt",
    version: "0.1.0",
    probe: probe,
    remove: remove,
}

const INTEL: u16 = 0x8086;

// Registers of the host interface; the control channel has the first ring
// of each kind.
const TX_RING: usize = 0x0_0000;
const RX_RING: usize = 0x0_8000;
const TX_OPTIONS: usize = 0x1_9800;
const RX_OPTIONS: usize = 0x2_9800;
const INTERRUPTS: usize = 0x3_8200;
const CAPS: usize = 0x3_9640;
const RESET: usize = 0x3_9898;
const FIRMWARE: usize = 0x3_9944;
const REGISTERS: usize = 0x4_0000;

const RING_ON: u32 = 1 << 31 | 1 << 30; // enabled, no framing of its own

// Intel's integrated controllers, in PCI configuration space.
const FIRMWARE_STATE: u16 = 0xc8;
const FIRMWARE_READY: u32 = 1 << 31;
const POWER: u16 = 0xfc;
const FORCE_POWER: u32 = 1 << 1;

const SLOTS: usize = 10;
const DESCRIPTOR: usize = 16;
const TX_BUFFERS: usize = 2 * SLOTS * DESCRIPTOR;
const RX_BUFFERS: usize = TX_BUFFERS + SLOTS * packet::MAX_FRAME;
const MEMORY: usize = RX_BUFFERS + SLOTS * packet::MAX_FRAME;

const DONE: u32 = 0x2 << 20;
const BAD: u32 = 0x5 << 20; // checksum, overrun
const POST: u32 = 0xc << 20;

/// The control channel: a ring out and a ring in, watched by polling.
struct Rings {
    regs: Mmio,
    /// Descriptors out, descriptors in, buffers out, buffers in.
    memory: Dma,
    sent: usize,
    received: usize,
}

impl Rings {
    fn start(regs: Mmio, memory: Dma) -> Rings {
        let r = Rings { regs, memory, sent: 0, received: 0 };
        r.stop();
        // What was never sent counts as done.
        for i in 0..SLOTS {
            r.memory.write(i * DESCRIPTOR + 8, DONE);
        }
        // One stays empty: a full ring would look like an empty one.
        (0..SLOTS - 1).for_each(|i| r.post(i));
        let phys = r.memory.phys();
        for (ring, options, at, size) in [
            (TX_RING, TX_OPTIONS, phys, SLOTS as u32),
            (RX_RING, RX_OPTIONS, phys + (SLOTS * DESCRIPTOR) as u64, (packet::MAX_FRAME as u32) << 16 | SLOTS as u32),
        ] {
            r.regs.write32(ring, at as u32);
            r.regs.write32(ring + 4, (at >> 32) as u32);
            r.regs.write32(ring + 12, size);
            // Any kind of packet.
            r.regs.write32(options + 4, if ring == RX_RING { u32::MAX } else { 0 });
            r.regs.write32(options, RING_ON);
        }
        r.regs.write32(RX_RING + 8, SLOTS as u32 - 1);
        r
    }

    fn stop(&self) {
        // No interrupts, whatever the firmware used.
        self.regs.write32(INTERRUPTS, 0);
        for (ring, options) in [(TX_RING, TX_OPTIONS), (RX_RING, RX_OPTIONS)] {
            self.regs.write32(options, 0);
            for word in [0, 4, 8, 12] {
                self.regs.write32(ring + word, 0);
            }
        }
        // Reading back: the writes have arrived.
        self.regs.read32(RX_OPTIONS);
    }

    /// Gives a buffer to the controller to receive into.
    fn post(&self, slot: usize) {
        let at = (SLOTS + slot) * DESCRIPTOR;
        self.memory.write(at, self.memory.phys() + (RX_BUFFERS + slot * packet::MAX_FRAME) as u64);
        self.memory.write(at + 12, 0u32);
        fence(Ordering::SeqCst);
        self.memory.write(at + 8, POST);
    }
}

impl Link for Rings {
    fn send(&mut self, kind: u8, words: &[u32]) {
        let mut frame = [0; packet::MAX_FRAME];
        let len = packet::encode(words, &mut frame);
        if len == 0 {
            return;
        }
        let slot = self.sent;
        let next = (slot + 1) % SLOTS;
        // The one after must be free too; if the ring is stuck the packet is
        // dropped, and whoever sent it hears no answer.
        let free = |i: usize| self.memory.read::<u32>(i * DESCRIPTOR + 8) & DONE != 0;
        if !justdrv::wait_until(20, || free(slot) && free(next)) {
            return;
        }
        let buffer = TX_BUFFERS + slot * packet::MAX_FRAME;
        for (i, b) in frame[..len].iter().enumerate() {
            self.memory.write(buffer + i, *b);
        }
        let at = slot * DESCRIPTOR;
        self.memory.write(at, self.memory.phys() + buffer as u64);
        self.memory.write(at + 12, 0u32);
        // The kind goes at both ends of the frame.
        self.memory.write(at + 8, len as u32 | (kind as u32) << 12 | (kind as u32) << 16 | POST);
        fence(Ordering::SeqCst);
        self.sent = next;
        self.regs.write32(TX_RING + 8, (next as u32) << 16);
    }

    fn receive(&mut self) -> Option<(u8, Vec<u32>)> {
        loop {
            let slot = self.received;
            let state = self.memory.read::<u32>((SLOTS + slot) * DESCRIPTOR + 8);
            if state & DONE == 0 {
                return None;
            }
            fence(Ordering::SeqCst);
            let len = (state as usize & 0xfff).min(packet::MAX_FRAME);
            let buffer = RX_BUFFERS + slot * packet::MAX_FRAME;
            let words = packet::decode(&self.memory.as_slice()[buffer..buffer + len]);
            // The empty place moves on by one.
            self.post((slot + SLOTS - 1) % SLOTS);
            self.memory.write((SLOTS + slot) * DESCRIPTOR + 8, 0u32);
            fence(Ordering::SeqCst);
            self.regs.write32(RX_RING + 8, slot as u32);
            self.received = (slot + 1) % SLOTS;
            if let (Some(words), 0) = (words, state & BAD) {
                return Some(((state >> 12) as u8 & 0xf, words));
            }
        }
    }

    fn now_ms(&self) -> u64 {
        justdrv::time_ms()
    }
    fn sleep_ms(&self, ms: u64) {
        justdrv::sleep_ms(ms);
    }
    fn relax(&self) {
        justdrv::yield_now();
    }
    fn log(&self, line: core::fmt::Arguments<'_>) {
        justdrv::info!("thunderbolt: {line}");
    }
}

// What the thread is asked to do.
const RUN: u32 = 0;
const PAUSE: u32 = 1;
const STOP: u32 = 2;

struct Controller {
    pci: Pci,
    regs: Mmio,
    /// An Intel one inside the processor, to be kept powered.
    integrated: bool,
    wanted: AtomicU32,
    /// The rings are down and the thread touches nothing.
    idle: AtomicBool,
}

static CONTROLLERS: IrqLock<Vec<(u32, usize)>> = IrqLock::new(Vec::new());

impl Controller {
    fn power(&self, on: bool) -> bool {
        if !self.integrated {
            return true;
        }
        let v = self.pci.read32(POWER);
        if !on {
            self.pci.write32(POWER, v & !FORCE_POWER);
            return true;
        }
        self.pci.write32(POWER, v & 0x00ff_ffff | 0x22 << 24 | FORCE_POWER);
        justdrv::wait_until(1050, || self.pci.read32(FIRMWARE_STATE) & FIRMWARE_READY != 0)
    }

    /// Resets the host's router, where the host interface can (version 2).
    fn reset(&self) -> bool {
        if self.regs.read32(CAPS) >> 16 & 0xff < 0x40 {
            return false;
        }
        self.regs.write32(RESET, 1);
        justdrv::sleep_ms(100);
        justdrv::wait_until(500, || self.regs.read32(RESET) & 1 == 0)
    }

    /// Runs the connection manager until told otherwise.
    fn manage(&self) {
        if !self.power(true) {
            justdrv::warn!("thunderbolt: the controller did not power up");
            return;
        }
        let reset = self.reset();
        let Some(memory) = Dma::new(MEMORY) else {
            justdrv::error!("thunderbolt: no memory for the rings");
            return;
        };
        let mut manager = Manager::new(Rings::start(self.regs, memory));
        match manager.start(!reset) {
            Ok(()) => {
                justdrv::info!("thunderbolt: {} routers behind the host's", manager.routers.len() - 1);
                while self.wanted.load(Ordering::Acquire) == RUN {
                    if !manager.poll() {
                        justdrv::sleep_ms(20);
                    }
                }
            }
            Err(e) => justdrv::error!("thunderbolt: the host's router does not answer: {e:?}"),
        }
        manager.link.stop();
        self.power(false);
    }

    /// Has the thread leave the controller alone.
    fn quiet(&self, wanted: u32) -> bool {
        self.wanted.store(wanted, Ordering::Release);
        // It may be in the middle of taking over a dock.
        justdrv::wait_until(10_000, || self.idle.load(Ordering::Acquire))
    }
}

unsafe extern "C" fn worker(ctx: *mut c_void) {
    // SAFETY: the Controller probe gave as context; never freed.
    let c = unsafe { &*(ctx as *const Controller) };
    loop {
        c.idle.store(false, Ordering::Release);
        if c.wanted.load(Ordering::Acquire) == RUN {
            c.manage();
        }
        c.idle.store(true, Ordering::Release);
        // After a failure too: sleeping and waking up tries again.
        let mut was = RUN;
        loop {
            let now = c.wanted.load(Ordering::Acquire);
            if now == STOP {
                return;
            }
            if was == PAUSE && now == RUN {
                break;
            }
            was = now;
            justdrv::sleep_ms(50);
        }
    }
}

/// Whether the firmware makes the tunnels by itself: from Tiger
/// Lake on it says so, from Lunar Lake on it never does.
fn firmware_manages(dev: &DeviceInfo, regs: &Mmio) -> bool {
    match (dev.vendor, dev.device) {
        (INTEL, 0xa833 | 0xa834 | 0xe333 | 0xe334 | 0xe433 | 0xe434 | 0x4d33 | 0x5781 | 0x5784) => false,
        (INTEL, _) => justdrv::wait_until(10, || regs.read32(FIRMWARE) >> 31 != 0),
        _ => false,
    }
}

/// Intel's inside the processor, from Tiger Lake on.
fn integrated(dev: &DeviceInfo) -> bool {
    let models = [
        0x9a1b, 0x9a1d, 0x9a1f, 0x9a21, 0x463e, 0x466d, 0xa73e, 0xa76d, 0x7eb2, 0x7ec2, 0x7ec3, 0xa833, 0xa834, 0xe333, 0xe334, 0xe433,
        0xe434, 0x4d33,
    ];
    dev.vendor == INTEL && models.contains(&dev.device)
}

fn probe(dev: &DeviceInfo) -> Status {
    let bar = dev.resources[0];
    if dev.bus != BUS_PCI || bar.kind != RES_MEMORY || bar.base == 0 || bar.size < REGISTERS as u64 {
        return E_NODEV;
    }
    if dev.vendor == INTEL && matches!(dev.device, 0x8a0d | 0x8a17) {
        justdrv::info!("thunderbolt: Ice Lake's firmware makes the tunnels, left to it");
        return E_NODEV;
    }
    let pci = Pci(dev.id);
    pci.enable(false, true, true);
    let Some(regs) = Mmio::map(bar.base, REGISTERS) else { return E_NODEV };
    let c = Box::new(Controller { pci, regs, integrated: integrated(dev), wanted: AtomicU32::new(RUN), idle: AtomicBool::new(true) });
    let before = if c.integrated { pci.read32(POWER) } else { 0 };
    if !c.power(true) {
        justdrv::warn!("thunderbolt: the controller did not power up");
        pci.write32(POWER, before);
        return E_IO;
    }
    if firmware_manages(dev, &regs) {
        justdrv::info!("thunderbolt: the firmware makes the tunnels, left to it");
        if c.integrated {
            pci.write32(POWER, before);
        }
        return E_NODEV;
    }
    let ctx = Box::leak(c) as *const Controller as *mut c_void;
    let status = justdrv::spawn("thunderbolt", worker, ctx);
    if status != OK {
        return status;
    }
    CONTROLLERS.lock().push((dev.id, ctx as usize));
    justdrv::power_hooks(dev.id, ctx, Some(suspend), resume);
    OK
}

unsafe extern "C" fn suspend(ctx: *mut c_void) -> Status {
    // SAFETY: the Controller probe gave as context; never freed.
    let c = unsafe { &*(ctx as *const Controller) };
    if c.quiet(PAUSE) {
        return OK;
    }
    c.wanted.store(RUN, Ordering::Release);
    E_TIMEOUT
}

unsafe extern "C" fn resume(ctx: *mut c_void) -> Status {
    // SAFETY: the Controller probe gave as context; never freed.
    let c = unsafe { &*(ctx as *const Controller) };
    c.wanted.store(RUN, Ordering::Release);
    OK
}

fn remove(device: u32) {
    let mut all = CONTROLLERS.lock();
    let Some(i) = all.iter().position(|c| c.0 == device) else { return };
    let (_, ctx) = all.swap_remove(i);
    drop(all);
    // SAFETY: a Controller leaked by probe.
    let c = unsafe { &*(ctx as *const Controller) };
    if !c.quiet(STOP) {
        justdrv::warn!("thunderbolt: the controller is still busy");
    }
}
