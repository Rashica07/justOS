//! Setting a 20 MHz channel (rtw8922a_set_channel_help, _mac, _bb, _rf, and
//! the path set-up of rtw8922a_bb_cfg_txrx_path), in the single link mode
//! MLO_2_PLUS_0_1RF: PHY0 and MAC band 0 drive both radios.
//!
//! Not done: the calibrations and the transmit power tables (the baseband table's values stay).

use crate::gainreg;
use crate::{Chip, Fail};
use rtw8922a::channel::{BbGain, Chan, RxGain, CCK_FILTER, CCK_FILTER_14, PWR_COMP_2SS, SCO_BARKER, SCO_CCK};
use rtw8922a::regs::*;

impl Chip {
    /// Writes a baseband field of PHY0 (rtw89_phy_write32_idx for PHY0).
    fn bb(&self, addr: u32, mask: u32, v: u32) {
        self.phy_mask(addr, mask, v)
    }

    /// rtw89_phy_read_full_rf_v2_a, or the direct window.
    pub fn rf_read(&self, path: usize, addr: u32) -> Result<u32, Fail> {
        if addr & RTW89_RF_ADDR_ADSEL_MASK != 0 {
            return Ok(self.phy_read(self.rf_direct(path, addr)) & RFREG_MASK);
        }
        let (status, ctl) = if path == 0 { (0x2C24, 0x2ADC) } else { (0x2D24, 0x2BDC) };
        self.phy_mask(ctl, B_HWSI_ADD_CTL_MASK, 1);
        let val = self.phy_poll(status, 4, |v| v & B_HWSI_VAL_BUSY == 0).and_then(|_| {
            self.phy_mask(ctl, B_HWSI_ADD_MASK, addr);
            self.phy_mask(ctl, B_HWSI_ADD_RD, 1);
            self.udelay(2);
            self.phy_poll(status, 4, |v| v & B_HWSI_VAL_RDONE != 0)
        });
        self.phy_mask(ctl, B_HWSI_ADD_POLL_MASK, 0);
        val.map(|_| self.phy_read(status) & RFREG_MASK)
    }

    /// rtw89_write_rf with a mask.
    fn rf_field(&self, path: usize, addr: u32, mask: u32, v: u32) -> Result<(), Fail> {
        let old = self.rf_read(path, addr)?;
        self.rf_write(path, addr, old & !mask | v << mask.trailing_zeros() & mask)
    }

    /// rtw89_mac_stop_sch_tx_v2 (all queues): returns what was enabled.
    fn stop_tx(&self, mac: u32) -> u32 {
        let reg = self.idx(R_BE_CTN_DRV_TXEN, mac);
        let en = self.r32(reg);
        self.w32(reg, en & !B_BE_CTN_TXEN_ALL_MASK);
        en
    }

    fn resume_tx(&self, mac: u32, en: u32) {
        let reg = self.idx(R_BE_CTN_DRV_TXEN, mac);
        self.w32(reg, self.r32(reg) & !B_BE_CTN_TXEN_ALL_MASK | en & B_BE_CTN_TXEN_ALL_MASK);
    }

    /// rtw89_mac_cfg_ppdu_status_be: the reception report of each PPDU.
    pub fn ppdu_status(&self, mac: u32, on: bool) {
        let reg = self.idx(R_BE_PPDU_STAT, mac);
        if !on {
            self.clr32(reg, B_BE_PPDU_STAT_RPT_EN);
            return;
        }
        self.mask32(R_BE_HW_PPDU_STATUS, B_BE_FWD_PPDU_STAT_MASK, 3);
        self.w32(
            reg,
            B_BE_PPDU_STAT_RPT_EN
                | B_BE_PPDU_MAC_INFO
                | B_BE_APP_RX_CNT_RPT
                | B_BE_APP_PLCP_HDR_RPT
                | B_BE_PPDU_STAT_RPT_CRC32
                | B_BE_PPDU_STAT_RPT_DMA,
        );
    }

    /// rtw8922a_hal_reset of one PHY and its MAC band (`enter`: stop; else
    /// restart with `tx_en` from the stop). `paths` are the radios of the
    /// PHY in the current mode (bit 0: A, bit 1: B).
    fn hal_reset(&self, phy: u32, paths: u32, five_ghz: bool, tx_en: &mut u32, enter: bool) {
        if enter {
            *tx_en = self.stop_tx(phy);
            self.ppdu_status(phy, false);
            self.dfs(phy, false);
            self.tssi_cont(paths, false);
            self.adc(paths, false);
            self.udelay(40);
            // rtw8922a_bb_reset_en(false).
            self.phy_mask_at(R_RXCCA_BE1, B_RXCCA_BE1_DIS, 1, phy);
            self.phy_mask_at(R_PD_CTRL, B_PD_HIT_DIS, 1, phy);
            self.udelay(1);
            self.phy_mask_at(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0, phy);
        } else {
            self.ppdu_status(phy, true);
            self.adc(paths, true);
            self.dfs(phy, true);
            self.tssi_cont(paths, true);
            self.phy_mask_at(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1, phy);
            if !five_ghz {
                self.phy_mask_at(R_RXCCA_BE1, B_RXCCA_BE1_DIS, 0, phy);
            }
            self.phy_mask_at(R_PD_CTRL, B_PD_HIT_DIS, 0, phy);
            self.resume_tx(phy, *tx_en);
        }
    }

    fn dfs(&self, phy: u32, on: bool) {
        for ofst in [0, 0x100] {
            self.phy_mask_at(0x2800 + ofst, 1 << 1, on as u32, phy);
        }
    }

    fn tssi_cont(&self, paths: u32, on: bool) {
        for (path, reg) in [R_TSSI_PWR_P0, R_TSSI_PWR_P1].into_iter().enumerate() {
            if paths & 1 << path != 0 {
                self.bb(reg, B_TSSI_CONT_EN, !on as u32);
            }
        }
    }

    fn adc(&self, paths: u32, on: bool) {
        // A set bit stops the path's ADC FIFO.
        let v = (self.phy_read(R_ADC_FIFO_V1) & B_ADC_FIFO_EN_V1) >> B_ADC_FIFO_EN_V1.trailing_zeros();
        self.bb(R_ADC_FIFO_V1, B_ADC_FIFO_EN_V1, if on { v & !paths } else { v | paths });
    }

    /// rtw8922a_tssi_reset, both paths.
    fn tssi_reset(&self) {
        for (reg, mask) in [(R_TXPWR_RSTA, B_TXPWR_RSTA), (R_TXPWR_RSTB, B_TXPWR_RSTB)] {
            self.bb(reg, mask, 0);
            self.bb(reg, mask, 1);
        }
    }

    /// rtw8922a_set_syn01: the synthesizers, path A only (`both` false) or
    /// both.
    fn syn(&self, both: bool) -> Result<(), Fail> {
        if self.cv == CHIP_CAV as u8 {
            for v in [3, 2, 3] {
                self.rf_field(0, RR_POW, RR_POW_SYN, v)?;
            }
            if both {
                for v in [3, 2, 3] {
                    self.rf_field(1, RR_POW, RR_POW_SYN, v)?;
                }
            } else {
                self.rf_field(1, RR_POW, RR_POW_SYN, 0)?;
            }
        } else {
            self.rf_field(0, RR_POW, RR_POW_SYN_V1, 0xF)?;
            self.rf_field(1, RR_POW, RR_POW_SYN_V1, if both { 0xF } else { 0 })?;
        }
        Ok(())
    }

    /// rtw8922a_rfk_mlo_ctrl: the synthesizers of the mode, then the
    /// calibration table (the first: nothing is calibrated) of both paths.
    fn rfk_mlo_ctrl(&self, both_syn: bool) -> Result<(), Fail> {
        self.syn(both_syn)?;
        // rtw8922a_chlk_ktbl_sel, table 0.
        for (path, coef, cfir) in [(0, R_COEF_SEL, R_CFIR_LUT), (1, R_COEF_SEL_C1, R_CFIR_LUT_C1)] {
            self.bb(coef, B_COEF_SEL_EN, 1);
            self.bb(coef, B_COEF_SEL_IQC_V1, 0);
            self.bb(coef, B_COEF_SEL_MDPD_V1, 0);
            self.rf_field(path, RR_MODOPT, RR_TXG_SEL, 0x4)?;
            let v = self.phy_read(coef) & 1;
            self.bb(cfir, B_CFIR_LUT_G3, v);
            let v = (self.phy_read(coef) >> 1) & 1;
            self.bb(cfir, B_CFIR_LUT_G5, v);
        }
        Ok(())
    }

    /// rtw8922a_rfk_hw_init (MLO 1+1, the start mode): synthesizers and the
    /// crystal PLL.
    pub fn rfk_hw_init(&self) -> Result<(), Fail> {
        self.rfk_mlo_ctrl(true)?;
        for (reg, or, and) in [(XTAL_SI_PLL_1, 0xF8, 0xFF), (XTAL_SI_APBT, 0, !0x60), (XTAL_SI_XTAL_PLL, 0x38, 0xFF)] {
            let v = self.xtal_si_r(reg)?;
            self.xtal_si_w(reg, (v | or) & and, 0xFF)?;
        }
        Ok(())
    }

    /// rtw8922a_set_channel_mac at 20 MHz.
    fn set_channel_mac(&self, c: Chan) {
        self.w8(R_BE_WMAC_RFMOD, self.r8(R_BE_WMAC_RFMOD) as u32 & !B_BE_WMAC_RFMOD_MASK | BE_WMAC_RFMOD_20M);
        self.w32(R_BE_TX_SUB_BAND_VALUE, 1 << B_BE_PRI20_BITMAP_MASK.trailing_zeros());
        self.clr8(R_BE_TXRATE_CHK, B_BE_BAND_MODE | B_BE_CHECK_CCK_EN | B_BE_RTS_LIMIT_IN_OFDM6);
        self.set8(R_BE_TXRATE_CHK, if c.five_ghz { B_BE_CHECK_CCK_EN | B_BE_RTS_LIMIT_IN_OFDM6 } else { B_BE_BAND_MODE });
        self.mask32(R_BE_PREBKF_CFG_1, B_BE_SIFS_MACTXEN_T1_MASK, 0x3F);
        self.mask32(R_BE_MUEDCA_EN, B_BE_SIFS_MACTXEN_TB_T1_MASK, 0x3E);
    }

    /// rtw8922a_set_gain for one path.
    fn set_gain(&self, c: Chan, g: &BbGain, path: usize) {
        let band = c.gain_band();
        let ofst = 0x400 * path as u32;
        let set = |regs: &[[(u32, u32); 2]], values: &[u8]| {
            for (r, &v) in regs.iter().zip(values) {
                let (reg, mask) = r[c.five_ghz as usize];
                // The gains are s8: sign extended into the wider fields.
                self.bb(reg + ofst, mask, v as i8 as u32);
            }
        };
        set(&gainreg::LNA, &g.lna[band][0][path]);
        set(&gainreg::TIA, &g.tia[band][0][path]);
        set(&gainreg::LNA_OP1DB, &g.lna_op1db[band][0][path]);
        set(&gainreg::TIA_LNA_OP1DB, &g.tia_lna_op1db[band][0][path]);
        // rpl_comp_bw160, _bw80, _bw40, _bw20: consecutive bytes from 0x41E8.
        let rpl = g.rpl_160[band][path]
            .iter()
            .enumerate()
            .map(|(i, &v)| (0x41E9 + i as u32, v))
            .chain(g.rpl_80[band][path].iter().enumerate().map(|(i, &v)| (0x41F4 + i as u32, v)))
            .chain(g.rpl_40[band][path].iter().enumerate().map(|(i, &v)| (0x41F2 + i as u32, v)))
            .chain([(0x41F1, g.rpl_20[band][path])]);
        for (at, v) in rpl {
            self.bb((at & !3) + ofst, 0xFF << (8 * (at & 3)), v as u32);
        }
    }

    /// rtw8922a_set_rx_gain_normal for one path.
    fn set_factory_gain(&self, c: Chan, g: &RxGain, path: usize) {
        if !c.five_ghz {
            // One register for both paths, as in rtw89: path B's stays.
            let (bias, level) = g.cck(path);
            self.bb(R_MGAIN_BIAS, B_MGAIN_BIAS_BW20, bias);
            self.bb(R_MGAIN_BIAS, B_MGAIN_BIAS_BW40, bias);
            self.bb(R_CCK_RPL_OFST, B_CCK_RPL_OFST, level);
        }
        let ofst = 0x400 * path as u32;
        let (rssi, [v1, v2, v3]) = g.ofdm(path, c.gain_band());
        self.bb(0x40C8 + ofst, 0xFF00_0000, rssi);
        self.bb(0x41E8 + ofst, 0xFF, v1);
        self.bb(0x41F8 + ofst, 0xFF, v2);
        self.bb(0x41F8 + ofst, 0xFF00, v3);
        self.bb(0x41F8 + ofst, 0xFF_0000, v1);
        self.bb(0x4208 + ofst, 0xFF_0000, v2);
        self.bb(0x4208 + ofst, 0xFF00_0000, v3);
    }

    /// rtw8922a_set_channel_bb at 20 MHz (no spur to notch out).
    fn set_channel_bb(&self, c: Chan, g: &BbGain) {
        if !c.five_ghz {
            let i = c.num as usize - 1;
            self.bb(R_BK_FC0INV, B_BK_FC0INV, SCO_BARKER[i]);
            self.bb(R_CCK_FC0INV, B_CCK_FC0INV, SCO_CCK[i]);
        }
        // ctrl_ch.
        self.set_gain(c, g, 0);
        self.set_gain(c, g, 1);
        for reg in [0x4160, 0x4560] {
            self.bb(reg, 1 << 26, !c.five_ghz as u32);
        }
        if let Some(f) = &g.factory {
            self.set_factory_gain(c, f, 0);
            self.set_factory_gain(c, f, 1);
        }
        self.bb(R_FC0, B_FC0, c.freq as u32);
        self.bb(R_FC0INV_SBW, B_FC0_INV, c.sco());
        if !c.five_ghz {
            let words = if c.num == 14 { &CCK_FILTER_14 } else { &CCK_FILTER };
            let regs = [
                (R_PCOEFF01, B_PCOEFF01),
                (R_PCOEFF23, B_PCOEFF23),
                (R_PCOEFF45, B_PCOEFF45),
                (R_PCOEFF67, B_PCOEFF67),
                (R_PCOEFF89, B_PCOEFF89),
                (R_PCOEFFAB, B_PCOEFFAB),
                (R_PCOEFFCD, B_PCOEFFCD),
                (R_PCOEFFEF, B_PCOEFFEF),
            ];
            for ((reg, mask), &v) in regs.into_iter().zip(words) {
                self.bb(reg, mask, v);
            }
        }
        self.bb(R_MAC_PIN_SEL, B_CH_IDX_SEG0, c.chan_idx() as u32);
        // ctrl_bw, 20 MHz.
        self.bb(R_ANT_CHBW, B_CHBW_BW, 0);
        self.bb(R_FC0INV_SBW, B_SMALLBW, 0);
        self.bb(R_ANT_CHBW, B_CHBW_PRICH, 0);
        self.bb(R_DAC_CLK, B_DAC_CLK, 1);
        self.bb(R_GAIN_MAP0, B_GAIN_MAP0_EN, 0);
        self.bb(R_GAIN_MAP1, B_GAIN_MAP1_EN, 0);
        self.bb(R_FC0, B_BW40_2XFFT, 0);
        // ctrl_cck_en.
        let cck = !c.five_ghz;
        self.bb(R_RXCCA_BE1, B_RXCCA_BE1_DIS, !cck as u32);
        self.bb(R_UPD_CLK_ADC, B_ENABLE_CCK, cck as u32);
        self.bb(R_PD_ARBITER_OFF, B_PD_ARBITER_OFF, !cck as u32);
        // spur_elimination with no spur.
        self.bb(R_S0S1_CSI_WGT, B_S0S1_CSI_WGT_EN, 0);
        for reg in [0x41A0, 0x41AC, 0x45A0, 0x45AC] {
            self.bb(reg, 0x1000, 0);
        }
        self.bb(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1);
        self.tssi_reset();
    }

    /// rtw8922a_ctl_band_ch_bw: channel and band in both radios' RF18.
    fn set_channel_rf(&self, c: Chan) -> Result<(), Fail> {
        let mut rf18 = [[0; 2]; 2];
        for (path, r) in rf18.iter_mut().enumerate() {
            *r = [self.rf_read(path, RR_CFGCH)?, self.rf_read(path, RR_CFGCH_V1)?];
        }
        let mut val = (c.num as u32) << RR_CFGCH_CH.trailing_zeros() & RR_CFGCH_CH;
        if c.five_ghz {
            val |= CFGCH_BAND1_5G << RR_CFGCH_BAND1.trailing_zeros() | CFGCH_BAND0_5G << RR_CFGCH_BAND0.trailing_zeros();
        }
        val |= CFGCH_BW_V2_20M << RR_CFGCH_BW_V2.trailing_zeros() & RR_CFGCH_BW_V2;
        for (path, r) in rf18.iter().enumerate() {
            for (addr, &old) in [RR_CFGCH, RR_CFGCH_V1].iter().zip(r) {
                let v = old & !(RR_CFGCH_BAND1 | RR_CFGCH_BW_V2 | RR_CFGCH_BAND0 | RR_CFGCH_CH) | val;
                self.rf_write(path, *addr, v)?;
                self.udelay(100);
            }
        }
        if self.cv == CHIP_CAV as u8 {
            let lut = if c.five_ghz { 0x0C190 } else { 0x0C990 };
            for (reg, v) in [(RR_LUTWE, 0x80000), (RR_LUTWA, 0x3), (RR_LUTWD1, lut), (RR_LUTWD0, 0xEBE38), (RR_LUTWE, 0)] {
                self.rf_write(0, reg, v)?;
            }
        }
        Ok(())
    }

    /// The channel, with rtw8922a_set_channel_help around it.
    pub fn set_channel(&self, c: Chan, gain: &BbGain) -> Result<(), Fail> {
        // pre_set_channel_bb and _rf for PHY0.
        self.phy_mask(R_DBCC, B_DBCC_EN, 0);
        for v in [0x6180, 0xBBAB, 0xABA9, 0xEBA9, 0xEAA9] {
            self.phy_mask(R_EMLSR, B_EMLSR_PARM, v);
        }
        self.syn(false)?;
        justdrv::sleep_ms(1);
        let mut tx_en = 0;
        self.hal_reset(0, 3, c.five_ghz, &mut tx_en, true);
        self.set_channel_mac(c);
        self.set_channel_bb(c, gain);
        let rf = self.set_channel_rf(c);
        self.hal_reset(0, 3, c.five_ghz, &mut tx_en, false);
        // post_set_channel_bb: digital power compensation, then the mode.
        for base in [R_BE_LTPC_T0_PATH0, R_BE_LTPC_T0_PATH1] {
            for (i, &v) in PWR_COMP_2SS.iter().enumerate() {
                self.phy_write(base + 4 * i as u32, if c.five_ghz { v } else { 0 });
            }
        }
        self.ctrl_mlo(true);
        self.rfk_mlo_ctrl(false)?;
        rf
    }

    /// rtw8922a_bb_cfg_txrx_path: transmit and receive on both paths, two
    /// streams.
    pub fn cfg_txrx_path(&self, five_ghz: bool) {
        let mut en = [0; 2];
        // hal_reset of both bands around it (MLO 1+1: one radio each).
        for phy in 0..2 {
            self.hal_reset(phy, 1 << phy, five_ghz, &mut en[phy as usize], true);
        }
        for phy in 0..2 {
            // ctrl_tx_path_tmac, paths A and B.
            self.phy_mask_at(R_MAC_SEL, B_MAC_SEL, 0, phy);
            for (i, v) in
                [0x21C8_6900, 0x00E4_E433, 0x3939_0CC9, 0x4E43_3240, 0x90CC_900E, 0x0024_0393, 0x201C_8600].into_iter().enumerate()
            {
                self.w32(self.idx(0x11A00 + 4 * i as u32, phy), v);
            }
            // ctrl_rx_path_tmac, then cfg_rx_nss_limit twice as rtw89.
            self.phy_mask_at(R_ANT_CHBW, B_ANT_RX_SG0, 0, phy);
            self.phy_mask_at(R_ANT_CHBW, B_ANT_RX_SG0, 3, phy);
            self.phy_mask_at(R_FC0INV_SBW, B_RX_1RCCA, 3, phy);
            self.rx_nss2(phy);
            self.tssi_reset();
            self.rx_nss2(phy);
        }
        for phy in 0..2 {
            self.hal_reset(phy, 1 << phy, five_ghz, &mut en[phy as usize], false);
        }
    }

    fn rx_nss2(&self, phy: u32) {
        for (reg, mask, v) in [
            (R_BRK_R, B_HTMCS_LMT, 1),
            (R_BRK_R, B_VHTMCS_LMT, 1),
            (R_BRK_HE, B_N_USR_MAX, HE_N_USER_MAX_8922A),
            (R_BRK_HE, B_NSS_MAX, 1),
            (R_BRK_HE, B_TB_NSS_MAX, 1),
            (R_BRK_EHT, B_RXEHT_NSS_MAX, 1),
            (R_BRK_RXEHT, B_RXEHTTB_NSS_MAX, 1),
            (R_BRK_RXEHT, B_RXEHT_N_USER_MAX, HE_N_USER_MAX_8922A),
        ] {
            self.phy_mask_at(reg, mask, v, phy);
        }
    }
}
