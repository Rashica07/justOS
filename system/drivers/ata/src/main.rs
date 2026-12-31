//! ATA/IDE disk driver.
//!
//! Drives every hard disk on the two channels of an IDE controller, in
//! compatibility (legacy ports) or native (PCI BARs) mode, with 28- and
//! 48-bit addressing. When the controller has a bus master (BAR 4) and the
//! disk can do DMA, transfers go through a 64 KiB buffer the controller
//! fills or empties by itself, and other threads run meanwhile; otherwise,
//! or after a DMA error, they use programmed I/O, which is slow but works on
//! every controller and in every emulator. Completion is polled.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use justdrv::{port, BlockDesc, DeviceInfo, Dma, Mutex, Status, BLOCK_READONLY, E_INVAL, E_IO, E_NODEV, E_TIMEOUT, OK, RES_IO};
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};

justdrv::driver! {
    name: "ata",
    version: "1.2.0",
    probe: probe,
}

// Register offsets from the command block base.
const DATA: u16 = 0;
const ERROR: u16 = 1;
const COUNT: u16 = 2;
const LBA0: u16 = 3;
const LBA1: u16 = 4;
const LBA2: u16 = 5;
const DRIVE: u16 = 6;
const STATUS: u16 = 7;
const COMMAND: u16 = 7;

const BSY: u8 = 0x80;
const DF: u8 = 0x20;
const DRQ: u8 = 0x08;
const ERR: u8 = 0x01;

const CMD_READ: u8 = 0x20;
const CMD_READ_EXT: u8 = 0x24;
const CMD_WRITE: u8 = 0x30;
const CMD_WRITE_EXT: u8 = 0x34;
const CMD_FLUSH: u8 = 0xE7;
const CMD_FLUSH_EXT: u8 = 0xEA;
const CMD_PACKET: u8 = 0xA0;
const CMD_IDENTIFY_PACKET: u8 = 0xA1;
const CMD_IDENTIFY: u8 = 0xEC;
const ATAPI_SECTOR: usize = 2048;
const CMD_STANDBY_IMMEDIATE: u8 = 0xE0;
const CMD_READ_DMA: u8 = 0xC8;
const CMD_READ_DMA_EXT: u8 = 0x25;
const CMD_WRITE_DMA: u8 = 0xCA;
const CMD_WRITE_DMA_EXT: u8 = 0x35;
const CMD_SET_FEATURES: u8 = 0xEF;
const FEATURE_TRANSFER_MODE: u8 = 0x03;

// Bus master registers, from the channel's base in BAR 4.
const BM_COMMAND: u16 = 0;
const BM_STATUS: u16 = 2;
const BM_PRDT: u16 = 4;
const BM_START: u8 = 0x01;
/// The controller writes to memory (a disk read).
const BM_TO_MEMORY: u8 = 0x08;
const BM_ACTIVE: u8 = 0x01;
const BM_ERROR: u8 = 0x02;
const BM_IRQ: u8 = 0x04;
/// "Drive 0/1 can do DMA" bits, kept when the status is written.
const BM_CAPABLE: u8 = 0x60;

/// Sectors per DMA transfer (the size of the buffer).
const DMA_SECTORS: u32 = 128;

/// A channel's bus master: its registers, the table describing the buffer
/// and the buffer.
struct BusMaster {
    base: u16,
    prdt: Dma,
    buf: Dma,
}

struct Channel {
    base: u16,
    ctrl: u16,
    bm: Option<BusMaster>,
}

struct Disk {
    channel: &'static Mutex<Channel>,
    slave: bool,
    lba48: bool,
    atapi: bool,
    sectors: u64,
    /// Transfers use the bus master (until one fails).
    dma: AtomicBool,
}

enum Identify {
    Ata([u16; 256]),
    Atapi([u16; 256]),
}

/// How long [`poll`] keeps the processor before letting other threads run.
const POLL_SPIN_MS: u64 = 20;

/// Like [`justdrv::wait_until`], but lets other threads run when the drive
/// is slow. Not at once: the caller holds the volume's lock, which every
/// file system call waits for, and with many threads ready its turn would
/// come back long after the transfer ended.
fn poll(timeout_ms: u64, mut cond: impl FnMut() -> bool) -> bool {
    let start = justdrv::time_ms();
    loop {
        if cond() {
            return true;
        }
        let waited = justdrv::time_ms().saturating_sub(start);
        if waited >= timeout_ms {
            return cond();
        }
        if waited >= POLL_SPIN_MS {
            justdrv::yield_now();
        } else {
            // A pause between looks that is neither `pause` nor a port
            // access: both cost an emulator its global lock, which the
            // transfer itself needs.
            for i in 0..64u32 {
                core::hint::black_box(i);
            }
        }
    }
}

impl BusMaster {
    fn new(base: u16) -> Option<BusMaster> {
        Some(BusMaster { base, prdt: Dma::new(4096)?, buf: Dma::new(DMA_SECTORS as usize * 512)? })
    }

    /// Describes the first `bytes` of the buffer (entries that do not cross
    /// a 64 KiB boundary, the last one marked) and stops the bus master.
    fn prepare(&self, bytes: usize, write: bool) {
        let mut phys = self.buf.phys();
        let end = phys + bytes as u64;
        let mut i = 0;
        while phys < end {
            let next = ((phys >> 16) + 1) << 16;
            let len = next.min(end) - phys;
            let last = next >= end;
            self.prdt.write::<u32>(i * 8, phys as u32);
            // A length of 0 means 64 KiB.
            self.prdt.write::<u32>(i * 8 + 4, (len as u32 & 0xFFFF) | if last { 1 << 31 } else { 0 });
            phys += len;
            i += 1;
        }
        let dir = if write { 0 } else { BM_TO_MEMORY };
        port::outb(self.base + BM_COMMAND, dir);
        let st = port::inb(self.base + BM_STATUS);
        port::outb(self.base + BM_STATUS, (st & BM_CAPABLE) | BM_ERROR | BM_IRQ);
        port::outl(self.base + BM_PRDT, self.prdt.phys() as u32);
    }

    /// Starts the transfer the drive was just told about and waits for it.
    fn run(&self, ch: &Channel, write: bool) -> Status {
        let dir = if write { 0 } else { BM_TO_MEMORY };
        port::outb(self.base + BM_COMMAND, dir | BM_START);
        let mut st = 0;
        let ended = poll(10_000, || {
            st = port::inb(self.base + BM_STATUS);
            st & BM_ACTIVE == 0 || st & BM_ERROR != 0
        });
        let drive = if ended { ch.wait_not_busy(5000) } else { Err(E_TIMEOUT) };
        port::outb(self.base + BM_COMMAND, dir);
        port::outb(self.base + BM_STATUS, (st & BM_CAPABLE) | BM_ERROR | BM_IRQ);
        match drive {
            Err(e) => e,
            Ok(s) if s & (ERR | DF) != 0 || st & BM_ERROR != 0 => E_IO,
            Ok(_) => OK,
        }
    }
}

impl Channel {
    fn status(&self) -> u8 {
        port::inb(self.base + STATUS)
    }

    /// ~400 ns: four reads of the alternate status register.
    fn delay(&self) {
        for _ in 0..4 {
            port::inb(self.ctrl);
        }
    }

    fn wait_not_busy(&self, timeout_ms: u64) -> Result<u8, Status> {
        let mut status = 0;
        if justdrv::wait_until(timeout_ms, || {
            status = self.status();
            status & BSY == 0
        }) {
            Ok(status)
        } else {
            Err(E_TIMEOUT)
        }
    }

    /// Waits until the drive has data for us (or wants data).
    fn wait_drq(&self) -> Result<(), Status> {
        let status = self.wait_not_busy(5000)?;
        if status & (ERR | DF) != 0 {
            return Err(E_IO);
        }
        if status & DRQ == 0 {
            let mut s = 0;
            if !justdrv::wait_until(1000, || {
                s = self.status();
                s & (DRQ | ERR | DF) != 0
            }) {
                return Err(E_TIMEOUT);
            }
            if s & (ERR | DF) != 0 {
                return Err(E_IO);
            }
        }
        Ok(())
    }

    fn select(&self, slave: bool, high_bits: u8) {
        port::outb(self.base + DRIVE, 0xE0 | (slave as u8) << 4 | (high_bits & 0x0F));
        self.delay();
    }

    fn setup(&self, slave: bool, lba: u64, count: u32, lba48: bool) {
        if lba48 {
            self.select(slave, 0);
            port::outb(self.base + COUNT, (count >> 8) as u8);
            port::outb(self.base + LBA0, (lba >> 24) as u8);
            port::outb(self.base + LBA1, (lba >> 32) as u8);
            port::outb(self.base + LBA2, (lba >> 40) as u8);
            port::outb(self.base + COUNT, count as u8);
            port::outb(self.base + LBA0, lba as u8);
            port::outb(self.base + LBA1, (lba >> 8) as u8);
            port::outb(self.base + LBA2, (lba >> 16) as u8);
        } else {
            self.select(slave, (lba >> 24) as u8);
            port::outb(self.base + COUNT, count as u8);
            port::outb(self.base + LBA0, lba as u8);
            port::outb(self.base + LBA1, (lba >> 8) as u8);
            port::outb(self.base + LBA2, (lba >> 16) as u8);
        }
    }

    /// Picks the fastest DMA mode the drive offers (Ultra DMA, else
    /// multiword DMA); false if it has none or refuses.
    fn set_dma_mode(&self, slave: bool, id: &[u16; 256]) -> bool {
        if id[49] & (1 << 8) == 0 {
            return false;
        }
        let udma = id[88] & 0x7F;
        let mwdma = id[63] & 0x07;
        let mode = if id[53] & (1 << 2) != 0 && udma != 0 {
            0x40 | (15 - udma.leading_zeros()) as u8
        } else if mwdma != 0 {
            0x20 | (15 - mwdma.leading_zeros()) as u8
        } else {
            return false;
        };
        self.select(slave, 0);
        port::outb(self.base + ERROR, FEATURE_TRANSFER_MODE);
        port::outb(self.base + COUNT, mode);
        port::outb(self.base + COMMAND, CMD_SET_FEATURES);
        self.delay();
        matches!(self.wait_not_busy(2000), Ok(s) if s & (ERR | DF) == 0)
    }

    /// IDENTIFY DEVICE or IDENTIFY PACKET DEVICE (ATAPI).
    fn identify(&self, slave: bool) -> Option<Identify> {
        self.select(slave, 0);
        port::outb(self.base + COUNT, 0);
        port::outb(self.base + LBA0, 0);
        port::outb(self.base + LBA1, 0);
        port::outb(self.base + LBA2, 0);
        port::outb(self.base + COMMAND, CMD_IDENTIFY);
        self.delay();
        if self.status() == 0 {
            return None; // no drive
        }
        let _ = self.wait_not_busy(2000);
        let lba1 = port::inb(self.base + LBA1);
        let lba2 = port::inb(self.base + LBA2);
        if lba1 == 0x14 && lba2 == 0xEB {
            // ATAPI optical drive (CD/DVD/Blu-ray).
            self.select(slave, 0);
            port::outb(self.base + COMMAND, CMD_IDENTIFY_PACKET);
            self.delay();
            self.wait_not_busy(2000).ok()?;
            self.wait_drq().ok()?;
            let mut words = [0u16; 256];
            port::insw(self.base + DATA, &mut words);
            return Some(Identify::Atapi(words));
        }
        if lba1 != 0 || lba2 != 0 {
            return None;
        }
        self.wait_drq().ok()?;
        let mut words = [0u16; 256];
        port::insw(self.base + DATA, &mut words);
        Some(Identify::Ata(words))
    }

    /// Sends a 12-byte ATAPI PACKET command in PIO mode and reads `out` bytes.
    fn packet_read(&self, slave: bool, cdb: &[u8; 12], out: &mut [u8]) -> Status {
        if let Err(e) = self.wait_not_busy(5000) {
            return e;
        }
        self.select(slave, 0);
        port::outb(self.base + ERROR, 0); // PIO
        let limit = out.len().min(0xFFFE);
        port::outb(self.base + LBA1, limit as u8);
        port::outb(self.base + LBA2, (limit >> 8) as u8);
        port::outb(self.base + COMMAND, CMD_PACKET);
        self.delay();
        if let Err(e) = self.wait_drq() {
            return e;
        }
        let mut pkt = [0u16; 6];
        for i in 0..6 {
            pkt[i] = u16::from_le_bytes([cdb[i * 2], cdb[i * 2 + 1]]);
        }
        port::outsw(self.base + DATA, &pkt);

        if out.is_empty() {
            // No data: the status comes at once, or when the drive is done.
            self.delay();
            return match self.wait_not_busy(10_000) {
                Ok(st) if st & (ERR | DF) != 0 => E_IO,
                Ok(_) => OK,
                Err(e) => e,
            };
        }
        let mut done = 0usize;
        while done < out.len() {
            let st = match self.wait_not_busy(10_000) {
                Ok(s) => s,
                Err(e) => return e,
            };
            if st & (ERR | DF) != 0 {
                return E_IO;
            }
            if st & DRQ == 0 {
                break;
            }
            let chunk = ((port::inb(self.base + LBA2) as usize) << 8) | port::inb(self.base + LBA1) as usize;
            if chunk == 0 {
                return E_IO;
            }
            let words_n = chunk.div_ceil(2);
            let mut tmp = [0u16; 1024];
            let mut left = words_n;
            while left > 0 {
                let take = left.min(tmp.len());
                port::insw(self.base + DATA, &mut tmp[..take]);
                for &w in &tmp[..take] {
                    if done < out.len() {
                        out[done] = w as u8;
                        done += 1;
                    }
                    if done < out.len() {
                        out[done] = (w >> 8) as u8;
                        done += 1;
                    }
                }
                left -= take;
            }
        }
        OK
    }
}

impl Disk {
    fn transfer(&self, lba: u64, count: u32, buf: *mut u8, write: bool) -> Status {
        if count == 0 || lba + count as u64 > self.sectors {
            return E_INVAL;
        }
        let ch = self.channel.lock();
        if self.atapi {
            if write {
                return E_INVAL;
            }
            for i in 0..count {
                let blk = (lba + i as u64) as u32;
                let cdb = [
                    0x28, // READ(10)
                    0,
                    (blk >> 24) as u8,
                    (blk >> 16) as u8,
                    (blk >> 8) as u8,
                    blk as u8,
                    0,
                    0,
                    1,
                    0,
                    0,
                    0,
                ];
                // SAFETY: caller passes a buffer of `count` 2048-byte sectors.
                let slice = unsafe { core::slice::from_raw_parts_mut(buf.add(i as usize * ATAPI_SECTOR), ATAPI_SECTOR) };
                let st = ch.packet_read(self.slave, &cdb, slice);
                if st != OK {
                    return st;
                }
            }
            return OK;
        }
        if let Some(bm) = ch.bm.as_ref().filter(|_| self.dma.load(Ordering::Relaxed)) {
            let st = self.transfer_dma(&ch, bm, lba, count, buf, write);
            if st == OK {
                return OK;
            }
            justdrv::warn!("DMA {} at sector {lba} failed ({st}): programmed I/O from now on", if write { "write" } else { "read" });
            self.dma.store(false, Ordering::Relaxed);
        }
        self.transfer_pio(&ch, lba, count, buf, write)
    }

    fn transfer_dma(&self, ch: &Channel, bm: &BusMaster, lba: u64, count: u32, buf: *mut u8, write: bool) -> Status {
        let mut done = 0u32;
        while done < count {
            let n = (count - done).min(DMA_SECTORS);
            let at = lba + done as u64;
            let bytes = n as usize * 512;
            // SAFETY: the kernel passes a buffer of `count` sectors.
            let part = unsafe { core::slice::from_raw_parts_mut(buf.add(done as usize * 512), bytes) };
            if write {
                bm.buf.as_mut_slice()[..bytes].copy_from_slice(part);
            }
            let lba48 = self.lba48 && at + n as u64 > 1 << 28;
            if let Err(e) = ch.wait_not_busy(5000) {
                return e;
            }
            bm.prepare(bytes, write);
            ch.setup(self.slave, at, n, lba48);
            port::outb(
                ch.base + COMMAND,
                match (write, lba48) {
                    (false, false) => CMD_READ_DMA,
                    (false, true) => CMD_READ_DMA_EXT,
                    (true, false) => CMD_WRITE_DMA,
                    (true, true) => CMD_WRITE_DMA_EXT,
                },
            );
            let st = bm.run(ch, write);
            if st != OK {
                return st;
            }
            if !write {
                part.copy_from_slice(&bm.buf.as_slice()[..bytes]);
            }
            done += n;
        }
        OK
    }

    fn transfer_pio(&self, ch: &Channel, lba: u64, count: u32, buf: *mut u8, write: bool) -> Status {
        let mut done = 0u32;
        while done < count {
            let lba48 = self.lba48 && (lba + done as u64 + 256 > 1 << 28 || count - done > 256);
            let n = (count - done).min(if lba48 { 65536 } else { 256 });
            if let Err(e) = ch.wait_not_busy(5000) {
                return e;
            }
            ch.setup(self.slave, lba + done as u64, n & 0xFFFF, lba48);
            let cmd = match (write, lba48) {
                (false, false) => CMD_READ,
                (false, true) => CMD_READ_EXT,
                (true, false) => CMD_WRITE,
                (true, true) => CMD_WRITE_EXT,
            };
            port::outb(ch.base + COMMAND, cmd);
            for i in 0..n {
                if let Err(e) = ch.wait_drq() {
                    justdrv::warn!(
                        "{} sector {}: error {:#x}",
                        if write { "write" } else { "read" },
                        lba + (done + i) as u64,
                        port::inb(ch.base + ERROR)
                    );
                    return e;
                }
                // SAFETY: the kernel passes a buffer of `count` sectors.
                let words = unsafe { core::slice::from_raw_parts_mut(buf.add((done + i) as usize * 512) as *mut u16, 256) };
                if write {
                    port::outsw(ch.base + DATA, words);
                } else {
                    port::insw(ch.base + DATA, words);
                }
                ch.delay();
            }
            done += n;
        }
        if write {
            if let Err(e) = ch.wait_not_busy(5000) {
                return e;
            }
        }
        OK
    }

    fn flush(&self) -> Status {
        let ch = self.channel.lock();
        self.flush_locked(&ch)
    }

    fn flush_locked(&self, ch: &Channel) -> Status {
        ch.select(self.slave, 0);
        port::outb(ch.base + COMMAND, if self.lba48 { CMD_FLUSH_EXT } else { CMD_FLUSH });
        ch.delay();
        // Emptying the cache takes milliseconds (a disk writes it out, an
        // emulator has its host sync the image file), and programs fsync
        // many times a second: after a short look the drive is asked once
        // a millisecond, rather than in a loop that keeps the processor
        // (and an emulator's global lock, which finishing the flush needs).
        let start = justdrv::time_ms();
        let mut status = 0;
        let idle = poll(1, || {
            status = ch.status();
            status & BSY == 0
        }) || loop {
            justdrv::sleep_ms(1);
            status = ch.status();
            if status & BSY == 0 {
                break true;
            }
            if justdrv::time_ms().saturating_sub(start) >= 30_000 {
                break false;
            }
        };
        match idle {
            true if status & ERR == 0 => OK,
            true => E_IO,
            false => E_TIMEOUT,
        }
    }
}

/// The channels and disks of one controller, for sleep.
struct Controller {
    channels: Vec<&'static Mutex<Channel>>,
    disks: Vec<&'static Disk>,
}

/// Before sleep: the disks write out their caches and park their heads.
unsafe extern "C" fn suspend(ctx: *mut c_void) -> Status {
    // SAFETY: ctx is the Controller registered with the hooks.
    let c = unsafe { &*(ctx as *const Controller) };
    for d in c.disks.iter().filter(|d| !d.atapi) {
        let ch = d.channel.lock();
        let st = d.flush_locked(&ch);
        if st != OK {
            return st;
        }
        ch.select(d.slave, 0);
        port::outb(ch.base + COMMAND, CMD_STANDBY_IMMEDIATE);
        let _ = ch.wait_not_busy(10_000);
    }
    OK
}

/// After sleep: each channel is reset and waits for its disks to spin up;
/// interrupts stay off (we poll).
unsafe extern "C" fn resume(ctx: *mut c_void) -> Status {
    // SAFETY: as in suspend.
    let c = unsafe { &*(ctx as *const Controller) };
    let mut status = OK;
    for ch in &c.channels {
        let ch = ch.lock();
        port::outb(ch.ctrl, 0x06); // software reset, interrupts off
        justdrv::sleep_ms(1);
        port::outb(ch.ctrl, 0x02);
        justdrv::sleep_ms(2);
        if ch.status() != 0xFF && ch.wait_not_busy(31_000).is_err() {
            status = E_TIMEOUT;
        }
    }
    status
}

unsafe extern "C" fn read(ctx: *mut c_void, lba: u64, count: u32, buf: *mut u8) -> Status {
    // SAFETY: ctx is the Disk registered with this descriptor.
    unsafe { &*(ctx as *const Disk) }.transfer(lba, count, buf, false)
}

unsafe extern "C" fn write(ctx: *mut c_void, lba: u64, count: u32, buf: *mut u8) -> Status {
    // SAFETY: as in read.
    unsafe { &*(ctx as *const Disk) }.transfer(lba, count, buf, true)
}

unsafe extern "C" fn flush(ctx: *mut c_void) -> Status {
    // SAFETY: as in read.
    unsafe { &*(ctx as *const Disk) }.flush()
}

fn model(words: &[u16; 256]) -> String {
    let mut s = String::new();
    for w in &words[27..47] {
        for b in [(w >> 8) as u8, *w as u8] {
            if b.is_ascii_graphic() || b == b' ' {
                s.push(b as char);
            }
        }
    }
    String::from(s.trim())
}

fn probe(dev: &DeviceInfo) -> Status {
    if dev.class != 0x01 || dev.subclass != 0x01 {
        return E_NODEV;
    }
    let io = |i: usize| (dev.resources[i].kind == RES_IO && dev.resources[i].base != 0).then_some(dev.resources[i].base as u16);
    // prog-if bit 0/2: channel in native mode, ports in the BARs.
    let primary = if dev.prog_if & 1 != 0 { (io(0), io(1).map(|p| p + 2)) } else { (Some(0x1F0), Some(0x3F6)) };
    let secondary = if dev.prog_if & 4 != 0 { (io(2), io(3).map(|p| p + 2)) } else { (Some(0x170), Some(0x376)) };
    // BAR 4: the bus master's registers, 8 bytes per channel.
    let bm_base = io(4);
    justdrv::Pci(dev.id).enable(true, false, bm_base.is_some());

    let mut found = 0;
    let mut ctl = Controller { channels: Vec::new(), disks: Vec::new() };
    for (i, (base, ctrl)) in [primary, secondary].into_iter().enumerate() {
        let (Some(base), Some(ctrl)) = (base, ctrl) else { continue };
        let channel = Channel { base, ctrl, bm: None };
        if channel.status() == 0xFF {
            continue; // floating bus: nothing attached
        }
        port::outb(ctrl, 0x02); // no interrupts: we poll
        let channel = Channel { bm: bm_base.and_then(|b| BusMaster::new(b + 8 * i as u16)), ..channel };
        let channel: &'static Mutex<Channel> = Box::leak(Box::new(Mutex::new(channel)));
        ctl.channels.push(channel);
        for slave in [false, true] {
            let Some(ident) = channel.lock().identify(slave) else { continue };
            match ident {
                Identify::Atapi(id) => {
                    let drive_name = model(&id);
                    let tur_cdb = [0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]; // TEST UNIT READY
                    let cap_cdb = [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]; // READ CAPACITY(10)
                    let mut cap = [0u8; 8];
                    let sense_cdb = [0x03, 0, 0, 0, 18, 0, 0, 0, 0, 0, 0, 0]; // REQUEST SENSE
                    // A disc that is spinning up gets a few seconds; an empty
                    // drive says so, and is not waited for.
                    for _ in 0..8 {
                        if channel.lock().packet_read(slave, &tur_cdb, &mut []) == OK {
                            break;
                        }
                        let mut sense = [0u8; 18];
                        if channel.lock().packet_read(slave, &sense_cdb, &mut sense) != OK {
                            break;
                        }
                        match (sense[2] & 0xF, sense[12]) {
                            (6, _) => {} // tells of the reset: ask again
                            (2, 0x04) => justdrv::sleep_ms(500),
                            _ => break,
                        }
                    }
                    let sectors = if (0..3).any(|_| channel.lock().packet_read(slave, &cap_cdb, &mut cap) == OK) {
                        let last = u32::from_be_bytes([cap[0], cap[1], cap[2], cap[3]]) as u64;
                        let blk = u32::from_be_bytes([cap[4], cap[5], cap[6], cap[7]]);
                        if blk == ATAPI_SECTOR as u32 { last + 1 } else { 0 }
                    } else {
                        0
                    };
                    if sectors == 0 {
                        justdrv::info!("{} {}: optical drive ({drive_name}), no disc", if i == 0 { "primary" } else { "secondary" }, if slave { "slave" } else { "master" });
                        continue;
                    }
                    justdrv::info!("{} {}: ATAPI optical ({drive_name}, {} MiB)", if i == 0 { "primary" } else { "secondary" }, if slave { "slave" } else { "master" }, sectors * 2 / 1024);
                    let disk: &'static Disk = Box::leak(Box::new(Disk { channel, slave, lba48: false, atapi: true, sectors, dma: AtomicBool::new(false) }));
                    let desc: &'static BlockDesc = Box::leak(Box::new(BlockDesc {
                        ctx: disk as *const Disk as *mut c_void,
                        sector_size: ATAPI_SECTOR as u32,
                        flags: BLOCK_READONLY,
                        sector_count: sectors,
                        read,
                        write,
                        flush: None,
                        model: justdrv::model_name(&drive_name),
                    }));
                    if justdrv::block_register(dev.id, desc) >= 0 {
                        found += 1;
                        ctl.disks.push(disk);
                    }
                }
                Identify::Ata(id) => {
                    let lba48 = id[83] & (1 << 10) != 0;
                    let sectors = if lba48 {
                        id[100] as u64 | (id[101] as u64) << 16 | (id[102] as u64) << 32 | (id[103] as u64) << 48
                    } else {
                        id[60] as u64 | (id[61] as u64) << 16
                    };
                    if sectors == 0 {
                        continue;
                    }
                    let dma = {
                        let ch = channel.lock();
                        ch.bm.is_some() && ch.set_dma_mode(slave, &id)
                    };
                    justdrv::info!("{} {}: {} MiB, {}", if i == 0 { "primary" } else { "secondary" }, if slave { "slave" } else { "master" }, sectors / 2048, if dma { "DMA" } else { "programmed I/O" });
                    let disk: &'static Disk = Box::leak(Box::new(Disk { channel, slave, lba48, atapi: false, sectors, dma: AtomicBool::new(dma) }));
                    let desc: &'static BlockDesc = Box::leak(Box::new(BlockDesc {
                        ctx: disk as *const Disk as *mut c_void,
                        sector_size: 512,
                        flags: 0,
                        sector_count: sectors,
                        read,
                        write,
                        flush: Some(flush),
                        model: justdrv::model_name(&model(&id)),
                    }));
                    if justdrv::block_register(dev.id, desc) >= 0 {
                        found += 1;
                        ctl.disks.push(disk);
                    }
                }
            }
        }
    }
    if found == 0 {
        // A controller with only CD drives or nothing: still ours.
        justdrv::info!("no ATA disks on this controller");
    }
    let ctl: &'static Controller = Box::leak(Box::new(ctl));
    justdrv::power_hooks(dev.id, ctl as *const Controller as *mut c_void, Some(suspend), resume);
    OK
}
