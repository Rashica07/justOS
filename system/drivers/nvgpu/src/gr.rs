//! The graphics engine of Kepler, Maxwell and Pascal: its units, its
//! setup and its context-switching processors, as nouveau starts them
//! (`nvkm/engine/gr/gf100.c` and the files of each chip). Up to the first
//! Maxwell they take nouveau's own microcode; the later ones need NVIDIA's
//! signed one ([`crate::acr`]).

use crate::acr::{records, Acr, Files};
use crate::mem::{Card, Pool};
use crate::regs::{Chip, Regs};
use crate::{grtab, ucode};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// What differs between the chips.
pub struct Model {
    pub packs: &'static grtab::Packs,
    /// None when the processors only take NVIDIA's signed programs, which
    /// come with their own tables in place of `packs`.
    ucode: Option<&'static ucode::Ucode>,
    pub maxwell: bool,
    /// The first Kepler generation (GK104, GK106, GK107).
    pub first: bool,
    /// GK110 and GK110B.
    pub big: bool,
    /// Groups of texture processors (TPC) in a cluster (GPC).
    pub ppcs: usize,
    pub attrib: Attrib,
    pub fifo_depth: u32,
    pub token_limit: u32,
    /// The classes of 2D, inline copies, 3D, compute and copies.
    pub classes: [u32; 5],
    /// The class of the channels.
    pub channel: u32,
    /// What only Pascal has.
    pub pascal: Option<&'static Pascal>,
}

/// What the GeForce GTX 10 does in its own way.
pub struct Pascal {
    /// Share of the attribute buffer for a context that is stopped in the
    /// middle of its shapes, in the units of [`Attrib`]; 0 on GP100, which
    /// has the older layout.
    pub stopped: u32,
    /// The most clusters and TPCs per cluster of the design, which some
    /// tables are laid out for.
    pub limits: (usize, usize),
    /// GP102 clears two bits of its own at the end of the first state.
    pub largest: bool,
}

impl Pascal {
    /// GP100, the one that is not in a GeForce.
    pub fn first(&self) -> bool {
        self.stopped == 0
    }
}

/// Shares of the attribute buffer, in units of 32 bytes per TPC.
#[derive(Clone, Copy)]
pub struct Attrib {
    pub beta_max: u32,
    pub beta: u32,
    pub alpha_max: u32,
    pub alpha: u32,
}

const KEPLER: Attrib = Attrib { beta_max: 0x324, beta: 0x218, alpha_max: 0x7ff, alpha: 0x648 };
const MAXWELL: Attrib = Attrib { beta_max: 0xff0, beta: 0xaa0, alpha_max: 0x1800, alpha: 0x1000 };

static GK104: Model = Model {
    packs: &grtab::GK104,
    ucode: Some(&ucode::GK104),
    maxwell: false,
    first: true,
    big: false,
    ppcs: 1,
    attrib: KEPLER,
    fifo_depth: 0x180,
    token_limit: 0x600,
    classes: [0x902d, 0xa040, 0xa097, 0xa0c0, 0xa0b5],
    channel: 0xa06f,
    pascal: None,
};
static GK110: Model = Model {
    packs: &grtab::GK110,
    ucode: Some(&ucode::GK110),
    first: false,
    big: true,
    ppcs: 2,
    token_limit: 0x7c0,
    classes: [0x902d, 0xa140, 0xa197, 0xa1c0, 0xa0b5],
    channel: 0xa16f,
    ..GK104
};
static GK110B: Model = Model { packs: &grtab::GK110B, token_limit: 0x600, ..GK110 };
static GK208: Model = Model {
    packs: &grtab::GK208,
    ucode: Some(&ucode::GK208),
    big: false,
    ppcs: 1,
    fifo_depth: 0xc2,
    token_limit: 0x200,
    channel: 0xa06f,
    ..GK110
};
static GM107: Model = Model {
    packs: &grtab::GM107,
    ucode: Some(&ucode::GM107),
    maxwell: true,
    big: false,
    attrib: MAXWELL,
    token_limit: 0x2c0,
    classes: [0x902d, 0xa140, 0xb097, 0xb0c0, 0xb0b5],
    ..GK110
};
static GM200: Model = Model {
    ucode: None,
    attrib: Attrib { beta_max: 0x600, beta: 0x400, alpha_max: 0x1800, alpha: 0x1000 },
    fifo_depth: 0x180,
    token_limit: 0x780,
    classes: [0x902d, 0xa140, 0xb197, 0xb1c0, 0xb0b5],
    channel: 0xb06f,
    ..GM107
};
static GP100: Model = Model {
    attrib: Attrib { beta_max: 0x660, beta: 0x440, alpha_max: 0xc00, alpha: 0x800 },
    token_limit: 0x1080,
    classes: [0x902d, 0xa140, 0xc097, 0xc0c0, 0xc0b5],
    channel: 0xc06f,
    pascal: Some(&Pascal { stopped: 0, limits: (6, 5), largest: false }),
    ..GM200
};
static GP102: Model = Model {
    ppcs: 3,
    attrib: Attrib { beta_max: 0x4b0, beta: 0x320, alpha_max: 0xc00, alpha: 0x800 },
    token_limit: 0x900,
    classes: [0x902d, 0xa140, 0xc197, 0xc1c0, 0xc1b5],
    pascal: Some(&Pascal { stopped: 0xba8, limits: (6, 5), largest: true }),
    ..GP100
};
static GP104: Model = Model { pascal: Some(&Pascal { stopped: 0xba8, limits: (6, 5), largest: false }), ..GP102 };
static GP107: Model = Model {
    ppcs: 1,
    attrib: Attrib { beta_max: 0x15de, beta: 0x540, alpha_max: 0xc00, alpha: 0x800 },
    token_limit: 0x300,
    pascal: Some(&Pascal { stopped: 0xe94, limits: (2, 3), largest: false }),
    ..GP102
};

impl Model {
    /// Whether the processors only take NVIDIA's signed programs.
    pub fn signed(&self) -> bool {
        self.ucode.is_none()
    }
}

/// The model of a chip this driver can accelerate.
pub fn model(chip: Chip) -> Option<&'static Model> {
    Some(match chip.0 {
        0xe4 | 0xe6 | 0xe7 => &GK104,
        0xf0 => &GK110,
        0xf1 => &GK110B,
        0x106 | 0x108 => &GK208,
        0x117 | 0x118 => &GM107,
        0x120 | 0x124 | 0x126 => &GM200,
        0x130 => &GP100,
        0x132 => &GP102,
        0x134 | 0x136 => &GP104,
        0x137 | 0x138 => &GP107,
        _ => return None,
    })
}

const HUB: u32 = 0x40_9000;
const CLUSTER: u32 = 0x41_a000;
/// PMC_ENABLE's bit of the graphics engine.
const ENABLE: u32 = 0x1000;

pub const fn rop(u: u32, r: u32) -> u32 {
    0x41_0000 + u * 0x400 + r
}
pub const fn gpc(t: usize, r: u32) -> u32 {
    0x50_0000 + t as u32 * 0x8000 + r
}
pub const fn ppc(t: usize, m: usize, r: u32) -> u32 {
    gpc(t, 0x3000 + m as u32 * 0x200 + r)
}
pub const fn tpc(t: usize, m: usize, r: u32) -> u32 {
    gpc(t, 0x4000 + m as u32 * 0x800 + r)
}

/// Turns the power of the graphics engine on: the firmware may leave it
/// gated (`nvkm/subdev/pmu/gk104.c`, `gk110.c`). Nothing touches the engine
/// before this.
pub fn power_up<R: Regs>(r: &R, chip: Chip, m: &Model) -> bool {
    if m.maxwell || (m.first && !fused(r)) {
        return true;
    }
    r.mask(0x200, ENABLE, 0);
    r.rd(0x200);
    r.mask(0x200, 0x0800_0000, 0x0800_0000);
    r.delay_us(50_000);
    let settle = |on| {
        r.mask(0x10_a78c, 2, on);
        r.mask(0x10_a78c, 1, 1);
        r.mask(0x10_a78c, 1, 0);
    };
    settle(2);
    let mut done = true;
    if m.first {
        r.mask(0x2_0004, 0xc000_0000, 0x4000_0000);
        r.delay_us(50_000);
    } else {
        r.mask(0x2_06b4, 0, 0);
        for (at, values) in [
            (0x2_0520, &[0xffff_fffcu32] as &[u32]),
            (0x2_0524, &[0xffff_fffe, 0xffff_fffc, 0xffff_fff8, 0xffff_ffe0]),
            (0x2_0530, &[0xffff_fffe]),
            (0x2_052c, &[0xffff_fffa, 0xffff_fff0, 0xffff_ffc0, 0xffff_ff00, 0xffff_fc00, 0xfffc_fc00, 0xfff0_fc00, 0xff80_fc00]),
            (0x2_0528, &[0xffff_fffe, 0xffff_fffc]),
        ] {
            for &v in values {
                r.wr(at, v);
                done &= r.wait(at, 0x8000_0000, 0, 2000);
            }
        }
    }
    settle(0);
    r.mask(0x200, 0x0800_0000, 0);
    r.mask(0x200, ENABLE, ENABLE);
    r.rd(0x200);
    // The clusters that this chip's power switches are for.
    let ctrl: &[u32] = match chip.0 {
        0xe4 => &[0x04, 0x06, 0x0c, 0x0e],
        0xe6 => &[0x02, 0x04, 0x0a],
        0xe7 => &[0x02],
        _ => &[],
    };
    for c in ctrl {
        for (value, size) in [(0x8000_a41f | c << 24, 6), (0x8000_0421 | c << 24, 1)] {
            r.wr(0xc800, 0);
            r.wr(0xc808, 0);
            r.wr(0xc800, value);
            if r.wait(0xc800, 0x4000_0000, 0x4000_0000, 2000) {
                (0..size).for_each(|_| r.wr(0xc804, 0));
            }
            r.wr(0xc800, 0);
        }
    }
    done
}

/// Whether the fuses say that the engine starts without power.
fn fused<R: Regs>(r: &R) -> bool {
    let enable = r.mask(0x2_2400, 0x800, 0x800);
    let other = r.mask(0x2_1000, 1, 1);
    let v = r.rd(0x2_1100 + 0x31c);
    r.wr(0x2_1000, other);
    r.wr(0x2_2400, enable);
    v & 1 != 0
}

/// The privileged ring's timeouts and the second-level cache, which the
/// firmware does not always set up (`privring/gk104.c`, `ltc/gk104.c` and
/// `ltc/gm107.c`).
pub fn memory_side<R: Regs>(r: &R, m: &Model) {
    if m.signed() {
        // Large pages of 128 KiB, and no memory for compression.
        r.mask(0x10_0c80, 0x1801, 0);
        match m.pascal {
            None => r.wr(0x17_e278, 0),
            Some(_) => {
                // No second translation of the card's own addresses.
                r.mask(0x10_0c14, 0x4_0000, 0);
            }
        }
        return;
    }
    for (at, value) in [
        (0x12_2318, 0x1000),
        (0x12_231c, 0x200),
        (0x12_2310, 0x800),
        (0x12_2348, 0x100),
        (0x12_23b0, 0xfff),
        (0x12_2348, 0x200),
        (0x12_2358, 0x2880),
    ] {
        r.mask(at, 0x3_ffff, value);
    }
    // Large pages of 128 KiB.
    r.mask(0x10_0c80, 1, 0);
    let parts = r.rd(0x2_2438).min(32);
    let missing = r.rd(if m.maxwell { 0x2_1c14 } else { 0x2_2554 });
    let count = (0..parts).filter(|i| missing & 1 << i == 0).count() as u32;
    if m.maxwell {
        r.wr(0x17_e27c, count);
        r.mask(0x17_e264, 2, 2);
    } else {
        r.wr(0x17_e8d8, count);
        r.wr(0x17_e000, count);
        r.mask(0x17_e8c0, 2, 2);
    }
}

pub struct Gr {
    pub model: &'static Model,
    pub gpcs: usize,
    pub tpcs: Vec<u32>,
    pub total: u32,
    pub rops: u32,
    /// For every cluster and group: the TPCs in it; 0 when it is absent.
    pub groups: Vec<[u8; 3]>,
    /// The cluster of every screen tile.
    pub tiles: Vec<u8>,
    pub row: u32,
    /// The shader units in order, as (cluster, TPC).
    pub units: Vec<(usize, usize)>,
    /// Buffers of the memory unit for accesses that go nowhere.
    pub spare: [u64; 2],
    /// Bytes of a context, known once the processors run.
    pub size: u32,
    /// NVIDIA's signed programs and tables, for the models that need them.
    pub firmware: Option<(Acr, Files)>,
}

/// The registers and values of a pack.
pub fn flat(pack: grtab::Pack) -> impl Iterator<Item = (u32, u32)> {
    pack.iter().flat_map(|p| p.0).flat_map(|&(at, count, step, value)| (0..count as u32).map(move |i| (at + i * step, value)))
}

/// The methods of a pack, as the engine takes them, and their values.
pub fn flat_methods(pack: grtab::Pack) -> impl Iterator<Item = (u32, u32)> {
    pack.iter().flat_map(|&(list, class)| {
        list.iter().flat_map(move |&(at, count, step, value)| (0..count as u32).map(move |i| (class | (at + i * step) << 14, value)))
    })
}

/// The order in which the tiles of the screen go around the clusters.
fn tiles(tpcs: &[u32], total: u32) -> (Vec<u8>, u32) {
    const PRIMES: [u32; 17] = [3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61];
    let row = match total {
        15 => 6,
        14 => 5,
        13 => 2,
        11 => 7,
        10 => 6,
        7 | 5 => 1,
        3 => 2,
        2 | 1 => 1,
        n => PRIMES.into_iter().find(|p| n % p != 0).unwrap_or(3),
    };
    let max = tpcs.iter().copied().max().unwrap_or(0) as i32;
    let count = tpcs.len() as i32;
    // The largest clusters first.
    let mut order: Vec<usize> = (0..tpcs.len()).collect();
    order.sort_by_key(|&i| core::cmp::Reverse(tpcs[i]));
    let twice = if count * max & 1 != 0 { 2 } else { 1 };
    let whole = count * max * twice;
    let share: Vec<i32> = order.iter().map(|&i| tpcs[i] as i32 * count * twice).collect();
    let mut debt: Vec<i32> = (0..count).map(|i| share[i as usize] + i * max * twice - whole / 2).collect();
    let mut out = Vec::new();
    while whole > 0 && out.len() < total as usize {
        for i in 0..order.len() {
            if debt[i] * 2 >= whole {
                out.push(order[i] as u8);
                debt[i] -= whole;
            }
            debt[i] += share[i];
        }
    }
    out.truncate(total as usize);
    (out, row)
}

impl Gr {
    /// Reads which units the card has.
    pub fn new<C: Card>(card: &C, pool: &mut Pool, model: &'static Model) -> Option<Gr> {
        let v = card.rd(0x40_9604);
        let gpcs = (v & 0x1f) as usize;
        let rops = if model.signed() { card.rd(0x12_006c) & 0x1f } else { v >> 16 & 0x1f };
        let tpcs: Vec<u32> = (0..gpcs).map(|i| card.rd(gpc(i, 0x2608)) & 0x1f).collect();
        let total = tpcs.iter().sum();
        // An engine without power answers with an error pattern.
        let (clusters, each) = model.pascal.map_or((8, 8), |p| p.limits);
        if !(1..=clusters).contains(&gpcs) || rops == 0 || !(1..32).contains(&total) || tpcs.iter().any(|&n| n as usize > each) {
            return None;
        }
        let groups =
            (0..gpcs).map(|i| [0, 1, 2].map(|j| if j < model.ppcs { card.rd(gpc(i, 0xc30 + j as u32 * 4)) as u8 } else { 0 })).collect();
        let (tiles, row) = match (gpcs, total) {
            (2, 8) if model.signed() => ([0, 1, 1, 0, 0, 1, 1, 0].to_vec(), 1),
            (4, 16) if model.signed() => ([0, 1, 2, 3, 2, 3, 0, 1, 3, 0, 1, 2, 1, 2, 3, 0].to_vec(), 4),
            (6, 24) if model.signed() => ([0, 1, 2, 3, 4, 5, 3, 4, 5, 0, 1, 2].repeat(2), 5),
            _ => tiles(&tpcs, total),
        };
        let most = tpcs.iter().copied().max().unwrap_or(0) as usize;
        let units = (0..most).flat_map(|t| (0..gpcs).map(move |g| (g, t))).filter(|&(g, t)| t < tpcs[g] as usize);
        let units = units.collect();
        let spare = [pool.take(card, 0x2_0000)?, pool.take(card, 0x2_0000)?];
        Some(Gr { model, gpcs, tpcs, total, rops, groups, tiles, row, units, spare, size: 0, firmware: None })
    }

    /// Whether the engine has nothing to do.
    pub fn idle<R: Regs>(&self, r: &R) -> bool {
        let start = r.now_ms();
        loop {
            r.rd(0x40_0700);
            let switching = r.rd(0x2640) & 0x8000 != 0;
            if r.rd(0x200) & ENABLE == 0 || (r.rd(0x40_060c) & 1 == 0 && !switching) {
                return true;
            }
            if r.now_ms().saturating_sub(start) > 2000 {
                return false;
            }
            r.delay_us(1);
        }
    }

    pub fn mmio<R: Regs>(&self, r: &R, list: impl Iterator<Item = (u32, u32)>) {
        list.for_each(|(at, value)| r.wr(at, value));
    }

    /// The first state of the 3D pipeline, through the engine's own
    /// register for it.
    pub fn icmd<R: Regs>(&self, r: &R, list: impl Iterator<Item = (u32, u32)>) -> bool {
        let mut good = true;
        let mut last = None;
        r.wr(0x40_0208, 0x8000_0000);
        for (at, value) in list {
            if last.replace(value) != Some(value) {
                r.wr(0x40_0204, value);
            }
            r.wr(0x40_0200, at);
            if at & 0xffff == 0xe100 {
                good &= self.idle(r);
            }
            good &= r.wait(0x40_0700, 4, 0, 2000);
        }
        r.wr(0x40_0208, 0);
        good
    }

    /// The first state of each class.
    pub fn methods<R: Regs>(&self, r: &R, list: impl Iterator<Item = (u32, u32)>) {
        let mut last = None;
        for (method, value) in list {
            if last.replace(value) != Some(value) {
                r.wr(0x40_448c, value);
            }
            r.wr(0x40_4488, 0x8000_0000 | method);
        }
    }

    /// Starts the engine up to the point where contexts can be made.
    /// `voltage` holds the lines of the VBIOS for the first Maxwell and
    /// `script` runs the VBIOS's script for it.
    pub fn init<C: Card>(&mut self, card: &C, voltage: &[Vec<u32>], script: impl FnOnce()) -> Result<(), &'static str> {
        let r = card;
        let m = self.model;
        r.mask(0x40_0500, 0x0001_0001, 0);
        self.mmu(r);
        match &self.firmware {
            Some((_, files)) => self.mmio(r, records(&files.mmio, 8)),
            None => self.mmio(r, flat(m.packs.mmio)),
        }
        if !self.idle(r) {
            return Err("the engine does not become idle");
        }
        for (i, line) in voltage.iter().enumerate() {
            const PAIRS: [(u32, u32); 5] =
                [(0x41_9ed8, 0x41_9ee0), (0x41_9ad0, 0x41_9ad4), (0x41_9ae0, 0x41_9ae4), (0x41_9af0, 0x41_9af4), (0x41_9af8, 0x41_9afc)];
            let Some(&(control, data)) = PAIRS.get(i) else { break };
            let Some((first, rest)) = line.split_first() else { break };
            r.wr(control, *first);
            rest.iter().for_each(|&v| r.wr(data, v));
        }
        r.wr(gpc(0, 0x3018), 1);
        self.zcull(r);
        // As many second-level caches and pixel units as the card has.
        r.wr(0x41_88ac, r.rd(0x10_0800));
        if m.signed() {
            r.wr(0x41_833c, r.rd(0x10_0804));
        }
        let fbps = r.rd(if m.signed() { 0x12_006c } else { 0x12_0074 });
        let fbps = if m.pascal.is_some() { fbps & 0xf } else { fbps };
        r.mask(0x40_8850, 0xf, fbps);
        r.mask(0x40_8958, 0xf, fbps);
        if m.pascal.is_some_and(|p| !p.first()) {
            r.wr(0x41_81d0, (0..self.gpcs).fold(0, |all, g| all | (r.rd(gpc(g, 0xc50)) & 0xf) << (g * 4)));
        }
        script();
        r.wr(0x40_0500, 0x0001_0001);
        r.wr(0x40_0100, u32::MAX);
        r.wr(0x40_013c, u32::MAX);
        r.wr(0x40_0124, 2);
        self.exceptions(r);
        if m.pascal.is_none() {
            r.wr(0x40_0054, if m.maxwell { 0x2c35_0f63 } else { 0x34ce_3464 });
        }
        self.clear_values(r);
        self.start(r)?;
        // The largest known is under 1 MiB.
        if self.size == 0 || self.size > 0x40_0000 {
            Err("a context of an impossible size")
        } else {
            Ok(())
        }
    }

    fn mmu<R: Regs>(&self, r: &R) {
        if self.model.signed() {
            // The clusters get what the memory unit has.
            r.wr(0x10_0cc8, (self.spare[1] >> 8) as u32);
            r.wr(0x10_0ccc, (self.spare[0] >> 8) as u32);
            r.mask(0x10_0cc4, 0x6_0000, 2 << 17);
            if self.model.pascal.is_some_and(|p| p.first()) {
                for i in [0x80, 0xc4, 0xc8, 0xcc] {
                    r.wr(0x1f_ac00 + i, r.rd(0x10_0c00 + i));
                }
            }
            r.wr(0x41_8880, r.rd(0x10_0c80) & 0xf000_1fff);
            r.wr(0x41_8890, 0);
            r.wr(0x41_8894, 0);
            r.wr(0x41_88b0, r.rd(0x10_0cc4));
        } else if self.model.maxwell {
            for at in [0x41_8880, 0x41_8890, 0x41_8894] {
                r.wr(at, 0);
            }
        } else {
            r.wr(0x41_8880, r.rd(0x10_0c80) & 1);
            r.wr(0x41_88a4, 0x0300_0000);
            for at in [0x41_8888, 0x41_888c, 0x41_8890, 0x41_8894] {
                r.wr(at, 0);
            }
        }
        r.wr(0x41_88b4, (self.spare[1] >> 8) as u32);
        r.wr(0x41_88b8, (self.spare[0] >> 8) as u32);
    }

    /// Which cluster tests the depth of which tile.
    fn zcull<R: Regs>(&self, r: &R) {
        let share = 0x80_0000u32.div_ceil(self.total);
        let mut banks = [0u32; 32];
        for (i, tiles) in self.tiles.chunks(8).enumerate() {
            let mut data = 0;
            for (j, &t) in tiles.iter().enumerate() {
                data |= banks[t as usize] << (j * 4);
                banks[t as usize] += 1;
            }
            r.wr(0x41_8980 + i as u32 * 4, data);
        }
        for (i, tpcs) in self.tpcs.iter().enumerate() {
            r.wr(gpc(i, 0x914), self.row << 8 | tpcs);
            r.wr(gpc(i, 0x910), 0x0004_0000 | self.total);
            r.wr(gpc(i, 0x918), share);
        }
        r.wr(0x41_bfd4, share);
    }

    /// Makes every unit report its errors.
    fn exceptions<R: Regs>(&self, r: &R) {
        const ON: u32 = 0xc000_0000;
        let m = self.model;
        if m.first {
            r.wr(0x40_9ffc, 0);
            r.wr(0x40_9c14, 0x3e3e);
            r.wr(0x40_9c24, 0x000f_0001);
        } else {
            r.wr(
                0x40_9c24,
                match (m.pascal, m.signed()) {
                    (Some(_), _) => 0x000e_0002,
                    (None, true) => 0x000e_0000,
                    (None, false) => 0x000e_0001,
                },
            );
        }
        if m.signed() {
            r.wr(0x40_5848, ON);
            r.mask(0x40_584c, 1, 1);
        }
        for at in [0x40_4000, 0x40_4600, 0x40_8030, 0x40_6018, 0x40_4490] {
            r.wr(at, ON);
        }
        r.wr(0x40_7020, 0x4000_0000);
        r.wr(0x40_5840, ON);
        r.wr(0x40_5844, 0x00ff_ffff);
        r.mask(0x41_9cc0, 8, 8);
        if m.pascal.is_some_and(Pascal::first) {
            r.mask(0x41_9c9c, 0x1_0000, 0x1_0000);
            r.mask(0x41_9c9c, 0x2_0000, 0x2_0000);
        }
        for &(g, t) in &self.units {
            r.wr(tpc(g, t, 0x48c), ON);
        }
        if m.first {
            r.mask(0x41_9eb4, 0x1000, 0x1000);
        } else if m.big {
            for value in [0x1000, 0] {
                (0..4).for_each(|i| {
                    r.mask(0x41_9eb4, 0x1000 << i, value << i);
                });
            }
        }
        for (g, groups) in self.groups.iter().enumerate() {
            for (j, _) in groups.iter().enumerate().filter(|(_, t)| **t != 0) {
                r.wr(ppc(g, j, 0x38), ON);
            }
        }
        for g in 0..self.gpcs {
            for at in [0x420, 0x900, 0x1028, 0x824] {
                r.wr(gpc(g, at), ON);
            }
            for t in 0..self.tpcs[g] as usize {
                r.wr(tpc(g, t, 0x508), u32::MAX);
                r.wr(tpc(g, t, 0x50c), u32::MAX);
                r.wr(tpc(g, t, 0x224), ON);
                r.wr(tpc(g, t, 0x84), ON);
                if m.maxwell {
                    r.wr(tpc(g, t, 0x430), ON);
                }
                r.wr(tpc(g, t, 0x644), if m.maxwell { 0x00df_fffe } else { 0x001f_fffe });
                r.wr(
                    tpc(g, t, 0x64c),
                    match (m.pascal, m.maxwell) {
                        (Some(_), _) => 0x105,
                        (None, true) => 5,
                        (None, false) => 0xf,
                    },
                );
            }
            r.wr(gpc(g, 0x2c90), u32::MAX);
            r.wr(gpc(g, 0x2c94), u32::MAX);
        }
        for u in 0..self.rops {
            r.wr(rop(u, 0x144), 0x4000_0000);
            r.wr(rop(u, 0x70), 0x4000_0000);
            r.wr(rop(u, 0x204), u32::MAX);
            r.wr(rop(u, 0x208), u32::MAX);
        }
        for at in [0x40_0108, 0x40_0138, 0x40_0118, 0x40_0130, 0x40_011c, 0x40_0134] {
            r.wr(at, u32::MAX);
        }
    }

    /// The colours and depths that a cleared tile may stand for.
    fn clear_values<R: Regs>(&self, r: &R) {
        const ONE: u32 = 0x3f80_0000;
        let (pick, colour_at, depth_at) =
            if self.model.maxwell { (0x17_e338, 0x17_e33c, 0x17_e34c) } else { (0x17_ea44, 0x17_ea48, 0x17_ea58) };
        // Pascal keeps the values themselves in place of a port to them; the
        // formats are packed by four.
        let pascal = self.model.pascal;
        let pack = |at: u32, i: u32, format: u32| {
            let shift = (i - 1) % 4 * 7;
            r.mask(at + (i - 1) / 4 * 4, 0x7f << shift, format << shift);
        };
        // Format, value in the shaders' format, value in the cache's.
        let colours = [(1, 0, 0), (2, ONE, u32::MAX), (4, 0, 0), (4, ONE, ONE)];
        for i in 1..16u32 {
            let (format, value, cached) = colours.get(i as usize - 1).copied().unwrap_or((0, 0, 0));
            r.mask(pick, 0xf, i);
            (0..4).for_each(|k| r.wr(colour_at + k * 4, cached));
            if pascal.is_some() {
                if format != 0 {
                    (0..4).for_each(|k| r.wr(0x41_8010 + k * 0x3c + (i - 1) * 4, value));
                }
                pack(0x41_8100, i, format);
                continue;
            }
            if format != 0 {
                (0..4).for_each(|k| r.wr(0x40_5804 + k * 4, value));
            }
            r.wr(0x40_5814, format);
            r.wr(0x40_5820, i);
            r.wr(0x40_5824, 4);
        }
        let depths = [(1, 0), (1, ONE)];
        for i in 1..16u32 {
            let (format, value) = depths.get(i as usize - 1).copied().unwrap_or((0, 0));
            r.mask(pick, 0xf, i);
            r.wr(depth_at, value);
            if pascal.is_some() {
                if format != 0 {
                    r.wr(0x41_8110 + (i - 1) * 4, value);
                }
                pack(0x41_814c, i, format);
                continue;
            }
            if format != 0 {
                r.wr(0x40_5818, value);
            }
            r.wr(0x40_581c, format);
            r.wr(0x40_5820, i);
            r.wr(0x40_5824, 5);
        }
        if pascal.is_none_or(Pascal::first) {
            return;
        }
        let stencils = [(1, 0), (1, 1), (1, 0xff)];
        for i in 1..16u32 {
            let (format, value) = stencils.get(i as usize - 1).copied().unwrap_or((0, 0));
            r.mask(pick, 0xf, i);
            r.wr(0x17_e204, value);
            if format != 0 {
                r.wr(0x41_815c + (i - 1) * 4, value);
            }
            pack(0x41_8198, i, format);
        }
    }

    /// Loads and starts the two context-switching processors and tells them
    /// which registers make a context.
    fn start<C: Card>(&mut self, r: &C) -> Result<(), &'static str> {
        let Some(u) = self.model.ucode else { return self.start_signed(r) };
        r.wr(0x260, 0);
        load(r, HUB, u.hub_code, u.hub_data);
        load(r, CLUSTER, u.gpc_code, u.gpc_data);
        r.wr(0x260, 1);
        let p = self.model.packs;
        context_list(r, p.hub, HUB, 0, 0);
        context_list(r, p.gpc_0, CLUSTER, 0, 0x41_8000);
        context_list(r, p.gpc_1, CLUSTER, 0, 0x41_8000);
        context_list(r, p.tpc, CLUSTER, 4, 0x41_9800);
        context_list(r, p.ppc, CLUSTER, 8, 0x41_be00);
        r.wr(0x40_910c, 0);
        r.wr(0x40_9100, 2);
        if !r.wait(0x40_9800, 0x8000_0000, 0x8000_0000, 2000) {
            return Err("the context processors do not start");
        }
        self.size = r.rd(0x40_9804);
        Ok(())
    }

    /// The same with NVIDIA's signed programs, which know the registers.
    fn start_signed<C: Card>(&mut self, r: &C) -> Result<(), &'static str> {
        let (acr, _) = self.firmware.as_mut().ok_or("NVIDIA's microcode is missing")?;
        r.wr(0x260, 0);
        acr.load(r)?;
        r.wr(0x260, 1);
        for at in [0x40_9800, CLUSTER + 0x10c, HUB + 0x10c] {
            r.wr(at, 0);
        }
        for at in [CLUSTER, HUB] {
            // Another register starts a processor that a signed program closed.
            r.wr(at + if r.rd(at + 0x100) & 0x40 != 0 { 0x130 } else { 0x100 }, 2);
        }
        if !r.wait(0x40_9800, 1, 1, 2000) {
            return Err("the context processors do not start");
        }
        // The longest time for a switch.
        r.wr(0x40_9800, 0);
        r.wr(0x40_9500, 0x7fff_ffff);
        r.wr(0x40_9504, 0x21);
        r.wr(0x40_9800, 0);
        r.wr(0x40_9500, 0);
        r.wr(0x40_9504, 0x10);
        let start = r.now_ms();
        while self.size == 0 {
            if r.now_ms().saturating_sub(start) > 2000 {
                return Err("the context processors do not tell the size of a context");
            }
            self.size = r.rd(0x40_9800);
            r.delay_us(1);
        }
        Ok(())
    }

    /// Reads and answers what the engine reports; gives lines for the log.
    pub fn events<R: Regs>(&self, r: &R, out: &mut Vec<String>) {
        const ACK: u32 = 0xc000_0000;
        let stat = r.rd(0x40_0100);
        if stat == 0 {
            return;
        }
        let at = r.rd(0x40_0704);
        let (method, part) = (at & 0x3ffc, at >> 16 & 7);
        let data = r.rd(0x40_0708);
        let class = if part < 4 { r.rd(0x40_4200 + part * 4) & 0xffff } else { 0 };
        let place = format!("part {part}, class {class:04x}, method {method:04x}, data {data:08x}");
        if stat & 0x10 != 0 {
            // The one method the driver answers: whether shaders may stop
            // at their errors.
            if matches!(class & 0xff, 0x97 | 0xc0) && method == 0x1528 {
                let v = if data != 0 { u32::MAX } else { 0 };
                r.wr(0x41_9e44, v);
                r.wr(0x41_9e4c, v);
            } else {
                out.push(format!("unknown method: {place}"));
            }
        }
        if stat & 0x20 != 0 {
            out.push(format!("unknown class: {place}"));
        }
        if stat & 0x10_0000 != 0 {
            out.push(format!("wrong data (error {:#x}): {place}", r.rd(0x40_0110)));
        }
        if stat & 0x20_0000 != 0 {
            let trap = r.rd(0x40_0108);
            out.push(format!("trap {trap:#x}: {place}"));
            for (bit, unit) in
                [(0x01, 0x40_4000), (0x02, 0x40_4600), (0x08, 0x40_8030), (0x10, 0x40_5840), (0x40, 0x40_601c), (0x80, 0x40_4490)]
            {
                if trap & bit != 0 {
                    out.push(format!("  unit {unit:#x}: {:#x}", r.rd(unit)));
                    r.wr(unit, ACK);
                }
            }
            if trap & 0x100 != 0 {
                r.wr(0x40_7020, 0x4000_0000);
            }
            if trap & 0x0100_0000 != 0 {
                let which = r.rd(0x40_0118);
                for g in (0..self.gpcs).filter(|g| which & 1 << g != 0) {
                    self.cluster_trap(r, g, out);
                    r.wr(0x40_0118, 1 << g);
                }
            }
            if trap & 0x0200_0000 != 0 {
                for u in 0..self.rops {
                    r.wr(rop(u, 0x70), ACK);
                    r.wr(rop(u, 0x144), ACK);
                }
            }
            r.wr(0x40_0108, trap);
        }
        if stat & 0x8_0000 != 0 {
            let what = r.rd(0x40_9c18);
            out.push(format!("context processor: {what:#x}, code {:#x}", r.rd(0x40_9814)));
            r.wr(0x40_9c20, what);
        }
        r.wr(0x40_0100, stat);
        r.wr(0x40_0500, 0x0001_0001);
    }

    fn cluster_trap<R: Regs>(&self, r: &R, g: usize, out: &mut Vec<String>) {
        const ACK: u32 = 0xc000_0000;
        let stat = r.rd(gpc(g, 0x2c90));
        out.push(format!("  cluster {g}: {stat:#x}"));
        for (bit, at) in [(1, 0x420), (2, 0x900), (4, 0x1028), (8, 0x824)] {
            if stat & bit != 0 {
                r.wr(gpc(g, at), ACK);
            }
        }
        for t in (0..self.tpcs[g] as usize).filter(|t| stat & 0x1_0000 << t != 0) {
            let what = r.rd(tpc(g, t, 0x508));
            if what & 2 != 0 {
                let (warp, global) = (r.rd(tpc(g, t, 0x648)), r.rd(tpc(g, t, 0x650)));
                out.push(format!("  shader unit {t}: warp {warp:#x}, global {global:#x}"));
                r.wr(tpc(g, t, 0x648), 0);
                r.wr(tpc(g, t, 0x650), global);
            }
            for (bit, at) in [(1, 0x224), (4, 0x84), (8, 0x48c), (0x10, 0x430)] {
                if what & bit != 0 {
                    r.wr(tpc(g, t, at), ACK);
                }
            }
            r.wr(gpc(g, 0x2c90), 0x1_0000 << t);
        }
    }
}

/// Puts a program in one of the engine's processors (Falcon).
fn load<R: Regs>(r: &R, at: u32, code: &[u32], data: &[u32]) {
    r.wr(at + 0x1c0, 1 << 24);
    data.iter().for_each(|&w| r.wr(at + 0x1c4, w));
    r.wr(at + 0x180, 1 << 24);
    for (tag, page) in code.chunks(64).enumerate() {
        r.wr(at + 0x188, tag as u32);
        (0..64).for_each(|i| r.wr(at + 0x184, page.get(i).copied().unwrap_or(0)));
    }
}

/// Adds the registers of a pack to the list of the processor at `at`: runs
/// of up to 32 neighbours in a word.
fn context_list<R: Regs>(r: &R, pack: grtab::Pack, at: u32, slot: u32, base: u32) {
    r.wr(at + 0x1c0, 0x0200_0000 + slot);
    let first = r.rd(at + 0x1c4);
    let mut star = r.rd(at + 0x1c4).max(first);
    r.wr(at + 0x1c0, 0x0100_0000 + star);
    let mut run: Option<(u32, u32)> = None;
    let mut put = |(start, count): (u32, u32)| {
        r.wr(at + 0x1c4, (count - 1) << 26 | start);
        star += 4;
    };
    for &(address, count, step, _) in pack.iter().flat_map(|p| p.0) {
        for i in 0..count as u32 {
            let head = address - base + i * step;
            run = match run {
                Some((start, n)) if head == start + n * 4 && n < 32 => Some((start, n + 1)),
                was => {
                    was.into_iter().for_each(&mut put);
                    Some((head, 1))
                }
            };
        }
    }
    run.into_iter().for_each(&mut put);
    r.wr(at + 0x1c0, 0x0100_0004 + slot);
    r.wr(at + 0x1c4, star);
}
