use std::vec::Vec;

use super::*;
use crate::gc080 as g;
use crate::gfx::{get, Pm4};
use crate::gfx8::tests::Fake;
use crate::gfx8::{self, Ring};
use crate::Chip;

const ALL: [Island; 6] = [Island::Bonaire, Island::Hawaii, Island::Kaveri, Island::Spooky, Island::Kabini, Island::Mullins];

/// Registers of GFX 8 that GCN 2 does not have, or has as something else.
const NOT_HERE: [u32; 5] = [g::CP_RB_DOORBELL_CONTROL, g::SDMA0_GFX_DOORBELL, g::VM_L2_CNTL4, g::RLC_CNTL, g::SDMA0_GFX_RB_WPTR_POLL_CNTL];

fn file(code: &[u32], version: u32) -> Vec<u8> {
    let size = code.len() as u32 * 4;
    let head = [32 + size, 32, 1, 1, version, size, 32, 0];
    head.iter().chain(code).flat_map(|w| w.to_le_bytes()).collect()
}

/// What was written to a register, in order.
fn all(c: &Fake, reg: u32) -> Vec<u32> {
    c.writes.iter().filter(|w| w.0 == reg).map(|w| w.1).collect()
}

#[test]
fn chips() {
    let of = |id| gfx8::island(id).unwrap();
    assert_eq!(
        [0x67b0, 0x665f, 0x130f, 0x1316, 0x9839, 0x9851].map(of),
        [Island::Hawaii, Island::Bonaire, Island::Kaveri, Island::Spooky, Island::Kabini, Island::Mullins]
    );
    for id in [0x664a, 0x1308, 0x1314, 0x131a, 0x67a3, 0x67bf, 0x9840] {
        assert!(gfx8::island(id).is_none(), "{id:#x}");
    }
    assert_eq!(ALL.map(|i| i.external_revision(0)), [0x14, 0x28, 1, 0x41, 0x81, 0xa1]);
    assert_eq!([1, 2].map(|r| Island::Kabini.external_revision(r)), [0x82, 0x85]);
    assert_eq!(ALL.map(|i| Chip::Island(i).family()), [120, 120, 125, 125, 125, 125]);
    assert_eq!(ALL.map(|i| i.version()), [(7, 2), (7, 3), (7, 1), (7, 1), (7, 2), (7, 2)]);
    assert_eq!(ALL.map(|i| i.inside()), [false, false, true, true, true, true]);
    let shape = |i: Island| i.info(None).map(|i| (i.se, i.sa_per_se, i.cu_per_sa, i.rb_per_se, i.gl2c, i.gs_threads)).unwrap();
    assert_eq!(shape(Island::Bonaire), (2, 1, 7, 2, 4, 32));
    assert_eq!(shape(Island::Hawaii), (4, 1, 11, 4, 16, 32));
    assert_eq!(shape(Island::Kaveri), (1, 1, 8, 2, 4, 16));
    assert_eq!(shape(Island::Mullins), (1, 1, 2, 1, 2, 16));
}

#[test]
fn clock_and_revision() {
    /// The SMU's registers through this chip's pair, 0x80 and 0x81.
    struct Smc(u32, u32);
    impl Card for Smc {
        fn read(&mut self, reg: u32) -> u32 {
            match (reg, self.0) {
                (0x1559, _) => 0x2000_0001,
                (0x81, 0xc020_0000) => self.1 & 0x8000,
                (0x81, 0xc050_01a0) => self.1 & 2,
                _ => panic!("{reg:#x} {:#x}", self.0),
            }
        }
        fn write(&mut self, reg: u32, v: u32) {
            assert_eq!(reg, 0x80);
            self.0 = v;
        }
        fn delay_us(&mut self, _: u32) {}
        fn now_ms(&mut self) -> u64 {
            0
        }
    }
    let khz = |chip, bits| crate::smu7::clock_khz(&mut Smc(0, bits), chip, None);
    assert_eq!([0, 2, 0x8000].map(|b| khz(Island::Hawaii, b)), [27_000, 6750, 27_000]);
    assert_eq!([0, 2, 0x8000].map(|b| khz(Island::Kabini, b)), [48_000, 48_000, 24_000]);
    assert_eq!(crate::smu7::revision(&mut Smc(0, 0), Island::Kabini), 2);
}

#[test]
fn microcodes() {
    for chip in [Island::Bonaire, Island::Hawaii] {
        let mut c = Fake::default();
        c.regs.insert((x::RLC_LB_CNTL, 0), 0);
        load_rlc(&mut c, chip, &file(&[5, 6], 77)).unwrap();
        assert_eq!(all(&c, x::RLC_GPM_UCODE_ADDR), [0, 77]);
        assert_eq!(all(&c, x::RLC_GPM_UCODE_DATA), [5, 6]);
        assert!(c.when(x::RLC_GPM_UCODE_DATA, 6) < c.when(x::RLC_GPM_UCODE_ADDR, 77));
        assert_eq!(all(&c, x::RLC_LB_PARAMS), [0x0060_0408]);
        assert_eq!(all(&c, x::RLC_LB_CNTL), [0x8000_0004, 0x8000_0004 & !x::RLC_LB_CNTL__LOAD_BALANCE_ENABLE]);
        assert_eq!(all(&c, x::RLC_DRIVER_CPDMA_STATUS).len(), usize::from(chip == Island::Bonaire));
    }
    let mut c = Fake::default();
    load_ring(&mut c, &file(&[1], 11), &file(&[2], 12), &file(&[3], 13)).unwrap();
    load_sdma(&mut c, &file(&[4], 14)).unwrap();
    for (at, data, n) in [
        (x::CP_PFP_UCODE_ADDR, x::CP_PFP_UCODE_DATA, 1),
        (x::CP_CE_UCODE_ADDR, x::CP_CE_UCODE_DATA, 2),
        (x::CP_ME_RAM_WADDR, x::CP_ME_RAM_DATA, 3),
        (x::SDMA0_UCODE_ADDR, x::SDMA0_UCODE_DATA, 4),
    ] {
        assert_eq!((all(&c, at), all(&c, data)), ([0, 10 + n].to_vec(), [n].to_vec()));
    }
    let e = load_sdma(&mut c, &file(&[4], 14)[..34]).unwrap_err();
    assert!(e.contains("sdma"), "{e}");
}

#[test]
fn engine_constants() {
    for chip in ALL {
        let mut c = Fake::default();
        for reg in [x::SPI_CONFIG_CNTL, x::DB_DEBUG2, x::DB_DEBUG3, x::CB_HW_CONTROL] {
            c.regs.insert((reg, 0), u32::MAX);
        }
        // Rows of 4 KiB (2) in the cards' memory.
        c.regs.insert((g::MC_ARB_RAMCFG, 0), field(0, g::MC_ARB_RAMCFG__NOOFCOLS, 2));
        let s = gfx8::constants(&mut c, chip, &chip.info(None).unwrap());
        let base = if chip == Island::Hawaii { 0x1201_1003 } else { 0x1201_0001 };
        let size = g::GB_ADDR_CONFIG__ROW_SIZE;
        assert_eq!(s.addr_config & !size, base & !size);
        let row = get(s.addr_config, g::GB_ADDR_CONFIG__ROW_SIZE);
        assert_eq!(c.reg(x::DMIF_ADDR_CALC), s.addr_config);
        // The depth buffers of split tiles follow the row, the rest does not.
        let by_row: Vec<u32> = (0..32).filter(|i| s.tiles[*i as usize] >> 11 & 7 >= 4).collect();
        let expected: &[u32] = if chip == Island::Hawaii { &[4, 5, 6, 7] } else { &[4, 6, 7, 12, 17, 23, 30] };
        assert_eq!(by_row, expected, "{chip:?}");
        for i in by_row {
            assert_eq!(s.tiles[i as usize] >> 11 & 7, 4 + row, "{chip:?} {i}");
        }
        assert_eq!(c.reg(x::SPI_CONFIG_CNTL), u32::MAX);
        assert_eq!(c.reg(x::DB_DEBUG2), 0x0ff0_0400);
        assert_eq!(c.reg(x::DB_DEBUG3), !0x1c);
        assert_eq!(c.reg(x::CB_HW_CONTROL), !0);
        assert_eq!(c.reg(x::CP_MEQ_THRESHOLDS), 0x6030);
        assert_eq!(c.reg(x::SX_DEBUG_1), 0x20);
        assert_eq!(c.reg(x::TA_CNTL_AUX), 0x1_0000);
        assert_eq!(c.reg(x::PA_CL_ENHANCE), 7);
        assert_eq!(all(&c, x::SQ_CONFIG), [1, 0]);
        assert_eq!(c.reg(x::VGT_CACHE_INVALIDATION), 0xc2);
        assert_eq!(c.reg(x::VGT_GS_VERTEX_REUSE), 16);
        for vmid in [0, 1, 15] {
            let v = c.regs[&(g::SH_MEM_CONFIG, vmid)];
            assert_eq!(
                [x::SH_MEM_CONFIG__DEFAULT_MTYPE, x::SH_MEM_CONFIG__APE1_MTYPE, x::SH_MEM_CONFIG__ALIGNMENT_MODE].map(|m| get(v, m)),
                [1, 3, 3]
            );
        }
        for list in chip.golden_early() {
            assert!(!list.is_empty());
            gfx8::golden(&mut c, list);
        }
        assert!(chip.golden_engine().iter().all(|l| l.is_empty()));
    }
}

#[test]
fn starts() {
    for chip in ALL {
        let mut c = Fake::default();
        c.regs.insert((0x619, 0), 0xff);
        // What the BIOS leaves in the copier's control does not stay.
        c.regs.insert((g::SDMA0_GFX_RB_CNTL, 0), 0x8000_0000);
        c.regs.insert((x::RLC_CGCG_CGLS_CTRL, 0), 0xff);
        let m = gfx8::Memory { vram: (0xf4_0000_0000, 0xf4_8000_0000), scratch: 0xf4_0010_5000 };
        gfx8::memory(&mut c, chip, &m);
        gfx8::page_tables(&mut c, chip, &m);
        assert_eq!(get(c.reg(g::VM_CONTEXT1_CNTL), g::VM_CONTEXT1_CNTL__EXECUTE_PROTECTION_FAULT_ENABLE_DEFAULT), 0);
        let kaveri = matches!(chip, Island::Kaveri | Island::Spooky);
        assert_eq!(c.reg(0x619), if kaveri { 0xfe } else { 0xff });

        gfx8::stop_rlc(&mut c, chip, &chip.info(None).unwrap());
        assert_eq!(c.reg(x::RLC_CNTL), 0);
        assert_eq!(c.reg(x::RLC_CGCG_CGLS_CTRL), 0xfc);
        gfx8::start_rlc(&mut c, chip);
        assert_eq!(c.reg(x::RLC_CNTL), 1);

        let ring = |dwords| Ring { at: 0xf4_0011_0000, dwords, rptr: 0xf4_0012_4000, wptr: 0xf4_0012_4008 };
        gfx8::start_ring(&mut c, chip, &ring(0x4000));
        assert_eq!(c.reg(g::CP_RB0_CNTL), 9 << 8 | 13);
        assert_eq!(all(&c, x::CP_SEM_INCOMPLETE_TIMER_CNTL).len(), usize::from(chip != Island::Hawaii));
        assert_eq!(all(&c, x::SCRATCH_UMSK), [0]);
        gfx8::start_sdma(&mut c, chip, &ring(0x400), 0x1201_1073);
        assert!(all(&c, g::SDMA0_GFX_RB_CNTL).contains(&(10 << 1)));
        assert_eq!(c.reg(g::SDMA0_GFX_RB_CNTL) >> 31, 0);
        assert_eq!(c.reg(g::SDMA0_CNTL), g::SDMA0_CNTL__AUTO_CTXSW_ENABLE);
        for reg in NOT_HERE {
            assert!(all(&c, reg).is_empty(), "{chip:?} {reg:#x}");
        }
        c.regs.insert((x::RLC_GPU_CLOCK_COUNT_MSB, 0), 2);
        c.regs.insert((x::RLC_GPU_CLOCK_COUNT_LSB, 0), 7);
        assert_eq!(gfx8::clock(&mut c, chip), 0x2_0000_0007);
    }
}

#[test]
fn packets() {
    let mut p = Pm4::new();
    p.fence8(Island::Hawaii, 0xf4_0012_4040, 7);
    assert_eq!(p.0[..4], [0xc004_4700, 0x3_0514, 0x12_4040, 0x2000_00f4]);
    let mut p = Pm4::new();
    p.mem_sync8(Island::Hawaii);
    assert_eq!(p.0[..2], [0xc003_4300, 0x28c0_0000]);
    let mut p = Pm4::new();
    p.clear_state8(Island::Hawaii);
    assert!(p.0.windows(4).any(|w| w == [0xc002_6900, 0x316, 0xe, 0x10]));
    assert!(p.0.windows(2).any(|w| w == [0x3a00_161a, 0x2e]));
}

/// Every file goes in whole.
#[test]
fn real_files() {
    let Ok(dir) = std::env::var("AMDGPU_FIRMWARE") else { return };
    let open = |name: &str| std::fs::read(std::format!("{dir}/{name}.bin")).ok();
    for chip in ALL {
        let f = crate::smu7::Files::open(chip, open).unwrap();
        let mut c = Fake::default();
        load_rlc(&mut c, chip, &f.rlc).unwrap();
        load_ring(&mut c, &f.pfp, &f.ce, &f.me).unwrap();
        load_sdma(&mut c, &f.sdma).unwrap();
        for reg in [x::RLC_GPM_UCODE_DATA, x::CP_PFP_UCODE_DATA, x::CP_CE_UCODE_DATA, x::CP_ME_RAM_DATA, x::SDMA0_UCODE_DATA] {
            assert!(all(&c, reg).len() >= 1000, "{chip:?} {reg:#x}");
        }
        assert_eq!(crate::smu7::memory_file(&mut c, chip, 0, 0).is_some(), !chip.inside());
        assert!(crate::smu7::smu_file(&mut c, chip, 0, 0).is_none());
    }
}
