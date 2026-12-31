//! Intel ICH / PCH SMBus Host Controller driver (`pci-vendor 8086 0c:05`).
//!
//! Enables I/O access to the SMBus controller (BAR4), scans standard DIMM SPD
//! addresses (`0x50..=0x53`) for diagnostics, and attaches any ACPI-described
//! I²C slave devices through `justdrv::i2c_bus`.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use ismbus_hw::{Error, Io, Smbus, HOSTC_HST_EN, HOSTC_SMI_EN, PCI_HOSTC, PCI_SMB_BASE, SMB_BASE_MASK};
use justdrv::i2c::{I2cBus, I2cInterface, I2cSlave, I2C_TEN_BIT};
use justdrv::{port, DeviceInfo, IrqLock, Mutex, Pci, Status, BUS_I2C, E_BUSY, E_INVAL, E_IO, E_NODEV, E_TIMEOUT, OK, RES_IO};

justdrv::driver! {
    name: "ismbus",
    version: "0.1.0",
    probe: probe,
    remove: remove,
}

struct PortIo(u16);

impl Io for PortIo {
    fn inb(&self, offset: u16) -> u8 {
        port::inb(self.0.wrapping_add(offset))
    }

    fn outb(&self, offset: u16, val: u8) {
        port::outb(self.0.wrapping_add(offset), val);
    }

    fn delay_us(&self, us: u32) {
        for _ in 0..us {
            port::io_wait(); // about a microsecond
        }
        justdrv::yield_now();
    }
}

struct Controller {
    device: u32,
    smb: Mutex<Smbus<PortIo>>,
    children: IrqLock<Vec<u32>>,
}

static CONTROLLERS: IrqLock<Vec<(u32, usize)>> = IrqLock::new(Vec::new());

unsafe extern "C" fn transfer(ctx: *mut c_void, address: u16, flags: u16, write: *const u8, wlen: usize, read: *mut u8, rlen: usize) -> Status {
    if flags & I2C_TEN_BIT != 0 || address > 0x7F {
        return E_INVAL;
    }
    // SAFETY: ctx is the leaked Controller registered with this interface.
    let c = unsafe { &*(ctx as *const Controller) };
    // SAFETY: kernel passes valid pointers for wlen / rlen bytes.
    let (w, r) = unsafe {
        (
            if wlen == 0 { &[][..] } else { core::slice::from_raw_parts(write, wlen) },
            if rlen == 0 { &mut [][..] } else { core::slice::from_raw_parts_mut(read, rlen) },
        )
    };
    let smb = c.smb.lock();
    match smb.transfer(address as u8, w, r) {
        Ok(()) => OK,
        Err(Error::Timeout) => E_TIMEOUT,
        Err(Error::Unsupported) => E_INVAL,
        Err(_) => E_IO,
    }
}

fn resolve_io_base(dev: &DeviceInfo, pci: &Pci) -> Option<u16> {
    let bar4 = dev.resources[4];
    if bar4.kind == RES_IO && bar4.base != 0 && bar4.base <= u16::MAX as u64 {
        return Some((bar4.base as u32 & SMB_BASE_MASK) as u16);
    }
    let raw = pci.read32(PCI_SMB_BASE);
    let base = (raw & SMB_BASE_MASK) as u16;
    (base != 0).then_some(base)
}

fn probe(dev: &DeviceInfo) -> Status {
    if dev.vendor != 0x8086 || dev.class != 0x0C || dev.subclass != 0x05 {
        return E_NODEV;
    }
    let pci = Pci(dev.id);
    let Some(base) = resolve_io_base(dev, &pci) else {
        justdrv::warn!("PCI {:04x}:{:04x}: no SMBus I/O base (BAR4)", dev.vendor, dev.device);
        return E_NODEV;
    };
    pci.enable(true, false, false);
    let hostc16 = pci.read16(PCI_HOSTC);
    let hostc = hostc16 as u8;
    if hostc & HOSTC_SMI_EN != 0 {
        justdrv::info!("the firmware uses this SMBus itself (SMI): left alone");
        return E_NODEV;
    }
    if hostc & HOSTC_HST_EN == 0 {
        pci.write16(PCI_HOSTC, hostc16 | u16::from(HOSTC_HST_EN));
    }

    let smb = Smbus::new(PortIo(base));
    let mut spd_found = 0u32;
    for addr in 0x50u8..=0x53 {
        // Read, never the quick write: it can damage the EEPROM of some laptops.
        if smb.read_byte(addr).is_ok() {
            spd_found += 1;
            justdrv::debug!("SPD EEPROM present at {addr:#04x}");
        }
    }
    justdrv::info!("Intel SMBus {:04x}:{:04x} at I/O {base:#06x} ({spd_found} SPD device(s))", dev.vendor, dev.device);

    let c: &'static Controller = Box::leak(Box::new(Controller {
        device: dev.id,
        smb: Mutex::new(smb),
        children: IrqLock::new(Vec::new()),
    }));
    CONTROLLERS.lock().push((dev.id, c as *const Controller as usize));

    // Without it the computer could not sleep any more.
    justdrv::power_hooks(dev.id, c as *const Controller as *mut c_void, None, resume);

    let mut bus = I2cBus::default();
    match justdrv::i2c_bus(dev.id, &mut bus, &mut []) {
        E_BUSY => {
            justdrv::spawn("ismbus", later, c as *const Controller as *mut c_void);
        }
        n if n > 0 => attach_children(c),
        _ => {}
    }
    OK
}

/// After sleep: the controller may have lost its ports and its enable bit.
unsafe extern "C" fn resume(ctx: *mut c_void) -> Status {
    // SAFETY: ctx is the leaked Controller.
    let c = unsafe { &*(ctx as *const Controller) };
    let _smb = c.smb.lock();
    let pci = Pci(c.device);
    pci.enable(true, false, false);
    pci.write16(PCI_HOSTC, pci.read16(PCI_HOSTC) | u16::from(HOSTC_HST_EN));
    OK
}

unsafe extern "C" fn later(ctx: *mut c_void) {
    // SAFETY: ctx is a leaked Controller.
    let c = unsafe { &*(ctx as *const Controller) };
    for _ in 0..300 {
        justdrv::sleep_ms(100);
        match justdrv::i2c_bus(c.device, &mut I2cBus::default(), &mut []) {
            E_BUSY => continue,
            n if n > 0 => return attach_children(c),
            _ => return,
        }
    }
}

fn attach_children(c: &'static Controller) {
    let mut bus = I2cBus::default();
    let mut slaves = [I2cSlave::empty(); 16];
    let n = justdrv::i2c_bus(c.device, &mut bus, &mut slaves);
    if n <= 0 {
        return;
    }
    for s in &slaves[..(n as usize).min(16)] {
        let iface: &'static I2cInterface =
            Box::leak(Box::new(I2cInterface { ctx: c as *const Controller as *mut c_void, transfer, slave: *s }));
        let mut info = DeviceInfo::empty();
        info.bus = BUS_I2C;
        info.set_name(s.id());
        info.location = s.address as u32;
        info.interface = iface as *const I2cInterface as u64;
        let what = alloc::format!("{} (SMBus {:#04x})", s.hardware_id(), s.address);
        let id = justdrv::device_add(c.device, &info, &what, 0);
        if id > 0 {
            c.children.lock().push(id as u32);
        }
    }
}

fn remove(device: u32) {
    let Some(ptr) = CONTROLLERS.lock().iter().find(|(d, _)| *d == device).map(|(_, p)| *p) else { return };
    // SAFETY: ptr is a leaked Controller.
    let c = unsafe { &*(ptr as *const Controller) };
    let children = core::mem::take(&mut *c.children.lock());
    for id in children {
        justdrv::device_remove(id);
    }
    CONTROLLERS.lock().retain(|(d, _)| *d != device);
}
