//! Interrupts of devices: the 16 legacy lines (8259 PIC), shared between
//! kernel handlers and driver modules, and message-signalled interrupts
//! (MSI and MSI-X), one vector per device, delivered by the local APIC.

use crate::arch::{apic, pic};
use crate::sync::IrqLock;
use alloc::vec::Vec;
use justdk::IrqHandler;
use core::ffi::c_void;

#[derive(Clone, Copy)]
enum Handler {
    Kernel(fn()),
    Driver(IrqHandler, *mut c_void),
}

#[derive(Clone, Copy)]
struct Entry {
    owner: u32,
    handler: Handler,
    /// The owner's PCI domain (0 for the processor's own buses).
    domain: u32,
    /// The entry of the owner's MSI-X table that is used.
    slot: u16,
}

// SAFETY: driver contexts are only used by their own handler.
unsafe impl Send for Entry {}

static LINES: IrqLock<[Vec<Entry>; 16]> = IrqLock::new([const { Vec::new() }; 16]);
static COUNTS: IrqLock<[u64; 16]> = IrqLock::new([0; 16]);

/// Owner id of handlers that belong to the kernel itself.
pub const KERNEL: u32 = 0;

pub fn attach_kernel(irq: u8, handler: fn()) {
    attach(irq, Entry { owner: KERNEL, handler: Handler::Kernel(handler), domain: 0, slot: 0 });
}

pub fn attach_driver(device: u32, irq: u8, handler: IrqHandler, ctx: *mut c_void) -> bool {
    if irq >= 16 || irq == 2 {
        return false;
    }
    attach(irq, Entry { owner: device, handler: Handler::Driver(handler, ctx), domain: 0, slot: 0 });
    true
}

fn attach(irq: u8, entry: Entry) {
    let mut lines = LINES.lock();
    lines[irq as usize].push(entry);
    pic::unmask(irq);
}

/// Vectors for message-signalled interrupts.
pub const MSI_FIRST: u8 = 48;
pub const MSI_LAST: u8 = 127;

static MSI: IrqLock<[Option<Entry>; (MSI_LAST - MSI_FIRST + 1) as usize]> = IrqLock::new([None; (MSI_LAST - MSI_FIRST + 1) as usize]);
static MSI_COUNTS: IrqLock<[u64; (MSI_LAST - MSI_FIRST + 1) as usize]> = IrqLock::new([0; (MSI_LAST - MSI_FIRST + 1) as usize]);

const CAP_MSI: u8 = 0x05;
const CAP_MSIX: u8 = 0x11;

/// Points a device's MSI-X (preferred) or MSI at a free vector that runs
/// `handler`. Returns the vector, always on the first processor.
pub fn attach_msi(device: u32, handler: IrqHandler, ctx: *mut c_void) -> Result<u8, justdk::Status> {
    attach_entry(device, 0, handler, ctx)
}

/// [`attach_msi`] on entry `slot` of the device's MSI-X table.
fn attach_entry(device: u32, slot: u16, handler: IrqHandler, ctx: *mut c_void) -> Result<u8, justdk::Status> {
    let info = super::info(device).ok_or(justdk::E_INVAL)?;
    let pci = match info.bus {
        justdk::BUS_PCI => true,
        // Hyper-V's bus: the driver itself tells the hypervisor the vector.
        justdk::BUS_PLATFORM if info.name() == super::platform::VMBUS => false,
        _ => return Err(justdk::E_UNSUPPORTED),
    };
    let loc = info.location;
    if pci && super::pci::find_capability(loc, CAP_MSIX).is_none() && super::pci::find_capability(loc, CAP_MSI).is_none() {
        return Err(justdk::E_UNSUPPORTED);
    }
    apic::enable().ok_or(justdk::E_UNSUPPORTED)?;
    let domain = if pci { loc >> 16 } else { 0 };
    if let Some((parent, d)) = super::pci::domain(domain) {
        if d.msi_entry != justdk::PCI_MSI_DIRECT {
            listen_domain(domain, parent, d.msi_entry as u16)?;
        }
    }
    let vector = {
        let mut table = MSI.lock();
        let free = table.iter().position(|e| e.is_none()).ok_or(justdk::E_BUSY)?;
        table[free] = Some(Entry { owner: device, handler: Handler::Driver(handler, ctx), domain, slot });
        MSI_COUNTS.lock()[free] = 0;
        MSI_FIRST + free as u8
    };
    if pci && !program(&info, vector, slot) {
        MSI.lock()[(vector - MSI_FIRST) as usize] = None;
        return Err(justdk::E_IO);
    }
    Ok(vector)
}

/// Takes the bus driver's interrupt for a domain whose devices' messages all
/// arrive there, once.
fn listen_domain(domain: u32, parent: u32, slot: u16) -> Result<(), justdk::Status> {
    static TAKE: crate::sync::Mutex<()> = crate::sync::Mutex::new(());
    let _one = TAKE.lock();
    if MSI.lock().iter().flatten().any(|e| e.owner == parent && e.slot == slot) {
        return Ok(());
    }
    attach_entry(parent, slot, domain_interrupt, domain as usize as *mut c_void).map(|_| ())
}

/// The bus driver's interrupt: any device of the domain may have raised it,
/// so every handler of the domain runs.
unsafe extern "C" fn domain_interrupt(ctx: *mut c_void) {
    let domain = ctx as usize as u32;
    let handlers: Vec<Entry> = MSI.lock().iter().flatten().filter(|e| e.domain == domain).copied().collect();
    for e in handlers {
        if let Handler::Driver(f, ctx) = e.handler {
            // SAFETY: the driver registered this handler with this context.
            unsafe { f(ctx) };
        }
    }
}

/// Points the device's MSI-X (preferred) or MSI at `vector` on the first
/// processor (or, in a domain that collects them, at its bus driver), and
/// turns its legacy line off.
fn program(info: &justdk::DeviceInfo, vector: u8, slot: u16) -> bool {
    let loc = info.location;
    let Some(apic_id) = apic::enable() else { return false };
    let mut address = 0xFEE0_0000u32 | (apic_id & 0xFF) << 12;
    let mut data = vector as u32;
    if let Some((_, d)) = super::pci::domain(loc >> 16) {
        if d.msi_entry != justdk::PCI_MSI_DIRECT {
            // The destination is the entry of the bus driver's table.
            address = 0xFEE0_0000 | (d.msi_entry & 0xFF) << 12;
            data = 0;
        }
    }
    let ok = match (super::pci::find_capability(loc, CAP_MSIX), super::pci::find_capability(loc, CAP_MSI)) {
        (Some(cap), _) => program_msix(info, cap, slot, address, data),
        (None, Some(cap)) => {
            program_msi(loc, cap, address, data);
            true
        }
        (None, None) => false,
    };
    if ok {
        // Message interrupts replace the legacy line.
        let cmd = super::pci::read(loc, 0x04, 2);
        super::pci::write(loc, 0x04, 2, cmd | (1 << 10));
    }
    ok
}

/// After sleep: the devices forgot where their message interrupts go (an
/// MSI-X table lives in the device); tells them again.
pub fn restore_msi() {
    restore_msi_of(0);
}

/// [`restore_msi`] for the devices of one PCI domain (a bus driver's domain
/// is reachable only once that driver woke up).
pub fn restore_msi_of(domain: u32) {
    let owners: Vec<(u32, u8, u16)> = MSI
        .lock()
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.filter(|e| e.domain == domain).map(|e| (e.owner, MSI_FIRST + i as u8, e.slot)))
        .collect();
    for (device, vector, slot) in owners {
        match super::info(device) {
            Some(info) if info.bus != justdk::BUS_PCI || program(&info, vector, slot) => {}
            _ => crate::warn!("sleep", "device {device}: its message interrupt is lost"),
        }
    }
}

fn program_msi(loc: u32, cap: u16, address: u32, vector: u32) {
    use super::pci::{read, write};
    let control = read(loc, cap + 2, 2);
    let is64 = control & (1 << 7) != 0;
    write(loc, cap + 4, 4, address);
    if is64 {
        write(loc, cap + 8, 4, 0);
        write(loc, cap + 12, 2, vector);
    } else {
        write(loc, cap + 8, 2, vector);
    }
    // One message, enabled.
    write(loc, cap + 2, 2, (control & !(7 << 4)) | 1);
}

fn program_msix(info: &justdk::DeviceInfo, cap: u16, slot: u16, address: u32, data: u32) -> bool {
    use super::pci::{read, write};
    let loc = info.location;
    let control = read(loc, cap + 2, 2);
    let table = read(loc, cap + 4, 4);
    let Some(&bar) = info.resources.get((table & 7) as usize) else { return false };
    if bar.kind != justdk::RES_MEMORY || bar.base == 0 {
        return false;
    }
    let entries = (control & 0x7FF) as u64 + 1;
    if slot as u64 >= entries {
        return false;
    }
    let Some(t) = crate::mem::region::map_device(bar.base + (table & !7) as u64, entries * 16, crate::mem::paging::NO_CACHE) else {
        return false;
    };
    // Enabled with every vector masked, then one entry set and unmasked.
    write(loc, cap + 2, 2, control | (1 << 15) | (1 << 14));
    for i in 0..entries {
        // SAFETY: inside the mapped vector table.
        unsafe { core::ptr::write_volatile((t + i * 16 + 12) as *mut u32, 1) };
    }
    let t = t + slot as u64 * 16;
    // SAFETY: entry `slot` of the mapped table (checked above): address,
    // upper address, data, control.
    unsafe {
        core::ptr::write_volatile(t as *mut u32, address);
        core::ptr::write_volatile((t + 4) as *mut u32, 0);
        core::ptr::write_volatile((t + 8) as *mut u32, data);
        core::ptr::write_volatile((t + 12) as *mut u32, 0);
    }
    write(loc, cap + 2, 2, (control | (1 << 15)) & !(1 << 14));
    true
}

/// Turns off a device's message interrupts (its driver is going away).
fn disable_msi(device: u32) {
    let Some(info) = super::info(device) else { return };
    if info.bus != justdk::BUS_PCI {
        return;
    }
    let loc = info.location;
    if let Some(cap) = super::pci::find_capability(loc, CAP_MSIX) {
        let c = super::pci::read(loc, cap + 2, 2);
        super::pci::write(loc, cap + 2, 2, c & !(1 << 15));
    }
    if let Some(cap) = super::pci::find_capability(loc, CAP_MSI) {
        let c = super::pci::read(loc, cap + 2, 2);
        super::pci::write(loc, cap + 2, 2, c & !1);
    }
}

/// Runs the handler of a message-signalled interrupt.
pub fn dispatch_msi(vector: u8) {
    MSI_COUNTS.lock()[(vector - MSI_FIRST) as usize] += 1;
    let entry = MSI.lock()[(vector - MSI_FIRST) as usize];
    if let Some(Entry { handler: Handler::Driver(f, ctx), .. }) = entry {
        // SAFETY: the driver registered this handler with this context.
        unsafe { f(ctx) };
    }
}

/// Removes the handlers of `device` (on `irq`, or on every line for `None`),
/// and its message interrupts.
pub fn detach(device: u32, irq: Option<u8>) {
    let mut had_msi = false;
    for e in MSI.lock().iter_mut() {
        if e.is_some_and(|e| e.owner == device) {
            *e = None;
            had_msi = true;
        }
    }
    if had_msi {
        disable_msi(device);
    }
    let mut lines = LINES.lock();
    for (line, list) in lines.iter_mut().enumerate() {
        if irq.is_some_and(|i| i as usize != line) {
            continue;
        }
        let before = list.len();
        list.retain(|e| e.owner != device);
        if list.is_empty() && before != 0 {
            pic::mask(line as u8);
        }
    }
}

/// Runs every handler of a line (called with interrupts disabled).
pub fn dispatch(irq: u8) {
    COUNTS.lock()[irq as usize] += 1;
    let handlers: Vec<Entry> = LINES.lock()[irq as usize].clone();
    for e in handlers {
        match e.handler {
            Handler::Kernel(f) => f(),
            // SAFETY: the driver registered this handler with this context.
            Handler::Driver(f, ctx) => unsafe { f(ctx) },
        }
    }
}

/// How many interrupts a line has had so far.
pub fn count(irq: u8) -> u64 {
    COUNTS.lock()[irq as usize & 15]
}

/// (line, interrupts so far, handler owners) for every line in use.
pub fn stats() -> Vec<(u8, u64, Vec<u32>)> {
    let lines = LINES.lock();
    let counts = COUNTS.lock();
    (0..16u8)
        .filter(|&i| counts[i as usize] != 0 || !lines[i as usize].is_empty())
        .map(|i| (i, counts[i as usize], lines[i as usize].iter().map(|e| e.owner).collect()))
        .collect()
}

/// (vector, interrupts so far, owner) for every message interrupt in use.
pub fn msi_stats() -> Vec<(u8, u64, u32)> {
    let table = MSI.lock();
    let counts = MSI_COUNTS.lock();
    table.iter().enumerate().filter_map(|(i, e)| e.map(|e| (MSI_FIRST + i as u8, counts[i], e.owner))).collect()
}
