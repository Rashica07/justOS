//! The MAC: the power sequences, the packet buffer and flow control set-up,
//! and the DMAC and CMAC initialisation of the 802.11be generation
//! (rtw8922a.c, mac.c, mac_be.c), in the order of mac_be.c.

use crate::{Chip, Fail};
use rtw8922a::h2c;
use rtw8922a::quota::{self, Dle};
use rtw8922a::regs::*;

/// rtw8922a_imr_dmac_regs and _cmac_regs.
const IMR_DMAC: [(u32, u32, u32); 24] = [
    (R_BE_DISP_HOST_IMR, B_BE_DISP_HOST_IMR_CLR, B_BE_DISP_HOST_IMR_SET),
    (R_BE_DISP_CPU_IMR, B_BE_DISP_CPU_IMR_CLR, B_BE_DISP_CPU_IMR_SET),
    (R_BE_DISP_OTHER_IMR, B_BE_DISP_OTHER_IMR_CLR, B_BE_DISP_OTHER_IMR_SET),
    (R_BE_PKTIN_ERR_IMR, B_BE_PKTIN_ERR_IMR_CLR, B_BE_PKTIN_ERR_IMR_SET),
    (R_BE_INTERRUPT_MASK_REG, B_BE_INTERRUPT_MASK_REG_CLR, B_BE_INTERRUPT_MASK_REG_SET),
    (R_BE_MLO_ERR_IDCT_IMR, B_BE_MLO_ERR_IDCT_IMR_CLR, B_BE_MLO_ERR_IDCT_IMR_SET),
    (R_BE_MPDU_TX_ERR_IMR, B_BE_MPDU_TX_ERR_IMR_CLR, B_BE_MPDU_TX_ERR_IMR_SET),
    (R_BE_MPDU_RX_ERR_IMR, B_BE_MPDU_RX_ERR_IMR_CLR, B_BE_MPDU_RX_ERR_IMR_SET),
    (R_BE_SEC_ERROR_IMR, B_BE_SEC_ERROR_IMR_CLR, B_BE_SEC_ERROR_IMR_SET),
    (R_BE_CPUIO_ERR_IMR, B_BE_CPUIO_ERR_IMR_CLR, B_BE_CPUIO_ERR_IMR_SET),
    (R_BE_WDE_ERR_IMR, B_BE_WDE_ERR_IMR_CLR, B_BE_WDE_ERR_IMR_SET),
    (R_BE_WDE_ERR1_IMR, B_BE_WDE_ERR1_IMR_CLR, B_BE_WDE_ERR1_IMR_SET),
    (R_BE_PLE_ERR_IMR, B_BE_PLE_ERR_IMR_CLR, B_BE_PLE_ERR_IMR_SET),
    (R_BE_PLE_ERRFLAG1_IMR, B_BE_PLE_ERRFLAG1_IMR_CLR, B_BE_PLE_ERRFLAG1_IMR_SET),
    (R_BE_WDRLS_ERR_IMR, B_BE_WDRLS_ERR_IMR_CLR, B_BE_WDRLS_ERR_IMR_SET),
    (R_BE_TXPKTCTL_B0_ERRFLAG_IMR, B_BE_TXPKTCTL_B0_ERRFLAG_IMR_CLR, B_BE_TXPKTCTL_B0_ERRFLAG_IMR_SET),
    (R_BE_TXPKTCTL_B1_ERRFLAG_IMR, B_BE_TXPKTCTL_B1_ERRFLAG_IMR_CLR, B_BE_TXPKTCTL_B1_ERRFLAG_IMR_SET),
    (R_BE_BBRPT_COM_ERR_IMR, B_BE_BBRPT_COM_ERR_IMR_CLR, B_BE_BBRPT_COM_ERR_IMR_SET),
    (R_BE_BBRPT_CHINFO_ERR_IMR, B_BE_BBRPT_CHINFO_ERR_IMR_CLR, B_BE_BBRPT_CHINFO_ERR_IMR_SET),
    (R_BE_BBRPT_DFS_ERR_IMR, B_BE_BBRPT_DFS_ERR_IMR_CLR, B_BE_BBRPT_DFS_ERR_IMR_SET),
    (R_BE_LA_ERRFLAG_IMR, B_BE_LA_ERRFLAG_IMR_CLR, B_BE_LA_ERRFLAG_IMR_SET),
    (R_BE_CH_INFO_DBGFLAG_IMR, B_BE_CH_INFO_DBGFLAG_IMR_CLR, B_BE_CH_INFO_DBGFLAG_IMR_SET),
    (R_BE_PLRLS_ERR_IMR, B_BE_PLRLS_ERR_IMR_CLR, B_BE_PLRLS_ERR_IMR_SET),
    (R_BE_HAXI_IDCT_MSK, B_BE_HAXI_IDCT_MSK_CLR, B_BE_HAXI_IDCT_MSK_SET),
];
const IMR_CMAC: [(u32, u32, u32); 12] = [
    (R_BE_RESP_IMR, B_BE_RESP_IMR_CLR, B_BE_RESP_IMR_SET),
    (R_BE_RX_ERROR_FLAG_IMR, B_BE_RX_ERROR_FLAG_IMR_CLR, B_BE_RX_ERROR_FLAG_IMR_SET),
    (R_BE_TX_ERROR_FLAG_IMR, B_BE_TX_ERROR_FLAG_IMR_CLR, B_BE_TX_ERROR_FLAG_IMR_SET),
    (R_BE_RX_ERROR_FLAG_IMR_1, B_BE_TX_ERROR_FLAG_IMR_1_CLR, B_BE_TX_ERROR_FLAG_IMR_1_SET),
    (R_BE_PTCL_IMR1, B_BE_PTCL_IMR1_CLR, B_BE_PTCL_IMR1_SET),
    (R_BE_PTCL_IMR0, B_BE_PTCL_IMR0_CLR, B_BE_PTCL_IMR0_SET),
    (R_BE_PTCL_IMR_2, B_BE_PTCL_IMR_2_CLR, B_BE_PTCL_IMR_2_SET),
    (R_BE_SCHEDULE_ERR_IMR, B_BE_SCHEDULE_ERR_IMR_CLR, B_BE_SCHEDULE_ERR_IMR_SET),
    (R_BE_C0_TXPWR_IMR, B_BE_C0_TXPWR_IMR_CLR, B_BE_C0_TXPWR_IMR_SET),
    (R_BE_TRXPTCL_ERROR_INDICA_MASK, B_BE_TRXPTCL_ERROR_INDICA_MASK_CLR, B_BE_TRXPTCL_ERROR_INDICA_MASK_SET),
    (R_BE_RX_ERR_IMR, B_BE_RX_ERR_IMR_CLR, B_BE_RX_ERR_IMR_SET),
    (R_BE_PHYINFO_ERR_IMR_V1, B_BE_PHYINFO_ERR_IMR_V1_CLR, B_BE_PHYINFO_ERR_IMR_V1_SET),
];

impl Chip {
    /// rtw89_mac_write_xtal_si.
    pub fn xtal_si_w(&self, addr: u32, val: u32, mask: u32) -> Result<(), Fail> {
        let v = addr << B_BE_WL_XTAL_SI_ADDR_MASK.trailing_zeros()
            | val << B_BE_WL_XTAL_SI_DATA_MASK.trailing_zeros()
            | mask << B_BE_WL_XTAL_SI_BITMASK_MASK.trailing_zeros()
            | XTAL_SI_NORMAL_WRITE << B_BE_WL_XTAL_SI_MODE_MASK.trailing_zeros()
            | B_BE_WL_XTAL_SI_CMD_POLL;
        self.w32(R_BE_WLAN_XTAL_SI_CTRL, v);
        self.poll(R_BE_WLAN_XTAL_SI_CTRL, 50, |v| v & B_BE_WL_XTAL_SI_CMD_POLL == 0)?;
        Ok(())
    }

    /// rtw89_mac_read_xtal_si_be.
    pub fn xtal_si_r(&self, addr: u32) -> Result<u32, Fail> {
        let v = addr << B_BE_WL_XTAL_SI_ADDR_MASK.trailing_zeros()
            | XTAL_SI_NORMAL_READ << B_BE_WL_XTAL_SI_MODE_MASK.trailing_zeros()
            | B_BE_WL_XTAL_SI_CMD_POLL;
        self.w32(R_BE_WLAN_XTAL_SI_CTRL, v);
        self.poll(R_BE_WLAN_XTAL_SI_CTRL, 50, |v| v & B_BE_WL_XTAL_SI_CMD_POLL == 0)?;
        Ok(self.r8(R_BE_WLAN_XTAL_SI_CTRL + 1) as u32)
    }

    /// rtw8922a_pwr_on_func.
    pub fn pwr_on_func(&self, cv: u8) -> Result<(), Fail> {
        let c = self;
        c.clr32(R_BE_SYS_PW_CTRL, B_BE_AFSM_WLSUS_EN | B_BE_AFSM_PCIE_SUS_EN);
        c.set32(R_BE_SYS_PW_CTRL, B_BE_DIS_WLBT_PDNSUSEN_SOPC);
        c.set32(R_BE_WLLPS_CTRL, B_BE_DIS_WLBT_LPSEN_LOPC);
        c.clr32(R_BE_SYS_PW_CTRL, B_BE_APDM_HPDN);
        c.clr32(R_BE_SYS_PW_CTRL, B_BE_APFM_SWLPS);
        c.poll(R_BE_SYS_PW_CTRL, 3000, |val32| val32 & B_BE_RDY_SYSPWR != 0)?;
        c.set32(R_BE_SYS_PW_CTRL, B_BE_EN_WLON);
        c.set32(R_BE_WLRESUME_CTRL, B_BE_LPSROP_CMAC0 | B_BE_LPSROP_CMAC1);
        c.set32(R_BE_SYS_PW_CTRL, B_BE_APFN_ONMAC);
        c.poll(R_BE_SYS_PW_CTRL, 3000, |val32| val32 & B_BE_APFN_ONMAC == 0)?;
        c.clr32(R_BE_AFE_ON_CTRL1, B_BE_REG_CK_MON_CK960M_EN);
        c.set8(R_BE_ANAPAR_POW_MAC, B_BE_POW_PC_LDO_PORT0 | B_BE_POW_PC_LDO_PORT1);
        c.clr32(R_BE_FEN_RST_ENABLE, B_BE_R_SYM_ISO_ADDA_P02PP | B_BE_R_SYM_ISO_ADDA_P12PP);
        c.set8(R_BE_PLATFORM_ENABLE, B_BE_PLATFORM_EN);
        c.set32(R_BE_HCI_OPT_CTRL, B_BE_HAXIDMA_IO_EN);
        c.poll(R_BE_HCI_OPT_CTRL, 3000, |val32| val32 & B_BE_HAXIDMA_IO_ST != 0)?;
        c.poll(R_BE_HCI_OPT_CTRL, 3000, |val32| val32 & B_BE_HAXIDMA_BACKUP_RESTORE_ST == 0)?;
        c.set32(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_EN);
        c.poll(R_BE_HCI_OPT_CTRL, 3000, |val32| val32 & B_BE_HCI_WLAN_IO_ST != 0)?;
        c.clr32(R_BE_SYS_SDIO_CTRL, B_BE_PCIE_FORCE_IBX_EN);
        c.xtal_si_w(XTAL_SI_PLL, 0x02, 0x02)?;
        c.xtal_si_w(XTAL_SI_PLL, 0x01, 0x01)?;
        c.set32(R_BE_SYS_ADIE_PAD_PWR_CTRL, B_BE_SYM_PADPDN_WL_RFC1_1P3);
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0x40, 0x40)?;
        c.set32(R_BE_SYS_ADIE_PAD_PWR_CTRL, B_BE_SYM_PADPDN_WL_RFC0_1P3);
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0x20, 0x20)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0x04, 0x04)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0x08, 0x08)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0, 0x10)?;
        c.xtal_si_w(XTAL_SI_WL_RFC_S0, 0xEB, 0xFF)?;
        c.xtal_si_w(XTAL_SI_WL_RFC_S1, 0xEB, 0xFF)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0x01, 0x01)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0x02, 0x02)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0, 0x80)?;
        c.xtal_si_w(XTAL_SI_XREF_RF1, 0, 0x40)?;
        c.xtal_si_w(XTAL_SI_XREF_RF2, 0, 0x40)?;
        c.xtal_si_w(XTAL_SI_PLL_1, 0x40, 0x60)?;
        if cv != CHIP_CAV as u8 {
            c.set32(R_BE_PMC_DBG_CTRL2, B_BE_SYSON_DIS_PMCR_BE_WRMSK);
            c.set32(R_BE_SYS_ISO_CTRL, B_BE_ISO_EB2CORE);
            c.clr32(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_B);
            c.mdelay(1);
            c.clr32(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_S);
            c.clr32(R_BE_PMC_DBG_CTRL2, B_BE_SYSON_DIS_PMCR_BE_WRMSK);
        }
        c.set32(
            R_BE_DMAC_FUNC_EN,
            B_BE_MAC_FUNC_EN
                | B_BE_DMAC_FUNC_EN
                | B_BE_MPDU_PROC_EN
                | B_BE_WD_RLS_EN
                | B_BE_DLE_WDE_EN
                | B_BE_TXPKT_CTRL_EN
                | B_BE_STA_SCH_EN
                | B_BE_DLE_PLE_EN
                | B_BE_PKT_BUF_EN
                | B_BE_DMAC_TBL_EN
                | B_BE_PKT_IN_EN
                | B_BE_DLE_CPUIO_EN
                | B_BE_DISPATCHER_EN
                | B_BE_BBRPT_EN
                | B_BE_MAC_SEC_EN
                | B_BE_H_AXIDMA_EN
                | B_BE_DMAC_MLO_EN
                | B_BE_PLRLS_EN
                | B_BE_P_AXIDMA_EN
                | B_BE_DLE_DATACPUIO_EN
                | B_BE_LTR_CTL_EN,
        );
        c.set32(R_BE_CMAC_SHARE_FUNC_EN, B_BE_CMAC_SHARE_EN | B_BE_RESPBA_EN | B_BE_ADDRSRCH_EN | B_BE_BTCOEX_EN);
        c.set32(
            R_BE_CMAC_FUNC_EN,
            B_BE_CMAC_EN
                | B_BE_CMAC_TXEN
                | B_BE_CMAC_RXEN
                | B_BE_SIGB_EN
                | B_BE_PHYINTF_EN
                | B_BE_CMAC_DMA_EN
                | B_BE_PTCLTOP_EN
                | B_BE_SCHEDULER_EN
                | B_BE_TMAC_EN
                | B_BE_RMAC_EN
                | B_BE_TXTIME_EN
                | B_BE_RESP_PKTCTL_EN,
        );
        c.set32(R_BE_FEN_RST_ENABLE, B_BE_FEN_BB_IP_RSTN | B_BE_FEN_BBPLAT_RSTB);
        Ok(())
    }

    /// rtw8922a_pwr_off_func.
    pub fn pwr_off_func(&self) -> Result<(), Fail> {
        let c = self;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0x10, 0x10)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0, 0x08)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0, 0x04)?;
        c.xtal_si_w(XTAL_SI_WL_RFC_S0, 0xC6, 0xFF)?;
        c.xtal_si_w(XTAL_SI_WL_RFC_S1, 0xC6, 0xFF)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0x80, 0x80)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0, 0x02)?;
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0, 0x01)?;
        c.xtal_si_w(XTAL_SI_PLL, 0x02, 0xFF)?;
        c.xtal_si_w(XTAL_SI_PLL, 0x00, 0xFF)?;
        c.set32(R_BE_FEN_RST_ENABLE, B_BE_R_SYM_ISO_ADDA_P02PP | B_BE_R_SYM_ISO_ADDA_P12PP);
        c.clr8(R_BE_ANAPAR_POW_MAC, B_BE_POW_PC_LDO_PORT0 | B_BE_POW_PC_LDO_PORT1);
        c.set32(R_BE_SYS_PW_CTRL, B_BE_EN_WLON);
        c.clr8(R_BE_FEN_RST_ENABLE, B_BE_FEN_BB_IP_RSTN | B_BE_FEN_BBPLAT_RSTB);
        c.clr32(R_BE_SYS_ADIE_PAD_PWR_CTRL, B_BE_SYM_PADPDN_WL_RFC0_1P3);
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0, 0x20)?;
        c.clr32(R_BE_SYS_ADIE_PAD_PWR_CTRL, B_BE_SYM_PADPDN_WL_RFC1_1P3);
        c.xtal_si_w(XTAL_SI_ANAPAR_WL, 0, 0x40)?;
        c.clr32(R_BE_HCI_OPT_CTRL, B_BE_HAXIDMA_IO_EN);
        c.poll(R_BE_HCI_OPT_CTRL, 3000, |val32| val32 & B_BE_HAXIDMA_IO_ST == 0)?;
        c.poll(R_BE_HCI_OPT_CTRL, 3000, |val32| val32 & B_BE_HAXIDMA_BACKUP_RESTORE_ST == 0)?;
        c.clr32(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_EN);
        c.poll(R_BE_HCI_OPT_CTRL, 3000, |val32| val32 & B_BE_HCI_WLAN_IO_ST == 0)?;
        c.set32(R_BE_SYS_PW_CTRL, B_BE_APFM_OFFMAC);
        c.poll(R_BE_SYS_PW_CTRL, 3000, |val32| val32 & B_BE_APFM_OFFMAC == 0)?;
        c.w32(R_BE_WLLPS_CTRL, 0x0000A1B2);
        c.set32(R_BE_SYS_PW_CTRL, B_BE_XTAL_OFF_A_DIE);
        c.set32(R_BE_SYS_PW_CTRL, B_BE_APFM_SWLPS);
        c.w32(R_BE_UDM1, 0);
        Ok(())
    }

    /// True when the MAC is already powered (IC_PWR_STATE).
    pub fn mac_on(&self) -> bool {
        (self.r32(R_AX_IC_PWR_STATE) & B_AX_WLMAC_PWR_STE_MASK) >> B_AX_WLMAC_PWR_STE_MASK.trailing_zeros() == PWR_ACT
    }

    /// rtw89_mac_power_switch.
    pub fn power_on(&self) -> Result<(), Fail> {
        if self.mac_on() {
            self.power_off()?;
        }
        self.pwr_on_func(self.cv)?;
        self.w8(R_AX_SCOREBOARD + 3, MAC_AX_NOTIFY_TP_MAJOR);
        Ok(())
    }

    pub fn power_off(&self) -> Result<(), Fail> {
        self.pwr_off_func()?;
        self.w8(R_AX_SCOREBOARD + 3, MAC_AX_NOTIFY_PWR_MAJOR);
        Ok(())
    }

    /// rtw8922a_mac_enable_bb_rf.
    pub fn enable_bb_rf(&self) {
        self.set8(R_BE_FEN_RST_ENABLE, B_BE_FEN_BBPLAT_RSTB | B_BE_FEN_BB_IP_RSTN);
        self.w32(R_BE_DMAC_SYS_CR32B, 0x7FF9_7FF9);
    }

    /// rtw89_mac_dle_init: the pages of the WD and payload buffers, then
    /// their quotas (`wcpu`: the WD quota of the firmware while it loads).
    pub fn dle_init(&self, d: &Dle, wcpu: Option<u32>) -> Result<(), Fail> {
        // The tables must fill the buffer exactly.
        if d.used() != quota::FIFO_SIZE {
            return Err(Fail("DLE table size", d.used()));
        }
        // dle_func_en_be(false), dle_clk_en_be(true).
        self.clr32(R_BE_DMAC_FUNC_EN, B_BE_DLE_WDE_EN | B_BE_DLE_PLE_EN);
        self.set32(R_BE_DMAC_CLK_EN, B_BE_DLE_WDE_CLK_EN | B_BE_DLE_PLE_CLK_EN);
        // dle_mix_cfg_be.
        self.mask32(R_BE_WDE_PKTBUF_CFG, B_BE_WDE_PAGE_SEL_MASK, S_AX_WDE_PAGE_SEL_64);
        self.mask32(R_BE_WDE_PKTBUF_CFG, B_BE_WDE_START_BOUND_MASK, d.wde.start / DLE_BOUND_UNIT);
        self.mask32(R_BE_WDE_PKTBUF_CFG, B_BE_WDE_FREE_PAGE_NUM_MASK, d.wde.linked);
        self.mask32(R_BE_PLE_PKTBUF_CFG, B_BE_PLE_PAGE_SEL_MASK, S_AX_PLE_PAGE_SEL_128);
        self.mask32(R_BE_PLE_PKTBUF_CFG, B_BE_PLE_START_BOUND_MASK, d.ple.start / DLE_BOUND_UNIT);
        self.mask32(R_BE_PLE_PKTBUF_CFG, B_BE_PLE_FREE_PAGE_NUM_MASK, d.ple.linked);
        self.dle_quota_cfg(d, wcpu);
        self.set32(R_BE_DMAC_FUNC_EN, B_BE_DLE_WDE_EN | B_BE_DLE_PLE_EN);
        self.poll(R_AX_WDE_INI_STATUS, 2, |v| v & WDE_MGN_INI_RDY == WDE_MGN_INI_RDY)?;
        self.poll(R_AX_PLE_INI_STATUS, 2, |v| v & PLE_MGN_INI_RDY == PLE_MGN_INI_RDY)?;
        Ok(())
    }

    /// dle_quota_cfg: wde_quota_cfg_be and ple_quota_cfg_be.
    fn dle_quota_cfg(&self, d: &Dle, wcpu: Option<u32>) {
        // wde_quota_cfg_be: hif, wcpu, 0, packet in, CPU I/O.
        let q = d.wde_quota;
        let wmin = wcpu.unwrap_or(q[1]);
        let pair = |min: u32, max: u32, minm: u32, maxm: u32| min << minm.trailing_zeros() & minm | max << maxm.trailing_zeros() & maxm;
        self.w32(R_BE_WDE_QTA0_CFG, pair(q[0], q[0], B_BE_WDE_Q0_MIN_SIZE_MASK, B_BE_WDE_Q0_MAX_SIZE_MASK));
        self.w32(R_BE_WDE_QTA1_CFG, pair(wmin, q[1].max(wmin), B_BE_WDE_Q1_MIN_SIZE_MASK, B_BE_WDE_Q1_MAX_SIZE_MASK));
        self.w32(R_BE_WDE_QTA2_CFG, 0);
        self.w32(R_BE_WDE_QTA3_CFG, pair(q[2], q[2], B_BE_WDE_Q3_MIN_SIZE_MASK, B_BE_WDE_Q3_MAX_SIZE_MASK));
        self.w32(R_BE_WDE_QTA4_CFG, pair(q[3], q[3], B_BE_WDE_Q4_MIN_SIZE_MASK, B_BE_WDE_Q4_MAX_SIZE_MASK));
        // ple_quota_cfg_be: queues 0-12, four bytes apart; each register has
        // the same fields as queue 0.
        for i in 0..13 {
            let v = pair(d.ple_min[i], d.ple_max[i], B_BE_PLE_Q0_MIN_SIZE_MASK, B_BE_PLE_Q0_MAX_SIZE_MASK);
            self.w32(R_BE_PLE_QTA0_CFG + 4 * i as u32, v);
        }
    }

    /// rtw89_mac_hfc_init with reset, for the firmware command channel only
    /// (`en` false) while the firmware loads.
    pub fn hfc_init(&self, en: bool, h2c_en: bool) {
        self.hfc_func_en(false, false);
        if !en && h2c_en {
            self.w32(R_BE_CH_PAGE_CTRL, quota::HFC_PREC_H2C_DLFW << B_BE_PREC_PAGE_CH12_V1_MASK.trailing_zeros());
            self.hfc_func_en(en, h2c_en);
            return;
        }
        for (ch, &(min, max, grp)) in quota::HFC_CHANNELS.iter().enumerate() {
            let v = min << B_AX_MIN_PG_MASK.trailing_zeros() & B_AX_MIN_PG_MASK
                | max << B_AX_MAX_PG_MASK.trailing_zeros() & B_AX_MAX_PG_MASK
                | if grp != 0 { B_AX_GRP } else { 0 };
            self.w32(R_BE_CH0_PAGE_CTRL + 4 * ch as u32, v);
        }
        let (g0, g1, pub_max, wp_thrd) = quota::HFC_PUB;
        self.w32(R_BE_PUB_PAGE_CTRL1, g0 << B_AX_PUBPG_G0_MASK.trailing_zeros() | g1 << B_AX_PUBPG_G1_MASK.trailing_zeros());
        self.w32(R_BE_WP_PAGE_CTRL2, wp_thrd);
        // hfc_mix_cfg_be.
        self.w32(
            R_BE_CH_PAGE_CTRL,
            quota::HFC_PREC_CH011 << B_BE_PREC_PAGE_CH011_V1_MASK.trailing_zeros()
                | quota::HFC_PREC_H2C << B_BE_PREC_PAGE_CH12_V1_MASK.trailing_zeros(),
        );
        self.w32(R_BE_PUB_PAGE_CTRL2, pub_max << B_BE_PUBPG_ALL_MASK.trailing_zeros());
        self.w32(R_BE_WP_PAGE_CTRL1, 0);
        self.mask32(R_BE_HCI_FC_CTRL, B_BE_HCI_FC_MODE_MASK, RTW89_HCIFC_POH);
        for m in [
            B_BE_HCI_FC_WD_FULL_COND_MASK,
            B_BE_HCI_FC_CH12_FULL_COND_MASK,
            B_BE_HCI_FC_WP_CH07_FULL_COND_MASK,
            B_BE_HCI_FC_WP_CH811_FULL_COND_MASK,
        ] {
            self.mask32(R_BE_HCI_FC_CTRL, m, 0);
        }
        self.hfc_func_en(en, h2c_en);
        self.udelay(10);
    }

    fn hfc_func_en(&self, en: bool, h2c_en: bool) {
        let mut v = self.r32(R_BE_HCI_FC_CTRL) & !(B_BE_HCI_FC_EN | B_BE_HCI_FC_CH12_EN);
        v |= if en { B_BE_HCI_FC_EN } else { 0 } | if h2c_en { B_BE_HCI_FC_CH12_EN } else { 0 };
        self.w32(R_BE_HCI_FC_CTRL, v);
    }

    /// dmac_func_pre_en_be: PCIe DMA with no data through the CPU, the
    /// HAXI channel stops cleared, the DMAC address table mode.
    pub fn dmac_func_pre_en(&self) {
        self.mask32(R_BE_HAXI_INIT_CFG1, B_BE_DMA_MODE_MASK, S_BE_DMA_MOD_PCIE_NO_DATA_CPU);
        let stops = B_BE_STOP_CH0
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
            | B_BE_STOP_CH11
            | B_BE_STOP_CH12
            | B_BE_STOP_CH13
            | B_BE_STOP_CH14;
        self.clr32(R_BE_HAXI_DMA_STOP1, stops);
        self.set32(R_BE_DMAC_TABLE_CTRL, B_BE_DMAC_ADDR_MODE);
    }

    /// dmac_init_be, without the error interrupts.
    fn dmac_init(&self) -> Result<(), Fail> {
        self.dle_init(&quota::RUN, None)?;
        self.preload_init(0);
        self.hfc_init(true, true);
        // sta_sch_init_be.
        self.set8(R_BE_SS_CTRL, B_BE_SS_EN);
        self.poll(R_BE_SS_CTRL, 100, |v| v & B_BE_SS_INIT_DONE != 0)?;
        self.set32(R_BE_SS_CTRL, B_BE_WARM_INIT);
        self.clr32(R_BE_SS_CTRL, B_BE_BAND_TRIG_EN | B_BE_BAND1_TRIG_EN);
        // mpdu_proc_init_be.
        self.set32(R_BE_MPDU_PROC, B_BE_APPEND_FCS);
        self.w32(R_BE_CUT_AMSDU_CTRL, TRXCFG_MPDU_PROC_CUT_CTRL);
        let v = self.r32(R_BE_HDR_SHCUT_SETTING) | B_BE_TX_HW_SEQ_EN | B_BE_TX_HW_ACK_POLICY_EN | B_BE_TX_MAC_MPDU_PROC_EN;
        // As Linux: a set, so the cleared bit stays if it was on.
        self.set32(R_BE_HDR_SHCUT_SETTING, v & !B_BE_TX_ADDR_MLD_TO_LIK);
        self.w32(R_BE_RX_HDRTRNS, TRXCFG_MPDU_PROC_RX_HDR_CONV);
        for m in [
            B_BE_FWD_WLAN_CPU_TYPE_0_DATA_MASK,
            B_BE_FWD_WLAN_CPU_TYPE_0_MNG_MASK,
            B_BE_FWD_WLAN_CPU_TYPE_0_CTL_MASK,
            B_BE_FWD_WLAN_CPU_TYPE_1_MASK,
        ] {
            self.mask32(R_BE_DISP_FWD_WLAN_0, m, 1);
        }
        // sec_eng_init_be.
        self.set32(
            R_BE_SEC_ENG_CTRL,
            B_BE_CLK_EN_CGCMP
                | B_BE_CLK_EN_WAPI
                | B_BE_CLK_EN_WEP_TKIP
                | B_BE_SEC_TX_ENC
                | B_BE_SEC_RX_DEC
                | B_BE_MC_DEC
                | B_BE_BC_DEC
                | B_BE_BMC_MGNT_DEC
                | B_BE_UC_MGNT_DEC
                | B_BE_SEC_PRE_ENQUE_TX,
        );
        self.set32(R_BE_SEC_MPDU_PROC, B_BE_APPEND_ICV | B_BE_APPEND_MIC);
        // txpktctrl_init_be: the MPDU info pages follow the linked ones.
        self.mask32(R_BE_TXPKTCTL_MPDUINFO_CFG, B_BE_MPDUINFO_PKTID_MASK, quota::RUN.ple.linked);
        self.mask32(R_BE_TXPKTCTL_MPDUINFO_CFG, B_BE_MPDUINFO_B1_BADDR_MASK, MPDU_INFO_B1_OFST);
        self.set32(R_BE_TXPKTCTL_MPDUINFO_CFG, B_BE_MPDUINFO_FEN);
        // mlo_init_be.
        let v = self.r32(R_BE_MLO_INIT_CTL);
        self.w32(R_BE_MLO_INIT_CTL, v | B_BE_MLO_TABLE_REINIT);
        self.w32(R_BE_MLO_INIT_CTL, v & !B_BE_MLO_TABLE_REINIT);
        self.poll(R_BE_MLO_INIT_CTL, 1, |v| v & B_BE_MLO_TABLE_INIT_DONE != 0)?;
        self.set32(R_BE_SS_CTRL, B_BE_MLO_HW_CHGLINK_EN);
        self.set32(R_BE_CMAC_SHARE_ACQCHK_CFG_0, B_BE_R_MACID_ACQ_CHK_EN);
        Ok(())
    }

    /// preload_init_be.
    fn preload_init(&self, mac: u32) {
        let (cfg0, cfg1, n) = if mac == 0 {
            (R_BE_TXPKTCTL_B0_PRELD_CFG0, R_BE_TXPKTCTL_B0_PRELD_CFG1, PRELD_B0_ENT_NUM)
        } else {
            (R_BE_TXPKTCTL_B1_PRELD_CFG0, R_BE_TXPKTCTL_B1_PRELD_CFG1, PRELD_B1_ENT_NUM)
        };
        self.mask32(cfg0, B_BE_B0_PRELD_USEMAXSZ_MASK, n * PRELD_AMSDU_SIZE);
        self.set32(cfg0, B_BE_B0_PRELD_FEN);
        self.mask32(cfg1, B_BE_B0_PRELD_NXT_TXENDWIN_MASK, PRELD_NEXT_WND);
        self.mask32(cfg1, B_BE_B0_PRELD_NXT_RSVMINSZ_MASK, PRELD_AMSDU_SIZE);
    }

    /// cmac_init_be for one band: scheduler, address CAM, receive filter,
    /// NAV, spatial reuse, TMAC, TRX protocol, RMAC, responses, common,
    /// protocol and DMA blocks.
    pub fn cmac_init(&self, mac: u32) -> Result<(), Fail> {
        let c = self;
        // scheduler_init_be.
        let reg = c.idx(R_BE_HE_CTN_CHK_CCA_NAV, mac);
        c.w32(
            reg,
            B_BE_HE_CTN_CHK_CCA_P20
                | B_BE_HE_CTN_CHK_EDCCA_P20
                | B_BE_HE_CTN_CHK_CCA_BITMAP
                | B_BE_HE_CTN_CHK_EDCCA_BITMAP
                | B_BE_HE_CTN_CHK_NO_GNT_WL
                | B_BE_HE_CTN_CHK_BASIC_NAV
                | B_BE_HE_CTN_CHK_INTRA_NAV
                | B_BE_HE_CTN_CHK_TX_NAV,
        );
        c.w32(
            c.idx(R_BE_HE_SIFS_CHK_CCA_NAV, mac),
            B_BE_HE_SIFS_CHK_EDCCA_P20 | B_BE_HE_SIFS_CHK_EDCCA_BITMAP | B_BE_HE_SIFS_CHK_NO_GNT_WL,
        );
        c.w32(c.idx(R_BE_TB_CHK_CCA_NAV, mac), B_BE_TB_CHK_EDCCA_BITMAP | B_BE_TB_CHK_NO_GNT_WL | B_BE_TB_CHK_BASIC_NAV);
        c.clr32(c.idx(R_BE_CCA_CFG_0, mac), B_BE_NO_GNT_WL_EN);
        c.mask32(c.idx(R_BE_PREBKF_CFG_0, mac), B_BE_PREBKF_TIME_MASK, SCH_PREBKF_24US);
        c.mask32(c.idx(R_BE_CTN_CFG_0, mac), B_BE_PREBKF_TIME_NONAC_MASK, SCH_PREBKF_24US);
        let reg = c.idx(R_BE_EDCA_BCNQ_PARAM, mac);
        c.mask32(reg, B_BE_BCNQ_CW_MASK, 0x32);
        c.mask32(reg, B_BE_BCNQ_AIFS_MASK, BCN_IFS_25US);
        // addr_cam_init_be.
        let reg = c.idx(R_BE_ADDR_CAM_CTRL, mac);
        c.mask32(reg, B_BE_ADDR_CAM_RANGE_MASK, ADDR_CAM_SERCH_RANGE);
        c.set32(reg, B_BE_ADDR_CAM_EN | if mac == 0 { B_BE_ADDR_CAM_CLR } else { 0 });
        c.poll16(reg, TRXCFG_WAIT_CNT, |v| v & B_BE_ADDR_CAM_CLR == 0)?;
        // rx_fltr_init_be: management, control and data frames to the host.
        for reg in [R_BE_MGNT_FLTR, R_BE_CTRL_FLTR, R_BE_DATA_FLTR] {
            c.w32(c.idx(reg, mac), RX_FLTR_FRAME_ACCEPT_BE);
        }
        c.w32(
            c.idx(R_BE_RX_FLTR_OPT, mac),
            B_BE_A_BC_CAM_MATCH
                | B_BE_A_UC_CAM_MATCH
                | B_BE_A_MC
                | B_BE_A_BC
                | B_BE_A_A1_MATCH
                | B_BE_SNIFFER_MODE
                | 15 << B_BE_UID_FILTER_MASK.trailing_zeros(),
        );
        c.w16(
            c.idx(R_BE_PLCP_HDR_FLTR, mac),
            B_BE_HE_SIGB_CRC_CHK
                | B_BE_VHT_MU_SIGB_CRC_CHK
                | B_BE_VHT_SU_SIGB_CRC_CHK
                | B_BE_SIGA_CRC_CHK
                | B_BE_LSIG_PARITY_CHK_EN
                | B_BE_CCK_SIG_CHK
                | B_BE_CCK_CRC_CHK,
        );
        // nav_ctrl_init_be.
        let reg = c.idx(R_BE_WMAC_NAV_CTL, mac);
        c.clr32(reg, B_BE_WMAC_PLCP_UP_NAV_EN);
        c.set32(reg, B_BE_WMAC_TF_UP_NAV_EN | B_BE_WMAC_NAV_UPPER_EN);
        c.mask32(reg, B_BE_WMAC_NAV_UPPER_MASK, NAV_25MS);
        // spatial_reuse_init_be.
        c.clr8(c.idx(R_BE_RX_SR_CTRL, mac), B_BE_SR_EN | B_BE_SR_CTRL_PLCP_EN);
        c.set8(c.idx(R_BE_BSSID_SRC_CTRL, mac), B_BE_PLCP_SRC_EN);
        // tmac_init_be.
        c.clr32(c.idx(R_BE_TB_PPDU_CTRL, mac), B_BE_QOSNULL_UPD_MUEDCA_EN);
        let reg = c.idx(R_BE_WMTX_TCR_BE_4, mac);
        c.mask32(reg, B_BE_EHT_HE_PPDU_4XLTF_ZLD_USTIMER_MASK, 0x12);
        c.mask32(reg, B_BE_EHT_HE_PPDU_2XLTF_ZLD_USTIMER_MASK, 0xe);
        // trxptcl_init_be.
        let reg = c.idx(R_BE_MAC_LOOPBACK, mac);
        c.mask32(reg, B_BE_MACLBK_PLCP_DLY_MASK, S_BE_MACLBK_PLCP_DLY_DEF);
        c.clr32(reg, B_BE_MACLBK_EN);
        let reg = c.idx(R_BE_TRXPTCL_RESP_0, mac);
        c.mask32(reg, B_BE_WMAC_SPEC_SIFS_CCK_MASK, WMAC_SPEC_SIFS_CCK);
        c.mask32(reg, B_BE_WMAC_SPEC_SIFS_OFDM_MASK, WMAC_SPEC_SIFS_OFDM_1115E);
        c.clr32(c.idx(R_BE_WMAC_ACK_BA_RESP_LEGACY, mac), B_BE_ACK_BA_RESP_LEGACY_CHK_EDCCA);
        c.clr32(c.idx(R_BE_WMAC_ACK_BA_RESP_HE, mac), B_BE_ACK_BA_RESP_HE_CHK_EDCCA);
        c.clr32(c.idx(R_BE_WMAC_ACK_BA_RESP_EHT_LEG_PUNC, mac), B_BE_ACK_BA_EHT_LEG_PUNC_CHK_EDCCA);
        c.set32(c.idx(R_BE_RXTRIG_TEST_USER_2, mac), B_BE_RXTRIG_FCSCHK_EN);
        let reg = c.idx(R_BE_TRXPTCL_RESP_1, mac);
        c.w32(
            reg,
            c.r32(reg) & (B_BE_FTM_RRSR_RATE_EN_MASK | B_BE_WMAC_RESP_DOPPLEB_BE_EN | B_BE_WMAC_RESP_DCM_EN | B_BE_WMAC_RESP_REF_RATE_MASK),
        );
        // rtw8922a_rrsr_cfgs: the reference rate selection is 0.
        c.mask32(reg, B_BE_WMAC_RESP_REF_RATE_SEL, 0);
        let reg = c.idx(R_BE_PTCL_RRSR1, mac);
        c.w32(reg, c.r32(reg) & (B_BE_RRSR_RATE_EN_MASK | B_BE_RRSR_CCK_MASK | B_BE_RSC_MASK));
        let reg = c.idx(R_BE_PTCL_RRSR0, mac);
        c.w32(reg, c.r32(reg) & (B_BE_RRSR_OFDM_MASK | B_BE_RRSR_HT_MASK | B_BE_RRSR_VHT_MASK | B_BE_RRSR_HE_MASK));
        if c.cv == CHIP_CAV as u8 {
            c.mask32(c.idx(R_BE_PTCL_RRSR1, mac), B_BE_RSC_MASK, 1);
        }
        // rmac_init_be.
        if mac == 0 {
            c.mask32(R_BE_RESPBA_CAM_CTRL, B_BE_BACAM_RST_MASK, S_BE_BACAM_RST_ALL);
            c.poll(R_BE_RESPBA_CAM_CTRL, 1, |v| (v & B_BE_BACAM_RST_MASK) >> B_BE_BACAM_RST_MASK.trailing_zeros() == S_BE_BACAM_RST_DONE)?;
        }
        let reg = c.idx(R_BE_DLK_PROTECT_CTL, mac);
        c.mask16(reg, B_BE_RX_DLK_DATA_TIME_MASK, TRXCFG_RMAC_DATA_TO);
        c.mask16(reg, B_BE_RX_DLK_CCA_TIME_MASK, TRXCFG_RMAC_CCA_TO);
        c.set16(reg, B_BE_RX_DLK_RST_EN);
        // dle_info c0/c1_rx_qta (the CMAC DMA quota), in pages, capped.
        let pages = quota::RUN.ple_min[6 + mac as usize].min(PLD_RLS_MAX_PG);
        let len = (pages * quota::RUN.ple.page).min(RX_SPEC_MAX_LEN) / RX_MAX_LEN_UNIT;
        c.mask32(c.idx(R_BE_RX_FLTR_OPT, mac), B_BE_RX_MPDU_MAX_LEN_MASK, len);
        c.clr8(c.idx(R_BE_PLCP_HDR_FLTR, mac), B_BE_VHT_SU_SIGB_CRC_CHK);
        c.set16(c.idx(R_BE_RCR, mac), B_BE_BUSY_CHKSN);
        c.set16(c.idx(R_BE_RX_PLCP_EXT_OPTION_1, mac), B_BE_PLCP_SU_PSDU_LEN_SRC);
        // resp_pktctl_init_be: the CSI pages of the band.
        let start = quota::RUN.ple.linked + quota::RSVD_MPDU_INFO + mac * quota::RSVD_CSI;
        let reg = c.idx(R_BE_RESP_CSI_RESERVED_PAGE, mac);
        c.mask32(reg, B_BE_CSI_RESERVED_START_PAGE_MASK, start);
        c.mask32(reg, B_BE_CSI_RESERVED_PAGE_NUM_MASK, quota::RSVD_CSI);
        // cmac_com_init_be.
        let (reg, sb20, sb40, sb80, sb160) = if mac == 0 {
            (R_BE_TX_SUB_BAND_VALUE, S_BE_TXSB_20M_8, S_BE_TXSB_40M_4, S_BE_TXSB_80M_2, Some(S_BE_TXSB_160M_1))
        } else {
            (R_BE_TX_SUB_BAND_VALUE_C1, S_BE_TXSB_20M_2, S_BE_TXSB_40M_1, S_BE_TXSB_80M_0, Some(S_BE_TXSB_160M_0))
        };
        c.mask32(reg, B_BE_TXSB_20M_MASK, sb20);
        c.mask32(reg, B_BE_TXSB_40M_MASK, sb40);
        c.mask32(reg, B_BE_TXSB_80M_MASK, sb80);
        if let Some(v) = sb160 {
            c.mask32(reg, B_BE_TXSB_160M_MASK, v);
        }
        // ptcl_init_be.
        let reg = c.idx(R_BE_SIFS_SETTING, mac);
        c.mask32(reg, B_BE_HW_CTS2SELF_PKT_LEN_TH_MASK, S_AX_CTS2S_TH_1K);
        c.mask32(reg, B_BE_HW_CTS2SELF_PKT_LEN_TH_TWW_MASK, S_AX_CTS2S_TH_SEC_256B);
        c.set32(reg, B_BE_HW_CTS2SELF_EN);
        let reg = c.idx(R_BE_PTCL_FSM_MON, mac);
        c.mask32(reg, B_BE_PTCL_TX_ARB_TO_THR_MASK, S_AX_PTCL_TO_2MS);
        c.clr32(reg, B_BE_PTCL_TX_ARB_TO_MODE);
        let reg = c.idx(R_BE_PTCL_COMMON_SETTING_0, mac);
        c.set8(reg, B_BE_CMAC_TX_MODE_0 | B_BE_CMAC_TX_MODE_1);
        c.clr8(reg, B_BE_PTCL_TRIGGER_SS_EN_0 | B_BE_PTCL_TRIGGER_SS_EN_1 | B_BE_PTCL_TRIGGER_SS_EN_UL);
        c.mask32(c.idx(R_BE_AMPDU_AGG_LIMIT, mac), B_BE_AMPDU_MAX_TIME_MASK, AMPDU_MAX_TIME);
        // cmac_dma_init_be.
        let reg = c.idx(R_BE_RX_CTRL_1, mac);
        c.mask32(reg, B_BE_RXDMA_TXRPT_QUEUE_ID_SW_MASK, WLCPU_RXCH2_QID);
        c.mask32(reg, B_BE_RXDMA_F2PCMDRPT_QUEUE_ID_SW_MASK, WLCPU_RXCH2_QID);
        Ok(())
    }

    /// enable_imr_be.
    fn enable_imr(&self, mac: u32, table: &[(u32, u32, u32)]) {
        for &(reg, clr, set) in table {
            let reg = self.idx(reg, mac);
            self.w32(reg, self.r32(reg) & !clr | set);
        }
    }

    /// The second band (dbcc_enable_be, band1_enable_be).
    fn band1_enable(&self) -> Result<(), Fail> {
        // tx_idle_poll_band_be on band 0.
        self.poll8(R_BE_PTCL_TX_CTN_SEL, 66, |v| v & B_BE_PTCL_BUSY == 0)?;
        // rtw89_mac_dle_quota_change: the quotas written again, then
        // dle_quota_change_be takes up those of band 1.
        self.dle_quota_cfg(&quota::RUN, None);
        for id in [PLE_QTAID_B0_TXPL, PLE_QTAID_CMAC0_RX] {
            self.mask32(R_BE_PLE_BUFMGN_CTL, B_BE_PLE_AVAL_UPD_QTAID_MASK, id);
            self.set32(R_BE_PLE_BUFMGN_CTL, B_BE_PLE_AVAL_UPD_REQ);
            self.poll(R_BE_PLE_BUFMGN_CTL, 2, |v| v & B_BE_PLE_AVAL_UPD_REQ == 0)?;
        }
        self.preload_init(1);
        // cmac_func_en_be for band 1.
        self.set32(R_BE_AFE_CTRL1, B_BE_AFE_CTRL1_SET);
        self.clr32(R_BE_SYS_ISO_CTRL_EXTEND, B_BE_R_SYM_ISO_CMAC12PP);
        self.set32(R_BE_FEN_RST_ENABLE, B_BE_CMAC1_FEN);
        self.set32(self.idx(R_BE_CK_EN, 1), B_BE_CK_EN_SET);
        self.set32(self.idx(R_BE_CMAC_FUNC_EN, 1), B_BE_CMAC_FUNC_EN_SET);
        self.cmac_init(1)?;
        // dbcc_bb_ctrl_be.
        self.set32(R_BE_FEN_RST_ENABLE, B_BE_FEN_BB1PLAT_RSTB | B_BE_FEN_BB1_IP_RSTN);
        self.enable_imr(1, &IMR_CMAC);
        Ok(())
    }

    /// trx_init_be up to the second band's H2C, which the caller sends (the
    /// firmware is running by then).
    pub fn trx_init(&self) -> Result<(), Fail> {
        self.dmac_init()?;
        self.cmac_init(0)?;
        self.band1_enable()
    }

    /// The rest of trx_init_be.
    pub fn trx_init_late(&self) {
        self.enable_imr(0, &IMR_DMAC);
        self.enable_imr(0, &IMR_CMAC);
        // err_imr_ctrl_be.
        self.w32(R_BE_DMAC_ERR_IMR, !B_BE_DMAC_NOTX_ERR_INT_EN);
        self.w32(R_BE_CMAC_ERR_IMR, !0);
        self.w32(R_BE_CMAC_ERR_IMR_C1, !0);
        // set_host_rpr_be (PCIe: release reports by the hardware).
        self.mask32(R_BE_WDRLS_CFG, B_BE_WDRLS_MODE_MASK, RTW89_RPR_MODE_POH);
        let fltr = S_BE_WDRLS_FLTR_TXOK | S_BE_WDRLS_FLTR_RTYLMT | S_BE_WDRLS_FLTR_LIFTIM | S_BE_WDRLS_FLTR_MACID;
        self.mask32(R_BE_RLSRPT0_CFG1, B_BE_RLSRPT0_FLTR_MAP_MASK, fltr);
        self.mask32(R_BE_RLSRPT0_CFG1, B_BE_RLSRPT0_AGGNUM_MASK, 30);
        self.mask32(R_BE_RLSRPT0_CFG1, B_BE_RLSRPT0_TO_MASK, 255);
        self.clr32(R_BE_RSP_CHK_SIG, B_BE_RSP_STATIC_RTS_CHK_SERV_BW_EN);
    }

    /// The commands of rtw89_mac_feat_init_be: the block ack CAM of each band.
    pub fn feature_commands(&self) -> [h2c::Cmd; 2] {
        [h2c::ba_cam_init(1, 0, 0), h2c::ba_cam_init(1, 4, 1)]
    }
}
