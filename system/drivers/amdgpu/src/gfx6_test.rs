use std::vec::Vec;

use super::*;
use crate::gfx8::tests::Fake;
use crate::gfx8::{self, Memory};
use crate::Chip;

const ALL: [Island; 4] = [Island::Tahiti, Island::Pitcairn, Island::Verde, Island::Oland];

/// Registers of the later chips that GCN 1 does not have, or has as something
/// else.
const NOT_HERE: [u32; 12] = [
    g::RLC_CNTL,
    g::CP_MEC_CNTL,
    g::CP_RB0_BASE_HI,
    g::CP_RB_DOORBELL_CONTROL,
    g::PA_SC_RASTER_CONFIG_1,
    g::GB_MACROTILE_MODE0,
    g::SH_MEM_CONFIG,
    g::SH_MEM_BASES,
    g::SDMA0_GFX_RB_CNTL,
    g::SDMA0_GFX_RB_WPTR,
    g::VM_L2_CNTL4,
    g::HDP_MISC_CNTL,
];

fn absent(c: &Fake) {
    for (reg, _) in &c.writes {
        // The space of UCONFIG came with GCN 2.
        assert!(!NOT_HERE.contains(reg) && !(0xc000..0xe000).contains(reg), "{reg:#x}");
    }
}

fn file(code: &[u32]) -> Vec<u8> {
    let size = code.len() as u32 * 4;
    let head = [32 + size, 32, 1, 1, 9, size, 32, 0];
    head.iter().chain(code).flat_map(|w| w.to_le_bytes()).collect()
}

/// What was written to a register, in order.
fn all(c: &Fake, reg: u32) -> Vec<u32> {
    c.writes.iter().filter(|w| w.0 == reg).map(|w| w.1).collect()
}

#[test]
fn chips() {
    let of = |id| gfx8::island(id).unwrap();
    assert_eq!([0x6798, 0x6818, 0x683d, 0x6613].map(of), ALL);
    // Hainan, which has no monitors, and ids nobody has.
    for id in [0x6660, 0x6665, 0x666f, 0x6803, 0x6832, 0x6612] {
        assert!(gfx8::island(id).is_none(), "{id:#x}");
    }
    assert_eq!(ALL.map(|i| i.external_revision(1)), [5, 21, 41, 61]);
    assert_eq!([0, 2, 3].map(|r| Island::Tahiti.external_revision(r)), [1, 6, 6]);
    for i in ALL {
        assert_eq!((Chip::Island(i).family(), i.version()), (110, (6, 0)));
        assert!(i.gcn1() && !i.gcn2() && !i.inside());
    }
    let shape = |i: Island| i.info(None).map(|i| (i.se, i.sa_per_se, i.cu_per_sa, i.rb_per_se, i.gl2c, i.gs_threads)).unwrap();
    assert_eq!(shape(Island::Tahiti), (2, 2, 8, 4, 12, 32));
    assert_eq!(shape(Island::Pitcairn), (2, 2, 5, 4, 8, 32));
    assert_eq!(shape(Island::Verde), (1, 2, 5, 4, 4, 32));
    assert_eq!(shape(Island::Oland), (1, 1, 6, 2, 4, 16));
}

#[test]
fn clock_and_files() {
    let khz = |chain: u32, half: u32| {
        let mut c = Fake::default();
        c.regs.extend([((0x198, 0), chain), ((0x199, 0), half)]);
        crate::smu7::clock_khz(&mut c, Island::Tahiti, None)
    };
    assert_eq!([khz(0, 0), khz(2, 0), khz(2, 0x100)], [27_000, 6750, 10_000]);
    let mut c = Fake::default();
    assert_eq!(crate::smu7::memory_file(&mut c, Island::Verde, 0x683d, 0).as_deref(), Some("verde_mc"));
    c.regs.insert((g::MC_SEQ_MISC0, 0), 0x5800_0000);
    assert_eq!(crate::smu7::memory_file(&mut c, Island::Oland, 0x6613, 0).as_deref(), Some("si58_mc"));
    assert!(crate::smu7::smu_file(&mut c, Island::Oland, 0x6613, 0).is_none());
}

#[test]
fn microcodes() {
    let mut c = Fake::default();
    c.regs.insert((y::RLC_LB_CNTL, 0), 0x31);
    load_rlc(&mut c, &file(&[5, 6, 7])).unwrap();
    assert_eq!(all(&c, y::RLC_UCODE_ADDR), [0, 1, 2, 0]);
    assert_eq!(all(&c, y::RLC_UCODE_DATA), [5, 6, 7]);
    assert_eq!((c.reg(y::RLC_LB_CNTR_MAX), c.reg(y::RLC_LB_INIT_CU_MASK), c.reg(y::SPI_LB_CU_MASK)), (u32::MAX, u32::MAX, 0xff));
    assert_eq!(c.reg(y::RLC_LB_CNTL), 0);

    let mut c = Fake::default();
    load_ring(&mut c, &file(&[1, 2]), &file(&[3]), &file(&[4])).unwrap();
    let order = [
        (y::CP_PFP_UCODE_ADDR, 0),
        (y::CP_PFP_UCODE_DATA, 1),
        (y::CP_PFP_UCODE_DATA, 2),
        (y::CP_CE_UCODE_ADDR, 0),
        (y::CP_CE_UCODE_DATA, 3),
        (y::CP_ME_RAM_WADDR, 0),
        (y::CP_ME_RAM_DATA, 4),
        // And at the end all begin again.
        (y::CP_PFP_UCODE_ADDR, 0),
        (y::CP_CE_UCODE_ADDR, 0),
        (y::CP_ME_RAM_WADDR, 0),
        (y::CP_ME_RAM_RADDR, 0),
    ];
    assert_eq!(c.writes, order);
    assert!(load_ring(&mut c, &[], &file(&[3]), &file(&[4])).unwrap_err().contains("pfp"));
    assert!(load_rlc(&mut c, &[1, 2]).is_err());
}

#[test]
fn engine_constants() {
    let info = Island::Tahiti.info(None).unwrap();
    let mut c = Fake::default();
    c.regs.insert((g::MC_ARB_RAMCFG, 0), field(0, g::MC_ARB_RAMCFG__NOOFCOLS, 1));
    c.regs.insert((y::TCP_CHAN_STEER_LO, 0), 0x7654_3210);
    // HD 7950: a unit less in each array, a different one.
    for (n, at) in [0, 1, 0x100, 0x101].into_iter().enumerate() {
        c.regs.insert((g::CC_GC_SHADER_ARRAY_CONFIG, at), field(0, g::CC_GC_SHADER_ARRAY_CONFIG__INACTIVE_CUS, 1 << n));
        c.regs.insert((y::SPI_STATIC_THREAD_MGMT_3, at), 0xffff_ffff);
    }
    let s = gfx8::constants(&mut c, Island::Tahiti, &info);
    absent(&c);
    // Array 1 of an engine is at 0x100 in the fake.
    let mut units = [0; 16];
    (units[0], units[4], units[1], units[5]) = (0xfe, 0xfd, 0xfb, 0xf7);
    assert_eq!(s.units, units);
    let kept = |at| c.regs[&(y::SPI_STATIC_THREAD_MGMT_3, at)];
    assert_eq!([0, 1, 0x100, 0x101].map(kept), [!2, !1, !1, !1]);
    assert_eq!(s.backends, 0xff);
    assert_eq!(s.addr_config, 0x1201_1003 & !g::GB_ADDR_CONFIG__ROW_SIZE | field(0, g::GB_ADDR_CONFIG__ROW_SIZE, 1));
    for reg in [g::GB_ADDR_CONFIG, g::HDP_ADDR_CONFIG, y::DMIF_ADDR_CALC, y::DMIF_ADDR_CONFIG, 0x342e, 0x362e] {
        assert_eq!(c.reg(reg), s.addr_config, "{reg:#x}");
    }
    assert_eq!(all(&c, g::PA_SC_RASTER_CONFIG), [0x2a00_1260]);
    assert_eq!((s.raster[1][1], s.raster[2][1]), (0x2a00_1260, 0));
    // Nothing to go around.
    assert!(all(&c, y::TCP_CHAN_STEER_LO).is_empty());
    assert_eq!(c.reg(y::VGT_CACHE_INVALIDATION), 0xc2);
    assert_eq!(get(c.reg(g::PA_SC_FIFO_SIZE), g::PA_SC_FIFO_SIZE__SC_BACKEND_PRIM_FIFO_SIZE), 0x100);
    let mut other = Fake::default();
    constants(&mut other, Island::Pitcairn, &Island::Pitcairn.info(None).unwrap());
    assert_eq!(other.reg(g::PA_SC_FIFO_SIZE), c.reg(g::PA_SC_FIFO_SIZE));
    assert_eq!([0b1, 0b1100, 0b10100, 0b10_0100_0000, 0b100].map(first_tried), [Some(1), Some(8), None, Some(64), None]);
    assert_eq!(c.reg(y::PA_CL_ENHANCE), 7);
    // The tiles that depend on the row are split after it.
    for &(reg, v) in Island::Tahiti.tiling() {
        let row = y::BY_ROW.contains(&reg);
        assert_eq!(c.reg(reg), if row { field(v, TILE_SPLIT, 5) } else { v }, "{reg:#x}");
    }

    let two = Island::Oland.info(None).unwrap();
    let mut c = Fake::default();
    let s = constants(&mut c, Island::Oland, &two);
    absent(&c);
    assert_eq!((s.backends, s.units[0], s.units[1], s.units[4]), (3, 0x3f, 0, 0));
    assert_eq!((get(s.addr_config, y::GB_ADDR_CONFIG__NUM_SHADER_ENGINES), s.addr_config & 0xf), (0, 2));
    assert_eq!(get(c.reg(g::PA_SC_FIFO_SIZE), g::PA_SC_FIFO_SIZE__SC_BACKEND_PRIM_FIFO_SIZE), 0x40);
}

/// Backends missing from the second array of the first engine.
#[test]
fn missing_backends() {
    let info = Island::Pitcairn.info(None).unwrap();
    let mut c = Fake::default();
    c.regs.insert((g::GC_USER_RB_BACKEND_DISABLE, 0x100), field(0, g::CC_RB_BACKEND_DISABLE__BACKEND_DISABLE, 1));
    let s = constants(&mut c, Island::Pitcairn, &info);
    assert_eq!(s.backends, 0b1111_1011);
    let want = harvested(Island::Pitcairn.raster(), &info, 0b1111_1011);
    assert_eq!(all(&c, g::PA_SC_RASTER_CONFIG), [want[0][0], want[1][0]]);
    assert_ne!(want[0][0], y::TAHITI_RASTER);
    assert_eq!(want[1][0], y::TAHITI_RASTER);
}

#[test]
fn missing_caches() {
    let mut c = Fake::default();
    c.regs.extend([((y::TCP_CHAN_STEER_LO, 0), 0x7654_3210), ((y::TCP_CHAN_STEER_HI, 0), 0xba98)]);
    c.regs.insert((y::CGTS_TCC_DISABLE, 0), field(0, y::CGTS_TCC_DISABLE__TCC_DISABLE, 1 << 2));
    c.regs.insert((y::CGTS_USER_TCC_DISABLE, 0), field(0, y::CGTS_TCC_DISABLE__TCC_DISABLE, 1 << 9 | 1 << 13));
    caches(&mut c, 12);
    assert_eq!((c.reg(y::TCP_CHAN_STEER_HI), c.reg(y::TCP_CHAN_STEER_LO)), (0xba, 0x8765_4310));
    assert_eq!(get(c.reg(y::TCP_ADDR_CONFIG), y::TCP_ADDR_CONFIG__NUM_TCC_BANKS), 9);
}

#[test]
fn memory_and_tables() {
    let m = Memory { vram: (0xf4_0000_0000, 0xf4_c000_0000), scratch: 0xf4_0010_5000 };
    let mut c = Fake::default();
    gfx8::memory(&mut c, Island::Tahiti, &m);
    assert_eq!(c.reg(g::MC_VM_SYSTEM_APERTURE_LOW_ADDR), 0xf40_0000);
    assert!(all(&c, g::BIF_FB_EN).is_empty());
    gfx8::page_tables(&mut c, Island::Tahiti, &m);
    assert_eq!(get(c.reg(g::MC_VM_MX_L1_TLB_CNTL), y::MC_VM_MX_L1_TLB_CNTL__ECO_BITS), 0xa);
    assert_eq!(c.reg(g::VM_L2_CNTL) & g::VM_L2_CNTL__ENABLE_DEFAULT_PAGE_OUT_TO_SYSTEM_MEMORY, 0);
    assert_eq!(c.reg(g::VM_CONTEXT1_CNTL) & g::VM_CONTEXT1_CNTL__EXECUTE_PROTECTION_FAULT_ENABLE_DEFAULT, 0);
    gfx8::sparse(&mut c, Island::Tahiti);
    assert_eq!(c.reg(g::VM_PRT_CNTL), 0xf);
    absent(&c);
    c.regs.insert((g::VM_CONTEXT1_PROTECTION_FAULT_STATUS, 0), 1);
    assert_eq!(gfx8::fault(&mut c, Island::Tahiti).unwrap().2, *b"?   ");
}

#[test]
fn starts() {
    let ring = Ring { at: 0xf4_0020_0000, dwords: 4096, rptr: 0xf4_0030_0040, wptr: 0xf4_0030_0080 };
    let chip = Island::Pitcairn;
    let mut c = Fake::default();
    // The RLC says its engine is on and idle.
    c.regs.extend([((y::RLC_CNTL, 0), 1), ((y::RLC_STAT, 0), 6)]);
    gfx8::stop_rlc(&mut c, chip, &chip.info(None).unwrap());
    assert_eq!(c.reg(y::RLC_CNTL), 0);
    let resets: Vec<u32> = all(&c, g::GRBM_SOFT_RESET).iter().map(|v| get(*v, g::GRBM_SOFT_RESET__SOFT_RESET_RLC)).collect();
    assert_eq!(resets, [1, 0]);
    gfx8::halt(&mut c, chip);
    assert_eq!(c.reg(g::CP_ME_CNTL), 0x1500_0000);
    gfx8::start_rlc(&mut c, chip);
    assert_eq!(c.reg(y::RLC_CNTL), 1);

    gfx8::start_ring(&mut c, chip, &ring);
    let v = c.reg(g::CP_RB0_CNTL);
    // 2048 pairs of dwords; the pointer can only be written before it starts.
    assert_eq!((v & 0x3f, v >> 8 & 0x3f, v & g::CP_RB0_CNTL__RB_RPTR_WR_ENA), (11, 9, 0));
    assert_eq!(all(&c, g::CP_RB0_CNTL)[1] & g::CP_RB0_CNTL__RB_RPTR_WR_ENA, g::CP_RB0_CNTL__RB_RPTR_WR_ENA);
    assert_eq!((c.reg(g::CP_RB0_BASE), c.reg(g::CP_RB0_RPTR_ADDR), c.reg(g::CP_RB0_RPTR_ADDR_HI)), (0xf400_2000, 0x30_0040, 0xf4));
    assert!(c.when(g::CP_RB0_BASE, 0xf400_2000) < c.when(g::CP_ME_CNTL, 0));

    c.regs.insert((y::DMA_CNTL, 0), 0x1000_0403);
    gfx8::start_sdma(&mut c, chip, &ring, 0);
    assert_eq!(c.reg(y::DMA_RB_CNTL), 1 << 12 | 12 << 1 | 1);
    assert_eq!((c.reg(y::DMA_RB_BASE), c.reg(y::DMA_RB_RPTR_ADDR_LO), c.reg(y::DMA_RB_RPTR_ADDR_HI)), (0xf400_2000, 0x30_0040, 0xf4));
    assert_eq!((c.reg(y::DMA_IB_CNTL), c.reg(y::DMA_CNTL)), (0x8000_0001, 0x403));
    assert_eq!(c.writes.last(), Some(&(y::DMA_RB_CNTL, 0x1019)));
    gfx8::stop_sdma(&mut c, chip);
    assert_eq!(c.reg(y::DMA_RB_CNTL), 0x1018);

    c.regs.extend([((y::RLC_GPU_CLOCK_COUNT_LSB, 0), 3), ((y::RLC_GPU_CLOCK_COUNT_MSB, 0), 2)]);
    assert_eq!(gfx8::clock(&mut c, chip), 0x2_0000_0003);
    assert_eq!(c.reg(y::RLC_CAPTURE_GPU_CLOCK_COUNT), 1);
    absent(&c);
}

#[test]
fn packets() {
    let chip = Island::Tahiti;
    let made = |f: &dyn Fn(&mut Pm4)| {
        let mut p = Pm4::new();
        f(&mut p);
        p.0
    };
    // One event that ends the pipe, after the caches.
    let f = made(&|p| p.fence8(chip, 0xf4_0012_4040, 7));
    assert_eq!(f[..3], [0xc001_6800, y::CP_COHER_CNTL2 - 0x2000, 0]);
    assert_eq!(f[3..8], [0xc003_4300, 0x28c0_0000, u32::MAX, 0, 0xa]);
    assert_eq!(f[8..], [0xc004_4700, 0x514, 0x12_4040, 0x2000_00f4, 7, 0]);
    assert_eq!(made(&|p| p.mem_sync8(chip)), f[3..8]);
    // No packet that switches buffers, which would stop the ring here.
    let v = made(&|p| p.vm_flush8(chip, 9, 0xf4_1234_5000));
    let at = |x: u32| v.iter().position(|w| *w == x).unwrap();
    assert!(at(gfx8::root_register(9)) < at(0xf41_2345) && at(0xf41_2345) < at(1 << 9));
    assert_eq!(v[v.len() - 2..], [0xc000_4200, 0]);
    assert_eq!(made(&|p| p.hdp_flush8(chip))[2..], [g::HDP_MEM_COHERENCY_FLUSH_CNTL, 0, 1]);
    assert_eq!(made(&|p| p.context_control6(true)), [0xc001_2800, 0x8101_0003, 0]);
    assert_eq!(made(&|p| p.context_control6(false)), [0xc001_2800, 0x8000_0000, 0]);

    // What fills up the ring is a packet of type 2.
    let mut p = Pm4(std::vec![1; 3]);
    p.pad(Chip::Island(chip));
    assert!(p.0.len() % 64 == 0 && p.0[3..].iter().all(|v| *v == 0x8000_0000));

    let s = made(&|p| p.clear_state8(chip));
    assert_eq!(s[..11], [0xc005_4400, 1, 0, 7, 0x1_0000, 0, 0, 0xc002_1100, 3, 0xc000, 0xe000]);
    assert!(s.windows(3).any(|w| w == [0xc001_6900, 0xd4, 0x2a00_1260]));
    assert!(s.windows(4).any(|w| w == [0xc002_6900, 0x316, 0xe, 0x10]));

    // The copier's: how much is in dwords, the high address goes elsewhere.
    assert_eq!(gfx8::sdma_write(chip, 0xf4_0010_1000, 9), [0x2000_0001, 0x10_1000, 0xf4, 9, DMA_NOP]);
    assert_eq!(gfx8::sdma_zero(chip, 0xf4_0010_1000, 0x1000), [0xd000_0400, 0x10_1000, 0, 0xf4_0000, DMA_NOP]);
    assert!(gfx8::sdma_fill_max(chip) / 4 < 1 << 20 && gfx8::sdma_fill_max(chip) % 4096 == 0);
    assert_eq!((gfx8::sdma_nop(chip), gfx8::sdma_wptr(chip)), (DMA_NOP, y::DMA_RB_WPTR));
}

/// Every file goes in whole.
#[test]
fn real_files() {
    let Ok(dir) = std::env::var("AMDGPU_FIRMWARE") else { return };
    let open = |name: &str| std::fs::read(std::format!("{dir}/{name}.bin")).ok();
    for chip in ALL {
        let f = crate::smu7::Files::open(chip, open).unwrap();
        assert!(f.mec.is_empty() && f.sdma.is_empty());
        let mut c = Fake::default();
        load_rlc(&mut c, &f.rlc).unwrap();
        load_ring(&mut c, &f.pfp, &f.ce, &f.me).unwrap();
        for reg in [y::RLC_UCODE_DATA, y::CP_PFP_UCODE_DATA, y::CP_CE_UCODE_DATA, y::CP_ME_RAM_DATA] {
            assert!(all(&c, reg).len() >= 1000, "{chip:?} {reg:#x}");
        }
        for misc in [0, 0x5800_0000] {
            c.regs.insert((g::MC_SEQ_MISC0, 0), misc);
            let name = crate::smu7::memory_file(&mut c, chip, 0, 0).unwrap();
            let mut c = Fake::default();
            c.regs.insert((g::MC_SEQ_TRAIN_WAKEUP_CNTL, 0), u32::MAX);
            crate::smu7::load_memory(&mut c, chip, &open(&name).unwrap()).unwrap();
            assert!(all(&c, g::MC_SEQ_SUP_PGM).len() > 7000 && all(&c, g::MC_SEQ_IO_DEBUG_DATA).len() > 20, "{name}");
        }
    }
}
