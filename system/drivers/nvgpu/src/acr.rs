//! NVIDIA's signed microcode for the graphics engine of the second Maxwell:
//! the context-switching processors only take programs that another signed
//! program checked, out of a part of video memory that this program closes
//! (nouveau's `nvkm/subdev/acr`, `nvkm/falcon/gm200.c` and `falcon/fw.c`).

use crate::mem::{Card, Pool, PAGE};
use crate::regs::{Chip, Regs};
use crate::vmm::{self, Space};
use alloc::format;
use alloc::vec::Vec;

/// The closed part of memory starts and ends at multiples of this.
const REGION: u64 = 0x4_0000;
/// Where the checking program sees itself.
const SEEN_AT: u64 = 0x10_0000;

/// The program of one context-switching processor.
pub struct Part {
    pub loader: Vec<u8>,
    pub code: Vec<u8>,
    pub data: Vec<u8>,
    pub signature: Vec<u8>,
}

/// What NVIDIA publishes for a chip.
pub struct Files {
    pub check_loader: Vec<u8>,
    pub check: Vec<u8>,
    pub open: Vec<u8>,
    pub hub: Part,
    pub cluster: Part,
    /// Registers and first state, in place of nouveau's tables.
    pub mmio: Vec<u8>,
    pub context: Vec<u8>,
    pub bundles: Vec<u8>,
    pub methods: Vec<u8>,
}

/// The directory of a chip's file: the chips share many of them (the links
/// of linux-firmware's WHENCE).
fn directory(chip: Chip, file: &str) -> Option<&'static str> {
    let own = file.ends_with("cs_data.bin") || file.ends_with("cs_sig.bin");
    Some(match chip.0 {
        0x120 => "gm200",
        0x124 if own => "gm204",
        0x126 if own || file.starts_with("acr/ucode") => "gm206",
        0x124 | 0x126 => "gm200",
        _ => return None,
    })
}

impl Files {
    /// Reads the files of a chip with `read`.
    pub fn new(chip: Chip, read: impl Fn(&str) -> Option<Vec<u8>>) -> Option<Files> {
        let get = |file: &str| read(&format!("nvidia/{}/{file}", directory(chip, file)?));
        let part = |name: &str| {
            Some(Part {
                loader: get(&format!("gr/{name}_bl.bin"))?,
                code: get(&format!("gr/{name}_inst.bin"))?,
                data: get(&format!("gr/{name}_data.bin"))?,
                signature: get(&format!("gr/{name}_sig.bin"))?,
            })
        };
        Some(Files {
            check_loader: get("acr/bl.bin")?,
            check: get("acr/ucode_load.bin")?,
            open: get("acr/ucode_unload.bin")?,
            hub: part("fecs")?,
            cluster: part("gpccs")?,
            mmio: get("gr/sw_nonctx.bin")?,
            context: get("gr/sw_ctx.bin")?,
            bundles: get("gr/sw_bundle_init.bin")?,
            methods: get("gr/sw_method_init.bin")?,
        })
    }
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn slice(b: &[u8], at: u32, n: u32) -> Option<&[u8]> {
    b.get(at as usize..(at as usize).checked_add(n as usize)?)
}

/// The words of `b`, the last one filled up with zeros.
fn words(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
    b.chunks(4).map(|c| c.iter().rev().fold(0, |v, &x| v << 8 | x as u32))
}

/// The records of a table: address and value, with a third word between
/// them in the table of the context.
pub fn records(b: &[u8], size: usize) -> impl Iterator<Item = (u32, u32)> + '_ {
    b.chunks_exact(size).filter_map(move |r| Some((word(r, 0)?, word(r, size - 4)?)))
}

/// A loader's file: its tag and its code.
fn loader(file: &[u8]) -> Option<(u32, &[u8])> {
    let (header, data) = (word(file, 12)? as usize, word(file, 16)?);
    let (tag, at, n) = (word(file, header)?, word(file, header + 8)?, word(file, header + 12)?);
    Some((tag, slice(file, data.checked_add(at)?, n)?))
}

/// A signed program for a processor's secure mode, ready to load.
struct Signed {
    image: Vec<u8>,
    /// Offset and size of the plain and of the secure code.
    plain: (u32, u32),
    secure: (u32, u32),
    /// Offset and size of the data in the image.
    data: (u32, u32),
}

impl Signed {
    /// Takes a file apart and puts the signature in: the one for boards of
    /// developers when `debug`.
    fn new(file: &[u8], debug: bool) -> Option<Signed> {
        let (header, data, size) = (word(file, 12)? as usize, word(file, 16)?, word(file, 20)?);
        let mut image = slice(file, data, size)?.to_vec();
        let h = |i: usize| word(file, header + i * 4);
        let (mut place, mut which) = (h(4)?, h(5)?);
        match word(file, 0)? {
            0x10de => (place, which) = (word(file, place as usize)?, word(file, which as usize)?),
            0x3b1d_14f0 => {}
            _ => return None,
        }
        let n = h(3)?;
        let signature = slice(file, h(if debug { 0 } else { 2 })?.checked_add(which)?, n)?;
        image.get_mut(place as usize..(place as usize).checked_add(n as usize)?)?.copy_from_slice(signature);
        let load = h(6)? as usize;
        let l = |i: usize| word(file, load + i * 4);
        let apps = l(4)? as usize;
        Some(Signed {
            image,
            plain: (l(0)?, l(1)?),
            secure: (l(5)?.next_multiple_of(0x100), l(5usize.checked_add(apps)?)?),
            data: (l(2)?, l(3)?),
        })
    }

    fn set(&mut self, at: usize, value: u32) -> Option<()> {
        let at = self.data.0 as usize + at;
        self.image.get_mut(at..at + 4)?.copy_from_slice(&value.to_le_bytes());
        Some(())
    }

    /// Tells the checking program which memory to close.
    fn region(&mut self, start: u64, end: u64) -> Option<()> {
        self.set(0x200, 1)?;
        self.set(0x20c, 2)?;
        for (i, v) in [(start >> 8) as u32, (end >> 8) as u32, 1, 0xf, 0xc, 2].into_iter().enumerate() {
            self.set(0x210 + i * 4, v)?;
        }
        Some(())
    }
}

/// What a processor's loader reads to know what to load.
fn load_list(dma: u32, code: u64, plain: (u32, u32), secure: (u32, u32), data: u64, size: u32) -> [u32; 19] {
    let mut out = [0; 19];
    out[8] = dma;
    out[9..11].copy_from_slice(&[code as u32, (code >> 32) as u32]);
    out[11..15].copy_from_slice(&[plain.0, plain.1, secure.0, secure.1]);
    // The entry point is 0.
    out[16..].copy_from_slice(&[data as u32, (data >> 32) as u32, size]);
    out
}

const HUB_ID: u32 = 2;
const CLUSTER_ID: u32 = 3;
const PMU_ID: u32 = 0;

/// The memory that the checking program closes and loads the two
/// processors from, as it will lie at `start`.
fn region(hub: &Part, cluster: &Part, start: u64) -> Option<Vec<u8>> {
    const HEADER: usize = 20;
    const MOST: usize = 11;
    fn put(out: &mut Vec<u8>, at: usize, bytes: impl Iterator<Item = u8>) {
        for (i, b) in bytes.enumerate() {
            if out.len() <= at + i {
                out.resize(at + i + 1, 0);
            }
            out[at + i] = b;
        }
    }
    let bytes = |w: &[u32]| w.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
    let mut out = alloc::vec![0; MOST * HEADER];
    // The cluster's processor is loaded with the driver's rights.
    for (i, (id, part, flags)) in [(HUB_ID, hub, 0), (CLUSTER_ID, cluster, 8)].into_iter().enumerate() {
        if part.signature.len() != 76 {
            return None;
        }
        let (tag, boot) = loader(&part.loader)?;
        let boot_size = boot.len().next_multiple_of(256);
        let (code, data) = (part.code.len().next_multiple_of(256), part.data.len().next_multiple_of(256));
        let info = out.len().next_multiple_of(256);
        let image = (info + part.signature.len() + 48).next_multiple_of(4096);
        let list = image + boot_size + code + data;
        put(&mut out, i * HEADER, bytes(&[id, info as u32, PMU_ID, 0, 1]).into_iter());
        put(&mut out, info, part.signature.iter().copied());
        let tail =
            [image, boot_size + code, data, boot_size, (tag as usize) << 8, list, 256, boot_size, code, boot_size + code, data, flags];
        put(&mut out, info + part.signature.len(), bytes(&tail.map(|v| v as u32)).into_iter());
        put(&mut out, image, boot.iter().copied());
        put(&mut out, image + boot_size, part.code.iter().copied());
        put(&mut out, image + boot_size + code, part.data.iter().copied());
        let at = start + (image + boot_size) as u64;
        put(&mut out, list, bytes(&load_list(0, at, (0, code as u32), (0, 0), at + code as u64, data as u32)).into_iter());
        out.resize(list + 256, 0);
    }
    put(&mut out, 2 * HEADER, u32::MAX.to_le_bytes().into_iter());
    out.resize(out.len().next_multiple_of(REGION as usize), 0);
    Some(out)
}

/// The processor for power management, which runs the checking program.
const PMU: u32 = 0x10_a000;
const PMU_ENABLE: u32 = 0x2000;

fn disable<R: Regs>(r: &R) {
    r.mask(PMU + 0x48, 3, 0);
    r.wr(PMU + 0x14, u32::MAX);
    r.mask(0x200, PMU_ENABLE, 0);
    r.rd(0x200);
}

fn enable<R: Regs>(r: &R) -> bool {
    r.mask(0x200, PMU_ENABLE, PMU_ENABLE);
    r.rd(0x200);
    r.rd(PMU + 0x40);
    let clean = r.wait(PMU + 0x10c, 6, 0, 10);
    r.wr(PMU + 0x84, r.rd(0));
    clean
}

/// Waits until the processor's memory access is in the state `want`.
fn bound<R: Regs>(r: &R, want: u32) -> bool {
    let start = r.now_ms();
    loop {
        r.wr(PMU + 0x200, 0x30e);
        if r.rd(PMU + 0x20c) >> 12 & 7 == want {
            return true;
        }
        if r.now_ms().saturating_sub(start) > 10 {
            return false;
        }
        r.delay_us(1);
    }
}

/// The signed programs and the memory they work on.
pub struct Acr {
    region: u64,
    bytes: u64,
    /// The checking program and the one that opens the memory again, each
    /// with its place in the address space.
    check: (Signed, u64),
    open: (Signed, u64),
    boot: Vec<u8>,
    boot_at: u32,
    inst: u64,
    closed: bool,
}

impl Acr {
    /// Prepares the memory; nothing runs yet.
    pub fn new<C: Card>(card: &C, pool: &mut Pool, files: &Files) -> Result<Acr, &'static str> {
        const BAD: &str = "NVIDIA's microcode is not as expected";
        const FULL: &str = "no memory for NVIDIA's microcode";
        if !enable(card) {
            return Err("the power management processor does not start");
        }
        let debug = card.rd(PMU + 0xc08) & 0x10_0000 != 0;
        let mut check = Signed::new(&files.check, debug).ok_or(BAD)?;
        let open = Signed::new(&files.open, debug).ok_or(BAD)?;
        let (tag, boot) = loader(&files.check_loader).ok_or(BAD)?;

        let bytes = region(&files.hub, &files.cluster, 0).ok_or(BAD)?.len() as u64;
        let at = pool.ranges.alloc(bytes / PAGE, REGION / PAGE, pool.visible / PAGE, true).ok_or(FULL)? * PAGE;
        let image = region(&files.hub, &files.cluster, at).ok_or(BAD)?;
        (at..).step_by(4).zip(words(&image)).for_each(|(at, v)| card.vwr(at, v));
        check.region(at, at + bytes).ok_or(BAD)?;

        let mut space = Space::new(card, pool).ok_or(FULL)?;
        let mut va = SEEN_AT;
        let mut show = |image: &[u8]| {
            let n = (image.len() as u64).next_multiple_of(PAGE);
            let place = pool.take(card, n)?;
            (place..).step_by(4).zip(words(image)).for_each(|(at, v)| card.vwr(at, v));
            space.map(card, pool, va, place, n, false).then_some(())?;
            va += n;
            Some(va - n)
        };
        let check_at = show(&check.image).ok_or(FULL)?;
        let open_at = show(&open.image).ok_or(FULL)?;
        let inst = pool.take(card, PAGE).ok_or(FULL)?;
        vmm::join(card, inst, space.dir, vmm::END);
        if !space.commit(card) {
            return Err("the card does not take new page tables");
        }
        Ok(Acr {
            region: at,
            bytes,
            check: (check, check_at),
            open: (open, open_at),
            boot: boot.to_vec(),
            boot_at: tag << 8,
            inst,
            closed: false,
        })
    }

    fn run<R: Regs>(&self, r: &R, (program, at): &(Signed, u64)) -> Result<(), &'static str> {
        disable(r);
        if !enable(r) {
            return Err("the power management processor does not start");
        }
        r.mask(PMU + 0x48, 1, 1);
        for (i, v) in [4, 0, 4, 5, 6].into_iter().enumerate() {
            r.wr(PMU + 0xe00 + i as u32 * 4, v);
        }
        r.mask(PMU + 0x90, 0x1_0000, 0x1_0000);
        r.wr(PMU + 0x480, 1 << 30 | (self.inst >> 12) as u32);
        if !bound(r, 5) {
            return Err("the power management processor does not take its memory");
        }
        r.mask(PMU + 4, 8, 8);
        r.mask(PMU + 0x58, 2, 2);
        if !bound(r, 0) {
            return Err("the power management processor does not use its memory");
        }
        // The loader goes to the end of the memory for code.
        let end = (r.rd(PMU + 0x108) & 0x1ff) << 8;
        let start = end.checked_sub(self.boot.len() as u32).ok_or("no room for the loader")?;
        r.wr(PMU + 0x180, 1 << 24 | start);
        for (i, page) in self.boot.chunks(256).enumerate() {
            r.wr(PMU + 0x188, (self.boot_at >> 8) + i as u32);
            words(page).for_each(|v| r.wr(PMU + 0x184, v));
        }
        r.wr(PMU + 0x1c0, 1 << 24);
        load_list(1, *at, program.plain, program.secure, at + program.data.0 as u64, program.data.1)
            .into_iter()
            .for_each(|v| r.wr(PMU + 0x1c4, v));
        r.wr(PMU + 0x40, 0xcafe_beef);
        r.wr(PMU + 0x104, self.boot_at);
        r.wr(PMU + 0x100, 2);
        let done = r.wait(PMU + 0x100, 0x10, 0x10, 2000);
        let answer = r.rd(PMU + 0x40);
        r.mask(PMU + 4, u32::MAX, 0x10);
        disable(r);
        if done && answer == 0 {
            Ok(())
        } else {
            Err("NVIDIA's signed program fails")
        }
    }

    /// Checks and loads the programs of the two context-switching
    /// processors, which can then be started.
    pub fn load<C: Card>(&mut self, card: &C) -> Result<(), &'static str> {
        self.release(card);
        if !card.flush() {
            return Err("the card does not take its microcode");
        }
        self.run(card, &self.check)?;
        self.closed = true;
        let edge = |which| {
            card.wr(0x10_0cd4, which);
            ((card.rd(0x10_0cd4) & 0xffff_ff00) as u64) << 8
        };
        if (edge(2), edge(3) + 0x2_0000) == (self.region, self.region + self.bytes) {
            Ok(())
        } else {
            Err("the memory for microcode is not protected")
        }
    }

    /// Opens the memory again.
    pub fn release<R: Regs>(&mut self, r: &R) {
        if core::mem::take(&mut self.closed) {
            let _ = self.run(r, &self.open);
        }
    }
}
