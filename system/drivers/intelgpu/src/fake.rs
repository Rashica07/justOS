//! A display engine made of a register map, with monitors plugged in: it
//! checks that what the driver writes comes in a legal order and adds up to
//! a picture. Written by the same hand as the driver: what was misread in
//! the manuals is wrong in both.

use crate::clocks::Gen;
use crate::display::{Chip, Display, Io, Pch};
use crate::monitor::Child;
use crate::plan_planes;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub struct Plug {
    pub ddi: u8,
    pub pin: u8,
    pub hpd: u32,
    pub edid: Vec<u8>,
    pub dp: bool,
    /// The fastest link the cable takes (it fails to train above).
    pub cable_khz: u32,
}

pub struct Fake {
    gen: Gen,
    r: RefCell<BTreeMap<usize, u32>>,
    plugs: RefCell<Vec<Plug>>,
    /// Per DDI: the monitor's registers.
    dpcd: RefCell<BTreeMap<(u8, u32), u8>>,
    i2c_at: Cell<usize>,
    gmbus: Cell<(usize, usize)>,
    now: Cell<u64>,
    pub errors: RefCell<BTreeSet<String>>,
    ref_khz: u32,
}

fn combo_base(phy: u8) -> usize {
    [0x16_2000, 0x6_C000, 0x16_0000, 0x16_1000, 0x16_B000][phy as usize]
}

impl Fake {
    fn get(&self, r: usize) -> u32 {
        *self.r.borrow().get(&r).unwrap_or(&0)
    }
    fn put(&self, r: usize, v: u32) {
        self.r.borrow_mut().insert(r, v);
    }
    fn bad(&self, s: String) {
        self.errors.borrow_mut().insert(s);
    }

    fn new(gen: Gen, ref_khz: u32) -> Fake {
        let f = Fake {
            gen,
            r: Default::default(),
            plugs: Default::default(),
            dpcd: Default::default(),
            i2c_at: Cell::new(0),
            gmbus: Cell::new((0, 0)),
            now: Cell::new(0),
            errors: Default::default(),
            ref_khz,
        };
        f.put(0x4_6000, 1294); // 648 MHz
        f.put(0x4_6010, 3 << 30);
        if gen != Gen::Skl {
            f.put(0x4_6010, 0);
            f.put(0x4_6070, 3 << 30);
            f.put(0x5_1004, match ref_khz { 24_000 => 0, 19_200 => 1, _ => 2 } << 29);
            for phy in 0..5 {
                f.put(combo_base(phy) + 0x100, 1 << 31);
            }
            // Every DDI's clock off.
            f.put(0x16_4280, 0xFC00 | 7 << 24 | 0x30);
            f.put(0x16_42BC, 0xFC00 | 7 << 24 | 0x30);
        } else {
            f.put(0x6_C05C, 0x1F << 15);
        }
        for d in 0..8 {
            f.put(0x6_4000 + d * 0x100, 1 << 7);
        }
        f
    }

    fn phy(&self, ddi: u8) -> u8 {
        match (self.gen, ddi) {
            (Gen::Rkl, 3..) => ddi - 1,
            (Gen::Adls, 3..) => ddi - 2,
            _ => ddi,
        }
    }

    /// The clock a DDI gets, in kHz: the TMDS clock or the link rate.
    fn ddi_clock(&self, ddi: u8) -> Option<u32> {
        let phy = self.phy(ddi);
        if self.gen == Gen::Skl {
            let c = self.get(0x6_C05C);
            if c & 1 << (15 + ddi) != 0 || c & 1 << (ddi * 3) == 0 {
                return None;
            }
            let id = (c >> (ddi * 3 + 1) & 3) as usize;
            if id == 0 || self.get([0, 0x4_6014, 0x4_6040, 0x4_6060][id]) >> 31 == 0 {
                return None;
            }
            let ctrl = self.get(0x6_C058) >> (id * 6);
            if ctrl & 1 == 0 {
                return None;
            }
            if ctrl & 1 << 5 == 0 {
                return Some([540_000, 270_000, 0, 162_000][(ctrl >> 1 & 3) as usize]);
            }
            let (a, b) = (self.get(0x6_C038 + id * 8) as u64, self.get(0x6_C03C + id * 8) as u64);
            let q = if b & 1 << 7 != 0 { b >> 8 & 0xFF } else { 1 };
            let p = [1, 2, 3, 0, 7][(b >> 2 & 7) as usize];
            let k = [5, 2, 3, 1][(b >> 5 & 3) as usize];
            let dco = (a & 0x1FF) * 24_000 + ((a >> 9 & 0x7FFF) * 24_000) / 0x8000;
            return Some((dco / (p * q * k * 5)) as u32);
        }
        let off = [10, 11, 24, 4, 5];
        let (r, bit, sel) = match self.gen {
            Gen::Rkl => (0x16_4280, phy + 10, [0, 2, 4, 27][phy as usize]),
            Gen::Adls if phy >= 3 => (0x16_42BC, off[phy as usize], (phy - 3) * 2),
            _ => (0x16_4280, off[phy as usize], phy * 2),
        };
        let v = self.get(r);
        if v & 1 << bit != 0 {
            return None;
        }
        let id = (v >> sel & 3) as usize;
        let enable = self.get(match (self.gen, id) {
            (Gen::Ehl, 2) => 0x4_6030,
            _ => [0x4_6010, 0x4_6014, 0x4_6018, 0x4_6030][id],
        });
        if enable >> 31 == 0 {
            return None;
        }
        let cfg = match (self.gen, id) {
            (Gen::Ehl, 2) => 0x16_4200,
            (Gen::Icl | Gen::Ehl, _) => 0x16_4000 + id * 0x80,
            (_, 3) => 0x16_42C0,
            _ => 0x16_4284 + id * 8,
        };
        let (a, b) = (self.get(cfg) as u64, self.get(cfg + 4) as u64);
        let q = if b & 1 << 9 != 0 { b >> 10 & 0xFF } else { 1 };
        let p = [0, 2, 3, 0, 5, 0, 0, 0, 7][(b >> 2 & 15) as usize];
        let k = [0, 1, 2, 0, 3][(b >> 6 & 7) as usize];
        let reference = if self.ref_khz == 38_400 { 19_200 } else { self.ref_khz } as u64;
        let double = self.ref_khz == 38_400 && !matches!(self.gen, Gen::Icl | Gen::Rkl);
        let frac = (a >> 10 & 0x7FFF) * if double { 2 } else { 1 };
        let dco = (a & 0x3FF) * reference + frac * reference / 0x8000;
        Some((dco / (p * q * k * 5)) as u32)
    }

    fn io_power(&self, ddi: u8) -> bool {
        let (r, i) = if self.gen == Gen::Skl { (0x4_5404, ddi as u32 + 1) } else { (0x4_5454, ddi as u32) };
        self.get(r) >> (i * 2) & 1 != 0
    }

    fn port_of(&self, func: u32) -> u8 {
        if self.gen.ver() >= 12 {
            (func >> 27 & 15) as u8 - 1
        } else {
            (func >> 28 & 7) as u8
        }
    }

    fn trans_clock(&self, pipe: usize, ddi: u8) -> bool {
        self.get(0x4_6140 + pipe * 4) >> if self.gen.ver() >= 12 { 28 } else { 29 } == ddi as u32 + 1
    }

    fn tp(&self, ddi: u8) -> u32 {
        if self.gen.ver() < 12 {
            return self.get(0x6_4040 + ddi as usize * 0x100);
        }
        (0..4).map(|p| (self.get(0x6_0400 + p * 0x1000), self.get(0x6_0540 + p * 0x1000))).find(|x| x.0 >> 27 & 15 == ddi as u32 + 1).map_or(0, |x| x.1)
    }

    /// The picture on a pipe: (DDI, active size, source size).
    pub fn picture(&self, pipe: usize) -> Option<(u8, (u32, u32), (u32, u32))> {
        let o = pipe * 0x1000;
        if self.get(0x7_0008 + o) >> 31 == 0 {
            return None;
        }
        let func = self.get(0x6_0400 + o);
        let ddi = self.port_of(func);
        let size = |r: usize| (self.get(r) & 0xFFFF) + 1;
        let active = (size(0x6_0000 + o), size(0x6_000C + o));
        let total = (self.get(0x6_0000 + o) >> 16) + 1;
        let lines = (self.get(0x6_000C + o) >> 16) + 1;
        let src = self.get(0x6_001C + o);
        let src = ((src >> 16) + 1, (src & 0xFFFF) + 1);
        if func >> 31 == 0 || !self.trans_clock(pipe, ddi) || !self.io_power(ddi) {
            self.bad(format!("pipe {pipe}: a transcoder without its port, clock or power"));
        }
        if self.get(0x6_4000 + ddi as usize * 0x100) >> 31 == 0 {
            self.bad(format!("pipe {pipe}: DDI {ddi} is off"));
        }
        let Some(clock) = self.ddi_clock(ddi) else {
            self.bad(format!("DDI {ddi} has no clock"));
            return None;
        };
        let lanes = (func >> 1 & 7) + 1;
        let pixel = if func >> 24 & 7 == 2 {
            if self.tp(ddi) >> 8 & 7 != 3 {
                self.bad(format!("DDI {ddi}: the link does not carry the picture"));
            }
            let (m, n) = (self.get(0x6_0040 + o) as u64, self.get(0x6_0044 + o) as u64);
            let (dm, dn) = ((self.get(0x6_0030 + o) & 0xFF_FFFF) as u64, self.get(0x6_0034 + o) as u64);
            let pixel = clock as u64 * m / n;
            let load = dm * 1000 / dn;
            if load > 1000 || (pixel * 24 * 1000 / (clock as u64 * lanes as u64 * 8)).abs_diff(load) > 3 {
                self.bad(format!("DDI {ddi}: data ratio {load}"));
            }
            pixel as u32
        } else {
            clock
        };
        let hz = pixel as u64 * 1000 / (total as u64 * lines as u64);
        if !(29..=61).contains(&hz) {
            self.bad(format!("pipe {pipe}: {hz} Hz"));
        }
        let scaler = self.get(0x6_8180 + pipe * 0x800) >> 31 != 0;
        if scaler != (src != active) || scaler && self.get(0x6_8174 + pipe * 0x800) != active.0 << 16 | active.1 {
            self.bad(format!("pipe {pipe}: {src:?} on {active:?}, scaler {scaler}"));
        }
        if self.get(0x7_0180 + o) >> 31 != 0 {
            let size = self.get(0x7_0190 + o);
            if ((size & 0xFFFF) + 1, (size >> 16) + 1) != src {
                self.bad(format!("pipe {pipe}: the plane does not cover it"));
            }
            let (buf, wm) = (self.get(0x7_027C + o), self.get(0x7_0240 + o));
            let room = (buf >> 16 & 0xFFF) + 1 - (buf & 0xFFF);
            if wm >> 31 == 0 || wm & 0xFFF > room || buf == 0 {
                self.bad(format!("pipe {pipe}: watermark {wm:#x} in {room} blocks"));
            }
            for other in (0..pipe).filter(|p| self.get(0x7_0180 + p * 0x1000) >> 31 != 0) {
                let b = self.get(0x7_027C + other * 0x1000);
                // Alder Lake-P: A and D, B and C have a half each, and both
                // halves count from zero.
                let half = |p: usize| p == 1 || p == 2;
                if self.gen == Gen::Adlp && half(other) != half(pipe) {
                    continue;
                }
                if buf & 0xFFF <= b >> 16 && b & 0xFFF <= buf >> 16 {
                    self.bad(format!("pipes {other} and {pipe} share buffer blocks"));
                }
            }
        }
        Some((ddi, active, src))
    }

    fn lanes_status(&self, ddi: u8, r: u32) -> u8 {
        let d = |a: u32| *self.dpcd.borrow().get(&(ddi, a)).unwrap_or(&0);
        let plugs = self.plugs.borrow();
        let Some(p) = plugs.iter().find(|p| p.ddi == ddi) else { return 0 };
        let rate = d(0x100) as u32 * 27_000;
        let buf = self.get(0x6_4000 + ddi as usize * 0x100);
        let lanes = (d(0x101) & 31) as u32;
        let pattern = self.tp(ddi) >> 8 & 7;
        let wire = self.ddi_clock(ddi) == Some(rate) && buf >> 31 != 0 && (buf >> 1 & 7) + 1 == lanes && self.tp(ddi) >> 31 != 0;
        // It wants swing 1, then pre-emphasis 1 for the symbols.
        let strong = (0..lanes).all(|l| d(0x103 + l) & 3 >= 1);
        let shaped = (0..lanes).all(|l| d(0x103 + l) >> 3 & 3 >= 1);
        let said = match d(0x102) & 15 {
            0 => 3,
            1 => 0,
            2 => 1,
            3 => 4,
            _ => 7,
        };
        let clock = wire && strong && said == pattern && rate <= p.cable_khz;
        let symbols = clock && shaped && pattern != 0;
        let lane = |l: u32| if l >= lanes { 0 } else if symbols { 7 } else { clock as u8 };
        match r {
            0x202 | 0x203 => lane((r - 0x202) * 2) | lane((r - 0x202) * 2 + 1) << 4,
            0x204 => symbols as u8,
            0x206 | 0x207 => if clock { 0x55 } else { 0x11 },
            _ => d(r),
        }
    }

    fn aux(&self, ch: u8, ctl: u32) {
        let base = 0x6_4010 + ch as usize * 0x100;
        let done = |ok: bool, reply: &[u8]| {
            for (i, c) in reply.chunks(4).enumerate() {
                let mut w = [0; 4];
                w[..c.len()].copy_from_slice(c);
                self.put(base + 4 + i * 4, u32::from_be_bytes(w));
            }
            self.put(base, if ok { 1 << 30 | (reply.len() as u32) << 20 } else { 1 << 28 | 1 << 30 });
        };
        if self.gen != Gen::Skl && self.get(0x4_5444) >> (ch * 2) & 1 == 0 {
            self.bad(format!("AUX {ch} without power"));
        }
        let n = (ctl >> 20 & 31) as usize;
        let msg: Vec<u8> = (0..5).flat_map(|i| self.get(base + 4 + i * 4).to_be_bytes()).take(n).collect();
        let addr = (msg[0] as u32 & 15) << 16 | (msg[1] as u32) << 8 | msg[2] as u32;
        let plugs = self.plugs.borrow();
        let Some(p) = plugs.iter().find(|p| p.ddi == ch && p.dp) else { return done(false, &[]) };
        let len = msg.get(3).map_or(0, |l| *l as usize + 1);
        match msg[0] >> 4 {
            8 => {
                for (i, b) in msg[4..].iter().enumerate() {
                    self.dpcd.borrow_mut().insert((ch, addr + i as u32), *b);
                }
                done(true, &[0]);
            }
            9 => {
                let mut r = vec![0];
                r.extend((0..len as u32).map(|i| self.lanes_status(ch, addr + i)));
                done(true, &r);
            }
            4 => {
                self.i2c_at.set(msg[4] as usize);
                done(true, &[0]);
            }
            5 | 1 => {
                let at = self.i2c_at.get();
                let mut r = vec![0];
                r.extend(p.edid[at.min(p.edid.len())..].iter().take(len));
                self.i2c_at.set(at + len);
                done(true, &r);
            }
            c => self.bad(format!("AUX command {c}")),
        }
    }
}

impl Io for Rc<Fake> {
    fn rd(&self, r: usize) -> u32 {
        match r {
            0xC_4000 => self.plugs.borrow().iter().fold(0, |m, p| m | p.hpd),
            0xC_510C => {
                let (plug, at) = self.gmbus.get();
                self.gmbus.set((plug, at + 4));
                let plugs = self.plugs.borrow();
                let e = &plugs[plug].edid;
                u32::from_le_bytes([0, 1, 2, 3].map(|i| *e.get(at + i).unwrap_or(&0xFF)))
            }
            _ => self.get(r),
        }
    }

    fn wr(&self, r: usize, v: u32) {
        let old = self.get(r);
        let mut v = v;
        match r {
            // Power wells: the state follows the request.
            0x4_5404 | 0x4_5444 | 0x4_5454 => v = v & 0xAAAA_AAAA | (v & 0xAAAA_AAAA) >> 1,
            // PLLs.
            0x4_6010 | 0x4_6014 | 0x4_6018 | 0x4_6030 if self.gen != Gen::Skl => {
                if v >> 31 != 0 && old >> 26 & 1 == 0 {
                    self.bad(format!("PLL {r:#x} started without power"));
                }
                if v >> 27 & 1 == 0 && old >> 31 != 0 {
                    self.bad(format!("PLL {r:#x} cut off while running"));
                }
                v = v & !(1 << 30 | 1 << 26) | (v >> 31) << 30 | (v >> 27 & 1) << 26;
            }
            0x4_6014 | 0x4_6040 | 0x4_6060 => {
                let id = [0x4_6014, 0x4_6040, 0x4_6060].iter().position(|x| *x == r).unwrap() + 1;
                let s = self.get(0x6_C060) & !(1 << (id * 8));
                self.put(0x6_C060, s | (v >> 31) << (id * 8));
            }
            0x6_4000..=0x6_4600 if r & 0xFF == 0 => {
                let ddi = (r - 0x6_4000 >> 8) as u8;
                if v >> 31 != 0 && old >> 31 == 0 && (self.ddi_clock(ddi).is_none() || !self.io_power(ddi)) {
                    self.bad(format!("DDI {ddi} on without clock or power"));
                }
                v = v & !(1 << 7) | ((v >> 31 == 0) as u32) << 7;
            }
            0x6_4010..=0x6_4610 if r & 0xFF == 0x10 && v >> 31 != 0 => {
                if self.get(r) >> 31 == 0 {
                    return self.aux((r - 0x6_4000 >> 8) as u8, v);
                }
            }
            0x6_4010..=0x6_4610 if r & 0xFF == 0x10 => v = old & !(7 << 28),
            0x7_0008 | 0x7_1008 | 0x7_2008 | 0x7_3008 => {
                let pipe = (r - 0x7_0008) / 0x1000;
                if v >> 31 != 0 && old >> 31 == 0 {
                    let func = self.get(0x6_0400 + pipe * 0x1000);
                    if func >> 31 == 0 || !self.trans_clock(pipe, self.port_of(func)) || self.get(0x6_0000 + pipe * 0x1000) == 0 {
                        self.bad(format!("transcoder {pipe} on before it is set up"));
                    }
                }
                if v >> 31 == 0 && self.get(0x7_0180 + pipe * 0x1000) >> 31 != 0 {
                    self.bad(format!("transcoder {pipe} off with its plane on"));
                }
                v = v & !(1 << 30) | (v >> 31) << 30;
            }
            // Timings hold still while the transcoder runs.
            0x6_0000..=0x6_3014 if r & 0xFFF <= 0x14 && self.get(0x7_0008 + (r & 0xF000)) >> 31 != 0 => {
                self.bad(format!("{r:#x} changed while its transcoder runs"));
            }
            0xC_5100 => self.put(0xC_5108, 0),
            0xC_5104 => {
                let plugs = self.plugs.borrow();
                let plug = plugs.iter().position(|p| p.pin as u32 == self.get(0xC_5100) && !p.dp);
                if v >> 31 != 0 || v == 0 {
                    self.put(0xC_5108, 0);
                } else if v >> 25 & 7 == 4 {
                    self.put(0xC_5108, 1 << 14);
                } else if let Some(p) = plug.filter(|_| matches!(v >> 1 & 0x7F, 0x50 | 0x54)) {
                    self.gmbus.set((p, (v >> 8 & 0xFF) as usize));
                    self.put(0xC_5108, 1 << 14 | 1 << 11);
                } else {
                    self.put(0xC_5108, 1 << 10);
                }
            }
            0x13_8124 => v &= 0x7F << 8,
            _ => {}
        }
        self.put(r, v);
        // The first memory latency, 5 us.
        if r == 0x13_8128 {
            self.put(r, 5);
        }
    }

    fn us(&self, n: u32) {
        self.now.set(self.now.get() + n as u64);
    }
}

/// A base block with one detailed timing, and an HDMI extension.
pub fn edid(khz: u32, h: [u32; 4], v: [u32; 4], hdmi: Option<(u8, bool)>) -> Vec<u8> {
    let mut b = vec![0u8; 128];
    b[1..7].fill(255);
    let (hb, vb) = (h[3] - h[0], v[3] - v[0]);
    let (hs, hw, vs, vw) = (h[1] - h[0], h[2] - h[1], v[1] - v[0], v[2] - v[1]);
    b[54..56].copy_from_slice(&((khz / 10) as u16).to_le_bytes());
    b[56..72].copy_from_slice(&[
        h[0] as u8,
        hb as u8,
        (h[0] >> 8 << 4 | hb >> 8) as u8,
        v[0] as u8,
        vb as u8,
        (v[0] >> 8 << 4 | vb >> 8) as u8,
        hs as u8,
        hw as u8,
        (vs << 4 | vw) as u8,
        (hs >> 8 << 6 | hw >> 8 << 4) as u8,
        0,
        0,
        0,
        0,
        0,
        0x1E,
    ]
    [..16]);
    // Its flags are the last byte: digital, separate syncs, both positive.
    b[71] = 0x1E;
    b[126] = hdmi.is_some() as u8;
    let end = |b: &mut [u8]| b[127] = b[..127].iter().fold(0u8, |a, x| a.wrapping_sub(*x));
    end(&mut b);
    if let Some((tmds, fast)) = hdmi {
        let mut e = vec![0u8; 128];
        e[..4].copy_from_slice(&[2, 3, 0, 0]);
        let mut at = 4;
        for d in [&[0x67u8, 3, 0x0C, 0, 0x10, 0, 0, tmds][..], &[0xE2, 0, 0x40], &[0x42, 16, 4], &[0x67, 0xD8, 0x5D, 0xC4, 1, 120, 0x80, 0]] {
            if d[1] == 0xD8 && !fast {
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

const FHD: (u32, [u32; 4], [u32; 4]) = (148_500, [1920, 2008, 2052, 2200], [1080, 1084, 1089, 1125]);
const QHD: (u32, [u32; 4], [u32; 4]) = (241_500, [2560, 2608, 2640, 2720], [1440, 1443, 1448, 1481]);

fn hdmi(ddi: u8, pin: u8, hpd: u32) -> Plug {
    Plug { ddi, pin, hpd, edid: edid(FHD.0, FHD.1, FHD.2, Some((60, false))), dp: false, cable_khz: 0 }
}

fn dp(f: &Fake, ddi: u8, hpd: u32, cable_khz: u32) -> Plug {
    for (a, v) in [(0, 0x12), (1, 0x14), (2, 0xC4)] {
        f.dpcd.borrow_mut().insert((ddi, a), v);
    }
    Plug { ddi, pin: 0, hpd, edid: edid(QHD.0, QHD.1, QHD.2, None), dp: true, cable_khz }
}

fn chip(gen: Gen, device: u16) -> Chip {
    Chip { gen: Some(gen), ver: gen.ver(), device, pch: Some(Pch::usual(gen)), children: Vec::new() }
}

fn show(d: &mut Display<Rc<Fake>>, width: u32, heads: &[crate::display::Head]) -> bool {
    let Some(pipes) = d.prepare(heads) else { return false };
    d.show(&plan_planes(&pipes, width.next_multiple_of(16), 0x1000_0000, heads).unwrap());
    true
}

fn clean(f: &Fake, notes: &[String]) {
    assert!(f.errors.borrow().is_empty(), "{:?}: {:#?}\n{notes:#?}", f.gen, f.errors.borrow());
}

/// Two external connectors per generation: (generation, device, reference,
/// HDMI's DDI, pin and hot-plug bit, DisplayPort's DDI and hot-plug bit).
const BOARDS: &[(Gen, u16, u32, u8, u8, u32, u8, u32)] = &[
    (Gen::Skl, 0x1912, 24_000, 1, 5, 1 << 21, 2, 1 << 22),
    (Gen::Ehl, 0x4E61, 38_400, 1, 2, 1 << 17, 2, 1 << 24),
    (Gen::Rkl, 0x4C8A, 24_000, 1, 2, 1 << 17, 3, 1 << 24),
    (Gen::Adls, 0x4680, 38_400, 3, 9, 1 << 24, 4, 1 << 25),
];

#[test]
fn hdmi_and_displayport_together() {
    for &(gen, device, reference, h, pin, hpin, p, ppin) in BOARDS {
        let f = Rc::new(Fake::new(gen, reference));
        let plugs = vec![hdmi(h, pin, hpin), dp(&f, p, ppin, 540_000)];
        *f.plugs.borrow_mut() = plugs;
        let mut d = Display::new(f.clone(), chip(gen, device));
        let outs = d.outputs();
        let find = |s| outs.iter().position(|o| *o == Some(s)).unwrap_or_else(|| panic!("{gen:?}: {outs:?} {:#?}", d.notes)) as u32;
        let (a, b) = (find((1920, 1080)), find((2560, 1440)));
        assert!(d.modes().contains(&(2560, 1440)));
        assert!(show(&mut d, 4480, &[(a, 0, 0, 1920, 1080), (b, 1920, 0, 2560, 1440)]), "{gen:?} {:#?}", d.notes);
        assert_eq!(f.picture(0), Some((h, (1920, 1080), (1920, 1080))), "{gen:?}");
        assert_eq!(f.picture(1), Some((p, (2560, 1440), (2560, 1440))), "{gen:?}");
        clean(&f, &d.notes);
        // Mirrored at a size neither has: both scaled.
        assert!(show(&mut d, 1280, &[(a, 0, 0, 1280, 720), (b, 0, 0, 1280, 720)]));
        assert_eq!(f.picture(0), Some((h, (1920, 1080), (1280, 720))));
        assert_eq!(f.picture(1), Some((p, (2560, 1440), (1280, 720))));
        clean(&f, &d.notes);
        // Too large for the first.
        assert!(!show(&mut d, 2560, &[(a, 0, 0, 2560, 1440)]));
    }
}

#[test]
fn plugged_in_and_out() {
    for &(gen, device, reference, h, pin, hpin, p, ppin) in BOARDS {
        let f = Rc::new(Fake::new(gen, reference));
        let mut d = Display::new(f.clone(), chip(gen, device));
        assert!(d.outputs().iter().all(|o| o.is_none()) && !d.poll());
        let plug = dp(&f, p, ppin, 540_000);
        f.plugs.borrow_mut().push(plug);
        assert!(!d.poll() && d.poll());
        let b = d.outputs().iter().position(|o| *o == Some((2560, 1440))).unwrap() as u32;
        assert!(show(&mut d, 2560, &[(b, 0, 0, 2560, 1440)]), "{:#?}", d.notes);
        f.plugs.borrow_mut().push(hdmi(h, pin, hpin));
        assert!(!d.poll() && d.poll());
        // The first goes; the second takes its place.
        f.plugs.borrow_mut().remove(0);
        assert!(!d.poll() && d.poll());
        assert_eq!(f.picture(0), None);
        let a = d.outputs().iter().position(|o| *o == Some((1920, 1080))).unwrap() as u32;
        assert!(show(&mut d, 1920, &[(a, 0, 0, 1920, 1080)]), "{:#?}", d.notes);
        assert_eq!(f.picture(0), Some((h, (1920, 1080), (1920, 1080))));
        assert!(!d.poll());
        clean(&f, &d.notes);
    }
}

#[test]
fn a_poor_cable_gets_a_slower_link() {
    for &(gen, device, reference, _, _, _, p, ppin) in BOARDS {
        let f = Rc::new(Fake::new(gen, reference));
        let plug = dp(&f, p, ppin, 270_000);
        f.plugs.borrow_mut().push(plug);
        let mut d = Display::new(f.clone(), chip(gen, device));
        let b = d.outputs().iter().position(|o| o.is_some()).unwrap() as u32;
        assert!(show(&mut d, 2560, &[(b, 0, 0, 2560, 1440)]), "{gen:?} {:#?}", d.notes);
        assert_eq!(f.ddi_clock(p), Some(270_000));
        assert_eq!(f.picture(0), Some((p, (2560, 1440), (2560, 1440))));
        clean(&f, &d.notes);
    }
}

/// A laptop: the firmware lit the panel; an HDMI monitor joins and leaves.
#[test]
fn the_firmware_s_panel_stays() {
    for (gen, device, pin, hpd) in [(Gen::Icl, 0x8A52, 2, 1 << 17), (Gen::Tgl, 0x9A49, 2, 1 << 17), (Gen::Adlp, 0x46A6, 2, 1 << 17), (Gen::Skl, 0x5916, 5, 1 << 21)] {
        let f = Rc::new(Fake::new(gen, if gen == Gen::Skl { 24_000 } else { 38_400 }));
        let t = if gen.ver() < 12 { 0xF000 } else { 0 };
        for (r, v) in [
            (0x6_0000 + t, 2079 << 16 | 1919),
            (0x6_000C + t, 1110 << 16 | 1079),
            (0x6_0400 + t, 1 << 31 | 2 << 24 | 1 << 1 | if t == 0 { 1 << 27 } else { 0 }),
            (0x7_0008 + t, 3 << 30),
            (0x6_001C, 1919 << 16 | 1079),
            (0x7_0180, 1 << 31 | 4 << 24),
            (0x7_0188, 120),
            (0x7_0190, 1079 << 16 | 1919),
            (0x7_019C, 0x4_0000),
            (0x7_027C, 859 << 16),
            (0x7_0240, 1 << 31 | 1 << 14 | 40),
        ] {
            f.put(r, v);
        }
        f.plugs.borrow_mut().push(hdmi(1, pin, hpd));
        let mut c = chip(gen, device);
        let kid = Child { letter: 0, dp: true, hdmi: false, internal: true, ddc_pin: 0, aux: Some(0), lane_reversal: false };
        c.children = vec![kid, Child { letter: 1, dp: false, hdmi: true, internal: false, ..kid }];
        c.children[1].aux = None;
        let mut d = Display::new(f.clone(), c);
        assert_eq!(d.outputs(), [Some((1920, 1080)); 2], "{gen:?} {:#?}", d.notes);
        assert!(d.is_firmware((1920, 1080), &[(0, 0, 0, 1920, 1080)]));
        let before = f.r.borrow().clone();
        assert!(show(&mut d, 3840, &[(0, 0, 0, 1920, 1080), (1, 1920, 0, 1920, 1080)]), "{:#?}", d.notes);
        assert_eq!(f.picture(1), Some((1, (1920, 1080), (1920, 1080))));
        assert_eq!(f.get(0x7_11A4), 1920);
        assert_eq!(f.get(0x7_0180) >> 31, 1);
        // The panel's link is as it was.
        for r in [0x6_0000, 0x6_000C, 0x6_0400, 0x7_0008] {
            assert_eq!(f.get(r + t), before[&(r + t)]);
        }
        f.plugs.borrow_mut().clear();
        assert!(!d.poll() && d.poll());
        assert_eq!(f.picture(1), None);
        assert!(d.is_firmware((1920, 1080), &[(0, 0, 0, 1920, 1080)]) && d.restore());
        for r in [0x6_001C, 0x7_0180, 0x7_0188, 0x7_0190, 0x7_019C, 0x7_027C, 0x7_0240] {
            assert_eq!(f.get(r), before[&r], "{r:#x}");
        }
        clean(&f, &d.notes);
    }
}

#[test]
fn hdmi_4k_at_60() {
    let f = Rc::new(Fake::new(Gen::Rkl, 24_000));
    let mut p = hdmi(1, 2, 1 << 17);
    p.edid = edid(594_000, [3840, 4016, 4104, 4400], [2160, 2168, 2178, 2250], Some((68, true)));
    f.plugs.borrow_mut().push(p);
    let mut d = Display::new(f.clone(), chip(Gen::Rkl, 0x4C8A));
    let a = d.outputs().iter().position(|o| *o == Some((3840, 2160))).unwrap() as u32;
    assert!(show(&mut d, 3840, &[(a, 0, 0, 3840, 2160)]), "{:#?}", d.notes);
    assert_eq!(f.picture(0), Some((1, (3840, 2160), (3840, 2160))));
    // Scrambled, at the high character rate.
    assert_eq!(f.get(0x6_0400) & 0x11, 0x11);
    clean(&f, &d.notes);
}

#[test]
fn pll_clocks() {
    use crate::clocks::{combo_hdmi_pll, skl_hdmi_pll};
    // Every pixel clock a monitor may ask for comes out within 0.1 %.
    for khz in [25_175, 27_000, 65_000, 74_250, 108_000, 138_500, 148_500, 154_000, 241_500, 297_000] {
        let f = Fake::new(Gen::Skl, 24_000);
        let p = skl_hdmi_pll(khz).unwrap();
        f.put(0x6_C05C, 1 << 3 | 1 << 4);
        f.put(0x4_6014, 1 << 31);
        f.put(0x6_C058, p.ctrl << 6);
        f.put(0x6_C040, p.cfgcr0);
        f.put(0x6_C044, p.cfgcr1);
        assert!(f.ddi_clock(1).unwrap().abs_diff(khz) * 1000 <= khz, "{khz} {:?}", f.ddi_clock(1));
        for (gen, r) in [(Gen::Icl, 24_000), (Gen::Icl, 38_400), (Gen::Tgl, 19_200), (Gen::Tgl, 38_400), (Gen::Rkl, 24_000)] {
            let f = Fake::new(gen, r);
            let p = combo_hdmi_pll(gen, r, khz).unwrap();
            f.put(0x16_4280, 0);
            f.put(0x4_6010, 1 << 31);
            let at = if gen == Gen::Icl { 0x16_4000 } else { 0x16_4284 };
            f.put(at, p.cfgcr0);
            f.put(at + 4, p.cfgcr1);
            assert!(f.ddi_clock(1).unwrap().abs_diff(khz) * 1000 <= khz, "{gen:?} {r} {khz} {:?}", f.ddi_clock(1));
        }
    }
}

#[test]
fn the_firmware_s_table() {
    let child = |kind: u16, port: u8, pin: u8, aux: u8| {
        let mut c = [0u8; 39];
        c[2..4].copy_from_slice(&kind.to_le_bytes());
        (c[16], c[19], c[25]) = (port, pin, aux);
        c
    };
    let mut general = vec![0, 0, 0, 0, 39];
    // An internal panel on A, HDMI and DisplayPort on B, an empty slot.
    for c in [child(0x1806, 10, 0, 0x40), child(0x60D2, 1, 2, 0), child(0x68C6, 7, 0, 0x10), child(0, 0, 0, 0)] {
        general.extend(c);
    }
    let mut bdb = b"BIOS_DATA_BLOCK ".to_vec();
    bdb.extend([228, 0, 22, 0, 0, 0]);
    bdb.extend([1, 2, 0, 9, 9, 2]);
    bdb.extend((general.len() as u16).to_le_bytes());
    bdb.extend(&general);
    let end = (bdb.len() as u16).to_le_bytes();
    bdb[20..22].copy_from_slice(&end);
    let mut vbt = b"$VBT".to_vec();
    vbt.resize(48, 0);
    vbt[28] = 48;
    vbt.extend(&bdb);
    let kids = crate::monitor::parse_vbt(&vbt);
    assert_eq!(kids.len(), 2, "{kids:?}");
    assert!(kids[0].internal && kids[0].dp && kids[0].letter == 0 && kids[0].aux == Some(0));
    assert!(kids[1].dp && kids[1].hdmi && !kids[1].internal && kids[1].letter == 1);
    assert_eq!((kids[1].ddc_pin, kids[1].aux), (2, Some(1)));
    // Cut short anywhere, it is refused or shorter, never read past the end.
    for n in 0..vbt.len() {
        assert!(crate::monitor::parse_vbt(&vbt[..n]).len() <= 2);
    }
}
