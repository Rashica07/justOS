//! Starts what GFX 8 needs before its graphics engine: the memory
//! controller's microcode, and the system management unit (SMU 7 on cards,
//! SMU 8 in processors), which then loads the microcode of the other engines.
//! The order of the steps follows Linux's `gmc_v8_0.c`, `smu7_smumgr.c`,
//! `polaris10_smumgr.c`, `tonga_smumgr.c` and `smu8_smumgr.c` (MIT).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::atom::{Atom, Card};
use crate::dmub::Ram;
use crate::{gc070, gc080 as g};
use crate::gfx::field;
use crate::gfx8::{poll, Island};
use crate::{fw_header, hi, lo, mec_jump_table, payload, u32_at};

const SMC_IND_INDEX: u32 = 0x1ac;
const SMC_IND_DATA: u32 = 0x1ad;
const SMC_IND_ACCESS_CNTL: u32 = 0x92;
/// The address moves on by itself after each word.
const AUTO_INCREMENT: u32 = 0x800;

// SMU 7, by their address in the SMU.
const SMC_RESET: u32 = 0x8000_0000;
const SMC_CLOCK: u32 = 0x8000_0004;
const SMC_PC: u32 = 0x8000_0370;
const SMU_FIRMWARE: u32 = 0xe000_30a4;
const SMU_MODE: u32 = 0x1_0000;
const SMU_SEL: u32 = 0x2_0000;
const SMU_STATUS: u32 = 0xe000_3088;
const SMU_INPUT_DATA: u32 = 0xe000_30b8;
const RCU_UC_EVENTS: u32 = 0xc000_0004;
const BOOT_SEQ_DONE: u32 = 0x80;
const INTERRUPTS_ENABLED: u32 = 0x1_0000;
const SMC_START: u32 = 0x2_0000;
const SMC_SIZE: usize = 0x2_0000;
/// In the firmware's header, where its soft registers are; and in those, the
/// microcodes loaded so far.
const SOFT_REGISTERS: u32 = SMC_START + 0x30;
const LOAD_STATUS: u32 = 0x6c;

// SMU 8.
const MP0_IND_INDEX: u32 = 0x180;
const MP0_IND_DATA: u32 = 0x181;
const SMU8_LOAD_STATUS: u32 = 0x1000_0000 + 0x1_ff80 + 0x18;

/// How a message goes to the SMU: its number, its argument, the answer.
struct Mailbox {
    message: u32,
    argument: u32,
    response: u32,
}

const SMU7: Mailbox = Mailbox { message: 0x94, argument: 0xa4, response: 0x95 };
const SMU8: Mailbox = Mailbox { message: 0x1c0, argument: 0x1e0, response: 0x1d0 };

const WAIT_MS: u64 = 1000;

impl Mailbox {
    fn send(&self, c: &mut impl Card, message: u32, argument: u32) -> Result<(), String> {
        if !poll(c, WAIT_MS, |c| c.read(self.response) != 0) {
            return Err(format!("the SMU is still busy before message {message:#x}"));
        }
        c.write(self.argument, argument);
        c.write(self.response, 0);
        c.write(self.message, message);
        if !poll(c, WAIT_MS, |c| c.read(self.response) != 0) {
            return Err(format!("the SMU does not answer message {message:#x}"));
        }
        match c.read(self.response) {
            1 => Ok(()),
            e => Err(format!("the SMU refuses message {message:#x} ({e:#x})")),
        }
    }
}

/// GCN 2 has the pair elsewhere.
fn smc_read_gcn2(c: &mut impl Card, at: u32) -> u32 {
    c.write(gc070::SMC_IND_INDEX_0, at);
    c.read(gc070::SMC_IND_DATA_0)
}

fn smc_read(c: &mut impl Card, at: u32) -> u32 {
    c.write(SMC_IND_INDEX, at);
    c.read(SMC_IND_DATA)
}

fn smc_write(c: &mut impl Card, at: u32, v: u32) {
    c.write(SMC_IND_INDEX, at);
    c.write(SMC_IND_DATA, v);
}

fn smc_field(c: &mut impl Card, at: u32, mask: u32, v: u32) {
    let old = smc_read(c, at);
    smc_write(c, at, field(old, mask, v));
}

pub(crate) fn words(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
    b.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

// ----------------------------------------------------------------------------
// Files

/// Boards that run faster than the first ones have files of their own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kicker {
    No,
    First,
    Second,
}

fn kicker(chip: Island, device: u32, rev: u32) -> Kicker {
    let (first, second) = match (chip, device) {
        (Island::Tonga, 0x6938 | 0x6939) => (rev == 0xf1, false),
        (Island::Polaris10, 0x67df) => (matches!(rev, 0xe3 | 0xe4 | 0xe5 | 0xe7 | 0xef), matches!(rev, 0xe1 | 0xf7)),
        (Island::Polaris10, 0x6fdf) => (matches!(rev, 0xe7 | 0xef | 0xff), false),
        (Island::Polaris11, 0x67ef) => (matches!(rev, 0xe0 | 0xe5), rev == 0xe2),
        (Island::Polaris11, 0x67ff) => (matches!(rev, 0xcf | 0xef | 0xff), false),
        (Island::Polaris12, 0x6987) => (matches!(rev, 0xc0 | 0xc1 | 0xc3 | 0xc7), false),
        (Island::Polaris12, 0x6981) => (matches!(rev, 0x00 | 0x01 | 0x10), false),
        _ => (false, false),
    };
    match (first, second) {
        (true, _) => Kicker::First,
        (_, true) => Kicker::Second,
        _ => Kicker::No,
    }
}

/// The memory controller's microcode, for the chips that need one.
pub fn memory_file(c: &mut impl Card, chip: Island, device: u32, rev: u32) -> Option<String> {
    let k = kicker(chip, device, rev);
    let kind = match chip {
        // Boards with one kind of memory chip, whatever the GPU.
        _ if chip.gcn1() && c.read(g::MC_SEQ_MISC0) >> 24 == 0x58 => return Some("si58_mc".to_string()),
        _ if chip.gcn1() => "",
        Island::Tonga | Island::Bonaire | Island::Hawaii => "",
        Island::Polaris10 if k == Kicker::Second => "_k",
        Island::Polaris11 | Island::Polaris12 if k != Kicker::No => "_k",
        Island::Polaris10 | Island::Polaris11 => "",
        Island::Polaris12 => {
            // Boards with a 32-bit bus are told by what the BIOS left here.
            c.write(g::MC_SEQ_IO_DEBUG_INDEX, 0x9f);
            if c.read(g::MC_SEQ_IO_DEBUG_DATA) == 0x05b4_dc40 {
                "_32"
            } else {
                ""
            }
        }
        _ => return None,
    };
    Some(format!("{}{kind}_mc", chip.fw_name()))
}

/// The SMU's own firmware. Processors have it in their BIOS, and GCN 1 and 2
/// start without.
pub fn smu_file(c: &mut impl Card, chip: Island, device: u32, rev: u32) -> Option<String> {
    if chip.inside() || chip.gcn1() || chip.gcn2() {
        return None;
    }
    let secure = smc_read(c, SMU_FIRMWARE) & SMU_SEL != 0;
    let kind = match (chip, kicker(chip, device, rev)) {
        // Boards made for tests take a file signed otherwise.
        (Island::Polaris10 | Island::Polaris11, _) if !secure => "smc_sk",
        (_, Kicker::No) => "smc",
        (_, Kicker::First) => "k_smc",
        (_, Kicker::Second) => "k2_smc",
    };
    Some(format!("{}_{kind}", chip.fw_name()))
}

/// The microcode of the engines, in files.
pub struct Files {
    pub rlc: Vec<u8>,
    pub ce: Vec<u8>,
    pub pfp: Vec<u8>,
    pub me: Vec<u8>,
    pub mec: Vec<u8>,
    pub sdma: Vec<u8>,
    /// Stoney has one SDMA engine.
    pub sdma1: Option<Vec<u8>>,
}

impl Files {
    /// `get` opens a file by its name without folder and ending.
    pub fn open(chip: Island, mut get: impl FnMut(&str) -> Option<Vec<u8>>) -> Result<Files, String> {
        let name = chip.fw_name();
        // Polaris has newer files under a second name.
        let new = match chip {
            Island::Polaris10 | Island::Polaris11 | Island::Polaris12 => "_2",
            _ => "",
        };
        let mut open = |part: &str| {
            let file = format!("{name}_{part}");
            get(&file).ok_or_else(|| format!("no {file}.bin"))
        };
        Ok(Files {
            rlc: open("rlc")?,
            ce: open(&format!("ce{new}"))?,
            pfp: open(&format!("pfp{new}"))?,
            me: open(&format!("me{new}"))?,
            // GCN 1 has neither.
            mec: if chip.gcn1() { Vec::new() } else { open(&format!("mec{new}"))? },
            sdma: if chip.gcn1() { Vec::new() } else { open("sdma")? },
            sdma1: match chip {
                Island::Stoney => None,
                _ if chip.gcn1() => None,
                _ => Some(open("sdma1")?),
            },
        })
    }
}

// ----------------------------------------------------------------------------
// The memory controller

/// Gives the memory controller its microcode, which trains the memory again.
pub fn load_memory(c: &mut impl Card, chip: Island, file: &[u8]) -> Result<(), String> {
    let bad = || "bad memory controller firmware".to_string();
    let code = payload(file).ok_or_else(bad)?;
    let (size, at) = (u32_at(file, 32).ok_or_else(bad)?, u32_at(file, 36).ok_or_else(bad)?);
    let io = file.get(at as usize..).and_then(|f| f.get(..size as usize)).ok_or_else(bad)?;
    let io: Vec<u32> = words(io).collect();
    let old = chip == Island::Tonga || chip.gcn1() || chip.gcn2();
    if old {
        if c.read(g::MC_SEQ_SUP_CNTL) & g::MC_SEQ_SUP_CNTL__RUN != 0 {
            return Ok(());
        }
        c.write(g::MC_SEQ_SUP_CNTL, 8);
        c.write(g::MC_SEQ_SUP_CNTL, 0x10);
    } else {
        let v = c.read(g::MC_SEQ_MISC0);
        c.write(g::MC_SEQ_MISC0, v & !0x40);
    }
    for pair in io.chunks_exact(2) {
        c.write(g::MC_SEQ_IO_DEBUG_INDEX, pair[0]);
        c.write(g::MC_SEQ_IO_DEBUG_DATA, pair[1]);
    }
    if !old {
        c.write(g::MC_SEQ_SUP_CNTL, 8);
        c.write(g::MC_SEQ_SUP_CNTL, 0x10);
    }
    for w in words(code) {
        c.write(g::MC_SEQ_SUP_PGM, w);
    }
    for v in [8, 4, 1] {
        c.write(g::MC_SEQ_SUP_CNTL, v);
    }
    let trained = if old {
        let both = g::MC_SEQ_TRAIN_WAKEUP_CNTL__TRAIN_DONE_D0 | g::MC_SEQ_TRAIN_WAKEUP_CNTL__TRAIN_DONE_D1;
        poll(c, 200, |c| c.read(g::MC_SEQ_TRAIN_WAKEUP_CNTL) & both == both)
    } else {
        poll(c, 200, |c| c.read(g::MC_SEQ_MISC0) & 0x80 != 0)
    };
    if trained {
        Ok(())
    } else {
        Err("the video memory does not finish its training".to_string())
    }
}

// ----------------------------------------------------------------------------
// SMU 7

pub fn running(c: &mut impl Card) -> bool {
    smc_read(c, SMC_CLOCK) & 1 == 0 && smc_read(c, SMC_PC) >= 0x2_0100
}

fn upload(c: &mut impl Card, code: &[u8]) {
    c.write(SMC_IND_INDEX, SMC_START);
    let v = c.read(SMC_IND_ACCESS_CNTL);
    c.write(SMC_IND_ACCESS_CNTL, v | AUTO_INCREMENT);
    for w in words(code) {
        c.write(SMC_IND_DATA, w);
    }
    c.write(SMC_IND_ACCESS_CNTL, v & !AUTO_INCREMENT);
}

/// Starts the SMU of a card with its firmware, unless it runs already.
pub fn start(c: &mut impl Card, chip: Island, file: &[u8]) -> Result<(), String> {
    if running(c) {
        return Ok(());
    }
    let code = payload(file).filter(|p| p.len() <= SMC_SIZE && p.len() % 4 == 0);
    let code = code.ok_or("bad SMU firmware")?;
    let flags = if chip == Island::Tonga { 0x3_f800 } else { 0x3_f000 };
    let ready = |c: &mut _| poll(c, WAIT_MS, |c| smc_read(c, flags) & 1 != 0);
    let late = || Err("the SMU's firmware does not start".to_string());

    if smc_read(c, SMU_FIRMWARE) & SMU_MODE == 0 {
        if !poll(c, WAIT_MS, |c| smc_read(c, RCU_UC_EVENTS) & BOOT_SEQ_DONE != 0) {
            return Err("the SMU's boot does not finish".to_string());
        }
        smc_write(c, flags, 0);
        smc_field(c, SMC_RESET, 1, 1);
        upload(c, code);
        // A jump to the firmware's start.
        smc_write(c, 0, 0xe000_8040);
        smc_field(c, SMC_CLOCK, 1, 0);
        smc_field(c, SMC_RESET, 1, 0);
        return if ready(c) { Ok(()) } else { late() };
    }

    // The boot ROM checks the firmware's signature first.
    let older = matches!(chip, Island::Tonga | Island::Fiji);
    smc_field(c, SMC_RESET, 1, 1);
    upload(c, code);
    smc_write(c, SMU_STATUS, 0);
    smc_field(c, SMC_CLOCK, 1, 0);
    smc_field(c, SMC_RESET, 1, 0);
    if older {
        smc_field(c, SMU_INPUT_DATA, 0x8000_0000, 1);
        smc_write(c, flags, 0);
    }
    if !poll(c, WAIT_MS, |c| smc_read(c, RCU_UC_EVENTS) & INTERRUPTS_ENABLED != 0) {
        return Err("the SMU's boot ROM does not start".to_string());
    }
    // What counts is the status, not the answer.
    let _ = SMU7.send(c, 0x100, SMC_START);
    if !poll(c, WAIT_MS, |c| smc_read(c, SMU_STATUS) & 1 != 0) {
        return Err("the SMU does not finish checking its firmware".to_string());
    }
    if smc_read(c, SMU_STATUS) & 2 == 0 {
        return Err("the SMU refuses its firmware".to_string());
    }
    if !older {
        smc_write(c, flags, 0);
        smc_field(c, SMC_RESET, 1, 1);
        smc_field(c, SMC_RESET, 1, 0);
    }
    if ready(c) {
        Ok(())
    } else {
        late()
    }
}

// ----------------------------------------------------------------------------
// The clock and the revision

/// What the timestamps count, in kHz (`vi_get_xclk`, `cik_get_xclk`), from the reference
/// clock of the video BIOS.
pub fn clock_khz(c: &mut impl Card, chip: Island, bios: Option<&Atom>) -> u32 {
    // Its BIOS says 48 MHz, which is not so.
    if chip == Island::Stoney {
        return 100_000;
    }
    let told = bios.and_then(|b| b.u16(b.table(4)?.0 + 82)).map(|v| v as u32 * 10);
    let reference = told.filter(|v| (10_000..=200_000).contains(v)).unwrap_or(if chip.inside() { 48_000 } else { 27_000 });
    if chip.gcn1() {
        if c.read(SI_CLKPIN_CNTL_2) & 0x100 != 0 {
            10_000
        } else {
            reference / if c.read(SI_CLKPIN_CNTL) & 2 != 0 { 4 } else { 1 }
        }
    } else if chip.gcn2() {
        let (at, bit, by) = if chip.inside() { (GENERAL_PWRMGT, 0x8000, 2) } else { (CG_CLKPIN_CNTL, 2, 4) };
        reference / if smc_read_gcn2(c, at) & bit != 0 { by } else { 1 }
    } else if chip.inside() {
        reference
    } else if smc_read(c, CG_CLKPIN_CNTL_2) & 0x100 != 0 {
        10_000
    } else if smc_read(c, CG_CLKPIN_CNTL) & 2 != 0 {
        reference / 4
    } else {
        reference
    }
}
/// GCN 1's are registers like the others.
const SI_CLKPIN_CNTL: u32 = 0x198;
const SI_CLKPIN_CNTL_2: u32 = 0x199;
const GENERAL_PWRMGT: u32 = 0xc020_0000;
const CG_CLKPIN_CNTL: u32 = 0xc050_01a0;
const CG_CLKPIN_CNTL_2: u32 = 0xc050_01a4;

/// The revision of the chip (`vi_get_rev_id`).
pub fn revision(c: &mut impl Card, chip: Island) -> u32 {
    if chip.gcn1() || chip.gcn2() {
        c.read(gc070::CC_DRM_ID_STRAPS) >> 28
    } else if chip.inside() {
        smc_read(c, 0xc001_4044) >> 9 & 0xf
    } else {
        c.read(g::PCIE_EFUSE4) >> 28
    }
}

// ---------------------------------------------------------------------------
// The other engines

/// The video memory `load` takes, which stays taken.
pub const MEMORY: u64 = 4 << 20;
/// What the SMU keeps for itself.
const SMU_BUFFER: u64 = 200 * 4096;
const PAGE: u64 = 4096;

struct Image {
    at: u64,
    size: u32,
    version: u32,
}

struct Images {
    rlc: Image,
    ce: Image,
    pfp: Image,
    me: Image,
    mec: Image,
    jump: Image,
    sdma: Image,
    sdma1: Option<Image>,
}

fn place_images(m: &mut impl Ram, mut at: u64, f: &Files) -> Result<Images, String> {
    let mut put = |file: &[u8], bytes: Option<&[u8]>, less: usize| {
        let (Some(b), Some(h)) = (bytes, fw_header(file)) else {
            return Err("bad engine firmware".to_string());
        };
        if at + b.len() as u64 > MEMORY {
            return Err("engine firmware too big".to_string());
        }
        m.put(at, b);
        let image = Image { at, size: (b.len() - less.min(b.len())) as u32, version: h.ucode_version };
        at += (b.len() as u64).next_multiple_of(PAGE);
        Ok(image)
    };
    let jump = mec_jump_table(&f.mec);
    Ok(Images {
        rlc: put(&f.rlc, payload(&f.rlc), 0)?,
        ce: put(&f.ce, payload(&f.ce), 0)?,
        pfp: put(&f.pfp, payload(&f.pfp), 0)?,
        me: put(&f.me, payload(&f.me), 0)?,
        // Its jump table goes apart.
        mec: put(&f.mec, payload(&f.mec), jump.map_or(0, <[u8]>::len))?,
        jump: put(&f.mec, jump, 0)?,
        sdma: put(&f.sdma, payload(&f.sdma), 0)?,
        sdma1: match &f.sdma1 {
            Some(f) => Some(put(f, payload(f), 0)?),
            None => None,
        },
    })
}

/// Has the SMU load every engine. `m` is `MEMORY` bytes of video memory at
/// `mc` for the GPU.
pub fn load(c: &mut impl Card, m: &mut impl Ram, mc: u64, chip: Island, f: &Files) -> Result<(), String> {
    if chip.inside() {
        load8(c, m, mc, chip, f)
    } else {
        load7(c, m, mc, f)
    }
}

/// One `SMU_Entry` of the list: number, image, whether it goes apart.
fn entry(out: &mut Vec<u8>, mc: u64, id: u16, i: &Image) {
    let at = mc + i.at;
    out.extend(id.to_le_bytes());
    out.extend((i.version as u16).to_le_bytes());
    for v in [hi(at), lo(at), 0, 0, i.size] {
        out.extend(v.to_le_bytes());
    }
    // The RLC's and the MEC's stay in memory.
    out.extend(u16::from(id == 10 || id == 6).to_le_bytes());
    out.extend(0u16.to_le_bytes());
}

fn load7(c: &mut impl Card, m: &mut impl Ram, mc: u64, f: &Files) -> Result<(), String> {
    let i = place_images(m, SMU_BUFFER + PAGE, f)?;
    let sdma1 = i.sdma1.as_ref().ok_or("no firmware for the second SDMA engine")?;
    let list = [(10, &i.rlc), (3, &i.ce), (4, &i.pfp), (5, &i.me), (6, &i.mec), (7, &i.jump), (8, &i.jump), (1, &i.sdma), (2, sdma1)];
    let mut toc = Vec::new();
    toc.extend(1u32.to_le_bytes());
    toc.extend((list.len() as u32).to_le_bytes());
    for (id, image) in list {
        entry(&mut toc, mc, id, image);
    }
    m.zero(0, SMU_BUFFER + PAGE);
    m.put(SMU_BUFFER, &toc);
    m.flush();

    let soft = smc_read(c, SOFT_REGISTERS);
    if soft == 0 || soft == !0 {
        return Err("the SMU's firmware has no registers".to_string());
    }
    smc_write(c, soft + LOAD_STATUS, 0);
    SMU7.send(c, 0x252, hi(mc))?;
    SMU7.send(c, 0x253, lo(mc))?;
    SMU7.send(c, 0x250, hi(mc + SMU_BUFFER))?;
    SMU7.send(c, 0x251, lo(mc + SMU_BUFFER))?;
    // All but the jump tables, which come with the MEC.
    let all = 0x47e;
    SMU7.send(c, 0x254, all)?;
    if poll(c, WAIT_MS, |c| smc_read(c, soft + LOAD_STATUS) & all == all) {
        return Ok(());
    }
    let done = smc_read(c, soft + LOAD_STATUS);
    Err(format!("the SMU has loaded only {done:#x} of the engines"))
}

// SMU 8 takes jobs: chains of tasks in a table.
const TASK_LOAD: u8 = 1;
const TASK_SAVE: u8 = 2;
const TASK_INITIALIZE: u8 = 5;
const LAST: u16 = 0xffff;

/// The table under construction.
struct Jobs {
    /// The first task of the jobs the SMU starts by itself.
    list: [u8; 32],
    tasks: Vec<u8>,
}

impl Jobs {
    /// Adds a chain, and says where it starts.
    fn chain(&mut self, tasks: &[(u8, u8, u64, u32)]) -> u32 {
        let first = self.tasks.len() / 16;
        for (n, &(kind, arg, at, size)) in tasks.iter().enumerate() {
            let next = if n + 1 == tasks.len() { LAST } else { (first + n + 1) as u16 };
            self.tasks.extend([kind, arg]);
            self.tasks.extend(next.to_le_bytes());
            for v in [hi(at), lo(at), size] {
                self.tasks.extend(v.to_le_bytes());
            }
        }
        first as u32
    }
}

fn load8(c: &mut impl Card, m: &mut impl Ram, mc: u64, chip: Island, f: &Files) -> Result<(), String> {
    let i = place_images(m, 8 * PAGE, f)?;
    // Where the SMU keeps the RLC's state while graphics sleeps.
    let (scratch, aram) = (mc + PAGE, mc + PAGE + 0x1000);
    let (dram, power, clocks) = (aram + 0x2000, aram + 0x3000, aram + 0x3040);
    let load = |arg, image: &Image| (TASK_LOAD, arg, mc + image.at, image.size);
    let two = chip != Island::Stoney;
    let engines =
        [load(2, &i.ce), load(3, &i.pfp), load(4, &i.me), load(5, &i.jump), load(if two { 6 } else { 5 }, &i.jump), load(8, &i.rlc)];
    let mut j = Jobs { list: [0xff; 32], tasks: Vec::new() };
    let save_aram = j.chain(&[(TASK_SAVE, 10, aram, 0x2000)]);
    j.list[0] = j.chain(&[(TASK_SAVE, 9, scratch, 132), (TASK_SAVE, 11, dram, 0x1000)]) as u8;
    let mut wake = engines.to_vec();
    wake.extend([(TASK_LOAD, 9, scratch, 132), (TASK_LOAD, 10, aram, 0x2000), (TASK_LOAD, 11, dram, 0x1000)]);
    j.list[1] = j.chain(&wake) as u8;
    let profiling = j.chain(&[(TASK_INITIALIZE, 0, power, 48)]);
    let mut boot = Vec::from([load(0, &i.sdma)]);
    if let (true, Some(s)) = (two, &i.sdma1) {
        boot.push(load(1, s));
    }
    boot.extend(engines.iter().enumerate().filter(|(n, _)| two || *n != 4).map(|(_, t)| *t));
    let boot = j.chain(&boot);
    j.chain(&[(TASK_INITIALIZE, 1, clocks, 744)]);

    m.zero(0, 8 * PAGE);
    m.put(0, &j.list);
    m.put(32, &j.tasks);
    m.flush();

    c.write(MP0_IND_INDEX, SMU8_LOAD_STATUS);
    c.write(MP0_IND_DATA, 0);
    SMU8.send(c, 0x33, hi(mc))?;
    SMU8.send(c, 0x34, lo(mc))?;
    SMU8.send(c, 0x252, 0)?;
    for job in [save_aram, profiling, boot] {
        SMU8.send(c, 0x254, job)?;
    }
    let all = if two { 0x17f } else { 0x13d };
    c.write(MP0_IND_INDEX, SMU8_LOAD_STATUS);
    if !poll(c, WAIT_MS, |c| c.read(MP0_IND_DATA) & all == all) {
        let done = c.read(MP0_IND_DATA);
        return Err(format!("the SMU has loaded only {done:#x} of the engines"));
    }

    // The MEC reads its microcode from memory by itself.
    let v = c.read(g::CP_MEC_CNTL);
    c.write(g::CP_MEC_CNTL, v | g::CP_MEC_CNTL__MEC_ME1_HALT | g::CP_MEC_CNTL__MEC_ME2_HALT);
    let v = c.read(g::CP_CPC_IC_BASE_CNTL);
    let v = field(v, g::CP_CPC_IC_BASE_CNTL__VMID, 0);
    let v = field(v, g::CP_CPC_IC_BASE_CNTL__ATC, 0);
    let v = field(v, g::CP_CPC_IC_BASE_CNTL__CACHE_POLICY, 0);
    c.write(g::CP_CPC_IC_BASE_CNTL, field(v, g::CP_CPC_IC_BASE_CNTL__MTYPE, 1));
    c.write(g::CP_CPC_IC_BASE_LO, lo(mc + i.mec.at) & !0xfff);
    c.write(g::CP_CPC_IC_BASE_HI, hi(mc + i.mec.at) & 0xffff);
    Ok(())
}

#[cfg(test)]
#[path = "smu7_test.rs"]
mod tests;
