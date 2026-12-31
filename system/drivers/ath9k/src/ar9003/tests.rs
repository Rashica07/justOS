//! Host tests of the AR9485, AR9462 and AR9565. The sums come from the headers, the I/Q
//! corrections from `ar9003_hw_calc_iq_corr` compiled and run on its own.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cell::RefCell;

use super::calib::{replace_outlier, rx_coefficients, tx_correction};
use super::eeprom::{restore, Powers};
use super::hw::{cck_spur, channel_word, ofdm_spur, Ath};
use super::mac::{rx_status, tx_descriptor, tx_status, RXS_WORDS, TXS_WORDS};
use super::{board, regs as a, tables, templates as t, Model};
use crate::mac::{Series, TxStatus};
use crate::rate::HT;
use crate::{ms, r, Fail, Io};

#[test]
fn tables_match_the_header() {
    fn check<const N: usize>(t: &[[u32; N]], rows: usize, sum: u32) {
        assert_eq!(t.len(), rows);
        assert_eq!(t.iter().flatten().fold(0u32, |a, &v| a.wrapping_add(v)), sum);
    }
    check(&tables::AR9485_1_1, 16, 0x3e58_0a11);
    check(&tables::AR9485_1_1_BASEBAND_CORE, 133, 0x6164_9d12);
    check(&tables::AR9485_1_1_BASEBAND_POSTAMBLE, 35, 0x715f_8b8d);
    check(&tables::AR9485_1_1_RADIO_CORE, 61, 0x6e96_bd91);
    check(&tables::AR9485_COMMON_RX_GAIN_1_1, 134, 0xe5c7_93c5);
    check(&tables::AR9485MODES_HIGH_OB_DB_TX_GAIN_1_1, 90, 0xef1c_05f2);
    check(&tables::AR9331_1P1_MAC_POSTAMBLE, 8, 0x931a_1f20);
    check(&tables::AR9485_1_1_PLL_ON_CDR_ON_CLKREQ_DISABLE_L1, 3, 0x180d_d44e);
    check(&tables::AR9462_2P0_MAC_CORE, 159, 0xbc07_2c7d);
    check(&tables::AR9462_2P0_BASEBAND_CORE, 146, 0x73a2_62fc);
    check(&tables::AR9462_2P0_BASEBAND_POSTAMBLE, 55, 0x1f44_bbb2);
    check(&tables::AR9462_2P0_RADIO_CORE, 54, 0xb723_2f81);
    check(&tables::AR9462_2P0_RADIO_POSTAMBLE, 4, 0x459b_19b4);
    check(&tables::AR9462_2P0_RADIO_POSTAMBLE_SYS2ANT, 3, 0x1597_af8c);
    check(&tables::AR9462_2P0_SOC_PREAMBLE, 4, 0x00a2_57bd);
    check(&tables::AR9462_2P0_SOC_POSTAMBLE, 1, 0x0000_70dc);
    check(&tables::AR9462_2P0_COMMON_RX_GAIN, 256, 0xebf2_23a7);
    check(&tables::AR9462_2P0_COMMON_MIXED_RX_GAIN, 256, 0x401b_7cc0);
    check(&tables::AR9462_2P0_BASEBAND_CORE_MIX_RXGAIN, 1, 0x0a2e_0b63);
    check(&tables::AR9462_2P0_BASEBAND_POSTAMBLE_MIX_RXGAIN, 6, 0xbe24_0c66);
    check(&tables::AR9462_2P0_BASEBAND_POSTAMBLE_5G_XLNA, 1, 0x3ed4_ec80);
    check(&tables::AR9462_2P0_MODES_LOW_OB_DB_TX_GAIN, 65, 0x7ca8_bbaa);
    check(&tables::AR9462_2P0_MODES_HIGH_OB_DB_TX_GAIN, 65, 0x1aeb_5268);
    check(&tables::AR9462_2P0_MODES_MIX_OB_DB_TX_GAIN, 59, 0xf024_7008);
    check(&tables::AR9462_2P0_PCIEPHY_CLKREQ_DISABLE_L1, 3, 0x1831_5cce);
    check(&tables::AR9462_2P1_MAC_CORE, 159, 0xbc07_2c9d);
    check(&tables::AR9462_2P1_BASEBAND_POSTAMBLE, 55, 0x1f44_bbb2);
    check(&tables::AR9462_2P1_SOC_PREAMBLE, 4, 0x00a2_5fbd);
    check(&tables::AR9300COMMON_WO_XLNA_RX_GAIN_TABLE_2P2, 256, 0x8568_ce06);
    check(&tables::AR9565_1P0_BASEBAND_CORE, 137, 0xb35d_c746);
    check(&tables::AR9565_1P0_BASEBAND_POSTAMBLE, 42, 0x327c_75fd);
    check(&tables::AR9565_1P0_RADIO_CORE, 40, 0x53fe_38c3);
    check(&tables::AR9565_1P1_RADIO_POSTAMBLE, 5, 0x892e_fed4);
    check(&tables::AR9565_1P0_COMMON_RX_GAIN_TABLE, 259, 0x4452_4d07);
    check(&tables::AR9565_1P0_MODES_LOW_OB_DB_TX_GAIN_TABLE, 56, 0xe338_c230);
    check(&tables::AR9565_1P0_PCIEPHY_CLKREQ_DISABLE_L1, 3, 0x1831_4cce);
}

/// A block as the EEPROM holds it, first byte first.
fn block(code: u8, reference: u8, data: &[u8]) -> Vec<u8> {
    let n = data.len();
    let mut b = Vec::from([code << 5 | reference & 0x1f, (reference & 0x20) << 2 | (n >> 4) as u8 & 0x7f, (n << 4) as u8, 0]);
    b.extend(data);
    b.extend(data.iter().fold(0u16, |s, &v| s + v as u16).to_le_bytes());
    b
}

/// Memory read downwards from `TOP`, erased after the blocks.
const TOP: u32 = 0xfff;
fn memory(blocks: &[Vec<u8>]) -> impl Fn(u32) -> Result<u8, Fail> {
    let m = blocks.concat();
    move |at| Ok(m.get((TOP - at) as usize).copied().unwrap_or(0xff))
}

#[test]
fn eeprom_blocks() {
    assert!(restore(TOP, 1088, memory(&[])).unwrap().is_none());
    // The address, two bytes in, over the first template.
    let reference = t::TEMPLATES[0][t::TEMPLATE_VERSION];
    let mac = [0x00, 0x03, 0x7f, 0x11, 0x22, 0x33];
    let change = [&[t::MAC_ADDR as u8, 6][..], &mac].concat();
    let first = block(3, reference, &change);
    let e = restore(TOP, 1088, memory(&[first.clone()])).unwrap().unwrap();
    assert_eq!(e.mac(), mac);
    assert_eq!(e.u8(t::MAC_ADDR + 6), t::TEMPLATES[0][t::MAC_ADDR + 6]);

    // A later block, on what there is so far, wins; one with a wrong
    // checksum counts for nothing.
    let mut wrong = block(3, 0, &[t::MAC_ADDR as u8 + 5, 1, 0x55]);
    *wrong.last_mut().unwrap() ^= 1;
    let later = block(3, 0, &[t::MAC_ADDR as u8 + 4, 1, 0x44]);
    let e = restore(TOP, 1088, memory(&[first, wrong, later])).unwrap().unwrap();
    assert_eq!(e.mac(), [0x00, 0x03, 0x7f, 0x11, 0x44, 0x33]);

    // A reference nobody knows, and a change past the end.
    assert!(restore(TOP, 1088, memory(&[block(3, 63, &change)])).is_err());
    assert!(restore(TOP, 1088, memory(&[block(3, reference, &[250, 0, 250, 0, 250, 0, 250, 0, 250, 1, 7])])).unwrap().is_none());
}

#[test]
fn power_words() {
    let p = Powers { ofdm: [1, 2, 3, 4], cck: [5, 6, 7, 8], ht20: core::array::from_fn(|n| 10 + n as u8) };
    let at: BTreeMap<u32, u32> = board::power_registers(&p).into_iter().collect();
    // AR_PHY_POWER_TX_RATE(n) is 0xa3c0 + 4n.
    assert_eq!(at.len(), 12);
    assert_eq!(at[&0xa3c0], 0x0101_0101);
    assert_eq!(at[&0xa3c4], 0x0403_0201);
    assert_eq!(at[&0xa3cc], 0x0807_0605);
    assert_eq!(at[&0xa3d0], 0x0d0c_0b0a);
}

#[test]
fn descriptors_and_status() {
    let mut series = [Series { rate: HT[0], tries: 0 }; 4];
    series[0] = Series { rate: HT[7], tries: 3 };
    let d = tx_descriptor(Model::Ar9485.descriptor_words(), 0x1234_5000, 100, 104, &series, false, 1, 0x2a);
    // Atheros, transmit, control, queue 0, 23 words.
    assert_eq!(d[0], 0x168c_c017);
    let words = Model::Ar9565 { later: true }.descriptor_words();
    assert_eq!(tx_descriptor(words, 0x1234_5000, 100, 104, &series, false, 1, 0x2a)[0], 0x168c_c018);
    assert_eq!(d[2], 0x1234_5000);
    assert_eq!(ms(d[3], a::AR_BufLen), 104);
    let sum = d[..10].iter().fold(0u32, |s, &v| s.wrapping_add(v));
    assert_eq!(d[10], 0x2a << 16 | (sum >> 16).wrapping_add(sum & 0xffff) & 0xffff);
    assert_eq!(d[11] & a::AR_FrameLen, 104);
    assert_eq!(ms(d[13], a::AR_XmitDataTries0), 3);
    assert_eq!(ms(d[14], a::AR_XmitRate0), HT[7].code as u32);

    let mut s = [0u32; TXS_WORDS];
    assert_eq!(tx_status(&s), None);
    s[0] = 0x168c_8000;
    s[1] = 0x2a << 16;
    s[3] = 2 << 8;
    s[8] = 1 | 1 << 21;
    assert_eq!(tx_status(&s), Some((0x2a, TxStatus { acked: true, series: 1, failures: 2 })));

    let mut s = [0u32; RXS_WORDS];
    assert!(rx_status(&s).is_none());
    s[0] = 0x168c_0000;
    s[2] = 260;
    s[5] = 0xf0 << 24;
    s[11] = 3;
    let st = rx_status(&s).unwrap();
    assert_eq!((st.len, st.rssi, st.good, st.more), (260, -16, true, false));
}

#[test]
fn channels_and_spurs() {
    // Channel 1: 2412 * 4 / 120 = 80.4.
    assert_eq!(channel_word(2412), 80 << 17 | 52428);
    assert_eq!(channel_word(2400), 80 << 17);
    assert_eq!(cck_spur(0), 0);
    assert_eq!(cck_spur(5), 238_312);
    assert_eq!(cck_spur(-5), 0x10_0000 - 238_312);
    assert_eq!(ofdm_spur(5), (232, 0x4_0000, 16));
    assert_eq!(ofdm_spur(-5), (0x400 - 232, 0xc_0000, 0x80 - 17));
}

#[test]
fn iq_corrections() {
    for (words, want) in [
        ([0xc762_9f51, 0x56f, 0xd4f3_5707, 0x6a3e, 0x870d_70fd, 0xf4d6], 1128),
        ([0x6646_bf86, 0xf7ef, 0x3c02_45f6, 0x7adf, 0xf012_0107, 0xf3c5], 7082),
        ([0xb051_bf35, 0xef1f, 0x36f8_84dc, 0x7a1f, 0x7400_0f03, 0xfe97], 640),
        ([0xd579_9f8e, 0xcde, 0xc10e_b782, 0x459f, 0xdd0b_4fde, 0xf335], -3496),
        ([0x8f79_c03a, 0xf8ef, 0x27fd_d701, 0x725f, 0xba0e_10bf, 0xe97], -1002),
    ] {
        assert_eq!(tx_correction(&words), Some(want));
    }
    assert_eq!(tx_correction(&[0; 6]), None);
    assert_eq!(tx_correction(&[u32::MAX; 6]), None);

    let mut v = [3, 4, 30, 5];
    replace_outlier(&mut v, 11);
    assert_eq!(v, [3, 4, 4, 5]);
    let mut v = [3, 4, 10, 5];
    replace_outlier(&mut v, 11);
    assert_eq!(v, [3, 4, 10, 5]);

    // Equal powers and no correlation: nothing to correct.
    assert_eq!(rx_coefficients(1 << 20, 1 << 20, 0), Some((0, 0)));
    // Correlation 5 of the scale, either sign; I a sixteenth stronger.
    assert_eq!(rx_coefficients(1 << 20, 1 << 20, 5 << 12), Some((0x7b, 0)));
    assert_eq!(rx_coefficients(1 << 20, 1 << 20, (5u32 << 12).wrapping_neg()), Some((5, 0)));
    assert_eq!(rx_coefficients(17 << 16, 1 << 20, 0), Some((0, 4)));
    assert_eq!(rx_coefficients(100, 0, 9), None);
}

/// An idle chip: registers read back, except the bits the hardware clears,
/// and an EEPROM with the first template and an address.
struct Chip {
    regs: RefCell<BTreeMap<u32, u32>>,
    eeprom: Vec<u8>,
    /// The offset calibration never ends.
    stuck: bool,
    /// Version and revision, as AR_SREV has them.
    srev: u32,
    /// Bytes mapped.
    window: usize,
}

const MAC: [u8; 6] = [0x00, 0x03, 0x7f, 0x11, 0x22, 0x33];

fn chip(stuck: bool) -> Chip {
    let change = [&[t::MAC_ADDR as u8, 6][..], &MAC].concat();
    let eeprom = block(3, t::TEMPLATES[0][t::TEMPLATE_VERSION], &change);
    Chip { regs: RefCell::default(), eeprom, stuck, srev: 0x240 << 12 | 1 << 8, window: Model::from_pci(0x168c, 0x32).unwrap().1 }
}

impl Io for Chip {
    fn read(&self, reg: u32) -> u32 {
        assert!((reg as usize) < self.window, "{reg:#x}");
        let v = self.regs.borrow().get(&reg).copied().unwrap_or(0);
        match reg {
            r::AR_SREV => self.srev | 0xff,
            r::AR_RTC_STATUS => r::AR_RTC_STATUS_ON,
            a::AR_PHY_AGC_CONTROL if self.stuck => v,
            a::AR_PHY_AGC_CONTROL => v & !(a::AR_PHY_AGC_CONTROL_CAL | a::AR_PHY_AGC_CONTROL_NF),
            a::AR_PHY_TIMING4 => v & !a::AR_PHY_TIMING4_DO_CAL,
            a::AR_PHY_RFBUS_GRANT => a::AR_PHY_RFBUS_GRANT_EN,
            _ if reg == a::AR_EEPROM_STATUS_DATA => {
                // The word whose offset was read last.
                let w = self.regs.borrow().get(&0xffff_ffff).copied().unwrap_or(0);
                let byte = |at: u32| self.eeprom.get(a::AR9300_BASE_ADDR_4K.wrapping_sub(at) as usize).copied().unwrap_or(0xff) as u32;
                byte(w * 2) | byte(w * 2 + 1) << 8
            }
            _ if (r::AR5416_EEPROM_OFFSET..r::AR5416_EEPROM_OFFSET + 0x2000).contains(&reg) => {
                self.regs.borrow_mut().insert(0xffff_ffff, (reg - r::AR5416_EEPROM_OFFSET) >> r::AR5416_EEPROM_S);
                0
            }
            _ => v,
        }
    }
    fn write(&self, reg: u32, value: u32) {
        assert!((reg as usize) < self.window, "{reg:#x}");
        self.regs.borrow_mut().insert(reg, value);
    }
    fn delay_us(&self, _us: u32) {}
}

#[test]
fn attach_reset_and_channel_change() {
    let mut ath = Ath::attach(chip(false), true).unwrap();
    assert_eq!(ath.mac, MAC);
    ath.reset(2437).unwrap();
    let word = |freq| channel_word(freq) << 2 | 3 << 30;
    assert_eq!(ath.io.read(a::AR_PHY_65NM_CH0_SYNTH7), word(2437));
    assert_eq!(ath.io.read(a::AR_PHY_ACTIVE), a::AR_PHY_ACTIVE_EN);
    assert_eq!(ath.io.read(r::AR_STA_ID0), u32::from_le_bytes([0x00, 0x03, 0x7f, 0x11]));
    ath.change_channel(2412).unwrap();
    assert_eq!(ath.io.read(a::AR_PHY_65NM_CH0_SYNTH7), word(2412));
    ath.periodic(true, true).unwrap();

    let mut ath = Ath::attach(chip(true), false).unwrap();
    assert_eq!(ath.reset(2437).unwrap_err().0, "offset calibration does not end");
}

/// An AR9565 with spurs at 2437 and 2442 MHz.
fn chip_9565(revision: u32) -> Chip {
    let spurs = [(t::SPUR_CHANS - t::MAC_ADDR - 6) as u8, 3, 137, 142, 0];
    let change = [&[t::MAC_ADDR as u8, 6][..], &MAC, &spurs].concat();
    let eeprom = block(3, t::TEMPLATES[0][t::TEMPLATE_VERSION], &change);
    Chip { regs: RefCell::default(), eeprom, stuck: false, srev: 0x2c0 << 12 | revision << 8, window: Model::from_pci(0x168c, 0x36).unwrap().1 }
}

#[test]
fn attach_and_reset_of_the_ar9462() {
    for revision in [2, 3] {
        let mut chip = chip(false);
        (chip.srev, chip.window) = (0x280 << 12 | revision << 8, Model::from_pci(0x168c, 0x34).unwrap().1);
        let mut ath = Ath::attach(chip, true).unwrap();
        assert_eq!(ath.model, Model::Ar9462 { later: revision == 3 });
        assert_eq!((ath.tx_chainmask, ath.rx_chainmask), (3, 3));
        ath.reset(2437).unwrap();
        let io = &ath.io;
        assert_eq!(io.read(a::AR_PHY_65NM_CH0_SYNTH7), channel_word(2437) << 2 | 3 << 30);
        for mask in [a::AR_PHY_RX_CHAINMASK, a::AR_PHY_CAL_CHAINMASK, r::AR_SELFGEN_MASK] {
            assert_eq!(io.read(mask), 3, "{mask:#x}");
        }
        // Its own spur at 2440 MHz, with no spur in the EEPROM.
        assert_eq!(ms(io.read(a::AR_PHY_CCK_SPUR_MIT), a::AR_PHY_CCK_SPUR_MIT_USE_CCK_SPUR_MIT), 1);
        assert_eq!(ms(io.read(a::AR_PHY_CCK_SPUR_MIT), a::AR_PHY_CCK_SPUR_MIT_CCK_SPUR_FREQ), (3 << 19) / 11);
        // Nothing where the AR9485 has its baseband PLL.
        assert!(!io.regs.borrow().contains_key(&a::AR_CH0_BB_DPLL3));
        ath.change_channel(2412).unwrap();
        assert_eq!(ms(ath.io.read(a::AR_PHY_CCK_SPUR_MIT), a::AR_PHY_CCK_SPUR_MIT_USE_CCK_SPUR_MIT), 0);
        ath.periodic(true, true).unwrap();
    }
}

#[test]
fn attach_and_reset_of_the_ar9565() {
    for revision in [1, 2] {
        let mut ath = Ath::attach(chip_9565(revision), true).unwrap();
        assert_eq!(ath.model, Model::Ar9565 { later: revision == 2 });
        assert_eq!(ath.mac, MAC);
        assert_ne!(ath.io.read(a::AR_WA) & a::AR_WA_BIT22, 0);
        ath.reset(2437).unwrap();
        let io = &ath.io;
        assert_eq!(io.read(a::AR_PHY_65NM_CH0_SYNTH7), channel_word(2437) << 2 | 3 << 30);
        assert_eq!(io.read(a::AR_GLB_SWREG_DISCONT_MODE), 3);
        assert_ne!(io.read(a::AR_PHY_GLB_CONTROL) & a::AR_BTCOEX_CTRL_SPDT_ENABLE, 0);
        // The radio table is what differs between the two.
        assert_eq!(io.read(0x160ac), if revision == 2 { 0x2464_5808 } else { 0xa464_6c08 });
        // Nothing where only the AR9485 has its regulator and crystal.
        for other in [a::AR_PHY_PMU1, a::AR_PHY_PMU2, a::AR_CH0_XTAL] {
            let ours = tables::AR9565_1P0_RADIO_CORE.iter().any(|row| row[0] == other) || tables::AR9565_1P0_RADIO_POSTAMBLE.iter().any(|row| row[0] == other);
            assert!(ours || !io.regs.borrow().contains_key(&other), "{other:#x}");
        }
        // Both spurs are masked, and the filter is off on this channel.
        let (first, second) = (ofdm_spur(0).2, ofdm_spur(5).2);
        let mask = io.read(a::AR_PHY_PILOT_SPUR_MASK);
        assert_eq!(ms(mask, a::AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_A), first & 0x7f);
        assert_eq!(ms(mask, a::AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_B), second & 0x7f);
        assert_eq!(ms(io.read(a::AR_PHY_SPUR_REG), a::AR_PHY_SPUR_REG_EN_VIT_SPUR_RSSI), 1);
        ath.change_channel(2412).unwrap();
        ath.periodic(true, true).unwrap();
    }
}
