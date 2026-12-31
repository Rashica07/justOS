//! Transmit power: the MAC's power block (rtw89_phy_bb_wrap_init_be) and the
//! tables of a channel (rtw8922a_set_txpwr) for PHY0.

use crate::fwdl::FIRMWARE;
use crate::{Chip, Fail};
use rtw8922a::channel::Chan;
use rtw8922a::regs::*;
use rtw8922a::txpwr;

const MACIDS: u32 = 32;

impl Chip {
    /// rtw89_phy_bb_wrap_init_be: no power forced, no offsets, empty tables.
    pub fn bb_wrap_init(&self) {
        for i in 0..MACIDS {
            self.w32(R_BE_PWR_MACID_LMT_BASE + 4 * i, 0x0300_7F7F);
            self.w32(R_BE_PWR_MACID_PATH_BASE + 4 * i, 0x03C8_6000);
        }
        self.mask32(self.idx(R_BE_PWR_LISTEN_PATH, 1), B_BE_PWR_LISTEN_PATH_EN, 0x2);
        for a in (R_BE_PWR_BY_RATE..=R_BE_PWR_BY_RATE_END)
            .chain(R_BE_PWR_RU_LMT..=R_BE_PWR_RULMT_END)
            .chain(R_BE_PWR_RATE_OFST_CTRL..=R_BE_PWR_RATE_OFST_END)
            .step_by(4)
        {
            self.w32(a, 0);
        }
        for mac in 0..2 {
            for (reg, clear) in [
                (R_BE_PWR_FORCE_LMT, B_BE_PWR_FORCE_LMT_ON),
                (R_BE_PWR_BOOST, B_BE_PWR_FORCE_RATE_ON),
                (R_BE_PWR_OFST_RULMT, B_BE_PWR_FORCE_RU_ENON | B_BE_PWR_FORCE_RU_ON | B_BE_PWR_OFST_RULMT_DB),
                (
                    R_BE_PWR_FORCE_MACID,
                    B_BE_PWR_FORCE_MACID_DBM_ON | B_BE_PWR_FORCE_MACID_DBM_VAL | B_BE_PWR_FORCE_MACID_EN_VAL | B_BE_PWR_FORCE_MACID_EN_ON,
                ),
                (R_BE_PWR_COEX_CTRL, B_BE_PWR_FORCE_COEX_ON),
                (R_BE_PWR_RATE_CTRL, B_BE_FORCE_PWR_BY_RATE_EN | B_BE_PWR_OFST_BYRATE_DB),
                (R_BE_PWR_FTM_SS, 0x7),
                (R_BE_PWR_REF_CTRL, B_BE_PWR_OFST_LMT_DB),
                (R_BE_PWR_OFST_LMTBF, B_BE_PWR_OFST_LMTBF_DB),
                (R_BE_PWR_OFST_SW, B_BE_PWR_OFST_SW_DB),
            ] {
                self.clr32(self.idx(reg, mac), clear);
            }
            self.w32(self.idx(R_BE_PWR_FTM, mac), 0x00E4_E431);
            self.w32(self.idx(R_BE_PWR_RSSI_TARGET_LMT, mac), 0x0201_FE00);
            self.w32(self.idx(R_BE_PWR_TH, mac), 0x00FF_EC7E);
        }
    }

    /// rtw89_phy_ch_info_init_be.
    pub fn ch_info_init(&self) {
        self.phy_mask(R_CHINFO_SEG, B_CHINFO_SEG_LEN, 0);
        self.phy_mask(R_CHINFO_SEG, B_CHINFO_SEG, 0xF);
        self.phy_mask(R_CHINFO_DATA, B_CHINFO_DATA_BITMAP, 1);
        self.phy_both(R_CHINFO_ELM_SRC, B_CHINFO_ELM_BITMAP, 0x40303);
        self.phy_both(R_CHINFO_ELM_SRC, B_CHINFO_SRC, 0);
        self.phy_both(R_CHINFO_TYPE_SCAL, B_CHINFO_TYPE, 3);
        self.phy_both(R_CHINFO_TYPE_SCAL, B_CHINFO_SCAL, 0);
    }

    /// rtw8922a_set_txpwr on PHY0, without SAR and antenna gain: neither is
    /// known. An error means that nothing may be transmitted.
    pub fn set_txpwr(&self, c: Chan, rfe: u8) -> Result<(), Fail> {
        let w = txpwr::channel_words(FIRMWARE, rfe, c).ok_or(Fail("no transmit power table for the board's RFE type", rfe as u32))?;
        let table = |base: u32, v: &[u32]| {
            for (i, &v) in v.iter().enumerate() {
                self.w32(base + 4 * i as u32, v);
            }
        };
        table(R_BE_PWR_BY_RATE, &w.by_rate);
        self.w32(R_BE_PWR_RATE_OFST_CTRL, w.offset);
        self.phy_mask(R_BEDGE3, B_BEDGE_CFG, w.shape as u32);
        table(R_BE_PWR_LMT, &w.limit);
        table(R_BE_PWR_RU_LMT, &w.limit_ru);
        // set_txpwr_diff: 16 dBm in quarters on the first cut.
        let reference = if self.cv == CHIP_CAV as u8 { 16 << 2 } else { 0 };
        for path in [0, 0x100] {
            self.phy_mask(R_TXAGC_REF_DBM_P0 + path, B_TXAGC_OFDM_REF_DBM_P0, reference);
            self.phy_mask(R_TXAGC_REF_DBM_P0 + path, B_TXAGC_CCK_REF_DBM_P0, reference);
            self.phy_mask(R_TSSI_K_P0 + path, B_TSSI_K_OFDM_P0, 0x12);
        }
        // set_txpwr_ref.
        self.clr32(R_BE_PWR_REF_CTRL, B_BE_PWR_REF_CTRL_OFDM | B_BE_PWR_REF_CTRL_CCK);
        Ok(())
    }
}
