//! The first context of the graphics engine: the state every program starts
//! from, which the engine is driven to once and then saved (nouveau's
//! `gf100_grctx_generate` and the files `ctxgk104.c`, `ctxgk110.c`,
//! `ctxgk208.c`, `ctxgm107.c`, `ctxgm200.c`, `ctxgp100.c` and `ctxgp102.c`).

use crate::acr::records;
use crate::gr::{flat, flat_methods, gpc, ppc, tpc, Gr, Model, Pascal};
use crate::mem::{Card, Pool, PAGE};
use crate::regs::Regs;
use crate::vmm::Space;
use alloc::vec::Vec;

/// The part of every address space that the driver keeps for itself: 4 GiB
/// that programs are told not to use, at the top, where Mesa's Vulkan
/// driver leaves the kernel room.
pub const PRIVATE: u64 = PRIVATE_END - (4 << 30);
pub const PRIVATE_END: u64 = crate::vmm::END;
const SHARED: u64 = PRIVATE + 0xc000_0000;
const PAGEPOOL: u64 = SHARED;
const BUNDLE: u64 = SHARED + 0x4_0000;
const ATTRIB: u64 = SHARED + 0x10_0000;
const BUNDLE_BYTES: u64 = 0x3000;

fn pagepool_bytes(m: &Model) -> u64 {
    if m.signed() {
        0x2_0000
    } else {
        0x8000
    }
}

/// Bytes of the buffer for what the shaders of a shape hand to the next.
fn attrib_bytes(gr: &Gr) -> u64 {
    let a = &gr.model.attrib;
    let Some(p) = gr.model.pascal else { return 0x20 * (a.beta_max + a.alpha_max) as u64 * gr.total as u64 };
    // Room for every group of the design, present or not.
    let each = if p.first() { a.beta_max } else { p.stopped };
    let units = a.alpha_max * gr.total + gr.gpcs as u32 * each * gr.model.ppcs as u32 * largest_group(gr);
    let bytes = units as u64 * 0x20;
    (bytes + if p.first() { 128 } else { 127 }) & !127
}

/// The most TPCs that a group of the card has.
fn largest_group(gr: &Gr) -> u32 {
    gr.groups.iter().flatten().map(|mask| mask.count_ones()).max().unwrap_or(0)
}

/// The buffers that all contexts share, at the same addresses in each
/// address space.
pub struct Shared {
    pagepool: u64,
    pagepool_bytes: u64,
    bundle: u64,
    attrib: u64,
    attrib_bytes: u64,
    /// Whether programs may not touch the last one, as nouveau has it.
    closed: bool,
}

impl Shared {
    pub fn new<C: Card>(card: &C, pool: &mut Pool, gr: &Gr) -> Option<Shared> {
        let attrib_bytes = attrib_bytes(gr);
        let pagepool_bytes = pagepool_bytes(gr.model);
        Some(Shared {
            pagepool: pool.take(card, pagepool_bytes)?,
            pagepool_bytes,
            bundle: pool.take(card, BUNDLE_BYTES)?,
            attrib: pool.take(card, attrib_bytes)?,
            attrib_bytes,
            closed: gr.model.pascal.is_some(),
        })
    }

    /// Shows the buffers to an address space.
    pub fn map<C: Card>(&self, card: &C, pool: &mut Pool, space: &mut Space) -> bool {
        [
            (PAGEPOOL, self.pagepool, self.pagepool_bytes, true),
            (BUNDLE, self.bundle, BUNDLE_BYTES, true),
            (ATTRIB, self.attrib, self.attrib_bytes, self.closed),
        ]
        .into_iter()
        .all(|(va, at, bytes, private)| space.map(card, pool, va, at, bytes, private))
    }
}

/// The registers of a context that hold addresses and sizes of the shared
/// buffers; `put` writes them, to the card or to a list the engine reads.
pub fn patches<R: Regs>(r: &R, gr: &Gr, mut put: impl FnMut(u32, u32)) {
    let m = gr.model;
    let a = &m.attrib;
    put(0x40_800c, (PAGEPOOL >> 8) as u32);
    put(0x40_8010, if m.pascal.is_some() { 0x8007_d800 } else { 0x8000_0000 });
    put(0x41_9004, (PAGEPOOL >> 8) as u32);
    put(0x41_9008, 0);
    if m.pascal.is_none() {
        put(0x40_64cc, 0x8000_0000);
        if m.maxwell {
            put(0x41_8e30, 0x8000_0000);
        }
    }

    let size = 0x8000_0000 | (BUNDLE_BYTES >> 8) as u32;
    let to = if m.maxwell { 0x41_8e24 } else { 0x41_8808 };
    put(0x40_8004, (BUNDLE >> 8) as u32);
    put(0x40_8008, size);
    put(to, (BUNDLE >> 8) as u32);
    put(to + 4, size);
    put(0x40_64c8, m.fifo_depth.min(BUNDLE_BYTES as u32 / 0x20) << 16 | m.token_limit);

    put(0x41_8810, 0x8000_0000 | (ATTRIB >> 12) as u32);
    put(0x41_9848, 0x1000_0000 | (ATTRIB >> 12) as u32);
    if m.maxwell {
        put(0x41_9c2c, 0x1000_0000 | (ATTRIB >> 12) as u32);
    }

    if let Some(p) = m.pascal {
        put(0x41_9b00, (ATTRIB >> 12) as u32);
        put(0x41_9b04, 0x8000_0000 | (attrib_bytes(gr) >> 7) as u32);
        return pascal_shares(gr, p, put);
    }
    put(0x40_5830, a.beta << 16 | a.alpha);
    put(0x40_64c4, (a.alpha / 4) << 16 | 0xffff);
    let (mut beta_at, mut alpha_at) = (0, a.beta_max * gr.total);
    for (g, groups) in gr.groups.iter().enumerate() {
        for (p, mask) in groups.iter().enumerate().filter(|(_, mask)| **mask != 0) {
            let n = (g * m.ppcs + p) as u32;
            let count = mask.count_ones();
            let (beta, alpha) = (a.beta * count, a.alpha * count);
            if m.maxwell {
                put(ppc(g, p, 0xc0), beta);
                put(ppc(g, p, 0xf4), beta_at);
                put(ppc(g, p, 0xe4), alpha);
                put(ppc(g, p, 0xf8), alpha_at);
                put(0x41_8ea0 + n * 4, (beta / 3) << 16 | beta);
            } else {
                put(ppc(g, p, 0xc0), 1 << 28 | beta << 16 | beta_at);
                put(ppc(g, p, 0xe4), alpha << 16 | alpha_at);
            }
            beta_at += a.beta_max * count;
            alpha_at += a.alpha_max * count;
        }
    }
    if !m.maxwell {
        for at in [0x17_e91c, 0x17_e920] {
            put(at, r.rd(at));
        }
    }
}

/// The share of every group of Pascal in the attribute buffer.
fn pascal_shares(gr: &Gr, p: &Pascal, mut put: impl FnMut(u32, u32)) {
    let a = &gr.model.attrib;
    put(0x40_5830, a.beta);
    put(0x40_585c, a.alpha);
    put(0x40_64c4, (a.alpha / 4) << 16 | 0xffff);
    let most = largest_group(gr);
    let beta = a.beta * most;
    let kept = most * if p.first() { a.beta_max } else { p.stopped };
    let (mut alpha_at, mut beta_at) = (0, a.alpha_max * gr.total);
    for (g, groups) in gr.groups.iter().enumerate() {
        for (j, mask) in groups.iter().enumerate().filter(|(_, mask)| **mask != 0) {
            let count = mask.count_ones();
            if p.first() {
                put(ppc(g, j, 0xc0), beta);
            } else {
                put(ppc(g, j, 0xc0), kept);
                put(gpc(g, 0xc44 + j as u32 * 4), beta);
            }
            put(ppc(g, j, 0xf4), beta_at);
            put(ppc(g, j, 0xf0), beta);
            beta_at += kept;
            put(ppc(g, j, 0xe4), a.alpha * count);
            put(ppc(g, j, 0xf8), alpha_at);
            alpha_at += a.alpha_max * count;
            put(0x41_8ea0 + (g * gr.model.ppcs + j) as u32 * 4, beta);
        }
    }
    let (at, value) = if p.first() { (0x41_8eec, 0) } else { (0x41_81e4, 0x100) };
    put(at, value);
    put(0x41_befc, value);
}

/// Tells every unit which shader units, tiles and pixel units there are.
fn floorsweep<R: Regs>(r: &R, gr: &Gr) {
    let total = gr.total;
    for (i, &(g, t)) in (0..).zip(&gr.units) {
        r.wr(tpc(g, t, 0x698), i);
        if !gr.model.maxwell {
            r.wr(tpc(g, t, 0x4e8), i);
        }
        r.wr(gpc(g, 0xc10 + t as u32 * 4), i);
        r.wr(tpc(g, t, 0x88), i);
    }
    let mut counts = [0u32; 4];
    for (g, &tpcs) in gr.tpcs.iter().enumerate() {
        if !gr.model.signed() {
            r.wr(gpc(g, 0xc08), tpcs);
            r.wr(gpc(g, 0xc8c), tpcs);
        }
        counts[g / 8] |= tpcs << (g % 8 * 4);
    }
    for at in [0x40_6028, 0x40_5870] {
        (at..).step_by(4).zip(counts).for_each(|(at, v)| r.wr(at, v));
    }

    // Tiles to pixel units.
    let mut data = [0u32; 6];
    for i in 0..32 {
        let tile = gr.tiles.get(i).copied().unwrap_or(0xff) as u32;
        data[i / 6] |= (tile & 7) << (i % 6 * 5);
    }
    let (mut whole, mut shift) = (total, 0);
    while whole & 1 << 4 == 0 {
        whole <<= 1;
        shift += 1;
    }
    let first = whole << 16 | shift << 21 | (32 % whole) << 24;
    let second = (1..7).fold(0, |v, i| v | ((1 << (i + 5)) % whole) << ((i - 1) * 5));
    let size = total << 8 | gr.row;
    r.wr(0x41_8bb8, size);
    r.wr(0x41_bfd0, size | first);
    r.wr(0x41_bfe4, second);
    r.wr(0x40_78bc, size);
    for at in [0x41_8b08, 0x41_bf00, 0x40_780c] {
        (at..).step_by(4).zip(data).for_each(|(at, v)| r.wr(at, v));
    }

    if gr.model.signed() {
        (0..).zip(skipped(gr)).for_each(|(i, v)| r.wr(0x40_64d0 + i * 4, v));
        r.wr(0x40_6500, 0);
        r.wr(0x40_5b00, total << 8 | gr.gpcs as u32);
        // Tables of Pascal have a row of the design's clusters per four units.
        let (clusters, each) = gr.model.pascal.map_or((gr.gpcs, 4), |p| p.limits);
        let mask = (0..).zip(&gr.tpcs).fold(0, |v, (g, &n)| v | ((1 << n) - 1) << (g * each));
        r.wr(0x40_41c4, mask);
        // Which unit is which, both ways.
        let (mut dist, mut gpcs) = ([0u32; 16], [0u32; 16]);
        for (i, &(g, t)) in gr.units.iter().enumerate() {
            dist[i / 4] |= ((g << 4 | t) as u32) << (i % 4 * 8);
            gpcs[g + clusters * (t / 4)] |= (i as u32) << (t % 4 * 8);
        }
        (0..).zip(&dist[..total.div_ceil(4) as usize]).for_each(|(i, &v)| r.wr(0x40_5b60 + i * 4, v));
        let used = if gr.model.pascal.is_some() { gpcs.len() } else { gr.gpcs };
        (0..).zip(&gpcs[..used]).for_each(|(i, &v)| r.wr(0x40_5ba0 + i * 4, v));
        return;
    }
    shares(r, gr);
    (0..8).for_each(|i| r.wr(0x40_64d0 + i * 4, 0));
    if gr.model.maxwell {
        r.wr(0x40_6500, 1);
    }
    r.wr(0x40_5b00, total << 8 | gr.gpcs as u32);
    r.mask(0x41_9f78, if gr.model.first { 9 } else { 8 }, 0);
}

/// For every cluster a byte with the units that its groups have more than
/// the smallest group has.
fn skipped(gr: &Gr) -> [u32; 8] {
    let sizes = gr.groups.iter().flatten().map(|m| m.count_ones());
    let least = sizes.filter(|&n| n != 0).min().unwrap_or(0);
    let mut out = [0; 8];
    for (g, groups) in gr.groups.iter().enumerate() {
        for &group in groups {
            let kept = (least..group.count_ones()).fold(group, |m, _| m & (m - 1));
            out[g / 4] |= ((group ^ kept) as u32) << (g % 4 * 8);
        }
    }
    out
}

/// Which shader units serve vertices and which pixels, for 32 mixes.
fn shares<R: Regs>(r: &R, gr: &Gr) {
    for i in 0..32u32 {
        let mut a_left = (gr.total * i / 32).max(1);
        let mut b_left = gr.total.saturating_sub(a_left);
        let mut alpha = a_left < b_left;
        let (mut a_mask, mut b_mask) = (0u64, 0u64);
        for (g, groups) in gr.groups.iter().enumerate() {
            for &group in &groups[..gr.model.ppcs] {
                let count = group.count_ones();
                let a_bits = match (alpha, a_left, b_left) {
                    (true, 0, _) => 0,
                    (true, ..) => count,
                    (false, _, 0) => count,
                    (false, ..) => 0,
                };
                let b_bits = count - a_bits;
                // Drops the lowest unit once for each that is not alpha's.
                let mine = (0..b_bits).fold(group, |m, _| m & m.wrapping_sub(1));
                a_mask |= (mine as u64) << (g * 8);
                b_mask |= ((mine ^ group) as u64) << (g * 8);
                a_left -= a_bits.min(a_left);
                b_left -= b_bits.min(b_left);
                if count > 0 {
                    alpha = !alpha;
                }
            }
        }
        for j in (0..gr.gpcs as u32).step_by(4) {
            r.wr(0x40_6800 + i * 0x20 + j, a_mask as u32);
            r.wr(0x40_6c00 + i * 0x20 + j, b_mask as u32);
            a_mask >>= 32;
            b_mask >>= 32;
        }
    }
}

/// Drives the engine to its first state.
fn first_state<R: Regs>(r: &R, gr: &Gr) -> bool {
    let m = gr.model;
    r.wr(0x260, 0);
    let p = m.packs;
    let files = gr.firmware.as_ref().map(|(_, files)| files);
    match files {
        Some(files) => gr.mmio(r, records(&files.context, 12)),
        None => [p.hub, p.gpc_0, p.zcull, p.gpc_1, p.tpc, p.ppc].into_iter().for_each(|pack| gr.mmio(r, flat(pack))),
    }
    let mut good = gr.idle(r);
    let timeout = r.mask(0x40_4154, u32::MAX, 0);
    patches(r, gr, |at, value| r.wr(at, value));
    for (at, bit) in [(0x41_8c6c, 1), (0x41_980c, 0x10), (0x41_be08, 4), (0x40_64c0, 0x8000_0000), (0x40_5800, 0x0800_0000), (0x41_9c00, 8)]
    {
        r.mask(at, bit, bit);
    }
    floorsweep(r, gr);
    good &= gr.idle(r);
    good &= match files {
        Some(files) => gr.icmd(r, records(&files.bundles, 8)),
        None => gr.icmd(r, flat(p.icmd)),
    };
    r.wr(0x40_4154, timeout);
    match files {
        Some(files) => gr.methods(r, records(&files.methods, 8)),
        None => gr.methods(r, flat_methods(p.mthd)),
    }
    r.wr(0x260, 1);
    if m.big {
        r.mask(0x41_9eb0, 0x1000, 0x1000);
    }
    if let Some(p) = m.pascal {
        r.mask(0x41_9a3c, 0x14, 0);
        if p.largest {
            r.mask(0x40_8840, 3, 0);
        }
    } else if m.signed() {
        r.wr(0x41_8e94, 0xc423_0000);
        r.wr(0x41_8e4c, 0x7000_0000);
        r.mask(0x41_9a3c, 0x14, 0);
    } else if m.maxwell {
        r.mask(0x41_9e00, 0x0080_8080, 0x0080_8080);
        for at in [0x41_9ccc, 0x41_9f80, 0x41_9f88] {
            r.mask(at, 0x8000_0000, 0x8000_0000);
        }
    }
    good & gr.idle(r)
}

/// Makes the first context and gives its contents, which every channel
/// starts with. `inst` is an instance block with `space` in it; the
/// context's memory goes back to the pool.
pub fn golden<C: Card>(card: &C, pool: &mut Pool, gr: &Gr, space: &mut Space, inst: u64) -> Result<Vec<u32>, &'static str> {
    /// The engine saves some of its own state before the context.
    const BEFORE: u64 = 0x8_0000;
    let bytes = BEFORE + (gr.size as u64).next_multiple_of(PAGE);
    let data = pool.take(card, bytes).ok_or("no memory for the first context")?;
    let r = card;
    r.wr(0x40_4170, 0x12);
    let mut good = r.wait(0x40_4170, 0x10, 0, 2000);
    r.wr(0x40_9614, 0x70);
    r.delay_us(10);
    r.mask(0x40_9614, 0x700, 0x700);
    r.delay_us(10);
    r.rd(0x40_9614);
    r.wr(0x40_4170, 0x10);
    good &= r.wait(0x40_4170, 0x10, 0, 2000);
    r.wr(0x40_802c, 1);
    if !space.map(card, pool, PRIVATE, data, bytes, true) {
        return Err("no memory for the page tables");
    }
    context(card, inst, PRIVATE + BEFORE);
    good &= space.commit(card);
    if gr.model.signed() {
        for (i, v) in HEADER {
            card.vwr(data + i, v);
        }
        command(r, inst, 3, 0x10, 0x20)?;
    } else {
        r.wr(0x40_9840, 0x8000_0000);
        r.wr(0x40_9500, 0x8000_0000 | (inst >> 12) as u32);
        r.wr(0x40_9504, 1);
        if !r.wait(0x40_9800, 0x8000_0000, 0x8000_0000, 2000) {
            return Err("the engine does not take the first context");
        }
    }
    good &= first_state(card, gr);
    if gr.model.signed() {
        command(r, inst, 9, 1, 2)?;
        r.mask(0x40_9b00, 0x8000_0000, 0);
    } else {
        // Switching to no channel saves the state.
        r.mask(0x40_9b04, 0x8000_0000, 0);
        r.wr(0x40_9000, 0x100);
        if !r.wait(0x40_9b00, 0x8000_0000, 0, 2000) {
            return Err("the engine does not save the first context");
        }
    }
    if !good {
        return Err("the engine does not reach its first state");
    }
    let image = (0..gr.size as u64 / 4).map(|i| card.vrd(data + BEFORE + i * 4)).collect();
    card.vwr(inst + 0x210, 0);
    card.vwr(inst + 0x214, 0);
    space.clear(card, PRIVATE / PAGE, bytes / PAGE);
    space.commit(card);
    pool.give(data, bytes);
    Ok(image)
}

/// What NVIDIA's programs read in the header of a context.
const HEADER: [(u64, u32); 4] = [(0x1c, 1), (0x20, 0), (0x28, 0), (0x2c, 0)];

/// Has NVIDIA's program switch to or save the context of `inst`; it answers
/// with one of the bits.
fn command<R: Regs>(r: &R, inst: u64, what: u32, good: u32, bad: u32) -> Result<(), &'static str> {
    r.mask(0x40_9800, good | bad, 0);
    r.wr(0x40_9500, 0x8000_0000 | (inst >> 12) as u32);
    r.wr(0x40_9504, what);
    let start = r.now_ms();
    loop {
        let answer = r.rd(0x40_9800);
        if answer & good != 0 {
            return Ok(());
        }
        if answer & bad != 0 || r.now_ms().saturating_sub(start) > 2000 {
            return Err("NVIDIA's context program does not switch");
        }
        r.delay_us(1);
    }
}

/// Points an instance block to its context.
pub fn context<C: Card>(card: &C, inst: u64, va: u64) {
    card.vwr(inst + 0x210, va as u32 | 4);
    card.vwr(inst + 0x214, (va >> 32) as u32);
}

/// Fills a new channel's context at `at` with the first one, and the list
/// at `list` (mapped at `list_va`) with the registers to set on the first
/// switch to it.
pub fn fill<C: Card>(card: &C, gr: &Gr, image: &[u32], at: u64, list: u64, list_va: u64) {
    let mut n = 0;
    patches(card, gr, |register, value| {
        card.vwr(list + n * 8, register);
        card.vwr(list + n * 8 + 4, value);
        n += 1;
    });
    if gr.model.signed() {
        (0..).step_by(4).zip(image).for_each(|(i, &word)| card.vwr(at + i, word));
        for (i, v) in
            [(0xf4, 0), (0xf8, 0), (0x10, n as u32), (0x14, list_va as u32), (0x18, (list_va >> 32) as u32)].into_iter().chain(HEADER)
        {
            card.vwr(at + i, v);
        }
        return;
    }
    for (i, &word) in (0..).zip(image) {
        let word = match i {
            0 => n as u32,
            1 => (list_va >> 8) as u32,
            _ => word,
        };
        card.vwr(at + i * 4, word);
    }
}
