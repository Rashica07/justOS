//! A strict pretend card for the tests: a video BIOS, monitors on their
//! wires, and a display engine that runs the driver's commands from video
//! memory and panics on what the real one would not like.

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use crate::card::{Display, Head, Surface};
use crate::regs::{read_vbios, Chip, Regs};

const MIB: u64 = 1 << 20;
const VRAM: u64 = 4096 * MIB;
const MEM: u64 = 64 * MIB;
/// Where the BIOS scripts leave their marks (made relative to the output).
const MARK: u32 = 0x00e2_0000;

type Mode = (u32, [u32; 4], [u32; 4]);
const FHD: Mode = (148_500, [1920, 2008, 2052, 2200], [1080, 1084, 1089, 1125]);
const QHD: Mode = (241_500, [2560, 2608, 2640, 2720], [1440, 1443, 1448, 1481]);
const UHD: Mode = (594_000, [3840, 4016, 4104, 4400], [2160, 2168, 2178, 2250]);

fn edid(m: Mode, hdmi: Option<(u8, bool)>, six_bits: bool) -> Vec<u8> {
    let (khz, h, v) = m;
    let mut b = vec![0u8; 128];
    b[1..7].fill(255);
    b[20] = if six_bits { 0x95 } else { 0xa5 };
    let (hb, vb) = (h[3] - h[0], v[3] - v[0]);
    let (hs, hw, vs, vw) = (h[1] - h[0], h[2] - h[1], v[1] - v[0], v[2] - v[1]);
    b[54..56].copy_from_slice(&((khz / 10) as u16).to_le_bytes());
    let d = [h[0] as u8, hb as u8, (h[0] >> 8 << 4 | hb >> 8) as u8, v[0] as u8, vb as u8, (v[0] >> 8 << 4 | vb >> 8) as u8, hs as u8, hw as u8, (vs << 4 | vw) as u8, (hs >> 8 << 6 | hw >> 8 << 4) as u8];
    b[56..66].copy_from_slice(&d);
    b[71] = 0x1e;
    b[126] = hdmi.is_some() as u8;
    let end = |b: &mut [u8]| b[127] = b[..127].iter().fold(0u8, |a, x| a.wrapping_sub(*x));
    end(&mut b);
    if let Some((tmds, fast)) = hdmi {
        let mut e = vec![0u8; 128];
        e[..4].copy_from_slice(&[2, 3, 0, 0]);
        let mut at = 4;
        for d in [&[0x67u8, 3, 0x0c, 0, 0x10, 0, 0, tmds][..], &[0xe2, 0, 0x40], &[0x67, 0xd8, 0x5d, 0xc4, 1, 120, 0x80, 0]] {
            if d[1] == 0xd8 && !fast {
                continue;
            }
            e[at..at + d.len()].copy_from_slice(d);
            at += d.len();
        }
        e[2] = at as u8;
        end(&mut e);
        b.extend(e);
    }
    b
}

// ----------------------------------------------------------------------------
// The video BIOS

/// Connectors: 0 HDMI (pads 0), 1 DisplayPort that also does DVI (pads 1),
/// 2 a laptop panel (pads 2), 3 DVI with both links (pads 3).
fn bios_image(chip: Chip) -> Vec<u8> {
    let mut b = vec![0u8; 0x4000];
    let mut free = 0x1000usize;
    let put = |b: &mut Vec<u8>, at: usize, d: &[u8]| b[at..at + d.len()].copy_from_slice(d);
    let p16 = |b: &mut Vec<u8>, at: usize, v: usize| b[at..at + 2].copy_from_slice(&(v as u16).to_le_bytes());
    put(&mut b, 0, &[0x55, 0xaa]);
    p16(&mut b, 0x18, 0x60);
    p16(&mut b, 0x36, 0x400);
    put(&mut b, 0x60, b"PCIR");
    p16(&mut b, 0x6a, 0x18);
    p16(&mut b, 0x70, 0x4000 / 512);
    b[0x75] = 0x80;
    put(&mut b, 0x200, b"\xff\xb8BIT\0");
    put(&mut b, 0x206, &[0, 1, 12, 6, 4, 0]);
    for (i, (id, ver, len, at)) in [(b'I', 1u8, 0x20usize, 0x300usize), (b'U', 1, 2, 0x330), (b'd', 1, 2, 0x332), (b'C', 2, 4, 0x334)].into_iter().enumerate() {
        let e = 0x20c + i * 6;
        put(&mut b, e, &[id, ver]);
        p16(&mut b, e + 2, len);
        p16(&mut b, e + 4, at);
    }
    p16(&mut b, 0x330, 0x600);
    p16(&mut b, 0x332, 0x700);
    p16(&mut b, 0x334, 0x800);

    // DCB, wires, connectors, GPIO.
    put(&mut b, 0x400, &[0x41, 0x1b, 6, 8]);
    p16(&mut b, 0x404, 0x480);
    put(&mut b, 0x406, &0x4edc_bdcbu32.to_le_bytes());
    p16(&mut b, 0x40a, 0x4a0);
    p16(&mut b, 0x414, 0x4e0);
    let out = |kind: u32, wires: u32, conn: u32, or: u32, link: u32, rate: u32| -> [u8; 8] {
        let a = kind | wires << 4 | 0xf << 8 | conn << 12 | or << 24;
        let c = link << 4 | rate << 21 | if kind == 6 { 0xf << 24 } else { 0 };
        let mut o = [0; 8];
        o[..4].copy_from_slice(&a.to_le_bytes());
        o[4..].copy_from_slice(&c.to_le_bytes());
        o
    };
    for (i, o) in [out(2, 0, 0, 1, 1, 0), out(6, 1, 1, 2, 1, 3), out(2, 1, 1, 2, 1, 0), out(6, 2, 2, 4, 2, 2), out(2, 3, 3, 8, 3, 0), out(0xe, 0, 0, 0, 0, 0)].iter().enumerate() {
        put(&mut b, 0x41b + i * 8, o);
    }
    put(&mut b, 0x480, &[0x41, 5, 4, 4, 0x20]);
    for (i, (i2c, aux)) in [(0u32, 0x1fu32), (1, 1), (0x1f, 2), (3, 0x1f)].into_iter().enumerate() {
        put(&mut b, 0x485 + i * 4, &(i2c | aux << 5).to_le_bytes());
    }
    put(&mut b, 0x4e0, &[0x40, 5, 4, 4, 0]);
    // Hotplug lines 0, 1 and 3; the panel has none.
    put(&mut b, 0x4e5, &[0x61, 0x10, 0, 0, 0x46, 0x20, 0, 0, 0x47, 0, 0, 0, 0x31, 0, 2, 0]);
    put(&mut b, 0x4a0, &[0x41, 6, 5, 5, 0, 0]);
    // On is a high input; the panel's power is an output.
    for (i, (func, line, off, on)) in [(0x07u8, 4u8, 2u8, 3u8), (0x08, 5, 2, 3), (0x52, 6, 2, 3), (0x01, 7, 0, 1), (0xff, 0, 0, 0)].into_iter().enumerate() {
        put(&mut b, 0x4a6 + i * 5, &[line, func, 0, 0, off << 4 | on << 6]);
    }

    // Scripts that each leave a mark on the output resource they run for.
    let mut script = |b: &mut Vec<u8>, mark: u8| {
        let at = free;
        free += 10;
        b[at] = 0x7a;
        put(b, at + 1, &(MARK | 0x4000_0000).to_le_bytes());
        put(b, at + 5, &(mark as u32).to_le_bytes());
        b[at + 9] = 0x71;
        at
    };
    let outs = [(2u16, 1u16, 1u16), (6, 2, 1), (2, 2, 1), (6, 4, 2), (2, 8, 3)];
    // What to run around a change of mode.
    put(&mut b, 0x600, &[0x21, 6, 2, outs.len() as u8, 0xc, 0]);
    // What DisplayPort needs.
    let v42 = chip.ampere();
    let dps: Vec<_> = outs.iter().filter(|o| o.0 == 6).collect();
    put(&mut b, 0x700, &[if v42 { 0x42 } else { 0x40 }, 8, 2, dps.len() as u8, 0x11, 10, 4, 4]);
    for i in 0..40u8 {
        // Drive levels that say which row they are.
        put(&mut b, 0x700 + 8 + dps.len() * 2 + i as usize * 4, &if v42 { [i, i + 64, 1, 0] } else { [0, i, i + 64, 1] });
    }
    for (i, &(kind, or, link)) in outs.iter().enumerate() {
        let o = 0x900 + i * 0x40;
        p16(&mut b, 0x606 + i * 2, o);
        let mask = 0xf00 | link << 6 | or;
        p16(&mut b, o, kind as usize);
        p16(&mut b, o + 2, mask as usize);
        b[o + 5] = 1;
        for n in 0..3 {
            let s = script(&mut b, 0x10 + n);
            p16(&mut b, o + 6 + n as usize * 2, s);
        }
        put(&mut b, o + 0xc, &[0xff, (link == 3) as u8]);
        for n in 0..2u8 {
            // A script from 165 MHz up and one below.
            let list = o + 0x20 + n as usize * 8;
            p16(&mut b, o + 0xe + n as usize * 2, list);
            p16(&mut b, list, 16_500);
            let s = script(&mut b, 0x28 + n);
            p16(&mut b, list + 2, s);
            let s = script(&mut b, 0x20 + n);
            p16(&mut b, list + 6, s);
        }
    }
    for (i, &&(kind, or, link)) in dps.iter().enumerate() {
        let o = 0xb00 + i * 0x80;
        p16(&mut b, 0x708 + i * 2, o);
        p16(&mut b, o, kind as usize);
        p16(&mut b, o + 2, (0xf00 | link << 6 | or) as usize);
        let rates = |b: &mut Vec<u8>, at: usize, mark: u8, script: &mut dyn FnMut(&mut Vec<u8>, u8) -> usize| {
            for (n, bw) in [0x1eu8, 0x14, 0x0a, 0].into_iter().enumerate() {
                b[at + n * 3] = bw;
                let s = script(b, mark + n as u8);
                p16(b, at + n * 3 + 1, s);
            }
        };
        rates(&mut b, o + 0x20, 0x40, &mut script);
        p16(&mut b, o + 9, o + 0x20);
        if v42 {
            rates(&mut b, o + 0x40, 0x48, &mut script);
            p16(&mut b, o + 5, o + 0x40);
        } else {
            let s = script(&mut b, 0x30);
            p16(&mut b, o + 5, s);
        }
        for (n, at) in [7usize, 0xb, 0xd, 0xf].into_iter().enumerate() {
            let s = script(&mut b, 0x31 + n as u8);
            p16(&mut b, o + at, s);
        }
    }
    // Clock limits.
    put(&mut b, 0x800, &[0x50, 4, 0x13, 4]);
    for h in 0..4usize {
        let e = 0x804 + h * 0x13;
        b[e] = 0x80 + h as u8;
        for (i, v) in [27usize, 27, 1600, 3200, 25, 54].into_iter().enumerate() {
            p16(&mut b, e + 1 + i * 2, v);
        }
        put(&mut b, e + 13, &[1, 2, 8, 255, 1, 63]);
    }
    b
}

// ----------------------------------------------------------------------------
// Monitors

struct Mon {
    /// The pads it hangs on: 0 to 3.
    pads: u8,
    edid: Vec<u8>,
    dp: bool,
    /// The fastest rate the cable carries, and the drive it wants a lane.
    good: u8,
    drive: u8,
    dpcd: BTreeMap<u32, u8>,
    scdc: BTreeMap<u8, u8>,
    /// The last register number sent.
    at: u8,
    aux_at: u8,
}

#[derive(Default)]
struct Slave {
    lines: u32,
    active: bool,
    bits: u32,
    shift: u8,
    address: Option<u8>,
    /// The device answers this byte / the host does.
    reading: bool,
    named: bool,
    pull: bool,
}

struct Chan {
    started: bool,
    put: u32,
    get: u32,
    /// Stopped at an update until the core takes it along.
    held: bool,
    regs: BTreeMap<u32, u32>,
    armed: BTreeMap<u32, u32>,
}

/// What one head shows.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    pads: u8,
    mode: Mode,
    /// Address and line length in bytes, then the part shown.
    picture: (u64, u32),
    area: (u32, u32, u32, u32),
    scaled_to: (u32, u32),
}

pub struct Fake {
    chip: Chip,
    regs: RefCell<BTreeMap<u32, u32>>,
    vram: RefCell<BTreeMap<u64, u32>>,
    unflushed: Cell<bool>,
    now: Cell<u64>,
    mons: RefCell<Vec<Mon>>,
    slaves: RefCell<BTreeMap<u32, Slave>>,
    chans: RefCell<BTreeMap<u32, Chan>>,
    /// The supervisor step the engine waits in, and the heads it is about.
    step: Cell<u32>,
    marks: RefCell<Vec<(u8, u8)>>,
    /// Breaks: the engine never gets past a supervisor.
    stuck: Cell<bool>,
}

impl Regs for Rc<Fake> {
    fn rd(&self, reg: u32) -> u32 {
        Fake::rd(self, reg)
    }
    fn wr(&self, reg: u32, value: u32) {
        Fake::wr(self, reg, value)
    }
    fn rd8(&self, _: u32) -> u8 {
        0
    }
    fn wr8(&self, _: u32, _: u8) {}
    fn delay_us(&self, us: u32) {
        self.now.set(self.now.get() + us as u64);
    }
    fn now_ms(&self) -> u64 {
        self.now.get() / 1000
    }
}

impl Fake {
    fn new(chip: u16) -> Rc<Fake> {
        let chip = Chip(chip);
        let f = Fake {
            chip,
            regs: Default::default(),
            vram: Default::default(),
            unflushed: Cell::new(false),
            now: Cell::new(0),
            mons: Default::default(),
            slaves: Default::default(),
            chans: Default::default(),
            step: Cell::new(0),
            marks: Default::default(),
            stuck: Cell::new(false),
        };
        // The firmware's copy of the BIOS near the end of video memory.
        let at = VRAM - 2 * MIB;
        for (i, w) in bios_image(chip).chunks(4).enumerate() {
            f.vram.borrow_mut().insert(at + i as u64 * 4, u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        }
        for (reg, v) in [
            (0x62_5f04, (at >> 8) as u32 | 9),
            (0x61_0060, 0xf0f),
            (0x61_0064, 0xff),
            (0x61_0074, 0x404),
            (0x62_54e8, 3),
            (0x10_0ce0, 4 << 4 | 10),
            (0x11_83a4, 4096),
        ] {
            f.regs.borrow_mut().insert(reg, v);
        }
        Rc::new(f)
    }

    fn plug(&self, pads: u8, edid: Vec<u8>, dp: bool) {
        let mut dpcd = BTreeMap::new();
        for (a, v) in [(0, 0x12), (1, 0x1e), (2, 0xc4), (3, 1), (0x200, 1)] {
            dpcd.insert(a, v);
        }
        let mon = Mon { pads, edid, dp, good: 0x1e, drive: 1 | 1 << 3, dpcd, scdc: BTreeMap::new(), at: 0, aux_at: 0 };
        let mut m = self.mons.borrow_mut();
        m.retain(|m| m.pads != pads);
        m.push(mon);
    }
    fn unplug(&self, pads: u8) {
        self.mons.borrow_mut().retain(|m| m.pads != pads);
    }

    fn get(&self, reg: u32) -> u32 {
        self.regs.borrow().get(&reg).copied().unwrap_or(0)
    }
    fn set(&self, reg: u32, v: u32) {
        self.regs.borrow_mut().insert(reg, v);
    }
    fn mem(&self, at: u64) -> u32 {
        assert!(at < VRAM, "read past the end of video memory: {at:#x}");
        self.vram.borrow().get(&at).copied().unwrap_or(0)
    }

    fn rd(&self, reg: u32) -> u32 {
        assert!(reg & 3 == 0, "crooked register {reg:#x}");
        match reg {
            0x70_0000..=0x7f_ffff => self.mem(((self.get(0x1700) as u64) << 16) + (reg - 0x70_0000) as u64),
            0xd014..=0xd0f4 => {
                let pads = (reg - 0xd014) / 0x20;
                let lines = self.get(reg) & 3;
                let pull = self.slaves.borrow().get(&pads).is_some_and(|s| s.pull);
                lines | (lines & 1) << 4 | if lines & 2 != 0 && !pull { 0x20 } else { 0 }
            }
            0xd610..=0xd68c if !self.chip.ampere() => self.gpio((reg - 0xd610) / 4, reg),
            0x2_1200..=0x2_127c if self.chip.ampere() => self.gpio((reg - 0x2_1200) / 4, reg),
            0x61_0630 | 0x61_0664..=0x61_0760 => {
                let id = if reg == 0x61_0630 { 0 } else { (reg - 0x61_0664) / 4 + 1 };
                match (id, self.chans.borrow().get(&id).is_some_and(|c| c.started)) {
                    (0, _) => 0xb_0000,
                    (_, true) => 0x4_0000,
                    // Quiet either way.
                    _ => 0x4_0000,
                }
            }
            0x68_0004 => self.chans.borrow().get(&0).map_or(0, |c| c.get),
            0x69_0000..=0x6d_1fff if reg & 0xfff == 4 => {
                self.chans.borrow().get(&((reg - 0x69_0000) / 0x1000 + 1)).map_or(0, |c| c.get)
            }
            0x68_0100..=0x68_7fff => self.asked(0, reg - 0x68_0000),
            0x68_8100..=0x68_ffff => match self.chans.borrow().get(&0) {
                Some(c) => c.armed.get(&(reg - 0x68_8000)).copied().unwrap_or(0),
                None => self.get(reg),
            },
            _ => self.get(reg),
        }
    }

    fn asked(&self, chan: u32, method: u32) -> u32 {
        self.chans.borrow().get(&chan).and_then(|c| c.regs.get(&method).copied()).unwrap_or(0)
    }
    fn armed(&self, chan: u32, method: u32) -> u32 {
        self.chans.borrow().get(&chan).and_then(|c| c.armed.get(&method).copied()).unwrap_or(0)
    }

    fn gpio(&self, line: u32, reg: u32) -> u32 {
        let there = |pads: u8| self.mons.borrow().iter().any(|m| m.pads == pads);
        let high = match line {
            4 => there(0),
            5 => there(1),
            6 => there(3),
            _ => self.get(reg) & 0x1000 != 0,
        };
        self.get(reg) & !0x4000 | (high as u32) << 14
    }

    fn wr(&self, reg: u32, v: u32) {
        assert!(reg & 3 == 0, "crooked register {reg:#x}");
        match reg {
            0x70_0000..=0x7f_ffff => {
                let at = ((self.get(0x1700) as u64) << 16) + (reg - 0x70_0000) as u64;
                assert!((MEM..MEM + crate::nvd::ROOM).contains(&at), "write to somebody else's memory {at:#x}");
                self.vram.borrow_mut().insert(at, v);
                self.unflushed.set(true);
            }
            0x7_0000 => {
                assert_eq!(v, 1);
                self.unflushed.set(false);
            }
            0xd014..=0xd0f4 => {
                self.set(reg, v & 7);
                self.i2c((reg - 0xd014) / 0x20, v & 3);
            }
            0xd930..=0xdacf => {
                self.set(reg, v);
                let (ch, at) = ((reg - 0xd930) / 0x50, (reg - 0xd930) % 0x50);
                if at == 0x24 {
                    // Claim, then maybe start.
                    let base = reg - 0x24;
                    let owned = if v & 0x10_0000 != 0 { v & !0x0700_0000 | 0x0100_0000 } else { v & !0x0700_0000 };
                    self.set(reg, owned);
                    if v & 0x1_0000 != 0 {
                        assert!(v & 0x10_0000 != 0, "the AUX channel was not claimed");
                        self.aux(ch as u8, base, v);
                        self.set(reg, owned & !0x1_0000);
                    }
                }
                self.aux_presence(ch as u8);
            }
            0x61_04e0..=0x61_05e4 => {
                let id = (reg - 0x61_04e0) / 4;
                self.set(reg, v);
                if v & 0x13 == 0x13 {
                    self.start(id);
                } else if v & 0x10 == 0 {
                    if let Some(c) = self.chans.borrow_mut().get_mut(&id) {
                        c.started = false;
                    }
                }
            }
            0x68_0000 => self.kick(0, v),
            0x69_0000..=0x6d_1fff if reg & 0xfff == 0 => self.kick((reg - 0x69_0000) / 0x1000 + 1, v),
            0x68_0100..=0x68_ffff | 0x69_0001..=0x6d_1fff => panic!("the engine's own state written: {reg:#x}"),
            0x61_1860 => self.set(0x61_1c30, self.get(0x61_1c30) & !v),
            0x61_07a8 => {
                assert_eq!(v, 0x8000_0000);
                self.stepped();
            }
            0x62_54e8 => self.set(reg, if v & 1 == 0 { v & !2 } else { v }),
            0x61_1848..=0x61_185c => self.set(reg, self.get(reg) & !v),
            0x61_c004..=0x61_dc04 if reg & 0x7ff == 4 => self.set(reg, v & !0x8000_0000),
            0x61_c034..=0x61_dc34 if reg & 0x7ff == 0x34 => self.set(reg, v & !0x8000_0000),
            _ if reg & !0x3800 == MARK => self.marks.borrow_mut().push((((reg & 0x3800) >> 11) as u8, v as u8)),
            _ => {
                let known = matches!(
                    reg,
                    0x1700
                        | 0xd604
                        | 0xd610..=0xd68c
                        | 0x2_1200..=0x2_127c
                        | 0xe9c0..=0xe9cc
                        | 0xec00..=0xec3f
                        | 0xef00..=0xefff
                        | 0x61_0010..=0x61_0014
                        | 0x61_0078
                        | 0x61_07ac..=0x61_07b8
                        | 0x61_0b20..=0x61_0f3c
                        | 0x61_1cc0..=0x61_1cf4
                        | 0x61_1d80..=0x61_1db4
                        | 0x61_2200..=0x61_3aff
                        | 0x61_6550..=0x61_7dff
                        | 0x61_c10c..=0x61_ddff
                        | 0x64_0000..=0x64_0fff
                        | 0x6f_0000..=0x6f_0fff
                );
                assert!(known, "write to register {reg:#x}");
                self.set(reg, v);
            }
        }
    }

    // ------------------------------------------------------------------------
    // I2C, bit by bit

    fn wired(&self, pads: u8, aux: bool) -> bool {
        // Pads 1 and 2 carry I2C or AUX, as told.
        !matches!(pads, 1 | 2) || self.get(0xd970 + pads as u32 * 0x50) & 0xc003 == if aux { 2 } else { 0xc001 }
    }

    fn i2c(&self, bus: u32, lines: u32) {
        let pads = bus as u8;
        let mut slaves = self.slaves.borrow_mut();
        let s = slaves.entry(bus).or_default();
        let (was, scl, sda) = (s.lines, lines & 1 != 0, lines & 2 != 0);
        s.lines = lines;
        let mut mons = self.mons.borrow_mut();
        let Some(m) = mons.iter_mut().find(|m| m.pads == pads && !m.dp).filter(|_| self.wired(pads, false)) else {
            *s = Slave { lines, ..Slave::default() };
            return;
        };
        if was & 1 != 0 && scl {
            if was & 2 != 0 && !sda {
                // Start.
                *s = Slave { lines, active: true, ..Slave::default() };
            } else if was & 2 == 0 && sda {
                *s = Slave { lines, ..Slave::default() };
            }
            return;
        }
        if !s.active {
            return;
        }
        if was & 1 == 0 && scl {
            // The clock rises: take a bit.
            if s.bits < 8 && !s.reading {
                s.shift = s.shift << 1 | sda as u8;
            }
            if s.bits == 8 && s.reading && sda {
                // No acknowledge: the host has enough.
                s.active = false;
                s.pull = false;
                return;
            }
            s.bits += 1;
        } else if was & 1 != 0 && !scl {
            // The clock falls: put the next bit out.
            let fetch = |m: &mut Mon, address: u8| {
                let v = if address == 0x50 { m.edid.get(m.at as usize).copied().unwrap_or(0xff) } else { m.scdc.get(&m.at).copied().unwrap_or(0) };
                m.at = m.at.wrapping_add(1);
                v
            };
            if s.bits == 8 && !s.reading {
                match s.address {
                    None => {
                        let a = s.shift >> 1;
                        if a != 0x50 && !(a == 0x54 && m.edid.len() > 128) {
                            s.active = false;
                            return;
                        }
                        s.address = Some(s.shift);
                    }
                    Some(a) if !s.named => {
                        s.named = true;
                        m.at = s.shift;
                        let _ = a;
                    }
                    Some(a) => {
                        assert_eq!(a >> 1, 0x54, "write to the EDID");
                        m.scdc.insert(m.at, s.shift);
                    }
                }
                s.pull = true;
            } else if s.bits == 9 {
                s.bits = 0;
                s.pull = false;
                if s.address.is_some_and(|a| a & 1 != 0) {
                    s.reading = true;
                    s.shift = fetch(m, s.address.unwrap() >> 1);
                    s.pull = s.shift & 0x80 == 0;
                }
            } else if s.reading {
                s.pull = s.bits < 8 && s.shift << s.bits & 0x80 == 0;
            }
        }
    }

    // ------------------------------------------------------------------------
    // AUX

    fn aux_presence(&self, ch: u8) {
        let there = self.wired(ch, true) && self.mons.borrow().iter().any(|m| m.pads == ch && m.dp);
        let reg = 0xd930 + ch as u32 * 0x50 + 0x28;
        self.set(reg, self.get(reg) & !0x1000_0000 | (there as u32) << 28);
    }

    fn aux(&self, ch: u8, base: u32, control: u32) {
        let status = base + 0x28;
        let mut mons = self.mons.borrow_mut();
        let Some(m) = mons.iter_mut().find(|m| m.pads == ch && m.dp) else {
            self.set(status, 0x100);
            return;
        };
        let (kind, address) = (control >> 12 & 0xf, self.get(base + 0x20));
        let size = if control & 0x100 != 0 { 0 } else { (control & 0xf) as usize + 1 };
        let sent: Vec<u8> = (0..size).map(|i| (self.get(base + (i as u32 & !3)) >> (8 * (i & 3))) as u8).collect();
        let mut reply = Vec::new();
        match kind {
            // I2C over AUX, with and without "more to come".
            0 | 4 => {
                assert_eq!(address, 0x50);
                if let Some(&b) = sent.first() {
                    m.aux_at = b;
                }
            }
            1 | 5 => {
                for _ in 0..size {
                    reply.push(m.edid.get(m.aux_at as usize).copied().unwrap_or(0));
                    m.aux_at = m.aux_at.wrapping_add(1);
                }
            }
            8 => {
                for (i, b) in sent.iter().enumerate() {
                    m.dpcd.insert(address + i as u32, *b);
                }
            }
            9 => {
                let state = self.link_state(m);
                for i in 0..size as u32 {
                    reply.push(match address + i {
                        a @ 0x202..=0x207 => state[a as usize - 0x202],
                        a => m.dpcd.get(&a).copied().unwrap_or(0),
                    });
                }
            }
            k => panic!("AUX command {k}"),
        }
        for (i, w) in reply.chunks(4).enumerate() {
            let v = w.iter().enumerate().fold(0, |v, (k, b)| v | (*b as u32) << (8 * k));
            self.set(base + 0x10 + i as u32 * 4, v);
        }
        self.set(status, 0x1000_0000 | reply.len() as u32);
    }

    /// The output resource connected to some pads, and its link.
    fn sor_at(&self, pads: u8) -> Option<(u32, u32)> {
        let half = (pads == 2) as u32;
        let v = self.get(0x61_2308 + pads as u32 * 0x100 + half * 0x80);
        (v & 0xf != 0).then(|| ((v & 0xf) - 1, v >> 4 & 1))
    }

    /// Lane status and the drive asked for, as the monitor sees them.
    fn link_state(&self, m: &Mon) -> [u8; 6] {
        let cfg = |a: u32| m.dpcd.get(&a).copied().unwrap_or(0);
        let mut out = [0u8; 6];
        for i in 0..4 {
            // What it wants: swing 1, pre-emphasis 1.
            out[4 + i / 2] |= ((m.drive & 3) | (m.drive >> 3 & 3) << 2) << (4 * (i & 1));
        }
        let Some((id, link)) = self.sor_at(m.pads) else { return out };
        let (at, link_at) = (id * 0x800, id * 0x800 + link * 0x80);
        let bw = if cfg(0x100) != 0 {
            cfg(0x100)
        } else {
            let e = 0x10 + (cfg(0x115) & 7) as u32 * 2;
            ((cfg(e) as u32 | (cfg(e + 1) as u32) << 8) * 20 / 27_000) as u8
        };
        let field = self.get(0x61_2300 + at) >> 18 & 0x1f;
        let sent = if self.chip.0 >= 0x172 { [6, 0xa, 0x14, 0x1e, 8, 9, 0xc, 0x10][field as usize & 7] } else { field as u8 };
        let lanes = (cfg(0x101) & 0x1f) as u32;
        let control = self.get(0x61_c10c + link_at);
        let ok = bw != 0
            && sent == bw
            && bw <= m.good
            && control >> 16 & 0xf == (1 << lanes) - 1
            && (control & 0x4000 != 0) == (cfg(0x101) & 0x80 != 0)
            && self.get(0x61_c130 + link_at) & 0xf == (1 << lanes) - 1
            && cfg(0x600) & 3 != 2;
        let pattern = self.get(if link == 0 { 0x61_c110 } else { 0x61_c12c } + at);
        let want = match cfg(0x102) & 0xf {
            0 => 0x1010_1010,
            n @ 1..=3 => n as u32 * 0x0101_0101,
            7 => 0x1b1b_1b1b,
            _ => 0,
        };
        if !ok || pattern != want {
            return out;
        }
        for i in 0..lanes {
            let set = cfg(0x103 + i);
            // The drive registers must hold the table's row for it.
            let row = [0u32, 4, 7][(set & 3) as usize] + (set >> 3 & 3) as u32;
            let has = |reg: u32| self.get(reg + link_at) >> (8 * i) & 0xff;
            assert_eq!((has(0x61_c118), has(0x61_c120)), (row, row + 64), "lane {i} driven otherwise than told");
            if set & 0x1b == m.drive {
                out[i as usize / 2] |= if cfg(0x102) & 0xf == 1 { 1 } else { 7 } << (4 * (i & 1));
            }
        }
        out[2] = 1;
        out
    }

    // ------------------------------------------------------------------------
    // The display engine

    fn start(&self, id: u32) {
        assert_eq!(self.get(0x61_0010), 9);
        assert!(!self.unflushed.get(), "channel {id} started before its memory was flushed");
        assert!(self.get(0x62_54e8) & 2 == 0, "the firmware still holds the engine");
        let mut chans = self.chans.borrow_mut();
        // What the firmware armed carries over.
        let armed = if id == 0 {
            self.regs.borrow().range(0x68_8000..0x69_0000).map(|(r, v)| (r - 0x68_8000, *v)).collect()
        } else {
            BTreeMap::new()
        };
        let regs = armed.clone();
        chans.insert(id, Chan { started: true, put: 0, get: 0, held: false, regs, armed });
    }

    fn ring(&self, id: u32) -> u64 {
        let (low, high) = (self.get(0x61_0b24 + id * 0x10), self.get(0x61_0b20 + id * 0x10));
        assert_eq!(low & 3, 1, "ring {id} not in video memory");
        (((high as u64) << 32 | low as u64) & !3) << 8
    }

    fn kick(&self, id: u32, put: u32) {
        assert!(!self.unflushed.get(), "commands of channel {id} not flushed");
        {
            let mut chans = self.chans.borrow_mut();
            let Some(c) = chans.get_mut(&id) else {
                assert_eq!(put, 0);
                return;
            };
            c.put = put;
        }
        self.run(id);
        // A window may have been waiting for this, or this for a window.
        self.meet();
    }

    fn run(&self, id: u32) {
        let ring = self.ring(id);
        loop {
            let (get, put, stop) = {
                let c = &self.chans.borrow()[&id];
                (c.get, c.put, !c.started || c.held)
            };
            if get == put || stop {
                return;
            }
            let head = self.mem(ring + get as u64);
            if head == 0x2000_0000 {
                self.chans.borrow_mut().get_mut(&id).unwrap().get = 0;
                continue;
            }
            assert_eq!(head & 0xf003_0003, 0, "channel {id}: strange command {head:#x}");
            let (count, method) = (head >> 18 & 0x3ff, head & 0xfffc);
            assert!(count != 0, "channel {id}: empty command at {get:#x}");
            for i in 0..count {
                let (m, v) = (method + i * 4, self.mem(ring + (get + 4 + i * 4) as u64));
                assert!(method_known(self.chip, id, m), "channel {id}: method {m:#x} = {v:#x}");
                self.chans.borrow_mut().get_mut(&id).unwrap().regs.insert(m, v);
            }
            let mut chans = self.chans.borrow_mut();
            let c = chans.get_mut(&id).unwrap();
            c.get = get + 4 + count * 4;
            if method == 0x200 {
                c.held = true;
            }
        }
    }

    /// Lets updates through once everybody they name has arrived.
    fn meet(&self) {
        let held = |id: u32| self.chans.borrow().get(&id).is_some_and(|c| c.held);
        if !held(0) || self.step.get() != 0 {
            return;
        }
        let named = self.asked(0, 0x21c);
        for w in (0..32).filter(|w| named >> w & 1 != 0) {
            if !held(1 + w) {
                return;
            }
            assert_eq!((self.asked(1 + w, 0x370), self.asked(1 + w, 0x374)), (1, 1 << w), "window {w} does not wait for the core");
            if self.asked(1 + w, 0x200) & 1 << 12 != 0 {
                assert!(held(33 + w), "window {w} waits for its place");
            }
        }
        // Does an output or a clock change?
        let mut any = false;
        for h in 0..4u32 {
            let differs = |m: u32| self.asked(0, m) != self.armed(0, m);
            let or = (0..4).any(|s| {
                let m = 0x300 + s * 0x20;
                differs(m) && (self.asked(0, m) | self.armed(0, m)) >> h & 1 != 0
            });
            let raster = [0x2064, 0x2068, 0x206c, 0x2070, 0x200c].iter().any(|m| differs(m + h * 0x400));
            let mask = (or as u32) << 12 | ((or || raster) as u32) << 16;
            self.set(0x61_07ac + h * 4, mask);
            any |= mask != 0;
        }
        if any {
            self.step.set(1);
            self.set(0x61_1c30, 1);
        } else {
            self.arm();
        }
    }

    fn stepped(&self) {
        let step = self.step.get();
        assert!(step != 0, "a supervisor answered that nobody raised");
        assert_eq!(self.get(0x61_1c30) & 7, 0, "answered before it was acknowledged");
        if self.stuck.get() {
            return;
        }
        if step < 4 {
            self.step.set(step * 2);
            self.set(0x61_1c30, step * 2);
            // The masks are still wanted.
            for h in 0..4u32 {
                let was = (0..4).any(|s| {
                    let m = 0x300 + s * 0x20;
                    self.asked(0, m) != self.armed(0, m) && (self.asked(0, m) | self.armed(0, m)) >> h & 1 != 0
                });
                self.set(0x61_07ac + h * 4, if was { 0x1_1000 } else { 0 });
            }
        } else {
            self.step.set(0);
            self.arm();
        }
    }

    fn arm(&self) {
        let named = self.asked(0, 0x21c);
        {
            let mut chans = self.chans.borrow_mut();
            for (id, c) in chans.iter_mut() {
                let with = *id == 0 || (*id < 33 && named >> (id - 1) & 1 != 0) || (*id >= 33 && named >> (id - 33) & 1 != 0);
                if with && c.held {
                    c.held = false;
                    c.armed = c.regs.clone();
                }
            }
        }
        if self.asked(0, 0x20c) & 1 << 12 != 0 {
            let (flags, start, _) = self.object(0, self.asked(0, 0x208));
            assert_eq!(flags & 0xf, 5);
            self.vram.borrow_mut().insert(start, 2 << 30);
        }
        for h in 0..4 {
            self.shown(h);
        }
        let ids: Vec<u32> = self.chans.borrow().keys().copied().collect();
        for id in ids {
            self.run(id);
        }
    }

    /// Finds a memory description by its handle, as the engine does.
    fn object(&self, chan: u32, handle: u32) -> (u32, u64, u64) {
        let base = (self.get(0x61_0014) as u64) << 16;
        assert_eq!(base, MEM);
        let mut slot = (handle & 0x3ff) ^ (handle >> 10 & 0x3ff) ^ (handle >> 20 & 0x3ff) ^ handle >> 30 ^ chan << 6;
        for _ in 0..0x400 {
            let (h, c) = (self.mem(base + slot as u64 * 8), self.mem(base + slot as u64 * 8 + 4));
            assert!(c != 0, "channel {chan}: no object {handle:#x}");
            if h == handle && c >> 25 == chan {
                let at = base + (c >> 9 & 0xffff) as u64;
                let w = |i: u64| self.mem(at + i * 4) as u64;
                return (w(0) as u32, (w(1) | w(2) << 32) << 8, ((w(3) | w(4) << 32) << 8) + 0x100);
            }
            slot = (slot + 1) & 0x3ff;
        }
        panic!("channel {chan}: no object {handle:#x}");
    }

    fn table(&self, chan: u32, handle: u32, offset: u32, last: u32) {
        let (_, start, _) = self.object(chan, handle);
        let at = start + ((offset as u64) << 8) + 0x20;
        let step = |i: u64| self.mem(at + i * 8) & 0xffff;
        assert_eq!((step(0), step(1023), step(1024)), (0, last, last), "the colour table");
        assert!((1..1024).all(|i| step(i) > step(i - 1)));
        assert_eq!(self.mem(at + 5 * 8) >> 16, self.mem(at + 5 * 8 + 4));
    }

    fn pixel_khz(&self, h: u32) -> f64 {
        let at = h * 0x40;
        let (n, m, p, frac);
        if self.chip.ampere() {
            assert_eq!((self.get(0xef00 + at), self.get(0xe9c0 + h * 4)), (0x0208_0004, 1));
            let (a, b) = (self.get(0xef18 + at), self.get(0xef04 + at));
            (n, frac, p, m) = (a >> 16, a as u16, b >> 16, b & 0xff);
        } else {
            let a = self.get(0xef04 + at);
            (p, n, m) = (a >> 16, a >> 8 & 0xff, a & 0xff);
            frac = (self.get(0xef10 + at) >> 16) as u16;
        }
        27_000.0 * (n as f64 + (frac as i16 as f64 + 4096.0) / 8192.0) / (m * p) as f64
    }

    /// What a head shows, with every setting on the way checked.
    fn shown(&self, h: u32) -> Option<Shown> {
        let mut on = (0..4u32).filter(|s| self.armed(0, 0x300 + s * 0x20) >> h & 1 != 0);
        let sor = on.next()?;
        assert!(on.next().is_none(), "two outputs on head {h}");
        let control = self.armed(0, 0x300 + sor * 0x20);
        let proto = control >> 8 & 0xf;
        let a = |m: u32| self.armed(0, m + h * 0x400);
        let turing = self.chip.turing();

        // The raster, turned back into what an EDID says.
        let axis = |by: u32| {
            let g = |m: u32| a(m) >> by & 0x7fff;
            let (total, sync, end, start) = (g(0x2064), g(0x2068), g(0x206c), g(0x2070));
            let shown = start - end;
            let front = total - 1 - start;
            [shown, shown + front, shown + front + sync + 1, total]
        };
        let khz = a(0x200c) / 1000;
        let mode = (khz, axis(0), axis(16));
        assert!((self.pixel_khz(h) - khz as f64).abs() < khz as f64 / 2000.0, "head {h}: clock {} for {khz}", self.pixel_khz(h));
        assert_eq!(a(0x2028), a(0x200c));

        let pads = (0..4u8).find(|p| self.sor_at(*p).is_some_and(|(s, _)| s == sor)).expect("pixels go nowhere");
        let mons = self.mons.borrow();
        let dual = proto == 5;
        assert_eq!(self.sor_at(pads).unwrap().1, (proto == 2 || proto == 9) as u32, "wrong link");
        assert!(self.get(0x61_c004 + sor * 0x800) & 1 != 0, "output resource asleep");
        let clock = self.get(0x61_2300 + sor * 0x800);
        assert_eq!(self.get(0x61_2200 + h * 0x800) & 0xf, 1);
        let hdmi = self.get(0x61_65c0 + h * 0x800) & 0x4000_0000 != 0;
        // With the monitor pulled out in the meantime nobody complains.
        if let Some(m) = mons.iter().find(|m| m.pads == pads) {
            assert_eq!(m.dp, proto >= 8, "wrong kind of signal");
            if m.dp {
                let s = self.link_state(m);
                let lanes = m.dpcd[&0x101] & 0x1f;
                assert!((0..lanes).all(|i| s[i as usize / 2] >> (4 * (i & 1)) & 7 == 7), "head {h}: untrained link");
                assert!(!hdmi);
                assert!(self.get(0x61_6568 + h * 0x800) & 0xffff != 0);
                assert_eq!(self.get(0x61_6550 + h * 0x800) & 0x0800_0000, 0x0800_0000);
            } else {
                assert_eq!(hdmi, m.edid.len() > 128, "HDMI only for who asks");
                let fast = khz > 340_000;
                if self.chip.0 >= 0x172 {
                    assert_eq!(self.get(0xec04 + sor * 0x10), fast as u32);
                } else {
                    assert_eq!(clock & 0x7c_0000, if fast { 0x14 } else { 0xa } << 18);
                    assert_eq!(clock & 0x707, if dual { 0x101 } else { (fast as u32) << 8 });
                }
                assert_eq!(m.scdc.get(&0x20).copied().unwrap_or(0) & 3, if fast { 3 } else { 0 });
                assert_eq!(self.get(0x61_c5bc + sor * 0x800) & 3, if fast { 3 } else { 0 });
                assert_eq!(dual, khz > 165_000 && !hdmi);
            }
            if hdmi {
                let f = h * 0x400;
                let (r, w) = (|r: u32| self.get(r + f), |r: u32, i: u32| self.get(r + f) >> (8 * i) & 0xff);
                assert_eq!((r(0x6f_0000) & 1, r(0x6f_00c0) & 1, r(0x6f_0008)), (1, 1, 0x0d_0282));
                let sum: u32 = [0x82, 2, 13].iter().sum::<u32>()
                    + (0..4).map(|i| w(0x6f_000c, i) + w(0x6f_0014, i)).sum::<u32>()
                    + (0..3).map(|i| w(0x6f_0010, i) + w(0x6f_0018, i)).sum::<u32>();
                assert_eq!(sum & 0xff, 0, "the picture's description");
            }
        }

        let output = [0, if proto >= 8 { 1 } else { 2 }, 3, 4][pads as usize];
        assert_eq!(a(0x2020), 1 << output);
        let depth = a(0x2004) >> 4 & 0xf;
        assert_eq!((depth == 1, a(0x2018) & 1 != 0), (pads == 2, pads == 2), "six bits only on the panel");
        if turing {
            self.table(0, a(0x2288), a(0x228c), 0xffff);
        }

        let w = 2 * h;
        assert_eq!(self.armed(0, 0x1000 + w * 0x80), h);
        let g = |m: u32| self.armed(1 + w, m);
        let pair = |v: u32| (v & 0xffff, v >> 16);
        let (flags, start, end) = self.object(1 + w, g(0x240));
        assert_eq!(flags & 0xf, 5);
        assert_eq!(g(0x228), if self.chip.ampere() { 0 } else { 0x10 });
        assert_eq!(g(0x22c), 0xe6);
        let (address, pitch) = (start + ((g(0x260) as u64) << 8), g(0x230) * 64);
        let (across, down) = pair(g(0x224));
        assert_eq!(across * 4, pitch);
        let ((x, y), (cw, ch)) = (pair(g(0x290)), pair(g(0x298)));
        assert!(x + cw <= across && y + ch <= down);
        assert!(address + (pitch * down) as u64 <= end);
        assert_eq!((g(0x298), a(0x204c)), (g(0x2a4), g(0x298)));
        if turing {
            self.table(1 + w, g(0x444), g(0x448), 14 << 10 | 0x3ff);
        }
        assert_eq!(self.armed(33 + w, 0x208), 0);
        let scaled_to = pair(a(0x2058));
        assert!(scaled_to.0 <= mode.1[0] && scaled_to.1 <= mode.2[0]);
        Some(Shown { pads, mode, picture: (address, pitch), area: (x, y, cw, ch), scaled_to })
    }

    fn screen(&self) -> Vec<Shown> {
        (0..4).filter_map(|h| self.shown(h)).collect()
    }
}

/// The methods the driver has a reason to use, by channel and family.
fn method_known(chip: Chip, id: u32, m: u32) -> bool {
    let turing = chip.turing();
    match id {
        0 => match m {
            0x200 | 0x208 | 0x20c | 0x218 | 0x21c => true,
            0x300..=0x3ff => m & 0x1f == 0,
            0x1000..=0x17ff => matches!(m & 0x7f, 0 | 4 | 8 | 0x10),
            0x2000..=0x2fff => match m & 0x3ff {
                0x000 | 0x004 | 0x008 | 0x00c | 0x018 | 0x020 | 0x028 | 0x030 | 0x04c | 0x058 | 0x088 | 0x09c => true,
                0x064..=0x074 => true,
                0x280..=0x28c => turing,
                0x0ac => !turing,
                _ => false,
            },
            _ => false,
        },
        1..=32 => match m {
            0x200 | 0x224..=0x230 | 0x240 | 0x260 | 0x290 | 0x298 | 0x2a4 | 0x2ec..=0x304 | 0x308 | 0x370 | 0x374 => true,
            0x400..=0x42c | 0x440..=0x448 => turing,
            0x2b8 => !turing,
            _ => false,
        },
        _ => matches!(m, 0x200 | 0x208),
    }
}

// ----------------------------------------------------------------------------
// Tests

const CHIPS: [u16; 6] = [0x140, 0x162, 0x164, 0x168, 0x172, 0x174];
const PICTURE: Surface = Surface { address: 128 * MIB, pitch: 4480, height: 1440 };

fn open(f: &Rc<Fake>) -> Display<Rc<Fake>> {
    let bios = read_vbios(f, f.chip).expect("the BIOS");
    Display::new(f.clone(), f.chip, bios, MEM).unwrap()
}

fn hdmi_monitor(f: &Fake) {
    f.plug(0, edid(FHD, Some((60, false)), false), false);
}
fn dp_monitor(f: &Fake) {
    f.plug(1, edid(QHD, None, false), true);
}

fn expect(pads: u8, mode: Mode, area: (u32, u32, u32, u32)) -> Shown {
    Shown { pads, mode, picture: (PICTURE.address, PICTURE.pitch * 4), area, scaled_to: (mode.1[0], mode.2[0]) }
}

fn quiet(d: &mut Display<Rc<Fake>>) {
    let notes = d.notes();
    assert!(notes.is_empty(), "{notes:?}");
}

/// The marks since the last look, of one output resource.
fn marks(f: &Fake) -> Vec<u8> {
    f.marks.take().into_iter().map(|m| m.1).collect()
}

#[test]
fn board() {
    let f = Fake::new(0x164);
    hdmi_monitor(&f);
    dp_monitor(&f);
    let mut d = open(&f);
    assert_eq!(d.outputs(), [Some((1920, 1080)), Some((2560, 1440)), None, None]);
    assert!(d.modes().contains(&(1280, 720)));
    let notes = d.notes();
    assert_eq!(notes, ["HDMI 0: 1920x1080 at 60 Hz over HDMI", "DisplayPort 1: 2560x1440 at 60 Hz over DisplayPort"]);
}

#[test]
fn hdmi_and_displayport() {
    for chip in CHIPS {
        let f = Fake::new(chip);
        hdmi_monitor(&f);
        dp_monitor(&f);
        let mut d = open(&f);
        d.notes();
        let heads: [Head; 2] = [(0, 0, 0, 1920, 1080), (1, 1920, 0, 2560, 1440)];
        d.show(&heads, &PICTURE).unwrap();
        quiet(&mut d);
        let want = [expect(0, FHD, (0, 0, 1920, 1080)), expect(1, QHD, (1920, 0, 2560, 1440))];
        assert_eq!(f.screen(), want, "{chip:#x}");
        // HDMI: the clock's scripts, below 165 MHz. DisplayPort: spread
        // spectrum, the rate, the end; then the clock's from 165 MHz.
        let v42 = f.chip.ampere();
        let want: &[u8] = if v42 { &[0x20, 0x21, 0x32, 0x48, 0x40, 0x31, 0x28, 0x29] } else { &[0x20, 0x21, 0x32, 0x30, 0x40, 0x31, 0x28, 0x29] };
        assert_eq!(marks(&f), want, "{chip:#x}");
        // Moving the picture changes no clock and runs no script.
        d.show(&[(0, 640, 0, 1920, 1080), heads[1]], &PICTURE).unwrap();
        assert_eq!(f.screen()[0].area, (640, 0, 1920, 1080));
        assert!(marks(&f).is_empty());
        // One goes off, with the scripts for that.
        d.show(&heads[..1], &PICTURE).unwrap();
        assert_eq!(f.screen(), [expect(0, FHD, (0, 0, 1920, 1080))]);
        assert_eq!(marks(&f), [0x11, 0x12, 0x34]);
        quiet(&mut d);
    }
}

#[test]
fn many_changes() {
    // Enough for every ring to start again a few times.
    let f = Fake::new(0x172);
    hdmi_monitor(&f);
    dp_monitor(&f);
    let mut d = open(&f);
    d.notes();
    for i in 0..200u32 {
        let x = i % 64;
        let two: [Head; 2] = [(0, x, 0, 1920, 1080), (1, x, 0, 2560, 1440)];
        d.show(if i % 5 == 0 { &two[1..] } else { &two }, &PICTURE).unwrap();
        assert!(f.screen().iter().all(|s| s.area.0 == x));
    }
    quiet(&mut d);
}

#[test]
fn smaller_picture_is_scaled() {
    let f = Fake::new(0x164);
    hdmi_monitor(&f);
    let mut d = open(&f);
    d.show(&[(0, 0, 0, 1366, 768)], &PICTURE).unwrap();
    let s = f.screen();
    assert_eq!((s[0].mode, s[0].area, s[0].scaled_to), (FHD, (0, 0, 1366, 768), (1920, 1078)));
}

#[test]
fn laptop_panel() {
    for chip in CHIPS {
        let f = Fake::new(chip);
        f.plug(2, edid(FHD, None, true), true);
        // Newer panels list their rates; only 2.7 GB/s is in range.
        for (a, v) in [(0u32, 0x14u8), (0x10, 0xbc), (0x11, 0x34)] {
            f.mons.borrow_mut()[0].dpcd.insert(a, v);
        }
        let mut d = open(&f);
        assert_eq!(d.outputs()[2], Some((1920, 1080)));
        d.show(&[(2, 0, 0, 1920, 1080)], &PICTURE).unwrap();
        d.notes();
        assert_eq!(f.screen(), [expect(2, FHD, (0, 0, 1920, 1080))]);
        // Its power was off, and nobody else turns it on.
        assert_eq!(f.gpio(7, if f.chip.ampere() { 0x2_1200 } else { 0xd610 } + 28) & 0x1000, 0x1000);
    }
}

#[test]
fn dvi() {
    for (mode, dual) in [(FHD, false), (QHD, true)] {
        let f = Fake::new(0x140);
        f.plug(3, edid(mode, None, false), false);
        // The other DVI, on the connector that could do DisplayPort.
        f.plug(1, edid(FHD, None, false), false);
        let mut d = open(&f);
        let (w, h) = (mode.1[0], mode.2[0]);
        d.show(&[(3, 0, 0, w, h), (1, 0, 0, 1920, 1080)], &PICTURE).unwrap();
        d.notes();
        assert_eq!(f.screen(), [expect(3, mode, (0, 0, w, h)), expect(1, FHD, (0, 0, 1920, 1080))]);
        assert_eq!(f.get(0x61_c10c), 0);
        assert_eq!(f.get(0x61_2300) & 1 != 0, dual);
    }
}

#[test]
fn hdmi_two() {
    for chip in CHIPS {
        let f = Fake::new(chip);
        f.plug(0, edid(UHD, Some((68, true)), false), false);
        let mut d = open(&f);
        let fb = Surface { address: 128 * MIB, pitch: 3840, height: 2160 };
        d.show(&[(0, 0, 0, 3840, 2160)], &fb).unwrap();
        d.notes();
        let s = f.screen();
        assert_eq!((s[0].mode, s[0].scaled_to), (UHD, (3840, 2160)), "{chip:#x}");
    }
}

#[test]
fn bad_cable() {
    for chip in [0x140, 0x164, 0x174] {
        let f = Fake::new(chip);
        dp_monitor(&f);
        f.mons.borrow_mut()[0].good = 0x0a;
        let mut d = open(&f);
        d.notes();
        d.show(&[(1, 0, 0, 2560, 1440)], &PICTURE).unwrap();
        assert_eq!(f.mons.borrow()[0].dpcd[&0x100], 0x0a);
        // Too bad for any rate that carries it: an error, not a hang.
        let f = Fake::new(chip);
        dp_monitor(&f);
        f.mons.borrow_mut()[0].good = 0x06;
        let mut d = open(&f);
        let e = d.show(&[(1, 0, 0, 2560, 1440)], &PICTURE).unwrap_err();
        assert!(e.contains("does not come up"), "{e}");
        assert!(f.screen().is_empty());
        assert_eq!(f.get(0x61_2408) & 0x1f, 0);
    }
}

#[test]
fn plugging() {
    for chip in [0x140, 0x164, 0x172] {
        let f = Fake::new(chip);
        hdmi_monitor(&f);
        let mut d = open(&f);
        d.notes();
        d.show(&[(0, 0, 0, 1920, 1080)], &PICTURE).unwrap();
        assert!(!d.poll());
        dp_monitor(&f);
        assert!(d.poll());
        assert_eq!(d.outputs()[1], Some((2560, 1440)));
        d.show(&[(0, 0, 0, 1920, 1080), (1, 0, 0, 2560, 1440)], &PICTURE).unwrap();
        assert!(!d.poll());
        f.unplug(0);
        assert!(d.poll());
        assert_eq!(f.screen(), [expect(1, QHD, (0, 0, 2560, 1440))]);
        // A link that drops is trained again.
        f.mons.borrow_mut()[0].dpcd.insert(0x100, 0);
        assert!(d.poll());
        assert!(f.screen().is_empty());
        d.show(&[(1, 0, 0, 2560, 1440)], &PICTURE).unwrap();
        assert_eq!(f.screen().len(), 1);
        assert!(!d.poll());
    }
}

/// Puts a firmware's picture on the HDMI monitor: head 1, resource 2.
fn firmware(f: &Fake) {
    f.set(0x68_8340, 1 << 1 | 1 << 8);
    f.set(0x61_2308, 3);
}

#[test]
fn from_the_firmware() {
    for chip in CHIPS {
        let f = Fake::new(chip);
        hdmi_monitor(&f);
        firmware(&f);
        let mut d = open(&f);
        assert_eq!(d.firmware_heads(), Some(&[0usize][..]));
        assert!(d.is_firmware(&[(0, 0, 0, 1024, 768)]));
        assert!(!d.poll());
        assert_eq!(f.get(0x62_54e8), 3, "left alone until asked");
        d.notes();
        d.show(&[(0, 0, 0, 1920, 1080)], &PICTURE).unwrap();
        quiet(&mut d);
        assert_eq!(d.firmware_heads(), None);
        assert_eq!(f.screen(), [expect(0, FHD, (0, 0, 1920, 1080))]);
        // The firmware's output was taken down by the book first.
        assert_eq!(marks(&f), [0x11, 0x12, 0x20, 0x21], "{chip:#x}");
    }
}

#[test]
fn refusals() {
    let f = Fake::new(0x164);
    hdmi_monitor(&f);
    let mut d = open(&f);
    assert!(d.show(&[(3, 0, 0, 1920, 1080)], &PICTURE).is_err());
    assert!(d.show(&[(0, 0, 0, 2560, 1440)], &PICTURE).is_err());
    assert_eq!(f.get(0x62_54e8), 3, "nothing was touched for these");

    // An engine that hangs: an error after a while.
    f.stuck.set(true);
    let e = d.show(&[(0, 0, 0, 1920, 1080)], &PICTURE).unwrap_err();
    assert!(e.contains("does not finish"), "{e}");

    // An engine that is switched off, a chip the driver does not know.
    let f = Fake::new(0x164);
    let bios = || crate::vbios::Bios::new(bios_image(Chip(0x164))).unwrap();
    f.set(0x61_0060, 0xffff_ffff);
    assert!(Display::new(f.clone(), f.chip, bios(), MEM).is_err());
    assert!(Display::new(f.clone(), Chip(0x192), bios(), MEM).is_err());
}

#[test]
fn bios_from_the_rom_chip() {
    let f = Fake::new(0x164);
    f.set(0x62_5f04, 0);
    // Behind a header of its own.
    f.set(0x30_0000, 0x4947_564e);
    f.set(0x30_0004, 0x0010_0100);
    f.set(0x30_0014, 0x1000);
    for (i, w) in bios_image(f.chip).chunks(4).enumerate() {
        f.set(0x30_1000 + i as u32 * 4, u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
    }
    f.set(0x8_8050, 1);
    struct Shadow(Rc<Fake>);
    impl Regs for Shadow {
        fn rd(&self, r: u32) -> u32 {
            if r >> 20 == 3 && self.0.get(0x8_8050) & 1 != 0 { 0 } else { self.0.get(r) }
        }
        fn wr(&self, r: u32, v: u32) {
            assert_eq!(r, 0x8_8050);
            self.0.set(r, v);
        }
        fn rd8(&self, _: u32) -> u8 {
            0
        }
        fn wr8(&self, _: u32, _: u8) {}
        fn delay_us(&self, _: u32) {}
        fn now_ms(&self) -> u64 {
            0
        }
    }
    let bios = read_vbios(&Shadow(f.clone()), f.chip).unwrap();
    assert_eq!((bios.len(), bios.outputs().len()), (0x4000, 5));
    assert_eq!(f.get(0x8_8050), 1);
}

/// A damaged BIOS may be refused or make the card unusable, never crash or
/// hang the driver.
#[test]
fn damaged_bios() {
    let good = bios_image(Chip(0x164));
    let mut seed = 1u32;
    for _ in 0..3000 {
        let mut b = good.clone();
        for _ in 0..4 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let at = 0x200 + (seed >> 8) as usize % 0xe00;
            b[at] = (seed >> 4) as u8;
        }
        let Some(bios) = crate::vbios::Bios::new(b) else { continue };
        for o in bios.outputs() {
            let _ = (bios.connector(o.connector), bios.wires(o.i2c), bios.gpios(), bios.pll(0));
            let _ = (bios.ied_off(&o, 0, 1), bios.ied_on(&o, 0, 1, 0, 148_500, 1));
            if let Some(t) = bios.dp(&o) {
                let _ = (bios.dp_rate_script(&t, 10), bios.dp_rate_before(&t, 10), bios.dp_drive(&t, 0, 1, 1));
            }
        }
    }
}

