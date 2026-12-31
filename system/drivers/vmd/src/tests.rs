//! A made-up domain: configuration accesses are routed by the bridges' bus
//! number registers, as on real hardware, and BARs have size masks.

use super::*;

struct Sim {
    /// Dwords of the header and the writable bits of each.
    regs: [u32; 64],
    writable: [u32; 64],
    bus_behind: Vec<(u32, Sim)>,
}

impl Sim {
    fn new(vendor: u16, device: u16, class: u32, header: u8) -> Sim {
        let mut s = Sim { regs: [0; 64], writable: [0; 64], bus_behind: Vec::new() };
        s.regs[0] = (device as u32) << 16 | vendor as u32;
        s.regs[2] = class << 8 | 0x01;
        s.regs[3] = (header as u32) << 16;
        s.writable[1] = 0x0000_FFFF;
        if header & 0x7F == 1 {
            for reg in [0x18, 0x1C, 0x20, 0x24, 0x28, 0x2C, 0x30] {
                s.writable[reg / 4] = 0xFFFF_FFFF;
            }
        }
        s
    }

    /// A memory BAR at `index`: `flags` are its low bits (4: 64-bit).
    fn bar(mut self, index: usize, size: u64, flags: u32) -> Sim {
        let mask = !(size - 1);
        self.regs[4 + index] = flags;
        self.writable[4 + index] = mask as u32 & 0xFFFF_FFF0;
        if flags & 4 != 0 {
            self.writable[5 + index] = (mask >> 32) as u32;
        }
        self
    }

    fn behind(mut self, devfn: u32, s: Sim) -> Sim {
        self.bus_behind.push((devfn, s));
        self
    }
}

struct SimConfig {
    start: u32,
    root: Vec<(u32, Sim)>,
}

fn find(list: &mut [(u32, Sim)], here: u32, bus: u32, devfn: u32) -> Option<&mut Sim> {
    if bus == here {
        return list.iter_mut().find(|(d, _)| *d == devfn).map(|(_, s)| s);
    }
    for (_, s) in list {
        if (s.regs[3] >> 16) & 0x7F == 1 {
            let (secondary, subordinate) = ((s.regs[6] >> 8) & 0xFF, (s.regs[6] >> 16) & 0xFF);
            if secondary != here && (secondary..=subordinate).contains(&bus) {
                return find(&mut s.bus_behind, secondary, bus, devfn);
            }
        }
    }
    None
}

impl Config for SimConfig {
    fn read(&mut self, bdf: u32, reg: u16) -> u32 {
        find(&mut self.root, self.start, bdf >> 8, bdf & 0xFF).map_or(u32::MAX, |s| s.regs[reg as usize / 4])
    }

    fn write(&mut self, bdf: u32, reg: u16, value: u32) {
        if let Some(s) = find(&mut self.root, self.start, bdf >> 8, bdf & 0xFF) {
            let i = reg as usize / 4;
            s.regs[i] = (s.regs[i] & !s.writable[i]) | (value & s.writable[i]);
        }
    }
}

fn root_port() -> Sim {
    Sim::new(0x8086, 0x9a09, 0x060400, 1)
}

fn nvme() -> Sim {
    Sim::new(0x144d, 0xa80a, 0x010802, 0).bar(0, 0x4000, 4)
}

fn reg(c: &mut SimConfig, bdf: u32, reg: u16) -> u32 {
    c.read(bdf, reg)
}

const LOW: Window = Window { cpu: 0x8200_0000, size: 32 << 20, delta: 0 };

#[test]
fn root_port_and_nvme() {
    // Stale numbers and windows, as a firmware would leave them.
    let mut port = root_port().behind(0, nvme());
    port.regs[6] = 0x0005_0500;
    let mut c = SimConfig { start: 224, root: vec![(0x30, port)] };
    let d = enumerate(&mut c, 224, 32, LOW);
    assert_eq!((d.bridges, d.left_out, d.functions.len()), (1, 0, 1));
    let f = d.functions[0];
    assert_eq!((f.bdf, f.vendor, f.device, f.class, f.subclass, f.prog_if), (225 << 8, 0x144d, 0xa80a, 1, 8, 2));
    assert_eq!(f.bars[0], Bar { cpu: 0x8200_0000, size: 0x4000, is64: true, prefetch: false });
    assert_eq!(f.bars[1], Bar::default());
    let port = 224 << 8 | 0x30;
    // primary 0xe0, secondary 0xe1, subordinate 0xe1.
    assert_eq!(reg(&mut c, port, 0x18) & 0x00FF_FFFF, 0x00E1_E1E0);
    // Memory window: one megabyte at 0x82000000.
    assert_eq!(reg(&mut c, port, 0x20), 0x8200_8200);
    assert_eq!(reg(&mut c, port, 0x24), 0x0000_FFF0);
    assert_eq!(reg(&mut c, port, 0x04) & 0x406, 0x406);
    assert_eq!(reg(&mut c, 225 << 8, 0x10), 0x8200_0004);
    assert_eq!(reg(&mut c, 225 << 8, 0x14), 0);
    // The endpoint is not enabled: its driver does that.
    assert_eq!(reg(&mut c, 225 << 8, 0x04) & 0x7, 0);

    // Once more (after sleep), with the same result.
    let again = enumerate(&mut c, 224, 32, LOW);
    assert_eq!(again.functions, d.functions);
}

#[test]
fn two_ports_and_an_empty_one_between() {
    let root = vec![(0x08, root_port().behind(0, nvme())), (0x10, root_port()), (0x18, root_port().behind(0, nvme()))];
    let mut c = SimConfig { start: 0, root };
    let d = enumerate(&mut c, 0, 32, LOW);
    assert_eq!((d.bridges, d.functions.len(), d.left_out), (3, 2, 0));
    assert_eq!(d.functions[0].bdf, 1 << 8);
    assert_eq!(d.functions[1].bdf, 3 << 8);
    // Each port has its own megabyte; the empty one forwards nothing.
    assert_eq!(reg(&mut c, 0x08, 0x20), 0x8200_8200);
    assert_eq!(reg(&mut c, 0x10, 0x20), 0x0000_FFF0);
    assert_eq!(reg(&mut c, 0x18, 0x20), 0x8210_8210);
    assert_eq!(d.functions[1].bars[0].cpu, 0x8210_0000);
}

#[test]
fn a_switch_behind_a_port() {
    let switch = root_port().behind(0, root_port().behind(0, nvme())).behind(8, root_port().behind(0, nvme()));
    let mut c = SimConfig { start: 128, root: vec![(0x00, root_port().behind(0, switch))] };
    let d = enumerate(&mut c, 128, 32, LOW);
    assert_eq!((d.bridges, d.functions.len()), (4, 2));
    // 129: the switch's upstream, 130: its two downstream ports, 131 and 132.
    assert_eq!(reg(&mut c, 128 << 8, 0x18) & 0xFF_FFFF, 0x84_8180);
    assert_eq!(d.functions[0].bdf, 131 << 8);
    assert_eq!(d.functions[1].bdf, 132 << 8);
    assert_eq!(reg(&mut c, 128 << 8, 0x20), 0x8210_8200);
}

#[test]
fn translated_addresses() {
    // In a guest the domain keeps the host's addresses.
    let window = Window { cpu: 0x9000_0000, size: 1 << 20, delta: 0x1000_0000 };
    let mut c = SimConfig { start: 0, root: vec![(0, root_port().behind(0, nvme()))] };
    let d = enumerate(&mut c, 0, 32, window);
    assert_eq!(d.functions[0].bars[0].cpu, 0x9000_0000);
    assert_eq!(reg(&mut c, 1 << 8, 0x10), 0x8000_0004);
    assert_eq!(reg(&mut c, 0, 0x20), 0x8000_8000);
}

#[test]
fn what_does_not_fit_is_left_out() {
    let big = Sim::new(0x10, 2, 0x030000, 0).bar(0, 64 << 20, 0).bar(1, 0x1000, 0);
    let mut c = SimConfig { start: 0, root: vec![(0, big)] };
    let d = enumerate(&mut c, 0, 32, LOW);
    assert_eq!(d.left_out, 1);
    assert_eq!(d.functions[0].bars[0], Bar::default());
    assert_eq!(d.functions[0].bars[1].cpu, 0x8200_0000);
    assert_eq!(reg(&mut c, 0, 0x10), 0);

    // No bus number left for the second port.
    let mut c = SimConfig { start: 0, root: vec![(0, root_port().behind(0, nvme())), (8, root_port().behind(0, nvme()))] };
    let d = enumerate(&mut c, 0, 2, LOW);
    assert_eq!((d.bridges, d.functions.len(), d.left_out), (1, 1, 1));
}

#[test]
fn every_function_of_a_slot() {
    let multi = Sim::new(0x10, 2, 0x010802, 0x80);
    let second = Sim::new(0x10, 3, 0x010802, 0);
    let mut c = SimConfig { start: 0, root: vec![(0, multi), (1, second)] };
    assert_eq!(enumerate(&mut c, 0, 1, LOW).functions.len(), 2);
}

#[test]
fn models_and_first_bus() {
    let client = model(0x9a0b).unwrap();
    assert_eq!((client.msi_entry, client.can_bypass_remap, client.membar2_reserved()), (1, false, 0x2000));
    assert!(client.remaps((0, 0)));
    let server = model(0x28c0).unwrap();
    assert_eq!(server.membar2_reserved(), 0x2010);
    assert!(!server.remaps((0, 0)));
    assert!(server.remaps((0x1000, 0)));
    assert_eq!(model(0x1234), None);
    for id in [0x201d, 0x467f, 0x4c3d, 0xa77f, 0x7d0b, 0xad0b] {
        assert!(model(id).is_some());
    }
    assert_eq!(bus_start(client, 0, 0x0200), Some(0));
    assert_eq!(bus_start(client, 1, 0x0000), Some(0));
    assert_eq!(bus_start(client, 1, 0x0100), Some(128));
    assert_eq!(bus_start(client, 1, 0x0200), Some(224));
    assert_eq!(bus_start(client, 1, 0x0300), None);
    assert_eq!(bus_start(model(0x201d).unwrap(), 1, 0x0200), Some(0));
}

#[test]
fn config_offsets() {
    // ECAM: bus from the domain's first, device/function at bit 12.
    assert_eq!(cfg_offset(224, 225 << 8 | 0x31, 0x1A), Some(1 << 20 | 0x31 << 12 | 0x18));
    assert_eq!(cfg_offset(224, 0, 0), None);
}

#[test]
fn memory_windows() {
    let client = model(0x9a0b).unwrap();
    let w = windows(client, (0x8200_0000, 32 << 20), (0x60_0000_0000, 1 << 20), (0, 0));
    assert_eq!(w[1], Window { cpu: 0x60_0000_2000, size: (1 << 20) - 0x2000, delta: 0 });
    assert_eq!(low_window(&w), Some(w[0]));
    let high = windows(client, (0x61_0000_0000, 32 << 20), (0x60_0000_0000, 1 << 20), (0, 0));
    assert_eq!(low_window(&high), None);
    // High for the processor, low for the domain.
    let guest = windows(client, (0x61_0000_0000, 32 << 20), (0x60_0000_0000, 1 << 20), (0x60_8000_0000, 0));
    assert_eq!(low_window(&guest), Some(guest[0]));
    assert_eq!(shadow_delta(0x9000_0000, 0x8000_0004), 0x1000_0000);
}
