use core::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::vec;

use super::*;

const MC: u64 = 0xf4_0080_0000;

type Bytes = Rc<RefCell<Vec<u8>>>;

struct Vram(Bytes);

impl Ram for Vram {
    fn put(&mut self, at: u64, bytes: &[u8]) {
        self.0.borrow_mut()[at as usize..][..bytes.len()].copy_from_slice(bytes);
    }
    fn zero(&mut self, at: u64, len: u64) {
        self.0.borrow_mut()[at as usize..][..len as usize].fill(0);
    }
    fn get32(&mut self, at: u64) -> u32 {
        u32_at(&self.0.borrow(), at as usize).unwrap()
    }
    fn flush(&mut self) {}
}

/// An SMU: what it checks is what its boot ROM and firmware need.
struct Smu {
    chip: Island,
    ram: Bytes,
    regs: HashMap<u32, u32>,
    /// By the address in the SMU.
    smc: HashMap<u32, u32>,
    index: u32,
    signed: bool,
    good: bool,
    uploaded: Vec<u32>,
    sent: Vec<(u32, u32)>,
    pgm: Vec<u32>,
    now: u64,
}

impl Smu {
    fn new(chip: Island, signed: bool) -> Smu {
        let mut smc = HashMap::new();
        smc.insert(SMC_RESET, 0);
        smc.insert(SMC_CLOCK, 1);
        smc.insert(SMC_PC, 0);
        smc.insert(SMU_FIRMWARE, if signed { SMU_MODE | SMU_SEL } else { 0 });
        smc.insert(RCU_UC_EVENTS, BOOT_SEQ_DONE);
        let regs = HashMap::from([(0x95, 1), (0x1d0, 1)]);
        Smu {
            chip,
            ram: Rc::new(RefCell::new(vec![0; MEMORY as usize])),
            regs,
            smc,
            index: 0,
            signed,
            good: true,
            uploaded: vec![],
            sent: vec![],
            pgm: vec![],
            now: 0,
        }
    }
    fn vram(&self) -> Vram {
        Vram(self.ram.clone())
    }
    fn flags(&self) -> u32 {
        if self.chip == Island::Tonga {
            0x3f800
        } else {
            0x3f000
        }
    }
    fn word(&self, at: u64) -> u32 {
        u32_at(&self.ram.borrow(), (at - MC) as usize).unwrap()
    }
    fn arg(&self, message: u32) -> u32 {
        self.sent.iter().rev().find(|s| s.0 == message).unwrap().1
    }
    fn clocked(&self) -> bool {
        self.smc[&SMC_CLOCK] & 1 == 0 && self.smc[&SMC_RESET] & 1 == 0
    }
    /// The firmware runs: its flag, its place, its registers.
    fn up(&mut self) {
        let flags = self.flags();
        self.smc.insert(flags, 1);
        self.smc.insert(SMC_PC, 0x2_0100);
        self.smc.insert(SOFT_REGISTERS, 0x3_0000);
    }
    fn smc_written(&mut self, at: u32, old: u32, v: u32) {
        let out_of_reset = at == SMC_RESET && old & 1 == 1 && v & 1 == 0;
        if !out_of_reset {
            return;
        }
        assert!(self.clocked() && !self.uploaded.is_empty());
        if !self.signed {
            assert_eq!(self.smc[&0], 0xe000_8040);
            self.up();
        } else if self.smc.get(&SMU_STATUS) == Some(&3) {
            self.up();
        } else {
            self.smc.insert(RCU_UC_EVENTS, BOOT_SEQ_DONE | INTERRUPTS_ENABLED);
        }
    }
    fn message(&mut self, m: u32, arg: u32) -> u32 {
        self.sent.push((m, arg));
        match m {
            0x100 => {
                assert_eq!(arg, 0x2_0000);
                assert!(self.clocked());
                self.smc.insert(SMU_STATUS, if self.good { 3 } else { 1 });
                if self.good && matches!(self.chip, Island::Tonga | Island::Fiji) {
                    assert_eq!(self.smc[&SMU_INPUT_DATA], 0x8000_0000);
                    self.up();
                }
            }
            0x250..=0x253 => {}
            0x254 => {
                self.smc.insert(0x3_006c, arg);
            }
            _ => panic!("message {m:#x}"),
        }
        1
    }
    /// SMU 8: follows a chain of tasks, and says which engines it loads.
    fn job(&mut self, first: u32) -> u32 {
        let toc = (self.arg(0x33) as u64) << 32 | self.arg(0x34) as u64;
        let (mut n, mut done) = (first, 0);
        loop {
            let t = toc + 32 + n as u64 * 16;
            let head = self.word(t);
            let (kind, arg, next) = (head as u8, (head >> 8) as u8, head >> 16);
            let at = (self.word(t + 4) as u64) << 32 | self.word(t + 8) as u64;
            assert!(at > MC && at + self.word(t + 12) as u64 <= MC + MEMORY);
            assert!(self.word(t + 12) > 0);
            if kind == TASK_LOAD {
                done |= 1 << arg;
            }
            if next == 0xffff {
                return done;
            }
            n = next;
        }
    }
    fn message8(&mut self, m: u32, arg: u32) -> u32 {
        self.sent.push((m, arg));
        if m == 0x254 {
            let done = self.job(arg);
            *self.smc.get_mut(&SMU8_LOAD_STATUS).unwrap() |= done;
        }
        1
    }
}

impl Card for Smu {
    fn read(&mut self, reg: u32) -> u32 {
        match reg {
            SMC_IND_DATA | MP0_IND_DATA => self.smc.get(&self.index).copied().unwrap_or(0),
            g::MC_SEQ_IO_DEBUG_DATA if self.regs[&g::MC_SEQ_IO_DEBUG_INDEX] != 0x9f => panic!(),
            _ => self.regs.get(&reg).copied().unwrap_or(0),
        }
    }
    fn write(&mut self, reg: u32, v: u32) {
        match reg {
            SMC_IND_INDEX | MP0_IND_INDEX => self.index = v,
            SMC_IND_DATA if self.regs.get(&SMC_IND_ACCESS_CNTL).is_some_and(|v| v & AUTO_INCREMENT != 0) => {
                assert_eq!(self.smc[&SMC_RESET] & 1, 1);
                assert_eq!(self.index, 0x2_0000 + self.uploaded.len() as u32 * 4);
                self.uploaded.push(v);
                self.index += 4;
            }
            SMC_IND_DATA | MP0_IND_DATA => {
                let old = self.smc.insert(self.index, v).unwrap_or(0);
                self.smc_written(self.index, old, v);
            }
            0x94 => {
                let r = self.message(v, self.regs[&0xa4]);
                self.regs.insert(0x95, r);
            }
            0x1c0 => {
                let r = self.message8(v, self.regs[&0x1e0]);
                self.regs.insert(0x1d0, r);
            }
            g::MC_SEQ_SUP_PGM => {
                assert_eq!(self.regs[&g::MC_SEQ_SUP_CNTL], 0x10);
                self.pgm.push(v);
            }
            g::MC_SEQ_SUP_CNTL if v == 1 => {
                self.regs.insert(reg, v);
                let done = g::MC_SEQ_TRAIN_WAKEUP_CNTL__TRAIN_DONE_D0 | g::MC_SEQ_TRAIN_WAKEUP_CNTL__TRAIN_DONE_D1;
                self.regs.insert(g::MC_SEQ_TRAIN_WAKEUP_CNTL, done);
                *self.regs.entry(g::MC_SEQ_MISC0).or_default() |= 0x80;
            }
            _ => {
                self.regs.insert(reg, v);
            }
        }
    }
    fn delay_us(&mut self, us: u32) {
        self.now += us as u64;
    }
    fn now_ms(&mut self) -> u64 {
        self.now / 1000
    }
}

/// A firmware file with this in it, and `at` and `len` as its jump table's or
/// io registers' place.
fn file(code: &[u32], version: u32, extra: [u32; 3]) -> Vec<u8> {
    let mut f = vec![0u32; 64];
    f[0] = (256 + code.len() * 4) as u32;
    f[4] = version;
    f[5] = code.len() as u32 * 4;
    f[6] = 256;
    f[8..11].copy_from_slice(&extra);
    f.extend(code);
    f.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn files(chip: Island) -> Files {
    let mut asked = vec![];
    let f = Files::open(chip, |name| {
        asked.push(name.to_string());
        let n = asked.len() as u32;
        let code: Vec<u32> = (0..1500).map(|i| n << 16 | i).collect();
        // The jump table is the last 100 words.
        Some(file(&code, 0x5_0000 + n, [0, 1400, 100]))
    });
    let new = if matches!(chip, Island::Polaris10 | Island::Polaris11 | Island::Polaris12) { "_2" } else { "" };
    let name = chip.fw_name();
    assert_eq!(asked[1], format!("{name}_ce{new}"));
    assert_eq!(asked[4], format!("{name}_mec{new}"));
    assert_eq!(asked[5], format!("{name}_sdma"));
    f.unwrap()
}

#[test]
fn signed_cards_start_and_load() {
    for chip in [Island::Tonga, Island::Fiji, Island::Polaris10, Island::VegaM] {
        for signed in [true, false] {
            let mut c = Smu::new(chip, signed);
            let code: Vec<u32> = (0..3000).collect();
            let smc = file(&code, 1, [0x2_0000, 0, 0]);
            assert!(!running(&mut c));
            start(&mut c, chip, &smc).unwrap();
            assert_eq!(c.uploaded, code);
            assert!(running(&mut c));
            // A second start leaves it alone.
            start(&mut c, chip, &smc).unwrap();
            assert_eq!(c.uploaded.len(), 3000);

            let mut m = c.vram();
            load(&mut c, &mut m, MC, chip, &files(chip)).unwrap();
            assert_eq!((c.arg(0x252), c.arg(0x253)), (0xf4, 0x80_0000));
            assert_eq!(c.arg(0x254), 0x47e);
            let toc = (c.arg(0x250) as u64) << 32 | c.arg(0x251) as u64;
            assert_eq!((c.word(toc), c.word(toc + 4)), (1, 9));
            let mut seen = vec![];
            for n in 0..9 {
                let e = toc + 8 + n * 28;
                let id = c.word(e) & 0xffff;
                let at = (c.word(e + 4) as u64) << 32 | c.word(e + 8) as u64;
                let first = c.word(at);
                assert_eq!((at & 0xfff, c.word(e) >> 16), (0, first >> 16));
                assert_eq!((c.word(e + 12), c.word(e + 16)), (0, 0));
                seen.push((id, first, c.word(e + 20) / 4, c.word(e + 24)));
            }
            let whole = |id, n: u32| (id, n << 16, 1500, u32::from(id == 10));
            assert_eq!(
                seen,
                [
                    whole(10, 1),
                    whole(3, 2),
                    whole(4, 3),
                    whole(5, 4),
                    (6, 5 << 16, 1400, 1),
                    (7, 5 << 16 | 1400, 100, 0),
                    (8, 5 << 16 | 1400, 100, 0),
                    whole(1, 6),
                    whole(2, 7),
                ]
            );
        }
    }
}

#[test]
fn a_refused_firmware_is_said() {
    let mut c = Smu::new(Island::Polaris10, true);
    c.good = false;
    let e = start(&mut c, Island::Polaris10, &file(&[1, 2], 1, [0; 3])).unwrap_err();
    assert!(e.contains("refuses"), "{e}");
    let e = start(&mut c, Island::Polaris10, &file(&[0; 0x8001], 1, [0; 3])).unwrap_err();
    assert!(e.contains("bad"), "{e}");
}

#[test]
fn processors_load_by_jobs() {
    for chip in [Island::Carrizo, Island::Stoney] {
        let mut c = Smu::new(chip, true);
        let mut m = c.vram();
        load(&mut c, &mut m, MC, chip, &files(chip)).unwrap();
        let jobs: Vec<u32> = c.sent.iter().filter(|s| s.0 == 0x254).map(|s| s.1).collect();
        assert_eq!((c.arg(0x33), c.arg(0x34), jobs.len()), (0xf4, 0x80_0000, 3));
        // The state is saved and loaded by jobs it starts by itself.
        let list = c.word(MC);
        assert_eq!(list >> 16, 0xffff);
        assert_eq!(c.job(list & 0xff), 0);
        let engines = if chip == Island::Stoney { 0x13c } else { 0x17c };
        assert_eq!(c.job(list >> 8 & 0xff), engines | 0xe00);
        assert_eq!(c.job(jobs[2]), engines | if chip == Island::Stoney { 1 } else { 3 });
        let mec = (c.regs[&g::CP_CPC_IC_BASE_HI] as u64) << 32 | c.regs[&g::CP_CPC_IC_BASE_LO] as u64;
        assert_eq!(c.word(mec), 5 << 16);
        assert_eq!(c.regs[&g::CP_CPC_IC_BASE_CNTL], field(0, g::CP_CPC_IC_BASE_CNTL__MTYPE, 1));
    }
}

#[test]
fn memory_takes_its_microcode() {
    for chip in [Island::Tonga, Island::Hawaii, Island::Polaris11] {
        let old = chip != Island::Polaris11;
        let mut c = Smu::new(chip, true);
        c.regs.insert(g::MC_SEQ_MISC0, 0x5000_0040);
        let mut f = file(&[7, 8, 9], 1, [16, 128, 0]);
        for (n, v) in [0x9fu32, 0x11, 0x9f, 0x22].iter().enumerate() {
            f[128 + n * 4..][..4].copy_from_slice(&v.to_le_bytes());
        }
        load_memory(&mut c, chip, &f).unwrap();
        assert_eq!(c.pgm, [7, 8, 9]);
        assert_eq!(c.regs[&g::MC_SEQ_IO_DEBUG_DATA], 0x22);
        assert_eq!(c.regs[&g::MC_SEQ_SUP_CNTL], 1);
        assert_eq!(c.regs[&g::MC_SEQ_MISC0] & 0x40, if old { 0x40 } else { 0 });
        // The older ones' stays when it runs.
        load_memory(&mut c, chip, &f).unwrap();
        assert_eq!(c.pgm.len(), if old { 3 } else { 6 });
    }
    let mut c = Smu::new(Island::Tonga, true);
    assert!(load_memory(&mut c, Island::Tonga, &file(&[7], 1, [16, 4096, 0])).is_err());
}

#[test]
fn boards_have_their_files() {
    let mut c = Smu::new(Island::Polaris10, true);
    c.regs.insert(g::MC_SEQ_IO_DEBUG_INDEX, 0x9f);
    let mut both = |chip, device, rev| {
        (memory_file(&mut c, chip, device, rev).unwrap_or_default(), smu_file(&mut c, chip, device, rev).unwrap_or_default())
    };
    let names = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(both(Island::Tonga, 0x6938, 0xf1), names("tonga_mc", "tonga_k_smc"));
    assert_eq!(both(Island::Tonga, 0x6939, 0), names("tonga_mc", "tonga_smc"));
    assert_eq!(both(Island::Fiji, 0x7300, 0xcb), names("", "fiji_smc"));
    assert_eq!(both(Island::Polaris10, 0x67df, 0xe7), names("polaris10_mc", "polaris10_k_smc"));
    assert_eq!(both(Island::Polaris10, 0x67df, 0xe1), names("polaris10_k_mc", "polaris10_k2_smc"));
    assert_eq!(both(Island::Polaris10, 0x67df, 0xc7), names("polaris10_mc", "polaris10_smc"));
    assert_eq!(both(Island::Polaris11, 0x67ff, 0xcf), names("polaris11_k_mc", "polaris11_k_smc"));
    assert_eq!(both(Island::Polaris11, 0x67ef, 0xe2), names("polaris11_k_mc", "polaris11_k2_smc"));
    assert_eq!(both(Island::Polaris12, 0x6987, 0xc3), names("polaris12_k_mc", "polaris12_k_smc"));
    assert_eq!(both(Island::Polaris12, 0x699f, 0xc7), names("polaris12_mc", "polaris12_smc"));
    assert_eq!(both(Island::Carrizo, 0x9874, 0xc4), names("", ""));

    c.regs.insert(g::MC_SEQ_IO_DEBUG_DATA, 0x05b4_dc40);
    assert_eq!(memory_file(&mut c, Island::Polaris12, 0x699f, 0xc7).unwrap(), "polaris12_32_mc");
    let mut c = Smu::new(Island::Polaris10, false);
    assert_eq!(smu_file(&mut c, Island::Polaris11, 0x67ff, 0xcf).unwrap(), "polaris11_smc_sk");
    assert_eq!(smu_file(&mut c, Island::Polaris12, 0x699f, 0xc7).unwrap(), "polaris12_smc");
}

/// Every file of linux-firmware for these chips, when `AMDGPU_FIRMWARE` says
/// where they are.
#[test]
fn real_files() {
    let Ok(dir) = std::env::var("AMDGPU_FIRMWARE") else { return };
    let open = |name: &str| std::fs::read(format!("{dir}/{name}.bin")).ok();
    let mut used = 0;
    for id in 0..=u16::MAX {
        let Some(chip) = crate::gfx8::island(id) else { continue };
        let mut c = Smu::new(chip, true);
        for rev in 0..=u8::MAX as u32 {
            for bus in [0, 0x05b4_dc40] {
                c.regs.insert(g::MC_SEQ_IO_DEBUG_DATA, bus);
                let names = [memory_file(&mut c, chip, id as u32, rev), smu_file(&mut c, chip, id as u32, rev)];
                for name in names.into_iter().flatten() {
                    assert!(std::path::Path::new(&format!("{dir}/{name}.bin")).exists(), "{name}");
                    used += 1;
                }
            }
        }
    }
    assert!(used > 1000);
    use Island::*;
    for chip in [Tonga, Fiji, Polaris10, Polaris11, Polaris12, VegaM, Carrizo, Stoney] {
        let mut c = Smu::new(chip, true);
        let name = chip.fw_name();
        for kind in ["smc", "k_smc", "k2_smc", "smc_sk"] {
            let Some(f) = open(&format!("{name}_{kind}")) else { continue };
            c = Smu::new(chip, true);
            start(&mut c, chip, &f).unwrap_or_else(|e| panic!("{name} {kind}: {e}"));
            assert!(c.uploaded.len() > 0x4000);
        }
        for kind in ["mc", "k_mc", "32_mc"] {
            let Some(f) = open(&format!("{name}_{kind}")) else { continue };
            let mut c = Smu::new(chip, true);
            load_memory(&mut c, chip, &f).unwrap();
            assert!(c.pgm.len() > 1000);
        }
        let mut m = c.vram();
        load(&mut c, &mut m, MC, chip, &Files::open(chip, open).unwrap()).unwrap();
    }
}
