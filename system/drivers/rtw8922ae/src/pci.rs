//! The PCIe side (pci_be.c, pci.c): the rings the bring-up needs (the
//! firmware command channel 12, the receive queue for the firmware's
//! messages and the release report queue), the set-up before the firmware
//! download and after the MAC.

use crate::{Chip, Fail};
use alloc::vec::Vec;
use justdrv::Dma;
use rtw8922a::desc;
use rtw8922a::regs::*;

const H2C_ENTRIES: u32 = 32;
const H2C_BUF: usize = 4096;
const RXQ_ENTRIES: u32 = 32;
const RPQ_ENTRIES: u32 = 8;
const RX_BUF: usize = 11454 + 40 + 4;

struct RxRing {
    num: u32,
    idx: u32,
    desa_l: u32,
    desa_h: u32,
    bd: Dma,
    bufs: Vec<Dma>,
    wp: u32,
}

impl RxRing {
    fn new(len: u32, regs: (u32, u32, u32, u32)) -> Option<RxRing> {
        let bd = Dma::new(len as usize * 8)?;
        let mut bufs = Vec::new();
        for i in 0..len as usize {
            let b = Dma::new(RX_BUF)?;
            bd.as_mut_slice()[i * 8..i * 8 + 8].copy_from_slice(&desc::rxbd(RX_BUF, b.phys()));
            bufs.push(b);
        }
        Some(RxRing { num: regs.0, idx: regs.1, desa_l: regs.2, desa_h: regs.3, bd, bufs, wp: len - 1 })
    }

    fn len(&self) -> u32 {
        self.bufs.len() as u32
    }
}

pub struct Rings {
    bd: Dma,
    bufs: Vec<Dma>,
    wp: u32,
    rxq: RxRing,
    rpq: RxRing,
}

impl Rings {
    pub fn new() -> Option<Rings> {
        let mut bufs = Vec::new();
        for _ in 0..H2C_ENTRIES {
            bufs.push(Dma::new(H2C_BUF)?);
        }
        Some(Rings {
            bd: Dma::new(H2C_ENTRIES as usize * 8)?,
            bufs,
            wp: 0,
            rxq: RxRing::new(
                RXQ_ENTRIES,
                (R_BE_RXQ0_RXBD_NUM_V1, R_BE_RXQ0_RXBD_IDX_V1, R_BE_RXQ0_RXBD_DESA_L_V1, R_BE_RXQ0_RXBD_DESA_H_V1),
            )?,
            rpq: RxRing::new(
                RPQ_ENTRIES,
                (R_BE_RPQ0_RXBD_NUM_V1, R_BE_RPQ0_RXBD_IDX_V1, R_BE_RPQ0_RXBD_DESA_L_V1, R_BE_RPQ0_RXBD_DESA_H_V1),
            )?,
        })
    }

    /// Sends a firmware command (`fwdl` false, `data` starting with the H2C
    /// header) or a piece of firmware on channel 12.
    pub fn send(&mut self, chip: &Chip, data: &[u8], fwdl: bool) -> Result<(), Fail> {
        if desc::FWCMD_DESC_LEN + data.len() > H2C_BUF {
            return Err(Fail("command too long", data.len() as u32));
        }
        let next = (self.wp + 1) % H2C_ENTRIES;
        // The card's index is in bits 27:16; a full ring would reuse a
        // buffer the card still reads.
        chip.poll(R_BE_CH12_TXBD_IDX_V1, 500, |v| (v & TXBD_HW_IDX_MASK) >> 16 != next)?;
        let buf = &self.bufs[self.wp as usize];
        let b = buf.as_mut_slice();
        b[..desc::FWCMD_DESC_LEN].copy_from_slice(&desc::fwcmd(data.len(), fwdl));
        b[desc::FWCMD_DESC_LEN..desc::FWCMD_DESC_LEN + data.len()].copy_from_slice(data);
        let at = self.wp as usize * 8;
        let bd = desc::txbd(desc::FWCMD_DESC_LEN + data.len(), buf.phys());
        self.bd.as_mut_slice()[at..at + 8].copy_from_slice(&bd);
        self.wp = next;
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        chip.w16(R_BE_CH12_TXBD_IDX_V1, self.wp);
        Ok(())
    }

    /// Waits until the card has read every command.
    pub fn flush(&self, chip: &Chip) -> Result<(), Fail> {
        let wp = self.wp;
        chip.poll(R_BE_CH12_TXBD_IDX_V1, 500, |v| (v & TXBD_HW_IDX_MASK) >> 16 == wp)?;
        Ok(())
    }

    /// Takes what the card put in the receive queue and calls `c2h` for the
    /// firmware's messages; empties the release report queue.
    pub fn receive(&mut self, chip: &Chip, mut c2h: impl FnMut(&[u8])) {
        for (which, r) in [&mut self.rxq, &mut self.rpq].into_iter().enumerate() {
            let hw = (chip.r32(r.idx) & TXBD_HW_IDX_MASK) >> 16;
            let n = desc::rx_filled(hw, r.wp, r.len());
            for i in 1..=n {
                let slot = ((r.wp + i) % r.len()) as usize;
                if which == 0 {
                    let buf = r.bufs[slot].as_mut_slice();
                    if let Some(p) = desc::rx(buf).filter(|p| p.kind == desc::RX_C2H) {
                        c2h(&buf[p.at..p.at + p.len]);
                    }
                }
            }
            if n > 0 {
                r.wp = (r.wp + n) % r.len();
                chip.w16(r.idx, r.wp);
            }
        }
    }

    /// rtw89_pci_ops_reset: the rings' size and address.
    fn program(&mut self, chip: &Chip) {
        self.wp = 0;
        chip.w16(R_BE_CH12_TXBD_NUM_V1, H2C_ENTRIES);
        chip.w32(R_BE_CH12_TXBD_DESA_L_V1, self.bd.phys() as u32);
        chip.w32(R_BE_CH12_TXBD_DESA_H_V1, (self.bd.phys() >> 32) as u32);
        for r in [&mut self.rxq, &mut self.rpq] {
            r.wp = r.len() - 1;
            chip.w16(r.num, r.len());
            chip.w32(r.desa_l, r.bd.phys() as u32);
            chip.w32(r.desa_h, (r.bd.phys() >> 32) as u32);
            chip.w16(r.idx, r.wp);
        }
    }
}

impl Chip {
    /// rtw89_pci_ctrl_trxdma_pcie_be.
    fn trxdma(&self, dma: Option<bool>, io: Option<bool>) {
        let mut v = self.r32(R_BE_HAXI_INIT_CFG1);
        if let Some(on) = dma {
            v = if on { v | B_BE_TXDMA_EN | B_BE_RXDMA_EN } else { v & !(B_BE_TXDMA_EN | B_BE_RXDMA_EN) };
        }
        if let Some(on) = io {
            v = if on { v & !B_BE_STOP_AXI_MST } else { v | B_BE_STOP_AXI_MST };
        }
        self.w32(R_BE_HAXI_INIT_CFG1, v);
        if io == Some(true) {
            self.mask32(R_BE_HAXI_MST_WDT_TIMEOUT_SEL_V1, B_BE_HAXI_MST_WDT_TIMEOUT_SEL_MASK, 4);
        }
    }

    fn clear_ring_indexes(&self) {
        self.w32(
            R_BE_TXBD_RWPTR_CLR1,
            B_BE_CLR_CH0_IDX
                | B_BE_CLR_CH1_IDX
                | B_BE_CLR_CH2_IDX
                | B_BE_CLR_CH3_IDX
                | B_BE_CLR_CH4_IDX
                | B_BE_CLR_CH5_IDX
                | B_BE_CLR_CH6_IDX
                | B_BE_CLR_CH7_IDX
                | B_BE_CLR_CH8_IDX
                | B_BE_CLR_CH9_IDX
                | B_BE_CLR_CH10_IDX
                | B_BE_CLR_CH11_IDX
                | B_BE_CLR_CH12_IDX
                | B_BE_CLR_CH13_IDX
                | B_BE_CLR_CH14_IDX,
        );
        self.w32(R_BE_RXBD_RWPTR_CLR1_V1, B_BE_CLR_RXQ0_IDX | B_BE_CLR_RPQ0_IDX);
    }

    /// The transmit channels other than the firmware's (CH13/14 always
    /// stopped) and the firmware channel.
    fn tx_channels(&self, on: bool) {
        let all = B_BE_STOP_CH0
            | B_BE_STOP_CH1
            | B_BE_STOP_CH2
            | B_BE_STOP_CH3
            | B_BE_STOP_CH4
            | B_BE_STOP_CH5
            | B_BE_STOP_CH6
            | B_BE_STOP_CH7
            | B_BE_STOP_CH8
            | B_BE_STOP_CH9
            | B_BE_STOP_CH10
            | B_BE_STOP_CH11;
        let v = self.r32(R_BE_HAXI_DMA_STOP1) | B_BE_STOP_CH13 | B_BE_STOP_CH14;
        self.w32(R_BE_HAXI_DMA_STOP1, if on { v & !all } else { v | all });
        self.clr32(R_BE_HAXI_DMA_STOP1, B_BE_STOP_CH12);
    }

    /// rtw89_pci_ops_mac_pre_init_be.
    pub fn pci_pre_init(&self, rings: &mut Rings) -> Result<(), Fail> {
        let c = self;
        // set_io_rcy_be.
        c.w32(R_BE_AON_WDT_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_MDIO_WDT_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_LA_MODE_WDT_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_AR_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_AW_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_W_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_B_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_R_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WLAN_WDT_TMR, PL0_TMR_MAC_1MS / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_AXIDMA_WDT_TMR, PL0_TMR_MAC_1MS / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_LOCAL_WDT_TMR, PL0_TMR_AUX_1MS / PL0_TMR_SCALE_ASIC);
        // _patch_pcie_power_wake_be(true).
        c.set32(R_BE_HCI_OPT_CTRL, BIT_WAKE_CTRL_V1);
        // ctrl_wpdma_pcie_be(false), ctrl_trxdma_pcie_be(all off).
        c.set32(R_BE_HAXI_DMA_STOP1, B_BE_STOP_WPDMA);
        c.trxdma(Some(false), Some(false));
        c.clear_ring_indexes();
        // poll_dma_all_idle_be.
        c.poll(R_BE_HAXI_DMA_BUSY1, 1, |v| v & DMA_BUSY1_CHECK_BE == 0)?;
        c.poll(R_BE_HAXI_DMA_BUSY1, 1, |v| v & (B_BE_RXQ0_BUSY_V1 | B_BE_RPQ0_BUSY_V1) == 0)?;
        // mode_op_be with rtw8922a_pci_info: packet RXBDs.
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_RXQ_RXBD_MODE_MASK, PCIE_RXBD_NORM);
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_MAX_TXDMA_MASK, MAC_AX_TX_BURST_V1_256B);
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_MAX_RXDMA_MASK, MAC_AX_RX_BURST_V1_128B);
        c.mask32(R_BE_HAXI_EXP_CTRL_V1, B_BE_MAX_TAG_NUM_MASK, MAC_AX_TAG_NUM_8);
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_CFG_WD_PERIOD_IDLE_MASK, MAC_AX_WD_DMA_INTVL_256NS);
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_CFG_WD_PERIOD_ACTIVE_MASK, MAC_AX_WD_DMA_INTVL_256NS);
        rings.program(c);
        // rst_bdram_be.
        c.set32(R_BE_HAXI_INIT_CFG1, B_BE_SET_BDRAM_BOUND);
        c.poll(R_BE_HAXI_INIT_CFG1, 500, |v| v & B_BE_SET_BDRAM_BOUND == 0)?;
        // debounce_be.
        c.mask32(R_BE_SYS_PAGE_CLK_GATED, B_BE_PCIE_PRST_DEBUNC_PERIOD_MASK, 0);
        c.set32(R_BE_SYS_PAGE_CLK_GATED, B_BE_SYM_PRST_DEBUNC_SEL);
        // ldo_low_pwr_be.
        c.set32(R_BE_SYS_PW_CTRL, B_BE_PSUS_OFF_CAPC_EN);
        c.set32(R_BE_SYS_PAGE_CLK_GATED, B_BE_SOP_OFFPOOBS_PC | B_BE_CPHY_AUXCLK_OP | B_BE_CPHY_POWER_READY_CHK);
        c.clr32(R_BE_SYS_SDIO_CTRL, B_BE_PCIE_FORCE_IBX_EN | B_BE_PCIE_DIS_L2_RTK_PERST | B_BE_PCIE_DIS_L2__CTRL_LDO_HCI);
        c.clr32(R_BE_L1_2_CTRL_HCILDO, B_BE_PCIE_DIS_L1_2_CTRL_HCILDO);
        // pcie_setting_be.
        c.set32(R_BE_PCIE_FRZ_CLK, B_BE_PCIE_EN_AUX_CLK);
        c.clr32(R_BE_PCIE_PS_CTRL, B_BE_CMAC_EXIT_L1_EN);
        if c.cv != CHIP_CAV as u8 {
            c.set32(R_BE_EFUSE_CTRL_2_V1, B_BE_R_SYM_AUTOLOAD_WITH_PMC_SEL);
            c.set32(R_BE_PCIE_LAT_CTRL, B_BE_SYM_AUX_CLK_SEL);
        }
        // ser_setting_be.
        c.w32(R_BE_PL1_DBG_INFO, 0);
        c.set32(R_BE_FWS1IMR, B_BE_PCIE_SER_TIMEOUT_INDIC_EN);
        c.set32(R_BE_SER_PL1_CTRL, B_BE_PL1_SER_PL1_EN);
        c.mask32(R_BE_SER_PL1_CTRL, B_BE_PL1_TIMER_UNIT_MASK, 1);
        c.set32(
            R_BE_REG_PL1_MASK,
            B_BE_SER_PMU_IMR
                | B_BE_SER_L1SUB_IMR
                | B_BE_SER_PM_MASTER_IMR
                | B_BE_SER_LTSSM_IMR
                | B_BE_SER_PM_CLK_MASK
                | B_BE_SER_PCLKREQ_ACK_MASK,
        );
        c.tx_channels(false);
        c.trxdma(Some(true), Some(true));
        Ok(())
    }

    /// rtw89_pci_ops_mac_post_init_be. The LTR programming is skipped when
    /// its registers read as errors.
    pub fn pci_post_init(&self) {
        let c = self;
        c.ltr_set();
        c.trxdma(None, Some(true));
        c.clr32(R_BE_HAXI_DMA_STOP1, B_BE_STOP_WPDMA);
        c.tx_channels(true);
        c.configure_mit();
    }

    /// rtw89_pci_ltr_set_v2 (enable).
    fn ltr_set(&self) {
        let c = self;
        let bad = |v: u32| v == u32::MAX || v == 0xEAEA_EAEA;
        let regs = [
            R_BE_LTR_CTRL_0,
            R_BE_LTR_CFG_0,
            R_BE_LTR_CFG_1,
            R_BE_LTR_DECISION_CTRL_V1,
            R_BE_LTR_LATENCY_IDX3_V1,
            R_BE_LTR_LATENCY_IDX1_V1,
            R_BE_LTR_LATENCY_IDX0_V1,
        ];
        if regs.iter().any(|&r| bad(c.r32(r))) {
            justdrv::warn!("PCIe latency reporting registers not readable: not set");
            return;
        }
        let field = |v: u32, mask: u32, x: u32| v & !mask | x << mask.trailing_zeros() & mask;
        let mut dec = c.r32(R_BE_LTR_DECISION_CTRL_V1) | B_BE_ENABLE_LTR_CTL_DECISION | B_BE_LTR_HW_DEC_EN_V1;
        dec = field(dec, B_BE_LTR_SPACE_IDX_MASK, PCI_LTR_SPC_500US);
        dec = field(dec, B_BE_LTR_IDX_DISABLE_V1_MASK, 0);
        let mut cfg0 = field(c.r32(R_BE_LTR_CFG_0), B_BE_LTR_IDLE_TIMER_IDX_MASK, PCI_LTR_IDLE_TIMER_3_2MS);
        cfg0 = field(cfg0, B_BE_LTR_IDX_ACTIVE_MASK, 1);
        cfg0 = field(cfg0, B_BE_LTR_IDX_IDLE_MASK, 3);
        let mut cfg1 = field(c.r32(R_BE_LTR_CFG_1), B_BE_LTR_CMAC0_RX_USE_PG_TH_MASK, 0xC0);
        cfg1 = field(cfg1, B_BE_LTR_CMAC1_RX_USE_PG_TH_MASK, 0xC0);
        let ctrl0 = c.r32(R_BE_LTR_CTRL_0) | B_BE_LTR_HW_EN;
        // The order of rtw89_pci_ltr_set_v2: latencies, then the control.
        c.w32(R_BE_LTR_LATENCY_IDX3_V1, 0x9003_9003);
        c.w32(R_BE_LTR_LATENCY_IDX1_V1, 0x880b_880b);
        c.w32(R_BE_LTR_LATENCY_IDX0_V1, 0);
        c.w32(R_BE_LTR_DECISION_CTRL_V1, dec);
        c.w32(R_BE_LTR_CFG_0, cfg0);
        c.w32(R_BE_LTR_CFG_1, cfg1);
        c.w32(R_BE_LTR_CTRL_0, ctrl0);
    }

    /// rtw89_pci_configure_mit_be: receive interrupt moderation.
    fn configure_mit(&self) {
        self.mask32(R_BE_PCIE_MIT0_TMR, B_BE_PCIE_MIT0_RX_TMR_MASK, BE_MIT0_TMR_UNIT_1MS);
        let cnt = 0xFF.min(RTW89_PCI_RXBD_NUM_MAX / 2);
        self.mask32(R_BE_PCIE_MIT0_CNT, B_BE_PCIE_RX_MIT0_CNT_MASK, cnt);
        self.mask32(R_BE_PCIE_MIT0_CNT, B_BE_PCIE_RX_MIT0_TMR_CNT_MASK, 2);
    }

    /// The DMA stopped before the power goes (mac_pre_deinit_be).
    pub fn pci_stop(&self) {
        self.clr32(R_BE_HCI_OPT_CTRL, BIT_WAKE_CTRL_V1);
        self.trxdma(Some(false), Some(false));
        self.clear_ring_indexes();
    }
}
