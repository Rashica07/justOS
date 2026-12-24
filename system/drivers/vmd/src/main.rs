//! Intel Volume Management Device: a PCI domain of its own behind one PCI
//! function, where many laptops keep their NVMe drive. The driver numbers
//! its buses, places the devices' BARs in the VMD's memory windows and hands
//! them to the kernel, so that the `nvme` driver takes the drive as any
//! other.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{fence, Ordering};
use justdrv::{
    DeviceInfo, IrqLock, Mmio, Pci, PciDomain, Resource, Status, BUS_PCI, E_IO, E_NODEV, E_NOMEM, OK, PCI_MSI_DIRECT, RES_64BIT,
    RES_MEMORY, RES_PREFETCH,
};
use vmd_core::{Config, Domain, Model, Shadow, Window};

justdrv::driver! {
    name: "vmd",
    version: "0.1.0",
    probe: probe,
}

/// The configuration space of the domain, through CFGBAR.
struct Ecam {
    map: Mmio,
    size: u64,
    start: u8,
}

impl Ecam {
    fn at(&self, bdf: u32, reg: u16) -> Option<usize> {
        let at = vmd_core::cfg_offset(self.start, bdf, reg)?;
        (at + 4 <= self.size).then_some(at as usize)
    }
}

impl Config for Ecam {
    fn read(&mut self, bdf: u32, reg: u16) -> u32 {
        self.at(bdf, reg).map_or(u32::MAX, |at| self.map.read32(at))
    }

    fn write(&mut self, bdf: u32, reg: u16, value: u32) {
        if let Some(at) = self.at(bdf, reg) {
            self.map.write32(at, value);
            // The VMD posts configuration writes: reading back waits for it.
            fence(Ordering::SeqCst);
            let _ = self.map.read32(at);
        }
    }
}

struct Vmd {
    id: u32,
    /// Accesses must not overlap (some parts hang).
    ecam: IrqLock<Ecam>,
    start: u8,
    buses: u32,
    window: Window,
    bypass: bool,
    /// The command register of each function, kept while the machine sleeps.
    commands: IrqLock<Vec<(u32, u32)>>,
}

unsafe extern "C" fn read(ctx: *mut c_void, bdf: u32, reg: u16) -> u32 {
    // SAFETY: ctx is the leaked Vmd.
    unsafe { &*(ctx as *const Vmd) }.ecam.lock().read(bdf, reg)
}

unsafe extern "C" fn write(ctx: *mut c_void, bdf: u32, reg: u16, value: u32) {
    // SAFETY: as in read.
    unsafe { &*(ctx as *const Vmd) }.ecam.lock().write(bdf, reg, value);
}

/// Turns the remapping of message interrupts on or off.
fn set_bypass(id: u32, bypass: bool) {
    let pci = Pci(id);
    let old = pci.read16(vmd_core::REG_VMCONFIG);
    let new = if bypass { old | vmd_core::VMCONFIG_BYPASS_REMAP } else { old & !vmd_core::VMCONFIG_BYPASS_REMAP };
    pci.write16(vmd_core::REG_VMCONFIG, new);
}

impl Vmd {
    fn enumerate(&self) -> Domain {
        set_bypass(self.id, self.bypass);
        vmd_core::enumerate(&mut *self.ecam.lock(), self.start, self.buses, self.window)
    }
}

unsafe extern "C" fn suspend(ctx: *mut c_void) -> Status {
    // SAFETY: ctx is the leaked Vmd.
    let vmd = unsafe { &*(ctx as *const Vmd) };
    for (bdf, command) in vmd.commands.lock().iter_mut() {
        *command = vmd.ecam.lock().read(*bdf, 0x04) & 0xFFFF;
    }
    OK
}

/// How long the devices may take to answer after sleep.
const RESUME_MS: u64 = 1000;

/// After sleep the domain is set up again as `probe` did (same buses, same
/// addresses), before the drivers of its devices wake up.
unsafe extern "C" fn resume(ctx: *mut c_void) -> Status {
    // SAFETY: as in suspend.
    let vmd = unsafe { &*(ctx as *const Vmd) };
    let commands = vmd.commands.lock().clone();
    // The links train again after sleep: a drive may take a moment to answer.
    let back = justdrv::wait_until(RESUME_MS, || {
        let found = vmd.enumerate().functions;
        commands.iter().all(|(bdf, _)| found.iter().any(|f| f.bdf == *bdf))
    });
    if !back {
        justdrv::warn!("not every device came back after sleep");
    }
    for (bdf, command) in commands {
        vmd.ecam.lock().write(bdf, 0x04, command);
    }
    OK
}

/// Processor address minus domain address of MEMBAR1 and MEMBAR2.
fn offsets(dev: &DeviceInfo, model: Model) -> Result<(u64, u64), Status> {
    let pci = Pci(dev.id);
    let (bar1, bar2) = (dev.resources[2].base, dev.resources[4].base);
    let delta = |phys1: u64, phys2: u64| (vmd_core::shadow_delta(bar1, phys1), vmd_core::shadow_delta(bar2, phys2));
    let pair = |lo: u32, hi: u32| (hi as u64) << 32 | lo as u64;
    match model.shadow {
        Shadow::None => Ok((0, 0)),
        Shadow::Native => {
            let lock = pci.read32(vmd_core::REG_VMLOCK);
            if lock == u32::MAX {
                return Err(E_IO);
            }
            if lock & vmd_core::VMLOCK_SHADOW == 0 {
                return Ok((0, 0));
            }
            let at = vmd_core::SHADOW_OFFSET;
            if dev.resources[4].size < at + 16 {
                return Err(E_IO);
            }
            let Some(m) = Mmio::map(bar2, (at + 16) as usize) else { return Err(E_NOMEM) };
            let at = at as usize;
            Ok(delta(pair(m.read32(at), m.read32(at + 4)), pair(m.read32(at + 8), m.read32(at + 12))))
        }
        Shadow::Capability => Ok(match pci.find_capability(0x09, 0) {
            Some(c) if pci.read32(c + 4) == vmd_core::SHADOW_MAGIC => {
                delta(pair(pci.read32(c + 8), pci.read32(c + 12)), pair(pci.read32(c + 16), pci.read32(c + 20)))
            }
            _ => (0, 0),
        }),
    }
}

fn child(vmd: &DeviceInfo, domain: u32, f: &vmd_core::Function) -> DeviceInfo {
    let mut info = DeviceInfo::empty();
    info.bus = BUS_PCI;
    info.vendor = f.vendor;
    info.device = f.device;
    info.subsystem_vendor = f.subsystem_vendor;
    info.subsystem = f.subsystem;
    info.class = f.class;
    info.subclass = f.subclass;
    info.prog_if = f.prog_if;
    info.revision = f.revision;
    info.location = domain << 16 | f.bdf;
    info.parent = vmd.id;
    for (r, bar) in info.resources.iter_mut().zip(f.bars) {
        if bar.cpu != 0 {
            let flags = if bar.is64 { RES_64BIT } else { 0 } | if bar.prefetch { RES_PREFETCH } else { 0 };
            *r = Resource { kind: RES_MEMORY, flags, base: bar.cpu, size: bar.size };
        }
    }
    info
}

fn probe(dev: &DeviceInfo) -> Status {
    let Some(model) = vmd_core::model(dev.device).filter(|_| dev.vendor == 0x8086) else { return E_NODEV };
    let (cfgbar, membar1, membar2) = (dev.resources[0], dev.resources[2], dev.resources[4]);
    if [cfgbar, membar1, membar2].iter().any(|r| r.kind != RES_MEMORY || r.base == 0) || cfgbar.size < 1 << 20 {
        justdrv::warn!("the firmware left the BARs unset");
        return E_IO;
    }
    let pci = Pci(dev.id);
    // Bus mastering: the DMA of the devices behind goes through the VMD.
    pci.enable(false, true, true);

    let offsets = match offsets(dev, model) {
        Ok(o) => o,
        Err(e) => return e,
    };
    let Some(start) = vmd_core::bus_start(model, pci.read16(vmd_core::REG_VMCAP), pci.read16(vmd_core::REG_VMCONFIG)) else {
        justdrv::warn!("unknown bus number setting, left alone");
        return E_NODEV;
    };
    let windows = vmd_core::windows(model, (membar1.base, membar1.size), (membar2.base, membar2.size), offsets);
    let Some(window) = vmd_core::low_window(&windows) else {
        justdrv::warn!("no memory window below 4 GiB, left alone");
        return E_NODEV;
    };
    let size = cfgbar.size.min((256 - start as u64) << 20);
    let Some(map) = Mmio::map(cfgbar.base, size as usize) else { return E_NOMEM };
    let remaps = model.remaps(offsets);
    let old_config = pci.read16(vmd_core::REG_VMCONFIG);
    let vmd: &'static mut Vmd = Box::leak(Box::new(Vmd {
        id: dev.id,
        ecam: IrqLock::new(Ecam { map, size, start }),
        start,
        buses: (size >> 20) as u32,
        window,
        bypass: !remaps,
        commands: IrqLock::new(Vec::new()),
    }));
    let found = vmd.enumerate();
    *vmd.commands.lock() = found.functions.iter().map(|f| (f.bdf, 0)).collect();

    let ctx = vmd as *mut Vmd as *mut c_void;
    let msi_entry = if remaps { model.msi_entry } else { PCI_MSI_DIRECT };
    let domain = justdrv::pci_domain_add(dev.id, &PciDomain { ctx, read, write, msi_entry });
    if domain < 1 {
        justdrv::warn!("this kernel cannot take a PCI domain");
        pci.write16(vmd_core::REG_VMCONFIG, old_config);
        return E_IO;
    }
    // From here on the kernel calls into the module: it must not fail.
    justdrv::power_hooks(dev.id, ctx, Some(suspend), resume);
    justdrv::info!(
        "bus {:#04x} and up, {} bridge(s), {} device(s), interrupts {}",
        start,
        found.bridges,
        found.functions.len(),
        if remaps { "through the VMD" } else { "direct" }
    );
    if found.left_out > 0 {
        justdrv::warn!("{} BAR(s) or bridge(s) did not fit and were left out", found.left_out);
    }
    for f in &found.functions {
        justdrv::info!("{:02x}:{:02x}.{}: {:04x}:{:04x}", f.bdf >> 8, (f.bdf >> 3) & 0x1F, f.bdf & 7, f.vendor, f.device);
        justdrv::device_add(dev.id, &child(dev, domain as u32, f), "", 0);
    }
    OK
}
