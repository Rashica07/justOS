use std::collections::HashMap;
use std::vec;

use super::*;
use crate::Chip;

/// Registers that keep what is written; some are one for each engine, some
/// one for each context.
#[derive(Default)]
pub(crate) struct Fake {
    pub regs: HashMap<(u32, u32), u32>,
    pub writes: Vec<(u32, u32)>,
}

const PER_ENGINE: [u32; 7] = [
    crate::gc060::SPI_STATIC_THREAD_MGMT_3,
    g::CC_RB_BACKEND_DISABLE,
    g::GC_USER_RB_BACKEND_DISABLE,
    g::CC_GC_SHADER_ARRAY_CONFIG,
    g::GC_USER_SHADER_ARRAY_CONFIG,
    g::PA_SC_RASTER_CONFIG,
    g::PA_SC_RASTER_CONFIG_1,
];

impl Fake {
    fn at(&self, reg: u32) -> (u32, u32) {
        let index = |r| self.regs.get(&(r, 0)).copied().unwrap_or(0);
        if PER_ENGINE.contains(&reg) {
            // GCN 1 has it elsewhere; a chip only ever writes one.
            let at = index(g::GRBM_GFX_INDEX) | index(crate::gc060::GRBM_GFX_INDEX);
            (reg, get(at, g::GRBM_GFX_INDEX__SE_INDEX) | get(at, crate::gc060::GRBM_GFX_INDEX__SH_INDEX) << 8)
        } else if reg == g::SH_MEM_CONFIG || reg == g::SH_MEM_BASES {
            (reg, get(index(g::SRBM_GFX_CNTL), g::SRBM_GFX_CNTL__VMID))
        } else {
            (reg, 0)
        }
    }
    pub fn reg(&self, reg: u32) -> u32 {
        self.regs.get(&(reg, 0)).copied().unwrap_or(0)
    }
    /// The place of a write, in order.
    pub fn when(&self, reg: u32, v: u32) -> usize {
        self.writes.iter().position(|w| *w == (reg, v)).unwrap()
    }
}

impl Card for Fake {
    fn read(&mut self, reg: u32) -> u32 {
        self.regs.get(&self.at(reg)).copied().unwrap_or(0)
    }
    fn write(&mut self, reg: u32, v: u32) {
        assert!(reg < 0x1_0000);
        self.regs.insert(self.at(reg), v);
        self.writes.push((reg, v));
    }
    fn delay_us(&mut self, _: u32) {}
    fn now_ms(&mut self) -> u64 {
        0
    }
}

#[test]
fn chips() {
    // Every chip here is one whose monitors are driven, of GFX 6 to 8.
    let mut seen = 0;
    for id in 0..=u16::MAX {
        let gc = crate::older(id).map(|ips| crate::find_ip(&ips, crate::hwid::GC).unwrap().version);
        if gc.is_some_and(|v| (6..=8).contains(&v.0)) {
            assert!(island(id).is_some(), "{id:#x}");
            seen += 1;
        }
        if let Some(chip) = island(id) {
            assert!(gc.is_none_or(|v| u32::from(v.0) == chip.version().0), "{id:#x}");
            assert_eq!((chip.gcn1(), chip.gcn2()), (chip.version().0 == 6, chip.version().0 == 7));
        }
    }
    assert!(seen > 100, "{seen}");
    assert_eq!(Island::Polaris10.external_revision(0xf), 0x5f);
    assert_eq!(Chip::Island(Island::Carrizo).family(), 135);
    assert_eq!(Chip::Island(Island::Fiji).family(), 130);
}

#[test]
fn shapes() {
    let bios = |gfx: (u8, u8), shape: [u8; 5]| {
        let mut b = vec![0u8; 0x400];
        (b[0], b[1], b[0x48]) = (0x55, 0xaa, 0x50);
        b[0x54..0x58].copy_from_slice(b"ATOM");
        b[0x70..0x72].copy_from_slice(&0x100u16.to_le_bytes());
        b[0x104 + 8..0x104 + 10].copy_from_slice(&0x200u16.to_le_bytes());
        b[0x104 + 28..0x104 + 30].copy_from_slice(&0x300u16.to_le_bytes());
        b[0x200 + 82..0x202 + 82].copy_from_slice(&2500u16.to_le_bytes());
        (b[0x302], b[0x303]) = gfx;
        for (i, v) in [6, 8, 9, 10, 11].into_iter().zip(shape) {
            b[0x300 + i] = v;
        }
        Atom::new(b).unwrap()
    };
    let shape = |i: &GcInfo| (i.se, i.sa_per_se, i.cu_per_sa, i.rb_per_se, i.gl2c);
    let polaris = bios((2, 1), [4, 9, 1, 2, 8]);
    assert_eq!(shape(&Island::Polaris10.info(Some(&polaris)).unwrap()), (4, 1, 9, 2, 8));
    assert!(Island::Polaris10.info(None).is_none());
    assert!(Island::Polaris11.info(Some(&bios((3, 1), [4, 9, 1, 2, 8]))).is_none());
    for wrong in [[0, 9, 1, 2, 8], [5, 9, 1, 2, 8], [4, 17, 1, 2, 8], [4, 9, 2, 2, 8], [4, 9, 1, 3, 8], [4, 9, 1, 2, 0]] {
        assert!(Island::VegaM.info(Some(&bios((2, 1), wrong))).is_none());
    }
    assert_eq!(shape(&Island::Fiji.info(None).unwrap()), (4, 1, 16, 4, 16));
    assert_eq!([Island::Fiji, Island::Stoney].map(|i| i.info(None).unwrap().gs_threads), [32, 16]);

    // What the timestamps count: the BIOS's 25 MHz, unless the card divides it.
    let clock = |chip, main: u32, other: u32| {
        struct Smc(u32, [u32; 2]);
        impl Card for Smc {
            fn read(&mut self, _: u32) -> u32 {
                match self.0 {
                    0xc050_01a0 => self.1[0],
                    0xc050_01a4 => self.1[1],
                    _ => 0,
                }
            }
            fn write(&mut self, _: u32, v: u32) {
                self.0 = v;
            }
            fn delay_us(&mut self, _: u32) {}
            fn now_ms(&mut self) -> u64 {
                0
            }
        }
        crate::smu7::clock_khz(&mut Smc(0, [main, other]), chip, Some(&polaris))
    };
    assert_eq!(clock(Island::Polaris10, 0, 0), 25_000);
    assert_eq!(clock(Island::Polaris10, 2, 0), 6250);
    assert_eq!(clock(Island::Polaris10, 2, 0x100), 10_000);
    assert_eq!(clock(Island::Carrizo, 2, 0x100), 25_000);
    assert_eq!(clock(Island::Stoney, 0, 0), 100_000);
}

#[test]
fn engine_constants() {
    let info = Island::Tonga.info(None).unwrap();
    let mut c = Fake::default();
    c.regs.insert((g::MC_ARB_RAMCFG, 0), field(0, g::MC_ARB_RAMCFG__NOOFCOLS, 3));
    // R9 380: a unit less in each engine, by the fuses or by the BIOS.
    for se in 0..4 {
        let reg = if se < 2 { g::CC_GC_SHADER_ARRAY_CONFIG } else { g::GC_USER_SHADER_ARRAY_CONFIG };
        c.regs.insert((reg, se), field(0, g::CC_GC_SHADER_ARRAY_CONFIG__INACTIVE_CUS, 1 << se));
    }
    let s = constants(&mut c, Island::Tonga, &info);
    assert_eq!(s.units, [0xfe, 0, 0, 0, 0xfd, 0, 0, 0, 0xfb, 0, 0, 0, 0xf7, 0, 0, 0]);
    assert_eq!(s.backends, 0xff);
    assert_eq!(s.addr_config, 0x2201_1003 & !g::GB_ADDR_CONFIG__ROW_SIZE | field(0, g::GB_ADDR_CONFIG__ROW_SIZE, 2));
    assert_eq!([g::GB_ADDR_CONFIG, g::HDP_ADDR_CONFIG, g::DMIF_ADDR_CALC].map(|r| c.reg(r)), [s.addr_config; 3]);
    assert_eq!(s.raster, [[0, 0x1600_0012, 0x2a]; 4]);
    // The tiles are told as they are written.
    for (n, v) in s.tiles.iter().enumerate() {
        assert_eq!(*v, c.reg(g::GB_TILE_MODE0 + n as u32), "{n}");
    }
    for (n, v) in s.macrotiles.iter().enumerate() {
        assert_eq!(*v, c.reg(g::GB_MACROTILE_MODE0 + n as u32), "{n}");
    }
    assert!(s.tiles[0] != 0 && s.macrotiles[0] != 0);
    // Everybody is spoken to again, and context 0 is chosen.
    assert_eq!(c.reg(g::SRBM_GFX_CNTL), 0);
    assert!(c.reg(g::GRBM_GFX_INDEX) & g::GRBM_GFX_INDEX__SE_BROADCAST_WRITES != 0);
    assert_eq!(c.regs[&(g::SH_MEM_BASES, 0)], 0);
    assert_eq!(c.regs[&(g::SH_MEM_BASES, 15)], 0x2000);
    assert_eq!(get(c.regs[&(g::SH_MEM_CONFIG, 0)], g::SH_MEM_CONFIG__DEFAULT_MTYPE), 3);
    assert_eq!(get(c.regs[&(g::SH_MEM_CONFIG, 7)], g::SH_MEM_CONFIG__DEFAULT_MTYPE), 1);

    // The second engine without its first backend.
    let off = field(0, g::CC_RB_BACKEND_DISABLE__BACKEND_DISABLE, 1);
    c.regs.insert((g::CC_RB_BACKEND_DISABLE, 1), off);
    let s = constants(&mut c, Island::Tonga, &info);
    assert_eq!(s.backends, 0xfb);
    let less = field(0x1600_0012, g::PA_SC_RASTER_CONFIG__RB_MAP_PKR0, 3);
    assert_eq!(s.raster, [[0, 0x1600_0012, 0x2a], [off, less, 0x2a], [0, 0x1600_0012, 0x2a], [0, 0x1600_0012, 0x2a]]);
    assert_eq!(c.regs[&(g::PA_SC_RASTER_CONFIG, 1)], less);

    // The rows of a processor's memory modules.
    let mut c = Fake::default();
    assert_eq!(Island::Stoney.addr_config(&mut c), 0x2201_0001 & !g::GB_ADDR_CONFIG__ROW_SIZE);
    c.regs.insert((0xa12, 0), 0xb0);
    assert_eq!(get(Island::Stoney.addr_config(&mut c), g::GB_ADDR_CONFIG__ROW_SIZE), 1);
    c.regs.insert((0xa12, 0), 0xb);
    assert_eq!(get(Island::Stoney.addr_config(&mut c), g::GB_ADDR_CONFIG__ROW_SIZE), 1);
}

#[test]
fn golden_values() {
    let mut c = Fake::default();
    c.regs.insert((0x100, 0), 0x1234_5678);
    golden(&mut c, &[(0x100, 0xff00, 0xab00), (0x101, u32::MAX, 7)]);
    assert_eq!((c.reg(0x100), c.reg(0x101)), (0x1234_ab78, 7));
}

#[test]
fn missing_backends() {
    let fiji = Island::Fiji.info(None).unwrap();
    let full = Island::Fiji.raster();
    let r = |engine: usize, backends| harvested(full, &fiji, backends)[engine];
    let with = |fields: &[(u32, u32)]| fields.iter().fold(full[0], |v, &(m, f)| field(v, m, f));
    assert!(harvested(full, &fiji, 0xffff).iter().all(|v| *v == full));
    // The second pair of the first engine, then half of each pair.
    assert_eq!(r(0, 0xfff3), [with(&[(g::PA_SC_RASTER_CONFIG__PKR_MAP, 0), (g::PA_SC_RASTER_CONFIG__RB_MAP_PKR1, 3)]), full[1]]);
    assert_eq!(r(0, 0xfffc)[0], with(&[(g::PA_SC_RASTER_CONFIG__PKR_MAP, 3), (g::PA_SC_RASTER_CONFIG__RB_MAP_PKR0, 3)]));
    assert_eq!(r(3, 0x5fff)[0], with(&[(g::PA_SC_RASTER_CONFIG__RB_MAP_PKR0, 0), (g::PA_SC_RASTER_CONFIG__RB_MAP_PKR1, 0)]));
    // A whole engine, then a pair of them.
    assert_eq!(get(r(1, 0xfff0)[0], g::PA_SC_RASTER_CONFIG__SE_MAP), 3);
    assert_eq!(get(r(2, 0x0fff)[0], g::PA_SC_RASTER_CONFIG__SE_MAP), 0);
    assert_eq!(get(r(0, 0x00ff)[1], g::PA_SC_RASTER_CONFIG_1__SE_PAIR_MAP), 0);
    assert_eq!(get(r(0, 0xff00)[1], g::PA_SC_RASTER_CONFIG_1__SE_PAIR_MAP), 3);
}

#[test]
fn memory_and_tables() {
    let m = Memory { vram: (0xf4_0000_0000, 0xf5_0000_0000), scratch: 0xf4_0010_5000 };
    let mut c = Fake::default();
    memory(&mut c, Island::Tonga, &m);
    assert_eq!(c.reg(g::MC_VM_SYSTEM_APERTURE_LOW_ADDR), 0xf40_0000);
    assert_eq!(c.reg(g::MC_VM_SYSTEM_APERTURE_HIGH_ADDR), 0xf4f_ffff);
    assert_eq!(c.reg(g::MC_VM_SYSTEM_APERTURE_DEFAULT_ADDR), 0xf40_0105);
    page_tables(&mut c, Island::Tonga, &m);
    assert_eq!(c.reg(g::VM_CONTEXT1_PAGE_TABLE_START_ADDR), 0);
    assert_eq!(c.reg(g::VM_CONTEXT1_PAGE_TABLE_END_ADDR), 0xff_ffff);
    assert_eq!(get(c.reg(g::VM_CONTEXT1_CNTL), g::VM_CONTEXT1_CNTL__PAGE_TABLE_DEPTH), 1);
    // The root's pages hold a table for every 2 MiB.
    assert_eq!(ROOT_PAGES * 512, VA_END >> 21);
    assert_eq!(
        (root_register(7) + 1, root_register(9)),
        (g::VM_CONTEXT0_PAGE_TABLE_BASE_ADDR + 8, g::VM_CONTEXT8_PAGE_TABLE_BASE_ADDR + 1)
    );

    // A fault is told once.
    assert!(fault(&mut c, Island::Tonga).is_none());
    let status = field(0, g::VM_CONTEXT1_PROTECTION_FAULT_STATUS__VMID, 5)
        | field(0, g::VM_CONTEXT1_PROTECTION_FAULT_STATUS__MEMORY_CLIENT_RW, 1)
        | field(0, g::VM_CONTEXT1_PROTECTION_FAULT_STATUS__PROTECTIONS, 1);
    c.regs.insert((g::VM_CONTEXT1_PROTECTION_FAULT_STATUS, 0), status);
    c.regs.insert((g::VM_CONTEXT1_PROTECTION_FAULT_ADDR, 0), 0x1234);
    c.regs.insert((g::VM_CONTEXT1_PROTECTION_FAULT_MCCLIENT, 0), 0x5443_3030);
    assert_eq!(fault(&mut c, Island::Tonga), Some((0x123_4000, 5, *b"TC00", true, 1)));
    assert_eq!(c.reg(g::VM_CONTEXT1_CNTL2) & 1, 1);

    sparse(&mut c, Island::Tonga);
    assert_eq!(c.reg(g::VM_PRT_APERTURE0_LOW_ADDR + 3), 0x200);
    assert_eq!(c.reg(g::VM_PRT_APERTURE0_HIGH_ADDR), 0xff_fe00);
}

#[test]
fn rings() {
    let ring = |dwords| Ring { at: 0xf4_0011_0000, dwords, rptr: 0xf4_0012_4000, wptr: 0xf4_0012_4008 };
    let mut c = Fake::default();
    c.regs.insert((g::CP_ME_CNTL, 0), HALTS);
    start_ring(&mut c, Island::Tonga, &ring(0x4000));
    assert_eq!((c.reg(g::CP_RB0_BASE), c.reg(g::CP_RB0_BASE_HI)), (0xf400_1100, 0));
    assert_eq!((c.reg(g::CP_RB0_RPTR_ADDR), c.reg(g::CP_RB0_RPTR_ADDR_HI)), (0x12_4000, 0xf4));
    // 2^13 quadwords, and the pointers may no longer be written.
    assert_eq!(get(c.reg(g::CP_RB0_CNTL), g::CP_RB0_CNTL__RB_BUFSZ), 13);
    assert_eq!(c.reg(g::CP_RB0_CNTL) & g::CP_RB0_CNTL__RB_RPTR_WR_ENA, 0);
    assert_eq!(c.reg(g::CP_ME_CNTL), 0);
    assert!(c.when(g::CP_RB0_BASE, 0xf400_1100) < c.when(g::CP_ME_CNTL, 0));
    halt(&mut c, Island::Tonga);
    assert_eq!(c.reg(g::CP_ME_CNTL), HALTS);

    start_sdma(&mut c, Island::Tonga, &ring(0x400), 0x2201_1073);
    let cntl = c.reg(g::SDMA0_GFX_RB_CNTL);
    assert_eq!(get(cntl, g::SDMA0_GFX_RB_CNTL__RB_SIZE), 10);
    assert_eq!(get(cntl, g::SDMA0_GFX_RB_CNTL__RB_ENABLE), 1);
    assert_eq!(get(cntl, g::SDMA0_GFX_RB_CNTL__RPTR_WRITEBACK_ENABLE), 1);
    assert_eq!(c.reg(g::SDMA0_TILING_CONFIG), 0x70);
    assert_eq!(get(c.reg(g::SDMA0_F32_CNTL), g::SDMA0_F32_CNTL__HALT), 0);
    stop_sdma(&mut c, Island::Tonga);
    assert_eq!(get(c.reg(g::SDMA0_F32_CNTL), g::SDMA0_F32_CNTL__HALT), 1);

    stop_rlc(&mut c, Island::Tonga, &Island::Tonga.info(None).unwrap());
    assert_eq!(get(c.reg(g::GRBM_SOFT_RESET), g::GRBM_SOFT_RESET__SOFT_RESET_RLC), 0);
    start_rlc(&mut c, Island::Tonga);
    assert_eq!(get(c.reg(g::RLC_CNTL), g::RLC_CNTL__RLC_ENABLE_F32), 1);
    c.regs.insert((g::RLC_GPU_CLOCK_COUNT_MSB, 0), 2);
    c.regs.insert((g::RLC_GPU_CLOCK_COUNT_LSB, 0), 7);
    assert_eq!(clock(&mut c, Island::Tonga), 0x2_0000_0007);
}

#[test]
fn packets() {
    assert_eq!(sdma_write(Island::Tonga, 0xf4_0010_1000, 9), [2, 0x10_1000, 0xf4, 1, 9]);
    assert_eq!(sdma_zero(Island::Tonga, 0xf4_0010_1000, 0x1000), [0xb, 0x10_1000, 0xf4, 0, 0x1000]);
    let made = |f: &dyn Fn(&mut Pm4)| {
        let mut p = Pm4::new();
        f(&mut p);
        p.0
    };
    // Two events that end the pipe, only the second with the number waited for.
    let f = made(&|p| p.fence8(Island::Tonga, 0xf4_0012_4040, 7));
    assert_eq!(f.len(), 12);
    assert_eq!(f[..6], [0xc004_4700, 0x3_8514, 0x12_4040, 0x2000_00f4, 6, 0]);
    assert_eq!(f[10], 7);
    // The root is a page number.
    let v = made(&|p| p.vm_flush8(Island::Tonga, 9, 0xf4_1234_5000));
    let at = |v: &[u32], x: u32| v.iter().position(|w| *w == x);
    assert!(at(&v, root_register(9)).unwrap() < at(&v, 0xf41_2345).unwrap());
    assert!(at(&v, 0xf41_2345).unwrap() < at(&v, 1 << 9).unwrap());
    assert_eq!(made(&|p| p.mem_sync8(Island::Tonga))[..2], [0xc003_4300, 0x28c4_0000]);
    // Every packet is as long as its header says.
    for chip in [Island::Tonga, Island::Stoney, Island::Hawaii] {
        let w = made(&|p| {
            p.clear_state8(chip);
            p.vm_flush8(Island::Tonga, 1, 0);
            p.hdp_flush8(Island::Tonga);
            p.vgt_flush8();
            p.mem_sync8(chip);
            p.fence8(chip, 0, 1);
        });
        let mut i = 0;
        while i < w.len() {
            assert_eq!(w[i] >> 30, 3, "{i}");
            i += (w[i] >> 16 & 0x3fff) as usize + 2;
        }
        assert_eq!(i, w.len());
    }
}
