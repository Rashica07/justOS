//! The PCI domain behind an Intel Volume Management Device: what each model
//! can do, where its bus numbers start, how addresses translate, and the
//! enumeration that numbers the buses and places every BAR in the VMD's
//! memory windows.
//!
//! Register facts from Linux v6.12 `drivers/pci/controller/vmd.c`; standard
//! PCI header and bridge layout. Nothing here touches
//! hardware: [`Config`] does.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::vec::Vec;

#[cfg(test)]
mod tests;

/// Registers of the VMD's own configuration space.
pub const REG_VMCAP: u16 = 0x40;
pub const REG_VMCONFIG: u16 = 0x44;
pub const REG_VMLOCK: u16 = 0x70;
/// `VMCONFIG`: message interrupts of the domain are not remapped.
pub const VMCONFIG_BYPASS_REMAP: u16 = 1 << 1;
/// `VMLOCK`: MEMBAR2 holds the host addresses of both windows.
pub const VMLOCK_SHADOW: u32 = 1 << 1;
/// Where in MEMBAR2 they are (two qwords).
pub const SHADOW_OFFSET: u64 = 0x2000;
/// The vendor-specific capability a hypervisor emulates: "SHDW".
pub const SHADOW_MAGIC: u32 = 0x5348_4457;

/// Where a domain's bridges may give addresses in MEMBAR2: after the VMD's
/// own registers there.
const MEMBAR2_RESERVED: u64 = 0x2000;

/// How the addresses the domain uses differ from those the processor uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shadow {
    None,
    /// Registers in MEMBAR2, enabled by `VMLOCK`.
    Native,
    /// A vendor-specific capability (guests).
    Capability,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub shadow: Shadow,
    /// `VMCAP`/`VMCONFIG` may move the first bus number.
    pub bus_restrictions: bool,
    /// The hardware can leave message interrupts alone.
    pub can_bypass_remap: bool,
    /// The entry of the VMD's MSI-X table that remapped messages raise
    /// (entry 0 is for software on the newer parts).
    pub msi_entry: u32,
}

/// The models of Linux's table.
pub fn model(device: u16) -> Option<Model> {
    let client = Model { shadow: Shadow::Capability, bus_restrictions: true, can_bypass_remap: false, msi_entry: 1 };
    Some(match device {
        0x201d => Model { shadow: Shadow::Capability, bus_restrictions: false, can_bypass_remap: false, msi_entry: 0 },
        0x28c0 => Model { shadow: Shadow::Native, bus_restrictions: true, can_bypass_remap: true, msi_entry: 0 },
        0x467f | 0x4c3d | 0xa77f | 0x7d0b | 0xad0b | 0x9a0b => client,
        _ => return None,
    })
}

impl Model {
    /// Bytes at the start of MEMBAR2 that are not for the domain.
    pub fn membar2_reserved(&self) -> u64 {
        if self.shadow == Shadow::Native {
            MEMBAR2_RESERVED + 16
        } else {
            MEMBAR2_RESERVED
        }
    }

    /// Whether the messages go through the VMD: always where it cannot do
    /// otherwise, and in a guest (addresses differ).
    pub fn remaps(&self, offsets: (u64, u64)) -> bool {
        !self.can_bypass_remap || offsets != (0, 0)
    }
}

/// The first bus number of the domain. `None`: a setting nobody knows.
pub fn bus_start(model: Model, vmcap: u16, vmconfig: u16) -> Option<u8> {
    if !model.bus_restrictions || vmcap & 1 == 0 {
        return Some(0);
    }
    match (vmconfig >> 8) & 3 {
        0 => Some(0),
        1 => Some(128),
        2 => Some(224),
        _ => None,
    }
}

/// Offset of a function's registers in CFGBAR (ECAM, counted from the
/// domain's first bus).
pub fn cfg_offset(start: u8, bdf: u32, reg: u16) -> Option<u64> {
    let bus = (bdf >> 8).checked_sub(start as u32)?;
    Some((bus as u64) << 20 | ((bdf & 0xFF) as u64) << 12 | (reg & 0xFFC) as u64)
}

/// How much to subtract from a processor address to get the domain's, from
/// the shadow copy of the host address (`phys`, flag bits and all).
pub fn shadow_delta(cpu_base: u64, phys: u64) -> u64 {
    cpu_base.wrapping_sub(phys & !0xF)
}

/// Dword access to the configuration space of the domain. Absent functions
/// read as all ones.
pub trait Config {
    fn read(&mut self, bdf: u32, reg: u16) -> u32;
    fn write(&mut self, bdf: u32, reg: u16, value: u32);
}

/// A memory window of the VMD, as the processor sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub cpu: u64,
    pub size: u64,
    /// Processor address minus domain address.
    pub delta: u64,
}

/// The windows the domain may use: MEMBAR1, then MEMBAR2 past its reserved
/// start.
pub fn windows(model: Model, membar1: (u64, u64), membar2: (u64, u64), offsets: (u64, u64)) -> [Window; 2] {
    let reserved = model.membar2_reserved().min(membar2.1);
    [
        Window { cpu: membar1.0, size: membar1.1, delta: offsets.0 },
        Window { cpu: membar2.0 + reserved, size: membar2.1 - reserved, delta: offsets.1 },
    ]
}

/// Bridges forward memory with 32-bit addresses (the prefetchable window is
/// left closed), so only a window wholly below 4 GiB serves.
pub fn low_window(windows: &[Window]) -> Option<Window> {
    windows.iter().copied().find(|w| {
        let base = w.cpu.wrapping_sub(w.delta);
        w.size > 0 && base.checked_add(w.size).is_some_and(|end| end <= 1 << 32)
    })
}

/// A memory BAR that was given an address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    /// Processor address, 0 if the BAR has none.
    pub cpu: u64,
    pub size: u64,
    pub is64: bool,
    pub prefetch: bool,
}

/// A function of the domain that is not a bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Function {
    pub bdf: u32,
    pub vendor: u16,
    pub device: u16,
    pub subsystem_vendor: u16,
    pub subsystem: u16,
    pub class: u8,
    pub subclass: u8,
    pub prog_if: u8,
    pub revision: u8,
    pub bars: [Bar; 6],
}

/// What [`enumerate`] found.
#[derive(Default, Debug)]
pub struct Domain {
    pub functions: Vec<Function>,
    pub bridges: usize,
    /// BARs and bridges that did not fit (bus numbers or addresses).
    pub left_out: usize,
}

/// How deep bridges may nest.
const MAX_DEPTH: usize = 8;
/// Granularity of a bridge's memory window.
const BRIDGE_ALIGN: u64 = 1 << 20;

const CMD_MEMORY: u32 = 1 << 1;
const CMD_MASTER: u32 = 1 << 2;
/// The VMD has no legacy interrupt lines.
const CMD_NO_INTX: u32 = 1 << 10;
/// Base above limit: the window forwards nothing.
const MEMORY_CLOSED: u32 = 0x0000_FFF0;

struct Walk<'a, C: Config> {
    cfg: &'a mut C,
    window: Window,
    /// Next free offset in the window.
    used: u64,
    last_bus: u32,
    next_bus: u32,
    out: Domain,
}

fn align_up(v: u64, a: u64) -> u64 {
    v.div_ceil(a) * a
}

/// Numbers the buses of the domain whose first is `start` and which has
/// `buses` of them, places every memory BAR in `window` and sets the bridges
/// to forward it. Always the same result for the same hardware, so that it
/// also sets the domain up again after sleep.
pub fn enumerate<C: Config>(cfg: &mut C, start: u8, buses: u32, window: Window) -> Domain {
    let last_bus = (start as u32 + buses.max(1) - 1).min(255);
    let mut w = Walk { cfg, window, used: 0, last_bus, next_bus: start as u32 + 1, out: Domain::default() };
    w.bus(start as u32, 0);
    w.out
}

impl<C: Config> Walk<'_, C> {
    fn present(&mut self, bdf: u32) -> bool {
        !matches!(self.cfg.read(bdf, 0) & 0xFFFF, 0xFFFF | 0x0000 | 0x0001)
    }

    fn functions(&mut self, bus: u32) -> Vec<u32> {
        let mut out = Vec::new();
        for slot in 0..32 {
            let first = bus << 8 | slot << 3;
            if !self.present(first) {
                continue;
            }
            out.push(first);
            if self.cfg.read(first, 0x0C) & 0x80_0000 != 0 {
                for f in 1..8 {
                    if self.present(first | f) {
                        out.push(first | f);
                    }
                }
            }
        }
        out
    }

    fn header(&mut self, bdf: u32) -> u32 {
        (self.cfg.read(bdf, 0x0C) >> 16) & 0x7F
    }

    fn command(&mut self, bdf: u32, value: u32) {
        // The status half is write-one-to-clear: zeros leave it.
        self.cfg.write(bdf, 0x04, value & 0xFFFF);
    }

    /// Nothing decodes and no bridge claims a bus or a range: what the
    /// firmware left may overlap what comes now.
    fn close(&mut self, bus: u32, list: &[u32]) {
        for &bdf in list {
            let cmd = self.cfg.read(bdf, 0x04) & !(1 | CMD_MEMORY | CMD_MASTER);
            self.command(bdf, cmd);
            if self.header(bdf) == 1 {
                let latency = self.cfg.read(bdf, 0x18) & 0xFF00_0000;
                self.cfg.write(bdf, 0x18, latency | bus);
                self.cfg.write(bdf, 0x1C, 0x0000_00F0); // I/O closed
                self.cfg.write(bdf, 0x20, MEMORY_CLOSED);
                self.cfg.write(bdf, 0x24, MEMORY_CLOSED);
                self.cfg.write(bdf, 0x28, 0xFFFF_FFFF);
                self.cfg.write(bdf, 0x2C, 0);
                self.cfg.write(bdf, 0x30, 0);
            }
        }
    }

    fn bus(&mut self, bus: u32, depth: usize) {
        let list = self.functions(bus);
        self.close(bus, &list);
        for &bdf in &list {
            match self.header(bdf) {
                0 => self.endpoint(bdf),
                1 => self.bridge(bdf, bus, depth),
                _ => self.out.left_out += 1,
            }
        }
    }

    /// An aligned range of the window: (processor address, domain address).
    fn take(&mut self, size: u64) -> Option<(u64, u64)> {
        let base = self.window.cpu.wrapping_sub(self.window.delta);
        let at = align_up(base + self.used, size);
        let end = at.checked_add(size)?;
        if end - base > self.window.size {
            return None;
        }
        self.used = end - base;
        Some((at.wrapping_add(self.window.delta), at))
    }

    /// Sizes and places the `count` BARs at 0x10 (decoding is off).
    fn bars(&mut self, bdf: u32, count: usize) -> [Bar; 6] {
        let mut out = [Bar::default(); 6];
        let mut i = 0;
        while i < count {
            let reg = 0x10 + i as u16 * 4;
            self.cfg.write(bdf, reg, 0xFFFF_FFFF);
            let low = self.cfg.read(bdf, reg);
            let io = low & 1 != 0;
            let is64 = !io && (low >> 1) & 3 == 2 && i + 1 < count;
            let mut mask = (low & 0xFFFF_FFF0) as u64;
            if is64 {
                self.cfg.write(bdf, reg + 4, 0xFFFF_FFFF);
                mask |= (self.cfg.read(bdf, reg + 4) as u64) << 32;
            } else if mask != 0 {
                mask |= 0xFFFF_FFFF_0000_0000;
            }
            let mut address = 0;
            // The VMD forwards no I/O ports.
            if !io && mask != 0 && low != 0xFFFF_FFFF {
                let size = (!mask).wrapping_add(1);
                match self.take(size.max(0x1000)) {
                    Some((cpu, at)) => {
                        address = at;
                        out[i] = Bar { cpu, size, is64, prefetch: low & 8 != 0 };
                    }
                    None => self.out.left_out += 1,
                }
            }
            self.cfg.write(bdf, reg, address as u32);
            if is64 {
                self.cfg.write(bdf, reg + 4, (address >> 32) as u32);
                i += 1;
            }
            i += 1;
        }
        out
    }

    fn endpoint(&mut self, bdf: u32) {
        let bars = self.bars(bdf, 6);
        self.cfg.write(bdf, 0x30, 0); // no expansion ROM
        let cmd = self.cfg.read(bdf, 0x04) | CMD_NO_INTX;
        self.command(bdf, cmd);
        let id = self.cfg.read(bdf, 0);
        let class = self.cfg.read(bdf, 0x08);
        let sub = self.cfg.read(bdf, 0x2C);
        self.out.functions.push(Function {
            bdf,
            vendor: id as u16,
            device: (id >> 16) as u16,
            subsystem_vendor: sub as u16,
            subsystem: (sub >> 16) as u16,
            class: (class >> 24) as u8,
            subclass: (class >> 16) as u8,
            prog_if: (class >> 8) as u8,
            revision: class as u8,
            bars,
        });
    }

    fn bridge(&mut self, bdf: u32, bus: u32, depth: usize) {
        self.bars(bdf, 2);
        self.cfg.write(bdf, 0x38, 0); // no expansion ROM
        if self.next_bus > self.last_bus || depth >= MAX_DEPTH {
            self.out.left_out += 1;
            return;
        }
        self.out.bridges += 1;
        let secondary = self.next_bus;
        self.next_bus += 1;
        let latency = self.cfg.read(bdf, 0x18) & 0xFF00_0000;
        // Every bus still free is behind this bridge while it is searched.
        self.cfg.write(bdf, 0x18, latency | self.last_bus << 16 | secondary << 8 | bus);

        let base = self.window.cpu.wrapping_sub(self.window.delta);
        let before = self.used;
        let first = align_up(base + before, BRIDGE_ALIGN) - base;
        self.used = first;
        self.bus(secondary, depth + 1);
        let subordinate = self.next_bus - 1;
        self.cfg.write(bdf, 0x18, latency | subordinate << 16 | secondary << 8 | bus);

        if self.used == first {
            self.used = before;
        } else {
            self.used = align_up(base + self.used, BRIDGE_ALIGN) - base;
            let low = base + first;
            let high = base + self.used - 1;
            // Base in bits 4-15, limit in bits 20-31: address bits 20-31.
            self.cfg.write(bdf, 0x20, (high as u32 & 0xFFF0_0000) | (low >> 16) as u32 & 0xFFF0);
        }
        let cmd = self.cfg.read(bdf, 0x04) | CMD_MEMORY | CMD_MASTER | CMD_NO_INTX;
        self.command(bdf, cmd);
    }
}
