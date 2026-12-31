//! The chip behind PCI Express: registers in memory, four rings of
//! descriptors. Not yet tried on hardware.
//!
//! From the Linux mt76 driver (mmio.c, dma.c, mt76x02_mmio.c,
//! mt76x02_mcu.c), Copyright (C) 2016 Felix Fietkau, BSD-3-Clause-Clear.

use alloc::vec::Vec;
use core::sync::atomic::{fence, Ordering};
use justdrv::{sleep_ms, Dma, Mmio, Status, E_BUSY, E_INVAL};
use mt76x2u_hw::{self as lib, desc, reg};

/// The registers and the windows into the chip's memory.
pub const BAR_SIZE: usize = 0x10_0000;

const DESC_BYTES: usize = 16;
/// Room for one frame to send, with its descriptor.
const TX_SLOT: usize = 2560;
const RX_SLOT: usize = 4096;
/// Longer than any frame: a chain of buffers that goes on is noise.
const RX_MOST: usize = 16384;

/// One ring: `count` descriptors and as many buffers.
struct Ring {
    desc: Dma,
    buf: Dma,
    /// Its registers: base, size, the driver's index, the chip's index.
    regs: u32,
    count: usize,
    slot: usize,
    next: usize,
}

impl Ring {
    fn new(regs: u32, count: usize, slot: usize) -> Option<Ring> {
        let low = |d: &Dma| d.phys() + d.len() as u64 <= 1 << 32;
        let desc = Dma::new(count * DESC_BYTES).filter(low)?;
        let buf = Dma::new(count * slot).filter(low)?;
        Some(Ring { desc, buf, regs, count, slot, next: 0 })
    }

    fn put(&self, i: usize, word: usize, v: u32) {
        self.desc.write(i * DESC_BYTES + word * 4, v);
    }

    fn get(&self, i: usize, word: usize) -> u32 {
        self.desc.read(i * DESC_BYTES + word * 4)
    }

    fn address(&self, i: usize) -> u32 {
        (self.buf.phys() + (i * self.slot) as u64) as u32
    }

    fn data(&self, i: usize) -> &mut [u8] {
        &mut self.buf.as_mut_slice()[i * self.slot..(i + 1) * self.slot]
    }

    /// Gives descriptor `i` to the chip, to receive into.
    fn offer(&self, i: usize) {
        self.put(i, 0, self.address(i));
        self.put(i, 2, 0);
        self.put(i, 3, 0);
        fence(Ordering::SeqCst);
        self.put(i, 1, desc::first(self.slot, false));
    }
}

pub struct Rings {
    io: Mmio,
    data: Ring,
    commands: Ring,
    rx: Ring,
    answers: Ring,
    /// The first buffers of a frame longer than one.
    part: Vec<u8>,
}

impl Rings {
    pub fn new(io: Mmio) -> Option<Rings> {
        Some(Rings {
            io,
            // Queue 0 is best effort, 8 the firmware's.
            data: Ring::new(reg::TX_RING, 64, TX_SLOT)?,
            commands: Ring::new(reg::TX_RING + 8 * 16, 32, 256)?,
            rx: Ring::new(reg::RX_RING, 64, RX_SLOT)?,
            answers: Ring::new(reg::RX_RING + 16, 32, RX_SLOT)?,
            part: Vec::new(),
        })
    }

    pub fn rd(&self, r: u32) -> u32 {
        self.io.read32(lib::mmio_addr(r) as usize)
    }

    pub fn wr(&self, r: u32, v: u32) {
        self.io.write32(lib::mmio_addr(r) as usize, v);
    }

    /// Tells the chip where the rings are. Its DMA must be off.
    pub fn attach(&mut self) {
        self.wr(reg::WPDMA_RST_IDX, !0);
        for tx in [&self.data, &self.commands] {
            for i in 0..tx.count {
                tx.put(i, 1, desc::DONE);
            }
        }
        for rx in [&self.rx, &self.answers] {
            (0..rx.count).for_each(|i| rx.offer(i));
        }
        fence(Ordering::SeqCst);
        let io = &self.io;
        for q in [&mut self.data, &mut self.commands, &mut self.rx, &mut self.answers] {
            let r = q.regs as usize;
            io.write32(r + 8, 0);
            io.write32(r + 12, 0);
            io.write32(r, q.desc.phys() as u32);
            io.write32(r + 4, q.count as u32);
            q.next = io.read32(r + 12) as usize % q.count;
        }
        for q in [&self.rx, &self.answers] {
            io.write32(q.regs as usize + 8, ((q.next + q.count - 1) % q.count) as u32);
        }
    }

    /// A descriptor the chip has finished with: waits up to 20 ms.
    fn room(&self, q: &Ring) -> Result<usize, Status> {
        for _ in 0..20 {
            if (q.next + 1) % q.count != self.io.read32(q.regs as usize + 12) as usize {
                return Ok(q.next);
            }
            sleep_ms(1);
        }
        Err(E_BUSY)
    }

    fn push(&mut self, commands: bool, bytes: &[u8], split: Option<usize>, info: u32) -> Result<(), Status> {
        let q = if commands { &self.commands } else { &self.data };
        if bytes.len() > q.slot {
            return Err(E_INVAL);
        }
        let i = self.room(q)?;
        q.data(i)[..bytes.len()].copy_from_slice(bytes);
        let (second, ctrl) = match split {
            Some(n) => (q.address(i) + n as u32, desc::two(n, bytes.len() - n)),
            None => (0, desc::first(bytes.len(), true)),
        };
        q.put(i, 0, q.address(i));
        q.put(i, 2, second);
        q.put(i, 3, info);
        fence(Ordering::SeqCst);
        q.put(i, 1, ctrl);
        fence(Ordering::SeqCst);
        let q = if commands { &mut self.commands } else { &mut self.data };
        q.next = (i + 1) % q.count;
        self.io.write32(q.regs as usize + 8, q.next as u32);
        Ok(())
    }

    /// A packet of [`lib::tx_packet`], `frame` bytes long without padding.
    pub fn send(&mut self, packet: &[u8], frame: usize) -> Result<(), Status> {
        let (info, body) = desc::frame(packet, frame);
        self.push(false, body, Some(lib::TXWI), info)
    }

    /// A message of [`lib::command`].
    pub fn command(&mut self, message: &[u8]) -> bool {
        let (info, body) = desc::message(message);
        self.push(true, body, None, info).is_ok()
    }

    /// The next finished buffer of a receive ring: its bytes, its info
    /// word, and whether the frame goes on in the next one.
    fn take(&mut self, answers: bool) -> Option<(Vec<u8>, u32, bool)> {
        let q = if answers { &mut self.answers } else { &mut self.rx };
        let i = q.next;
        let ctrl = q.get(i, 1);
        if ctrl & desc::DONE == 0 {
            return None;
        }
        fence(Ordering::SeqCst);
        let (len, more) = desc::received(ctrl);
        let out = q.data(i)[..len.min(q.slot)].to_vec();
        let info = q.get(i, 3);
        q.offer(i);
        fence(Ordering::SeqCst);
        q.next = (i + 1) % q.count;
        self.io.write32(q.regs as usize + 8, i as u32);
        Some((out, info, more))
    }

    /// Waits up to a second for the answer to command `seq`.
    pub fn answered(&mut self, seq: u8) -> bool {
        for _ in 0..1000 {
            while let Some((_, info, _)) = self.take(true) {
                if info >> 16 & 15 == seq as u32 {
                    return true;
                }
            }
            sleep_ms(1);
        }
        false
    }

    /// The next received frame, in the form of [`lib::rx_packet`].
    pub fn receive(&mut self) -> Option<Vec<u8>> {
        loop {
            let (bytes, _, more) = self.take(false)?;
            if self.part.len() + bytes.len() <= RX_MOST {
                self.part.extend_from_slice(&bytes);
            }
            if !more {
                let whole = core::mem::take(&mut self.part);
                return Some(desc::rx_frame(&whole));
            }
        }
    }

    /// Clears what was reported, then lets the next frame interrupt.
    pub fn rearm(&self) {
        self.wr(reg::INT_SOURCE, self.rd(reg::INT_SOURCE));
        self.wr(reg::INT_MASK, reg::INT_RX);
    }
}

/// For the interrupt handler: is it ours? Then silent until
/// [`Rings::rearm`].
pub fn interrupted(io: &Mmio) -> bool {
    let v = io.read32(reg::INT_SOURCE as usize);
    if v == !0 || v & io.read32(reg::INT_MASK as usize) == 0 {
        return false;
    }
    io.write32(reg::INT_MASK as usize, 0);
    true
}
