//! virtio SCSI controller driver.
//!
//! Every disk (target and logical unit) found at start becomes a disk of
//! the system. One request at a time for the whole controller, through a
//! bounce buffer, completion polled on the used ring. Units that are not
//! disks (CD drives) and disks plugged in later are left alone.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use core::ffi::c_void;
use justdrv::{BlockDesc, DeviceInfo, Dma, Mutex, Status, BLOCK_READONLY, E_INVAL, E_IO, E_NODEV, E_NOMEM, E_TIMEOUT, OK};
use justvirtio::{Queue, Virtio, DESC_NEXT, DESC_WRITE};

justdrv::driver! {
    name: "virtioscsi",
    version: "1.0.0",
    probe: probe,
}

// Device configuration.
const CFG_MAX_SECTORS: usize = 8;
const CFG_MAX_TARGET: usize = 30;

// The request and its answer, in one page.
const REQUEST_LEN: u32 = 51;
const CDB_AT: usize = 19;
const RESPONSE_AT: usize = 512;
const RESPONSE_LEN: u32 = 108;
const SENSE_AT: usize = RESPONSE_AT + 12;

/// Answers of the controller itself, before any SCSI status.
const RESPONSE_OK: u8 = 0;
const RESPONSE_RESET: u8 = 4;
const RESPONSE_BUSY: u8 = 5;

const BOUNCE: usize = 64 * 1024;

const KEY_NOT_READY: u8 = 2;
const KEY_ILLEGAL_REQUEST: u8 = 5;
const KEY_UNIT_ATTENTION: u8 = 6;

#[derive(Clone, Copy)]
enum Data {
    None,
    In(usize),
    Out(usize),
}

/// Why a command failed.
enum Fail {
    /// The unit refused it, with this sense key.
    Sense(u8),
    Other(Status),
}

impl Fail {
    fn status(&self) -> Status {
        match self {
            Fail::Sense(_) => E_IO,
            Fail::Other(s) => *s,
        }
    }
}

struct Inner {
    /// Control and event queues: the device wants them, nothing is sent.
    control: Queue,
    event: Queue,
    requests: Queue,
    cmd: Dma,
    bounce: Dma,
}

struct Host {
    vio: Virtio,
    inner: Mutex<Inner>,
    features: u64,
    /// Most bytes in one request.
    most: usize,
}

#[derive(Clone, Copy)]
struct Address {
    target: u8,
    lun: u16,
}

struct Unit {
    host: &'static Host,
    at: Address,
    sectors: u64,
    sector_size: u32,
}

impl Host {
    /// Resets the device and hands it its queues again.
    fn restart(&self, d: &mut Inner) -> bool {
        if !self.vio.restore(self.features, &mut [&mut d.control, &mut d.event, &mut d.requests]) {
            return false;
        }
        d.control.quiet();
        d.event.quiet();
        d.requests.quiet();
        self.vio.ready();
        true
    }

    /// One request, as it comes back: the controller's answer and the SCSI
    /// status.
    fn send(&self, d: &mut Inner, at: Address, cdb: &[u8], data: Data) -> Result<(u8, u8), Status> {
        let m = d.cmd.as_mut_slice();
        m.fill(0);
        m[0] = 1;
        m[1] = at.target;
        m[2] = 0x40 | (at.lun >> 8) as u8;
        m[3] = at.lun as u8;
        m[CDB_AT..CDB_AT + cdb.len()].copy_from_slice(cdb);
        // Not a value the device writes.
        m[RESPONSE_AT + 11] = 0xFF;
        let (request, response, bounce) = (d.cmd.phys(), d.cmd.phys() + RESPONSE_AT as u64, d.bounce.phys());
        // What the device reads comes first, then what it writes.
        let q = &mut d.requests;
        q.desc(0, request, REQUEST_LEN, DESC_NEXT, 1);
        match data {
            Data::None => q.desc(1, response, RESPONSE_LEN, DESC_WRITE, 0),
            Data::In(n) => {
                q.desc(1, response, RESPONSE_LEN, DESC_WRITE | DESC_NEXT, 2);
                q.desc(2, bounce, n as u32, DESC_WRITE, 0);
            }
            Data::Out(n) => {
                q.desc(1, bounce, n as u32, DESC_NEXT, 2);
                q.desc(2, response, RESPONSE_LEN, DESC_WRITE, 0);
            }
        }
        q.publish(0);
        self.vio.notify(q);
        if !justdrv::wait_until(30_000, || q.take_used().is_some()) {
            // The device must not write in our memory later on.
            justdrv::warn!("target {}: command {:#x} lost, the controller restarts", at.target, cdb[0]);
            self.restart(d);
            return Err(E_TIMEOUT);
        }
        // Reading the ISR register acknowledges the interrupt line.
        if !self.vio.uses_msix() {
            self.vio.isr();
        }
        Ok((d.cmd.read::<u8>(RESPONSE_AT + 11), d.cmd.read::<u8>(RESPONSE_AT + 10)))
    }

    /// A SCSI command; its data goes through the bounce buffer. Returns the
    /// bytes that did not move. A unit attention (every unit has one after
    /// a reset) is taken and the command sent again.
    fn command(&self, d: &mut Inner, at: Address, cdb: &[u8], data: Data) -> Result<usize, Fail> {
        for _ in 0..8 {
            match self.send(d, at, cdb, data).map_err(Fail::Other)? {
                (RESPONSE_OK, 0) => return Ok(d.cmd.read::<u32>(RESPONSE_AT + 4) as usize),
                (RESPONSE_OK, 2) => {
                    // Sense data in the fixed or in the descriptor format.
                    let s = &d.cmd.as_slice()[SENSE_AT..];
                    let key = if s[0] & 0x7F >= 0x72 { s[1] } else { s[2] } & 0xF;
                    if key != KEY_UNIT_ATTENTION {
                        return Err(Fail::Sense(key));
                    }
                }
                // Busy, or the unit's queue is full: a moment later.
                (RESPONSE_OK, 8 | 0x28) | (RESPONSE_BUSY | RESPONSE_RESET, _) => justdrv::sleep_ms(10),
                _ => return Err(Fail::Other(E_IO)),
            }
        }
        Err(Fail::Other(E_IO))
    }

    fn sync(&self, d: &mut Inner, at: Address) -> Status {
        match self.command(d, at, &[0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0], Data::None) {
            // A unit without a cache may not know the command.
            Ok(_) | Err(Fail::Sense(KEY_ILLEGAL_REQUEST)) => OK,
            Err(e) => e.status(),
        }
    }

    /// The logical units of a target, or none if there is no target.
    fn units(&self, d: &mut Inner, target: u8) -> Vec<u16> {
        const ROOM: usize = 2048;
        let mut cdb = [0xA0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        cdb[6..10].copy_from_slice(&(ROOM as u32).to_be_bytes());
        match self.command(d, Address { target, lun: 0 }, &cdb, Data::In(ROOM)) {
            Ok(left) => {
                let b = &d.bounce.as_slice()[..ROOM.saturating_sub(left)];
                if b.len() < 8 {
                    return Vec::new();
                }
                let bytes = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
                // Peripheral and flat addresses; the others are not disks.
                b[8..].chunks_exact(8).take(bytes / 8).filter(|l| l[0] >> 6 < 2).map(|l| ((l[0] & 0x3F) as u16) << 8 | l[1] as u16).collect()
            }
            Err(Fail::Sense(_)) => vec![0],
            Err(Fail::Other(_)) => Vec::new(),
        }
    }

    /// Sectors and size of one.
    fn capacity(&self, d: &mut Inner, at: Address) -> Result<(u64, u32), Fail> {
        self.command(d, at, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], Data::In(8))?;
        let b = d.bounce.as_slice();
        let (last, size) = (u32::from_be_bytes([b[0], b[1], b[2], b[3]]), u32::from_be_bytes([b[4], b[5], b[6], b[7]]));
        if last != u32::MAX {
            return Ok((last as u64 + 1, size));
        }
        // More than 2^32 sectors.
        self.command(d, at, &[0x9E, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 32, 0, 0], Data::In(32))?;
        let b = d.bounce.as_slice();
        let last = u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
        Ok((last.saturating_add(1), u32::from_be_bytes([b[8], b[9], b[10], b[11]])))
    }

    /// Looks at a unit: a disk becomes a disk of the system.
    fn offer(&'static self, dev: &DeviceInfo, at: Address) -> bool {
        let mut d = self.inner.lock();
        if self.command(&mut d, at, &[0x12, 0, 0, 0, 36, 0], Data::In(36)).is_err() {
            return false;
        }
        let b = d.bounce.as_slice();
        // Peripheral type 0, connected: a disk.
        if b[0] != 0 {
            return false;
        }
        let model = format!("{} {}", text(&b[8..16]), text(&b[16..32]));
        let mut size = self.capacity(&mut d, at);
        for _ in 0..20 {
            if !matches!(size, Err(Fail::Sense(KEY_NOT_READY))) {
                break;
            }
            justdrv::sleep_ms(100);
            size = self.capacity(&mut d, at);
        }
        let Ok((sectors, sector_size)) = size else {
            justdrv::warn!("target {} unit {}: its size can't be read", at.target, at.lun);
            return false;
        };
        if !sector_size.is_power_of_two() || !(512..=4096).contains(&sector_size) {
            justdrv::warn!("target {} unit {}: sectors of {} bytes are not supported", at.target, at.lun, sector_size);
            return false;
        }
        // MODE SENSE(6): bit 7 of the third byte is the write protection.
        let readonly = self.command(&mut d, at, &[0x1A, 0, 0x3F, 0, 4, 0], Data::In(4)).is_ok() && d.bounce.read::<u8>(2) & 0x80 != 0;
        drop(d);
        let unit: &'static Unit = Box::leak(Box::new(Unit { host: self, at, sectors, sector_size }));
        let desc: &'static BlockDesc = Box::leak(Box::new(BlockDesc {
            ctx: unit as *const Unit as *mut c_void,
            sector_size,
            flags: if readonly { BLOCK_READONLY } else { 0 },
            sector_count: sectors,
            read,
            write,
            flush: Some(flush),
            model: justdrv::model_name(&model),
        }));
        justdrv::block_register(dev.id, desc) >= 0
    }
}

impl Unit {
    fn transfer(&self, lba: u64, count: u32, buf: *mut u8, write: bool) -> Status {
        if count == 0 || lba.checked_add(count as u64).is_none_or(|end| end > self.sectors) {
            return E_INVAL;
        }
        let ss = self.sector_size as usize;
        let per = (self.host.most / ss).max(1) as u32;
        let mut d = self.host.inner.lock();
        let mut done = 0;
        while done < count {
            let n = (count - done).min(per);
            let bytes = n as usize * ss;
            // SAFETY: the kernel passes a buffer of `count` sectors.
            let chunk = unsafe { core::slice::from_raw_parts_mut(buf.add(done as usize * ss), bytes) };
            if write {
                d.bounce.as_mut_slice()[..bytes].copy_from_slice(chunk);
            }
            let at = lba + done as u64;
            let data = if write { Data::Out(bytes) } else { Data::In(bytes) };
            let r = if at + n as u64 <= 1 << 32 {
                // READ(10) and WRITE(10), which every disk knows.
                let mut cdb = [if write { 0x2A } else { 0x28 }, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                cdb[2..6].copy_from_slice(&(at as u32).to_be_bytes());
                cdb[7..9].copy_from_slice(&(n as u16).to_be_bytes());
                self.host.command(&mut d, self.at, &cdb, data)
            } else {
                let mut cdb = [if write { 0x8A } else { 0x88 }, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                cdb[2..10].copy_from_slice(&at.to_be_bytes());
                cdb[10..14].copy_from_slice(&n.to_be_bytes());
                self.host.command(&mut d, self.at, &cdb, data)
            };
            match r {
                Ok(0) => {}
                // Part of the data did not move.
                Ok(_) => return E_IO,
                Err(e) => return e.status(),
            }
            if !write {
                chunk.copy_from_slice(&d.bounce.as_slice()[..bytes]);
            }
            done += n;
        }
        OK
    }
}

/// Completions are polled; the handler only acknowledges a line that the
/// device raised anyway.
unsafe extern "C" fn irq(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Host.
    let host = unsafe { &*(ctx as *const Host) };
    if !host.vio.uses_msix() {
        host.vio.isr();
    }
}

unsafe extern "C" fn read(ctx: *mut c_void, lba: u64, count: u32, buf: *mut u8) -> Status {
    // SAFETY: ctx is the Unit registered with this descriptor.
    unsafe { &*(ctx as *const Unit) }.transfer(lba, count, buf, false)
}

unsafe extern "C" fn write(ctx: *mut c_void, lba: u64, count: u32, buf: *mut u8) -> Status {
    // SAFETY: as in read.
    unsafe { &*(ctx as *const Unit) }.transfer(lba, count, buf, true)
}

unsafe extern "C" fn flush(ctx: *mut c_void) -> Status {
    // SAFETY: as in read.
    let unit = unsafe { &*(ctx as *const Unit) };
    let mut d = unit.host.inner.lock();
    unit.host.sync(&mut d, unit.at)
}

/// The disks of a controller, for the power hooks.
struct Power {
    host: &'static Host,
    units: Vec<Address>,
}

/// Before sleep: everything written is flushed, then the device stops.
unsafe extern "C" fn suspend(ctx: *mut c_void) -> Status {
    // SAFETY: ctx is the leaked Power.
    let p = unsafe { &*(ctx as *const Power) };
    let mut d = p.host.inner.lock();
    for &at in &p.units {
        let st = p.host.sync(&mut d, at);
        if st != OK {
            return st;
        }
    }
    p.host.vio.reset();
    OK
}

unsafe extern "C" fn resume(ctx: *mut c_void) -> Status {
    // SAFETY: as in suspend.
    let p = unsafe { &*(ctx as *const Power) };
    let mut d = p.host.inner.lock();
    if p.host.restart(&mut d) {
        OK
    } else {
        E_IO
    }
}

fn text(bytes: &[u8]) -> String {
    String::from(core::str::from_utf8(bytes).unwrap_or("").trim_matches([' ', '\0']))
}

fn probe(dev: &DeviceInfo) -> Status {
    if dev.vendor != 0x1AF4 || !(dev.device == 0x1004 || dev.device == 0x1048) {
        return E_NODEV;
    }
    let Some(vio) = Virtio::open(dev) else {
        justdrv::warn!("no usable virtio registers");
        return E_IO;
    };
    let Some(features) = vio.negotiate(0) else { return E_IO };
    let (Some(control), Some(event), Some(requests)) = (vio.queue(0, 16), vio.queue(1, 16), vio.queue(2, 16)) else {
        vio.set_status(justvirtio::STATUS_FAILED);
        return E_IO;
    };
    let (Some(cmd), Some(bounce)) = (Dma::new(4096), Dma::new(BOUNCE)) else {
        vio.reset();
        return E_NOMEM;
    };
    control.quiet();
    event.quiet();
    requests.quiet();
    // In sectors of 512 bytes; 0 is a device that doesn't say.
    let most = match vio.config32(CFG_MAX_SECTORS) {
        0 => BOUNCE,
        n => (n as usize).saturating_mul(512).min(BOUNCE),
    };
    let last_target = vio.config16(CFG_MAX_TARGET).min(255) as u8;
    let inner = Mutex::new(Inner { control, event, requests, cmd, bounce });
    let host: &'static Host = Box::leak(Box::new(Host { vio, inner, features, most }));
    host.vio.attach_irq(dev, irq, host as *const Host as *mut c_void);
    host.vio.ready();

    let mut units = Vec::new();
    for target in 0..=last_target {
        let luns = host.units(&mut host.inner.lock(), target);
        for lun in luns {
            let at = Address { target, lun };
            if host.offer(dev, at) {
                units.push(at);
            }
        }
    }
    justdrv::info!("{} disks", units.len());
    let power: &'static Power = Box::leak(Box::new(Power { host, units }));
    justdrv::power_hooks(dev.id, power as *const Power as *mut c_void, Some(suspend), resume);
    OK
}
