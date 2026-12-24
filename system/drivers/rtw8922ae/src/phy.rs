//! The baseband and the radios (rtw8922a.c, phy.c, phy_be.c): the reset
//! before the firmware, the tables of the firmware file after the MAC, the
//! radio tables (through the radio's serial interface) and the IQK/DPK
//! control table. No channel is set and no calibration run.

use crate::pci::Rings;
use crate::{Chip, Fail};
use rtw8922a::channel::BbGain;
use rtw8922a::fw;
use rtw8922a::h2c;
use rtw8922a::phytbl::{self, BbOp};
use rtw8922a::regs::*;

/// rtw89_phy_gen_be cr_base: where the baseband's registers start.
const CR_BASE: u32 = 0x20000;
/// rtw8922a rf_base_addr: the radios' direct windows.
const RF_BASE: [u32; 2] = [0xE000, 0xF000];
/// The baseband processor's window (RTW89_BBMCU_ADDR_OFFSET).
const BBMCU_OFFSET: u32 = RTW89_BBMCU_ADDR_OFFSET;

/// rtw8922a bb_mcu0_init_reg (bb_mcu1_init_reg is the same list).
const BBMCU_INIT: [(u32, u32); 10] = [
    (0x6990, 0x00000000),
    (0x6994, 0x00000000),
    (0x6998, 0x00000000),
    (0x6820, 0xFFFFFFFE),
    (0x6800, 0xC0000FFE),
    (0x6808, 0x76543210),
    (0x6814, 0xBFBFB000),
    (0x6818, 0x0478C009),
    (0x6800, 0xC0000FFF),
    (0x6820, 0xFFFFFFFF),
];

/// rtw89_phy0_phy1_offset_be: the second PHY's copy of a register.
fn phy1_offset(addr: u32) -> u32 {
    match addr >> 8 {
        0x4..=0xF | 0x20..=0x2B | 0x40..=0x4F | 0x60..=0x6F | 0xE4..=0xE5 | 0xE8..=0xED => 0x1000,
        _ => 0,
    }
}

impl Chip {
    pub(crate) fn phy_read(&self, addr: u32) -> u32 {
        self.r32(CR_BASE + addr)
    }

    pub(crate) fn phy_write(&self, addr: u32, v: u32) {
        self.w32(CR_BASE + addr, v)
    }

    pub(crate) fn phy_mask(&self, addr: u32, mask: u32, v: u32) {
        self.mask32(CR_BASE + addr, mask, v)
    }

    /// rtw89_phy_write32_idx with DBCC on.
    pub(crate) fn phy_mask_at(&self, addr: u32, mask: u32, v: u32, phy: u32) {
        let addr = if phy == 1 { addr + phy1_offset(addr) } else { addr };
        self.phy_mask(addr, mask, v)
    }

    /// rtw89_phy_set_phy_regs: both PHYs.
    pub(crate) fn phy_both(&self, addr: u32, mask: u32, v: u32) {
        self.phy_mask_at(addr, mask, v, 0);
        self.phy_mask_at(addr, mask, v, 1);
    }

    /// rtw8922a_bb_preinit (with rtw8922a_bbmcu_cr_init) for one PHY.
    pub fn bb_preinit(&self, phy: u32) {
        let (dmac, bbrst, glbrst, bootrdy) = if phy == 0 {
            (B_BE_DMAC_BB_PHY0_MASK, B_BE_FEN_BBPLAT_RSTB, B_BE_FEN_BB_IP_RSTN, B_BE_BOOT_RDY0)
        } else {
            (B_BE_DMAC_BB_PHY1_MASK, B_BE_FEN_BB1PLAT_RSTB, B_BE_FEN_BB1_IP_RSTN, B_BE_BOOT_RDY1)
        };
        self.mask32(R_BE_DMAC_SYS_CR32B, dmac, 0x7FF9);
        self.mask32(R_BE_FEN_RST_ENABLE, glbrst, 0);
        self.mask32(R_BE_FEN_RST_ENABLE, bbrst, 0);
        self.mask32(R_BE_FEN_RST_ENABLE, glbrst, 1);
        self.mask32(R_BE_FEN_RST_ENABLE, bootrdy, phy);
        self.mask32(R_BE_MEM_PWR_CTRL, B_BE_MEM_BBMCU0_DS_V1, 0);
        self.udelay(1);
        for &(a, v) in &BBMCU_INIT {
            let a = if phy != 0 && a < 0x10000 { a + 0x20000 } else { a };
            self.w32(a + BBMCU_OFFSET, v);
        }
    }

    /// One register table of the firmware file, for this board and cut.
    fn table(&self, id: u32, rfe: u8) -> Result<alloc::vec::Vec<(u32, u32)>, Fail> {
        let t = fw::table(crate::fwdl::FIRMWARE, id).ok_or(Fail("a table missing from the firmware", id))?;
        phytbl::select(&t, rfe, self.cv).map_err(|_| Fail("no table branch for the board's RFE type", rfe as u32))
    }

    /// rtw89_phy_config_bb_reg over a table, for one PHY.
    fn config_bb(&self, t: &[(u32, u32)], phy: u32) {
        for &(a, d) in t {
            match phytbl::bb_op(a, d) {
                BbOp::Delay(us) if us >= 1000 => justdrv::sleep_ms(us as u64 / 1000),
                BbOp::Delay(us) => self.udelay(us),
                BbOp::Skip => {}
                BbOp::Write(a, d) => {
                    let a = if phy == 1 { a + phy1_offset(a) } else { a };
                    self.phy_write(a, d);
                }
            }
        }
    }

    /// The baseband table on both PHYs (rtw89_phy_init_bb_reg; the gain
    /// table only matters once a channel is set and is not read), then
    /// rtw8922a_bb_postinit. Returns the number of entries.
    pub fn bb_tables(&self, rfe: u8, gain: &mut BbGain) -> Result<usize, Fail> {
        let t = self.table(fw::ELEMENT_BB_REG, rfe)?;
        self.config_bb(&t, 0);
        self.config_bb(&t, 1);
        gain.parse(&self.table(fw::ELEMENT_BB_GAIN, rfe)?);
        self.bb_postinit(0);
        self.bb_postinit(1);
        Ok(t.len())
    }

    fn bb_postinit(&self, phy: u32) {
        if phy == 0 {
            self.set32(R_BE_FEN_RST_ENABLE, B_BE_BOOT_RDY0);
        }
        self.set32(R_BE_FEN_RST_ENABLE, if phy == 0 { B_BE_FEN_BBPLAT_RSTB } else { B_BE_FEN_BB1PLAT_RSTB });
        self.phy_write(R_BBCLK, self.phy_read(R_BBCLK) | B_CLK_640M);
        self.phy_write(R_TXSCALE, self.phy_read(R_TXSCALE) & !B_TXFCTR_EN);
        for (reg, mask, v) in [
            (R_TXFCTR, B_TXFCTR_THD, 0x200),
            (R_SLOPE, B_EHT_RATE_TH, 0xA),
            (R_BEDGE, B_HE_RATE_TH, 0xA),
            (R_BEDGE2, B_HT_VHT_TH, 0xAAA),
            (R_BEDGE, B_EHT_MCS14, 0x1),
            (R_BEDGE2, B_EHT_MCS15, 0x1),
            (R_BEDGE3, B_EHTTB_EN, 0),
            (R_BEDGE3, B_HEERSU_EN, 0),
            (R_BEDGE3, B_HEMU_EN, 0),
            (R_BEDGE3, B_TB_EN, 0),
            (R_SU_PUNC, B_SU_PUNC_EN, 0x1),
            (R_BEDGE5, B_HWGEN_EN, 0x1),
            (R_BEDGE5, B_PWROFST_COMP, 0x1),
            (R_MAG_AB, B_BY_SLOPE, 0x1),
            (R_MAG_A, B_MGA_AEND, 0xE0),
            (R_MAG_AB, B_MAG_AB, 0xE0_C000),
            (R_SLOPE, B_SLOPE_A, 0x3FE0),
            (R_SLOPE, B_SLOPE_B, 0x3FE0),
            (R_SC_CORNER, B_SC_CORNER, 0x200),
        ] {
            self.phy_both(reg, mask, v);
        }
        self.phy_mask_at(R_UDP_COEEF, B_UDP_COEEF, 0, phy);
        self.phy_mask_at(R_UDP_COEEF, B_UDP_COEEF, 1, phy);
    }

    pub(crate) fn rf_direct(&self, path: usize, addr: u32) -> u32 {
        RF_BASE[path] + ((addr & 0xFF) << 2)
    }

    /// A wait on a baseband register.
    pub(crate) fn phy_poll(&self, addr: u32, ms: u64, done: impl FnMut(u32) -> bool) -> Result<u32, Fail> {
        self.poll(CR_BASE + addr, ms, done)
    }

    /// rtw89_phy_write_rf_v2 with the whole register.
    pub(crate) fn rf_write(&self, path: usize, addr: u32, data: u32) -> Result<(), Fail> {
        if addr & RTW89_RF_ADDR_ADSEL_MASK != 0 {
            self.phy_mask(self.rf_direct(path, addr), RFREG_MASK, data);
            self.udelay(1);
            return Ok(());
        }
        let (idle, out) = if path == 0 { (0x2C24, 0x2AE0) } else { (0x2D24, 0x2BE0) };
        self.poll(CR_BASE + idle, 4, |v| v & (1 << 29) == 0)?;
        let v =
            (addr << B_HWSI_DATA_ADDR.trailing_zeros()) & B_HWSI_DATA_ADDR | (data << B_HWSI_DATA_VAL.trailing_zeros()) & B_HWSI_DATA_VAL;
        self.phy_write(out, v);
        Ok(())
    }

    /// rtw89_phy_init_rf_reg: both radios' tables into the radios, and the
    /// entries the firmware keeps into commands to it.
    pub fn rf_tables(&self, rings: &mut Rings, seq: &mut h2c::Seq, rfe: u8) -> Result<usize, Fail> {
        let mut total = 0;
        for (path, id) in [fw::ELEMENT_RADIO_A, fw::ELEMENT_RADIO_B].into_iter().enumerate() {
            let t = self.table(id, rfe)?;
            for &(a, d) in &t {
                self.rf_write(path, a, d)?;
            }
            total += t.len();
            for c in h2c::rf_reg_pages(path as u8, &t).map_err(|_| Fail("radio table too long", t.len() as u32))? {
                rings.send(self, &seq.next(&c), false)?;
            }
        }
        rings.flush(self)?;
        Ok(total)
    }

    /// rtw8922a_ctrl_mlo at 20 MHz: MLO_2_PLUS_0_1RF (`one_link`: both radios
    /// on PHY0) or MLO_1_PLUS_1_1RF.
    pub fn ctrl_mlo(&self, one_link: bool) {
        self.phy_mask(R_DBCC, B_DBCC_EN, !one_link as u32);
        self.phy_mask(R_DBCC_FA, B_DBCC_FA, one_link as u32);
        // rtw8922a_ctrl_afe_dac, both paths.
        for ofst in [0, 0x100] {
            self.phy_mask(R_AFEDAC0 + ofst, B_AFEDAC0, 0xE);
            self.phy_mask(R_AFEDAC1 + ofst, B_AFEDAC1, 0x7);
        }
        self.phy_mask(R_EMLSR, B_EMLSR_PARM, 0x6180);
        let steps: &[u32] = if one_link { &[0xBBAB, 0xABA9, 0xEBA9, 0xEAA9] } else { &[0x7BAB, 0x3BAB, 0x3AAB] };
        for &v in steps {
            self.phy_mask(R_EMLSR, B_EMLSR_PARM, v);
        }
    }

    /// rtw8922a_bb_sethw, then rtw89_phy_init_rf_nctl.
    pub fn bb_sethw_and_nctl(&self, rfe: u8) -> Result<(), Fail> {
        for reg in [R_EN_SND_WO_NDP, R_EN_SND_WO_NDP_C1] {
            self.phy_write(reg, self.phy_read(reg) & !B_EN_SND_WO_NDP);
        }
        self.mask32(R_BE_PWR_BOOST, B_BE_PWR_CTRL_SEL, 0);
        self.mask32(self.idx(R_BE_PWR_BOOST, 1), B_BE_PWR_CTRL_SEL, 0);
        // MLO_1_PLUS_1_1RF: the mode rtw89 starts in (both MAC bands), until
        // a channel context selects one link.
        self.ctrl_mlo(false);
        self.bb_wrap_init();
        self.ch_info_init();
        self.rfk_hw_init()?;
        // rtw89_phy_preinit_rf_nctl_be.
        for (reg, mask, v) in [
            (R_GOTX_IQKDPK_C0, B_GOTX_IQKDPK, 0x3),
            (R_GOTX_IQKDPK_C1, B_GOTX_IQKDPK, 0x3),
            (R_IQKDPK_HC, B_IQKDPK_HC, 0x1),
            (R_CLK_GCK, B_CLK_GCK, 0x00F_FFFF),
            (R_IOQ_IQK_DPK, B_IOQ_IQK_DPK_CLKEN, 0x3),
            (R_IQK_DPK_RST, B_IQK_DPK_RST, 0x1),
            (R_IQK_DPK_PRST, B_IQK_DPK_PRST, 0x1),
            (R_IQK_DPK_PRST_C1, B_IQK_DPK_PRST, 0x1),
            (R_TXRFC, B_TXRFC_RST, 0x1),
            (R_IQK_DPK_RST_C1, B_IQK_DPK_RST, 0x1),
            (R_TXRFC_C1, B_TXRFC_RST, 0x1),
        ] {
            self.phy_mask(reg, mask, v);
        }
        let t = self.table(fw::ELEMENT_RF_NCTL, rfe)?;
        self.config_bb(&t, 0);
        Ok(())
    }
}
