//! NVIDIA's signed microcode for the graphics engine of the second Maxwell
//! and of Pascal: the context-switching processors only take programs that another signed
//! program checked, out of a part of video memory that this program closes
//! (nouveau's `nvkm/subdev/acr`, `nvkm/falcon/gm200.c` and `falcon/fw.c`).
//!
//! On GM200 to GP100 the processor for power management runs that program,
//! which loads the two others at once. From GP102 a processor of its own
//! (SEC2) runs it, takes a third checked program and loads the two others
//! when asked: see `sec2`.

use crate::fifo;
use crate::mem::{Card, Pool, PAGE};
use crate::regs::{Chip, Regs};
use crate::sec2::Sec2;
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

/// The program of the processor that loads the others from GP102.
pub struct Second {
    pub image: Vec<u8>,
    pub desc: Vec<u8>,
    pub signature: Vec<u8>,
    /// Opens the memory that the video BIOS keeps for protected films.
    pub scrubber: Vec<u8>,
}

/// What NVIDIA publishes for a chip.
pub struct Files {
    pub check_loader: Vec<u8>,
    pub check: Vec<u8>,
    pub open_loader: Vec<u8>,
    pub open: Vec<u8>,
    pub second: Option<Second>,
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
    let code = file.ends_with("cs_inst.bin");
    let first = matches!(file, "gr/sw_bundle_init.bin" | "gr/sw_method_init.bin");
    let graphics = file.starts_with("gr/");
    Some(match chip.0 {
        0x120 => "gm200",
        0x124 if own => "gm204",
        0x126 if own || file.starts_with("acr/ucode") => "gm206",
        0x124 | 0x126 => "gm200",
        0x130 | 0x132 | 0x134 | 0x136 if file.ends_with("cs_bl.bin") => "gm200",
        0x130 => "gp100",
        0x134 if own || code => "gp104",
        0x136 if own => "gp106",
        0x137 if graphics && !first => "gp107",
        0x138 if graphics => "gp108",
        0x132 | 0x134 | 0x136..=0x138 => "gp102",
        _ => return None,
    })
}

/// Whether a processor of its own checks and loads the programs.
fn split(chip: Chip) -> bool {
    chip.0 > 0x130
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
        let second = if split(chip) {
            Some(Second {
                image: get("sec2/image-1.bin")?,
                desc: get("sec2/desc-1.bin")?,
                signature: get("sec2/sig-1.bin")?,
                scrubber: get("nvdec/scrubber.bin")?,
            })
        } else {
            None
        };
        Some(Files {
            check_loader: get("acr/bl.bin")?,
            check: get("acr/ucode_load.bin")?,
            open_loader: get(if second.is_some() { "acr/unload_bl.bin" } else { "acr/bl.bin" })?,
            open: get("acr/ucode_unload.bin")?,
            second,
            hub: part("fecs")?,
            cluster: part("gpccs")?,
            mmio: get("gr/sw_nonctx.bin")?,
            context: get("gr/sw_ctx.bin")?,
            bundles: get("gr/sw_bundle_init.bin")?,
            methods: get("gr/sw_method_init.bin")?,
        })
    }
}

pub fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn slice(b: &[u8], at: u32, n: u32) -> Option<&[u8]> {
    b.get(at as usize..(at as usize).checked_add(n as usize)?)
}

/// The words of `b`, the last one filled up with zeros.
pub fn words(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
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

    /// Tells the checking program which memory to close and, from GP102,
    /// where to copy its contents from.
    fn region(&mut self, start: u64, end: u64, from: Option<u64>) -> Option<()> {
        let at = if from.is_some() { 0x210 } else { 0x200 };
        self.set(at, 1)?;
        self.set(at + 0xc, 2)?;
        let from = from.map(|v| (v >> 8) as u32);
        for (i, v) in [(start >> 8) as u32, (end >> 8) as u32, 1, 0xf, 0xc, 2].into_iter().chain(from).enumerate() {
            self.set(at + 0x10 + i * 4, v)?;
        }
        Some(())
    }
}

/// What a processor's loader reads to know what to load.
#[derive(Default)]
struct Load {
    dma: u32,
    code: u64,
    /// Offset and size of the plain and of the secure code.
    plain: (u32, u32),
    secure: (u32, u32),
    entry: u32,
    data: u64,
    size: u32,
    args: [u32; 2],
}

impl Load {
    fn words(&self) -> [u32; 21] {
        let mut out = [0; 21];
        out[8] = self.dma;
        out[9..11].copy_from_slice(&[self.code as u32, (self.code >> 32) as u32]);
        out[11..15].copy_from_slice(&[self.plain.0, self.plain.1, self.secure.0, self.secure.1]);
        out[15] = self.entry;
        out[16..19].copy_from_slice(&[self.data as u32, (self.data >> 32) as u32, self.size]);
        out[19..].copy_from_slice(&self.args);
        out
    }
}

pub const HUB_ID: u32 = 2;
pub const CLUSTER_ID: u32 = 3;
const PMU_ID: u32 = 0;
const SEC2_ID: u32 = 7;

/// A program as the closed memory holds it: its loader, its code and its
/// data one after the other.
struct Program<'a> {
    id: u32,
    signature: &'a [u8],
    image: Vec<u8>,
    /// Size of the loader and where it goes in the memory for code.
    loader: (u32, u32),
    /// Size of the loader with the code, and of the data.
    parts: (u32, u32),
    /// Offsets and sizes of the code and of the data it starts with.
    code: (u32, u32),
    data: (u32, u32),
    flags: u32,
    /// What its loader loads; the addresses are offsets in the image.
    load: Load,
}

impl<'a> Program<'a> {
    /// The program of a context-switching processor.
    fn context(id: u32, part: &'a Part, flags: u32) -> Option<Program<'a>> {
        let (tag, boot) = loader(&part.loader)?;
        let mut image = boot.to_vec();
        image.resize(image.len().next_multiple_of(256), 0);
        let boot = image.len() as u32;
        image.extend_from_slice(&part.code);
        image.resize(image.len().next_multiple_of(256), 0);
        let code = image.len() as u32 - boot;
        image.extend_from_slice(&part.data);
        image.resize(image.len().next_multiple_of(256), 0);
        let data = image.len() as u32 - boot - code;
        Some(Program {
            id,
            signature: &part.signature,
            image,
            loader: (boot, tag << 8),
            parts: (boot + code, data),
            code: (boot, code),
            data: (boot + code, data),
            flags,
            load: Load { code: boot as u64, plain: (0, code), data: (boot + code) as u64, size: data, ..Load::default() },
        })
    }

    /// The program of the processor that loads the others.
    fn second(files: &'a Second) -> Option<Program<'a>> {
        let d = |i: usize| word(&files.desc, i * 4).filter(|&v| v < 1 << 24);
        let round = |v: u32| v.next_multiple_of(256);
        let (boot, app, size) = (round(d(21)?), d(24)?, round(d(25)?));
        let (code, data) = ((d(29)?, d(30)?), (d(31)?, d(32)?));
        let first = round(data.0) + boot;
        if files.image.len() as u32 != boot + size || d(20)? != 0 {
            return None;
        }
        Some(Program {
            id: SEC2_ID,
            signature: &files.signature,
            image: files.image.clone(),
            loader: (boot, d(22)?),
            parts: (first, (boot + size).checked_sub(first)?),
            code: (app + code.0, code.1),
            data: (app + data.0, data.1),
            flags: 0,
            load: Load {
                dma: 6,
                code: app as u64,
                plain: code,
                entry: d(27)?,
                data: (app + data.0) as u64,
                size: data.1,
                args: [1, 0x100_0000],
                ..Load::default()
            },
        })
    }
}

/// The memory that the checking program closes and loads the processors
/// from, as it will lie at `start`.
fn region(files: &Files, start: u64) -> Option<Vec<u8>> {
    fn put(out: &mut Vec<u8>, at: usize, bytes: &[u8]) {
        if out.len() < at + bytes.len() {
            out.resize(at + bytes.len(), 0);
        }
        out[at..at + bytes.len()].copy_from_slice(bytes);
    }
    let bytes = |w: &[u32]| w.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
    // The cluster's processor is loaded with the driver's rights.
    let mut all = alloc::vec![Program::context(HUB_ID, &files.hub, 0)?, Program::context(CLUSTER_ID, &files.cluster, 8)?];
    // The headers of eleven programs come first.
    let (header, signature, first) = if files.second.is_some() { (24, 192, 0x300) } else { (20, 76, 0x100) };
    if let Some(second) = &files.second {
        all.push(Program::second(second)?);
    }
    let mut out = alloc::vec![0; first];
    put(&mut out, all.len() * header, &u32::MAX.to_le_bytes());
    for (i, p) in all.iter().enumerate() {
        if p.signature.len() != signature {
            return None;
        }
        let info = out.len().next_multiple_of(256);
        let image = (info + signature + 48).next_multiple_of(4096);
        let list = (image + p.image.len()).next_multiple_of(256);
        if files.second.is_some() {
            // Only the loading processor is loaded without being asked.
            let version = word(p.signature, 80)?;
            put(&mut out, i * header, &bytes(&[p.id, info as u32, SEC2_ID, (p.id != SEC2_ID) as u32, version, 1]));
        } else {
            put(&mut out, i * header, &bytes(&[p.id, info as u32, PMU_ID, 0, 1]));
        }
        put(&mut out, info, p.signature);
        let (code, data) = (p.code, p.data);
        let tail = [image as u32, p.parts.0, p.parts.1, p.loader.0, p.loader.1, list as u32, 256, code.0, code.1, data.0, data.1, p.flags];
        put(&mut out, info + signature, &bytes(&tail));
        put(&mut out, image, &p.image);
        let at = start + image as u64;
        let load = Load { code: at + p.load.code, data: at + p.load.data, ..p.load };
        put(&mut out, list, &bytes(&load.words()));
        out.resize(list + 256, 0);
    }
    out.resize(out.len().next_multiple_of(REGION as usize), 0);
    Some(out)
}

/// How a processor is told where its memory is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sight {
    /// Power management up to GP100, and later.
    Pmu,
    LaterPmu,
    Sec2,
}

/// A processor that runs signed programs.
#[derive(Clone, Copy)]
struct Falcon {
    base: u32,
    /// Its bit in the master enable register.
    enable: u32,
    /// It has a reset of its own.
    reset: bool,
    /// The register that tells boards of developers.
    debug: u32,
    sight: Sight,
}

const PMU: Falcon = Falcon { base: 0x10_a000, enable: 0x2000, reset: false, debug: 0xc08, sight: Sight::Pmu };
const LATER_PMU: Falcon = Falcon { enable: 0, reset: true, sight: Sight::LaterPmu, ..PMU };

impl Falcon {
    /// The processor of kind `kind` in the card's table of units.
    fn find<C: Card>(card: &C, kind: u32) -> Option<Falcon> {
        let unit = fifo::units(card).into_iter().find(|u| u.kind == kind && u.base != 0)?;
        Some(Falcon {
            base: unit.base,
            enable: 1 << unit.reset?,
            reset: kind == SEC2_KIND,
            debug: if kind == SEC2_KIND { 0x408 } else { 0xd00 },
            sight: Sight::Sec2,
        })
    }

    fn clean<R: Regs>(&self, r: &R) -> bool {
        r.rd(self.base + 0x40);
        r.wait(self.base + 0x10c, 6, 0, 10)
    }

    fn reset<R: Regs>(&self, r: &R) -> bool {
        if !self.reset {
            return true;
        }
        r.mask(self.base + 0x3c0, 1, 1);
        r.delay_us(10);
        r.mask(self.base + 0x3c0, 1, 0);
        self.clean(r)
    }

    fn disable<R: Regs>(&self, r: &R) {
        r.mask(self.base + 0x48, 3, 0);
        r.wr(self.base + 0x14, u32::MAX);
        if self.enable != 0 {
            r.mask(0x200, self.enable, 0);
            r.rd(0x200);
        }
        self.reset(r);
    }

    fn enable<R: Regs>(&self, r: &R) -> bool {
        let reset = self.reset(r);
        if self.enable != 0 {
            r.mask(0x200, self.enable, self.enable);
            r.rd(0x200);
        }
        let clean = self.clean(r);
        r.wr(self.base + 0x84, r.rd(0));
        reset && clean
    }

    /// Takes a signed program with the signature for this board.
    fn signed<R: Regs>(&self, r: &R, file: &[u8]) -> Result<Signed, &'static str> {
        if !self.enable(r) {
            return Err("a processor for signed programs does not start");
        }
        Signed::new(file, r.rd(self.base + self.debug) & 0x10_0000 != 0).ok_or(BAD)
    }

    /// Waits until the processor's memory access is in the state `want`.
    fn bound<R: Regs>(&self, r: &R, want: u32) -> bool {
        let start = r.now_ms();
        loop {
            let state = if self.sight == Sight::Pmu {
                r.wr(self.base + 0x200, 0x30e);
                r.rd(self.base + 0x20c)
            } else {
                r.rd(self.base + 0xdc)
            };
            // SEC2 tells with an interrupt as well.
            let told = self.sight != Sight::Sec2 || want == 0 || r.rd(self.base + 8) & 8 != 0;
            if told && state >> 12 & 7 == want {
                return true;
            }
            if r.now_ms().saturating_sub(start) > 10 {
                return false;
            }
            r.delay_us(1);
        }
    }

    /// Gives the processor the address space of `inst`.
    fn bind<R: Regs>(&self, r: &R, inst: u64) -> Result<(), &'static str> {
        let (b, inst) = (self.base, 1 << 30 | (inst >> 12) as u32);
        r.mask(b + 0x48, 1, 1);
        if self.sight == Sight::Sec2 {
            r.mask(b + 0x604, 7, 0);
            r.wr(b + 0x54, inst);
            r.mask(b + 0x90, 0x1_0000, 0x1_0000);
            r.mask(b + 0xa4, 8, 8);
        } else {
            for (i, v) in [4, 0, 4, 5, 6].into_iter().enumerate() {
                r.wr(b + 0xe00 + i as u32 * 4, v);
            }
            r.mask(b + 0x90, 0x1_0000, 0x1_0000);
            r.wr(b + 0x480, inst);
        }
        if !self.bound(r, 5) {
            return Err("a processor for signed programs does not take its memory");
        }
        r.mask(b + 4, 8, 8);
        r.mask(b + 0x58, 2, 2);
        if !self.bound(r, 0) {
            return Err("a processor for signed programs does not use its memory");
        }
        Ok(())
    }

    /// Writes code to the processor's own memory.
    fn code<R: Regs>(&self, r: &R, at: u32, tag: u32, code: &[u8], secure: bool) {
        r.wr(self.base + 0x180, (secure as u32) << 28 | 1 << 24 | at);
        for (i, page) in code.chunks(256).enumerate() {
            r.wr(self.base + 0x188, tag + i as u32);
            words(page).for_each(|v| r.wr(self.base + 0x184, v));
        }
    }

    fn data<R: Regs>(&self, r: &R, data: impl Iterator<Item = u32>) {
        r.wr(self.base + 0x1c0, 1 << 24);
        data.for_each(|v| r.wr(self.base + 0x1c4, v));
    }

    /// Runs what was loaded.
    fn boot<R: Regs>(&self, r: &R, entry: u32) -> bool {
        r.wr(self.base + 0x40, 0xcafe_beef);
        r.wr(self.base + 0x104, entry);
        r.wr(self.base + 0x100, 2);
        let done = r.wait(self.base + 0x100, 0x10, 0x10, 2000);
        done && r.rd(self.base + 0x40) == 0
    }
}

/// Kinds in the card's table of units.
const SEC2_KIND: u32 = 0xd;
const VIDEO_KIND: u32 = 0x10;

const BAD: &str = "NVIDIA's microcode is not as expected";
const FULL: &str = "no memory for NVIDIA's microcode";

/// Opens the memory that the video BIOS closed for protected films, which
/// the graphics engine would otherwise not reach.
fn scrub<C: Card>(card: &C, file: &[u8]) -> Result<(), &'static str> {
    let closed = || {
        card.wr(0x10_0cd0, 2);
        card.rd(0x10_0cd0) & 0x10 != 0
    };
    if !closed() {
        return Ok(());
    }
    let f = Falcon::find(card, VIDEO_KIND).ok_or("the card tells of no video decoder")?;
    let p = f.signed(card, file)?;
    let part = |(at, n): (u32, u32)| slice(&p.image, at, n).ok_or(BAD);
    let (plain, secure, data) = (part((0, p.plain.1))?, part(p.secure)?, part(p.data)?);
    f.disable(card);
    if !f.enable(card) {
        return Err("the video decoder does not start");
    }
    card.mask(f.base + 0x624, 0x80, 0x80);
    card.wr(f.base + 0x10c, 0);
    f.code(card, p.plain.0, p.plain.0 >> 8, plain, false);
    f.code(card, p.secure.0, p.secure.0 >> 8, secure, true);
    f.data(card, words(data));
    if f.boot(card, p.plain.0) && !closed() {
        Ok(())
    } else {
        Err("the memory for protected films stays closed")
    }
}

/// A signed program, where it runs and what loads it.
struct Task {
    falcon: Falcon,
    program: Signed,
    /// Its place in the address space.
    at: u64,
    boot: Vec<u8>,
    boot_at: u32,
}

impl Task {
    /// Runs the program; the processor stays as it left it.
    fn run<R: Regs>(&self, r: &R, inst: u64, long: bool) -> Result<(), &'static str> {
        let (f, p) = (&self.falcon, &self.program);
        f.disable(r);
        if !f.enable(r) {
            return Err("a processor for signed programs does not start");
        }
        f.bind(r, inst)?;
        // The loader goes to the end of the memory for code.
        let end = (r.rd(f.base + 0x108) & 0x1ff) << 8;
        let start = end.checked_sub(self.boot.len() as u32).ok_or("no room for the loader")?;
        f.code(r, start, self.boot_at >> 8, &self.boot, false);
        let load = Load {
            dma: 1,
            code: self.at,
            plain: p.plain,
            secure: p.secure,
            data: self.at + p.data.0 as u64,
            size: p.data.1,
            ..Load::default()
        };
        f.data(r, load.words().into_iter().take(if long { 21 } else { 19 }));
        let done = f.boot(r, self.boot_at);
        r.mask(f.base + 4, u32::MAX, 0x10);
        done.then_some(()).ok_or("NVIDIA's signed program fails")
    }
}

/// The signed programs and the memory they work on.
pub struct Acr {
    region: u64,
    bytes: u64,
    /// The checking program and the one that opens the memory again.
    check: Task,
    open: Task,
    inst: u64,
    closed: bool,
    /// The processor that loads the others: whether the chip has it, and
    /// its queues while it runs.
    split: bool,
    second: Option<Sec2>,
}

impl Acr {
    /// Prepares the memory; nothing of it runs yet.
    pub fn new<C: Card>(card: &C, pool: &mut Pool, files: &Files) -> Result<Acr, &'static str> {
        let (checks, opens) = match &files.second {
            Some(second) => {
                scrub(card, &second.scrubber)?;
                (Falcon::find(card, SEC2_KIND).ok_or("the card tells of no processor for signed programs")?, LATER_PMU)
            }
            None => (PMU, PMU),
        };
        let mut check = checks.signed(card, &files.check)?;
        let open = opens.signed(card, &files.open)?;

        // From GP102 the checking program copies the contents into the
        // closed memory out of a second one of the same size.
        let split = files.second.is_some();
        let bytes = region(files, 0).ok_or(BAD)?.len() as u64;
        let all = if split { bytes * 2 } else { bytes };
        let built = pool.ranges.alloc(all / PAGE, REGION / PAGE, pool.visible / PAGE, true).ok_or(FULL)? * PAGE;
        let at = built + all - bytes;
        let image = region(files, at).ok_or(BAD)?;
        (built..).step_by(4).zip(words(&image)).for_each(|(at, v)| card.vwr(at, v));
        check.region(at, at + bytes, split.then_some(built)).ok_or(BAD)?;

        let mut space = Space::new(card, pool).ok_or(FULL)?;
        let mut va = SEEN_AT;
        let mut task = |falcon, program: Signed, file: &[u8]| {
            let (tag, boot) = loader(file).ok_or(BAD)?;
            let n = (program.image.len() as u64).next_multiple_of(PAGE);
            let place = pool.take(card, n).ok_or(FULL)?;
            (place..).step_by(4).zip(words(&program.image)).for_each(|(at, v)| card.vwr(at, v));
            space.map(card, pool, va, place, n, false).then_some(()).ok_or(FULL)?;
            va += n;
            Ok::<_, &'static str>(Task { falcon, program, at: va - n, boot: boot.to_vec(), boot_at: tag << 8 })
        };
        let check = task(checks, check, &files.check_loader)?;
        let open = task(opens, open, &files.open_loader)?;
        let inst = pool.take(card, PAGE).ok_or(FULL)?;
        vmm::join(card, inst, space.dir, vmm::END);
        if !space.commit(card) {
            return Err("the card does not take new page tables");
        }
        Ok(Acr { region: at, bytes, check, open, inst, closed: false, split, second: None })
    }

    /// Checks and loads the programs of the two context-switching
    /// processors, which can then be started.
    pub fn load<C: Card>(&mut self, card: &C) -> Result<(), &'static str> {
        self.release(card);
        if !card.flush() {
            return Err("the card does not take its microcode");
        }
        let checked = self.check.run(card, self.inst, self.split);
        // SEC2 already holds its own program: a reset would lose it.
        if checked.is_err() || !self.split {
            self.check.falcon.disable(card);
        }
        checked?;
        self.closed = true;
        let edge = |which| {
            card.wr(0x10_0cd4, which);
            ((card.rd(0x10_0cd4) & 0xffff_ff00) as u64) << 8
        };
        if (edge(2), edge(3) + 0x2_0000) != (self.region, self.region + self.bytes) {
            return Err("the memory for microcode is not protected");
        }
        if self.split {
            let second = self.second.insert(Sec2::start(card, self.check.falcon.base)?);
            second.load(card, HUB_ID)?;
            second.load(card, CLUSTER_ID)?;
        }
        Ok(())
    }

    /// Opens the memory again.
    pub fn release<R: Regs>(&mut self, r: &R) {
        if let Some(mut second) = self.second.take() {
            second.stop(r);
        }
        if core::mem::take(&mut self.closed) {
            if self.split {
                self.check.falcon.disable(r);
            }
            let _ = self.open.run(r, self.inst, self.split);
            self.open.falcon.disable(r);
        }
    }
}
