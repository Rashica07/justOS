//! Power, reset, the initialisation tables, the channel and the settings of
//! the MAC: `ath9k_hw_init` and `ath9k_hw_reset` of hw.c with the AR9002
//! parts of ar9002_hw.c, ar9002_phy.c and ar5008_phy.c.

use crate::calib::{self, NfHistory};
use crate::eeprom::{Eeprom, RatePowers};
use crate::{clr_bit, field, r, rmw, set_bit, sm, supported, tables, wait, Chip, Fail, Io, Res};

/// A key cache entry per station and group key; the driver clears them all
/// and never writes one (encryption is the kernel's).
const KEY_ENTRIES: u32 = 128;

/// AR_PHY(_n) of phy.h.
pub const fn phy(n: u32) -> u32 {
    r::AR_PHY_BASE + (n << 2)
}

/// The column of a five-column table used for 2.4 GHz, 20 MHz
/// (modesIndex 4).
pub(crate) const MODES_2G20: usize = 4;

/// AR_PHY_TIMING_CTRL4(0) of ar9002_phy.h (chain 1 is 0x1000 further).
pub const TIMING_CTRL4_0: u32 = 0x9920;

/// What is known of the card after [`Ath::attach`].
pub struct Ath<I: Io> {
    pub io: I,
    pub chip: Chip,
    pub rev: u32,
    pub eep: Eeprom,
    pub mac: [u8; 6],
    pub tx_chainmask: u8,
    pub rx_chainmask: u8,
    /// The kill switch: GPIO number and the level that means "off".
    pub rfkill: Option<(u32, u32)>,
    /// MHz of the channel tuned, 0 before the first reset.
    pub freq: u32,
    pub nf: NfHistory,
    pub cal: calib::Cal,
    /// The primary receive filter.
    pub rx_filter: u32,
    bssid: [u8; 6],
    aid: u16,
    power_on_done: bool,
    /// Ticks of the MAC clock per microsecond.
    clockrate: u32,
}

/// The centre frequency of 2.4 GHz channels 1 to 13.
pub fn frequency(channel: u8) -> Option<u32> {
    (1..=13).contains(&channel).then(|| 2407 + 5 * channel as u32)
}

/// `CHANSEL_2G`: the synthesizer word of a 2.4 GHz frequency, with
/// bMode and fracMode set (`ar9002_hw_set_channel`).
pub fn synth_word(old: u32, freq: u32) -> u32 {
    (old & 0xc000_0000) | (1 << 29) | (1 << 28) | (freq * 0x10000 / r::CHANSEL_DIV)
}

/// `ath9k_hw_get_delta_slope_vals`: mantissa and exponent.
pub fn delta_slope(coef_scaled: u32) -> (u32, u32) {
    let msb = 31 - coef_scaled.max(1).leading_zeros();
    let exp = 14 - (msb as i32 - r::COEF_SCALE_S as i32);
    let man = coef_scaled.wrapping_add(1 << (r::COEF_SCALE_S as i32 - exp - 1));
    (man >> (r::COEF_SCALE_S as i32 - exp), (exp - 16) as u32)
}

/// The pilot, channel and viterbi masks around a spur `bin` (kHz / 100 of
/// 312.5 kHz bins, `ar5008_hw_cmn_spur_mitigate`).
pub fn spur_masks(io: &impl Io, bin: i32) {
    let mut cur = -6000;
    let pilot = [r::AR_PHY_TIMING7, r::AR_PHY_TIMING8, r::AR_PHY_PILOT_MASK_01_30, r::AR_PHY_PILOT_MASK_31_60];
    let chan = [r::AR_PHY_TIMING9, r::AR_PHY_TIMING10, r::AR_PHY_CHANNEL_MASK_01_30, r::AR_PHY_CHANNEL_MASK_31_60];
    for i in 0..4 {
        let mut mask = 0u32;
        for bp in 0..30 {
            if cur > bin - 100 && cur < bin + 100 {
                mask |= 1 << bp;
            }
            cur += 100;
        }
        if i == 1 {
            cur += 100;
        }
        io.write(pilot[i], mask);
        io.write(chan[i], mask);
    }
    let mut m = [0u32; 123];
    let mut p = [0u32; 123];
    let mut v: i32 = 6100;
    for _ in 0..123 {
        if v > bin - 120 && v < bin + 120 {
            let amt = ((v - bin).abs() < 75) as u32;
            if v < 0 {
                m[(v / 100).unsigned_abs() as usize] = amt;
            } else {
                p[(v / 100) as usize] = amt;
            }
        }
        v -= 100;
    }
    // Sixteen two-bit fields from the top down.
    let pack = |a: &[u32; 123], idx: &[usize]| idx.iter().fold(0u32, |acc, &i| (acc << 2) | a[i]);
    let both = |a: u32, b: u32, v: u32| {
        io.write(a, v);
        io.write(b, v);
    };
    let v = pack(&m, &[46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61]);
    both(r::AR_PHY_BIN_MASK_1, r::AR_PHY_VIT_MASK2_M_46_61, v);
    // Linux takes entry 48 where 38 would be expected; kept.
    let v = pack(&m, &[31, 32, 33, 34, 35, 36, 37, 48, 39, 40, 41, 42, 43, 44, 45]);
    both(r::AR_PHY_BIN_MASK_2, r::AR_PHY_MASK2_M_31_45, v);
    let v = pack(&m, &[16, 16, 18, 18, 20, 20, 22, 22, 24, 24, 25, 26, 27, 28, 29, 30]);
    both(r::AR_PHY_BIN_MASK_3, r::AR_PHY_MASK2_M_16_30, v);
    let v = pack(&m, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
    both(r::AR_PHY_MASK_CTL, r::AR_PHY_MASK2_M_00_15, v);
    let v = pack(&p, &[15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]);
    both(r::AR_PHY_BIN_MASK2_1, r::AR_PHY_MASK2_P_15_01, v);
    let v = pack(&p, &[30, 29, 28, 27, 26, 25, 24, 23, 22, 21, 20, 19, 18, 17, 16]);
    both(r::AR_PHY_BIN_MASK2_2, r::AR_PHY_MASK2_P_30_16, v);
    let v = pack(&p, &[45, 44, 43, 42, 41, 40, 39, 38, 37, 36, 35, 34, 33, 32, 31]);
    both(r::AR_PHY_BIN_MASK2_3, r::AR_PHY_MASK2_P_45_31, v);
    let v = pack(&p, &[61, 60, 59, 58, 57, 56, 55, 54, 53, 52, 51, 50, 49, 48, 47, 46]);
    both(r::AR_PHY_BIN_MASK2_4, r::AR_PHY_MASK2_P_61_45, v);
}

/// The rate power registers. Powers are written relative to the detector
/// table, which starts at `AR5416_PWR_TABLE_OFFSET_DB` (-5 dBm).
pub fn power_registers(p: &RatePowers) -> [(u32, u32); 6] {
    let pack = |v: [u8; 4]| v.iter().rev().fold(0u32, |a, &x| (a << 8) | (((x as u32).min(r::MAX_RATE_POWER) + PWR_TABLE_SHIFT) & 0x3f));
    let [o6, o36, o48, o54] = p.ofdm;
    let [c1, c2, c5, c11] = p.cck;
    let h = p.ht20;
    [
        (r::AR_PHY_POWER_TX_RATE1, pack([o6, o6, o6, o6])),
        (r::AR_PHY_POWER_TX_RATE2, pack([o6, o36, o48, o54])),
        // 1L, XR, 2L, 2S.
        (r::AR_PHY_POWER_TX_RATE3, pack([c1, o6, c2, c2])),
        // 5.5L, 5.5S, 11L, 11S.
        (r::AR_PHY_POWER_TX_RATE4, pack([c5, c5, c11, c11])),
        (r::AR_PHY_POWER_TX_RATE5, pack([h[0], h[1], h[2], h[3]])),
        (r::AR_PHY_POWER_TX_RATE6, pack([h[4], h[5], h[6], h[7]])),
    ]
}

/// -2 * AR5416_PWR_TABLE_OFFSET_DB, in half dB.
const PWR_TABLE_SHIFT: u32 = 10;

/// Writes one column of a table, with the pauses ath9k makes: 100 us after
/// each analog shift register, 1 us every 64 writes (`DO_DELAY`).
pub(crate) fn write_table<const N: usize>(io: &impl Io, table: &[[u32; N]], column: usize) {
    for (i, row) in table.iter().enumerate() {
        io.write(row[0], row[column]);
        if (0x7800..0x78a0).contains(&row[0]) {
            io.delay_us(100);
        }
        if i % 64 == 63 {
            io.delay_us(1);
        }
    }
}

// ----------------------------------------------------------------------------
// Power and reset

/// The warm or cold reset of the MAC (`ath9k_hw_set_reset`).
fn set_reset(io: &impl Io, cold: bool) -> Res<()> {
    io.write(r::AR_RTC_FORCE_WAKE, r::AR_RTC_FORCE_WAKE_EN | r::AR_RTC_FORCE_WAKE_ON_INT);
    let stuck = io.read(r::AR_INTR_SYNC_CAUSE) & (r::AR_INTR_SYNC_LOCAL_TIMEOUT | r::AR_INTR_SYNC_RADM_CPL_TIMEOUT);
    if stuck != 0 {
        io.write(r::AR_INTR_SYNC_ENABLE, 0);
        io.write(r::AR_RC, r::AR_RC_HOSTIF | r::AR_RC_AHB);
    } else {
        io.write(r::AR_RC, r::AR_RC_AHB);
    }
    let flags = r::AR_RTC_RC_MAC_WARM | if cold { r::AR_RTC_RC_MAC_COLD } else { 0 };
    io.write(r::AR_RTC_RC, flags);
    io.delay_us(100);
    io.write(r::AR_RTC_RC, 0);
    if !wait(io, r::AR_RTC_RC, r::AR_RTC_RC_M, 0) {
        return Err(Fail("the MAC reset does not end", io.read(r::AR_RTC_RC)));
    }
    io.write(r::AR_RC, 0);
    Ok(())
}

/// The whole chip off and on again (`ath9k_hw_set_reset_power_on`).
fn reset_power_on(io: &impl Io) -> Res<()> {
    io.write(r::AR_RTC_FORCE_WAKE, r::AR_RTC_FORCE_WAKE_EN | r::AR_RTC_FORCE_WAKE_ON_INT);
    io.write(r::AR_RC, r::AR_RC_AHB);
    io.write(r::AR_RTC_RESET, 0);
    io.delay_us(2);
    io.write(r::AR_RC, 0);
    io.write(r::AR_RTC_RESET, 1);
    if !wait(io, r::AR_RTC_STATUS, r::AR_RTC_STATUS_M, r::AR_RTC_STATUS_ON) {
        return Err(Fail("the chip does not wake from reset", io.read(r::AR_RTC_STATUS)));
    }
    set_reset(io, false)
}

/// `ar9002_hw_compute_pll_control` for 2.4 GHz.
pub const fn pll_control() -> u32 {
    sm(5, r::AR_RTC_9160_PLL_REFDIV) | sm(0x2c, r::AR_RTC_9160_PLL_DIV)
}

fn init_pll(io: &impl Io) {
    io.write(r::AR_RTC_PLL_CONTROL, pll_control());
    io.delay_us(100);
    io.write(r::AR_RTC_SLEEP_CLK, r::AR_RTC_FORCE_DERIVED_CLK);
}

/// `ath9k_hw_set_power_awake`.
fn wake(io: &impl Io) -> Res<()> {
    if io.read(r::AR_RTC_STATUS) & r::AR_RTC_STATUS_M == r::AR_RTC_STATUS_SHUTDOWN {
        reset_power_on(io)?;
        init_pll(io);
    }
    set_bit(io, r::AR_RTC_FORCE_WAKE, r::AR_RTC_FORCE_WAKE_EN);
    io.delay_us(50);
    for _ in 0..r::POWER_UP_TIME / 50 {
        if io.read(r::AR_RTC_STATUS) & r::AR_RTC_STATUS_M == r::AR_RTC_STATUS_ON {
            clr_bit(io, r::AR_STA_ID1, r::AR_STA_ID1_PWR_SAV);
            return Ok(());
        }
        io.delay_us(50);
        set_bit(io, r::AR_RTC_FORCE_WAKE, r::AR_RTC_FORCE_WAKE_EN);
    }
    Err(Fail("the chip does not wake", io.read(r::AR_RTC_STATUS)))
}

/// The PCIe serialiser and workaround register, as `ar9002_hw_configpcipowersave`
/// sets them for a running card.
fn pcie_setup(io: &impl Io) {
    for row in &tables::AR9280PCIEPHY_CLKREQ_ALWAYS_ON_L1_9280 {
        io.write(row[0], row[1]);
    }
    io.delay_us(1000);
    let mut wa = r::AR9285_WA_DEFAULT & !r::AR_WA_D3_L1_DISABLE;
    wa |= r::AR_WA_BIT6 | r::AR_WA_BIT7;
    if io.read(r::AR_AN_SYNTH9) & 7 == 1 {
        wa |= r::AR_WA_BIT23;
    }
    io.write(r::AR_WA, wa);
    set_bit(io, r::AR_PCIE_PM_CTRL, r::AR_PCIE_PM_CTRL_ENA);
}

/// Registers written and read back (`ath9k_hw_chip_test`).
fn chip_test(io: &impl Io) -> Res<()> {
    for addr in [r::AR_STA_ID0, r::AR_PHY_BASE + (8 << 2)] {
        let hold = io.read(addr);
        let patterns = [0x5555_5555, 0xaaaa_aaaa, 0x6666_6666, 0x9999_9999];
        for v in (0..0x100u32).map(|j| (j << 16) | j).chain(patterns) {
            io.write(addr, v);
            if io.read(addr) != v {
                return Err(Fail("register test failed at", addr));
            }
        }
        io.write(addr, hold);
    }
    io.delay_us(100);
    Ok(())
}

/// The revision of the radio must be one ath9k knows
/// (`ar9002_hw_rf_claim`).
fn rf_claim(io: &impl Io) -> Res<()> {
    io.write(phy(0), 7);
    io.write(phy(0x36), 0x0000_7058);
    for _ in 0..8 {
        io.write(phy(0x20), 0x0001_0000);
    }
    let v = (io.read(phy(256)) >> 24) & 0xff;
    let v = (((v & 0xf0) >> 4) | ((v & 0x0f) << 4)) as u8;
    let v = v.reverse_bits() as u32;
    match v & r::AR_RADIO_SREV_MAJOR {
        0 | r::AR_RAD5133_SREV_MAJOR | r::AR_RAD5122_SREV_MAJOR | r::AR_RAD2133_SREV_MAJOR | r::AR_RAD2122_SREV_MAJOR => Ok(()),
        _ => Err(Fail("radio revision not supported", v)),
    }
}

/// Every key cache entry empty (`ath_hw_keyreset`).
pub(crate) fn clear_keys(io: &impl Io) {
    for e in 0..KEY_ENTRIES {
        let base = r::AR_KEYTABLE_0 + e * 32;
        for off in (0..20).step_by(4) {
            io.write(base + off, 0);
        }
        io.write(base + 20, r::AR_KEYTABLE_TYPE_CLR);
        io.write(base + 24, 0);
        io.write(base + 28, 0);
    }
}

/// Timings in MAC clock ticks: SIFS 10 us, slot 9 us, ACK and CTS
/// timeouts for 2.4 GHz (`ath9k_hw_init_global_settings`).
pub(crate) fn global_settings(io: &impl Io, clk: u32, async_fifo: bool) {
    let (eifs, usec) = if async_fifo {
        (r::AR_D_GBL_IFS_EIFS_ASYNC_FIFO, r::AR_USEC_ASYNC_FIFO)
    } else {
        (io.read(r::AR_D_GBL_IFS_EIFS) / clk, io.read(r::AR_USEC))
    };
    let (sifs, slot) = (10, 9);
    // slot + SIFS plus the 2.4 GHz correction of 64 - SIFS - slot (ACK)
    // and 48 - SIFS - slot (CTS).
    let (ack, cts) = (64, 48);
    io.write(r::AR_D_GBL_IFS_SIFS, ((sifs - 2) * clk).min(0xffff));
    io.write(r::AR_D_GBL_IFS_SLOT, (slot * clk).min(0xffff));
    field(io, r::AR_TIME_OUT, r::AR_TIME_OUT_ACK, (ack * clk).min(crate::ms(u32::MAX, r::AR_TIME_OUT_ACK)));
    field(io, r::AR_TIME_OUT, r::AR_TIME_OUT_CTS, (cts * clk).min(crate::ms(u32::MAX, r::AR_TIME_OUT_CTS)));
    io.write(r::AR_D_GBL_IFS_EIFS, eifs * clk);
    let lat = usec & (r::AR_USEC_TX_LAT | r::AR_USEC_RX_LAT);
    rmw(io, r::AR_USEC, (clk - 1) | lat, r::AR_USEC_TX_LAT | r::AR_USEC_RX_LAT | r::AR_USEC_USEC);
}

/// The station's address and the access point (`ath_hw_setbssidmask`,
/// `ath9k_hw_write_associd`).
pub(crate) fn write_addresses(io: &impl Io, m: [u8; 6], b: [u8; 6], aid: u16) {
    io.write(r::AR_STA_ID0, u32::from_le_bytes([m[0], m[1], m[2], m[3]]));
    let id1 = io.read(r::AR_STA_ID1) & !r::AR_STA_ID1_SADH_MASK;
    io.write(r::AR_STA_ID1, id1 | u16::from_le_bytes([m[4], m[5]]) as u32);
    io.write(r::AR_BSSMSKL, u32::MAX);
    io.write(r::AR_BSSMSKU, 0xffff);
    io.write(r::AR_BSS_ID0, u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    io.write(r::AR_BSS_ID1, u16::from_le_bytes([b[4], b[5]]) as u32 | sm(aid as u32, r::AR_BSS_ID1_AID));
}

/// Station mode after a reset (`ath9k_hw_reset_opmode`), without the addresses.
pub(crate) fn station_mode(io: &impl Io, sta_id1: u32, antenna: u32) {
    let defaults = r::AR_STA_ID1_CRPT_MIC_ENABLE | r::AR_STA_ID1_MCAST_KSRCH;
    rmw(io, r::AR_STA_ID1, sta_id1 | r::AR_STA_ID1_RTS_USE_DEF | defaults, !r::AR_STA_ID1_SADH_MASK);
    io.write(r::AR_DEF_ANTENNA, antenna);
    io.write(r::AR_ISR, u32::MAX);
    io.write(r::AR_RSSI_THR, r::INIT_RSSI_THR);
    clr_bit(io, r::AR_CFG, r::AR_CFG_AP_ADHOC_INDICATION);
    rmw(io, r::AR_STA_ID1, r::AR_STA_ID1_KSRCH_MODE, r::AR_STA_ID1_STA_AP | r::AR_STA_ID1_ADHOC);
}

/// `ath9k_hw_init_qos`.
pub(crate) fn init_qos(io: &impl Io) {
    io.write(r::AR_MIC_QOS_CONTROL, 0x100aa);
    io.write(r::AR_MIC_QOS_SELECT, 0x3210);
    io.write(r::AR_QOS_NO_ACK, sm(2, r::AR_QOS_NO_ACK_TWO_BIT) | sm(5, r::AR_QOS_NO_ACK_BIT_OFF));
    io.write(r::AR_TXOP_X, r::AR_TXOP_X_VAL);
    for reg in [r::AR_TXOP_0_3, r::AR_TXOP_4_7, r::AR_TXOP_8_11, r::AR_TXOP_12_15] {
        io.write(reg, u32::MAX);
    }
}

impl<I: Io> Ath<I> {
    /// Power on, the card's identity, its EEPROM (`ath9k_hw_init`).
    pub fn attach(io: I, expected: Chip) -> Res<Ath<I>> {
        let srev = io.read(r::AR_SREV);
        let Some((chip, rev)) = supported(srev) else { return Err(Fail("chip revision not supported (AR_SREV)", srev)) };
        if chip != expected {
            return Err(Fail("the chip does not match the PCI id (AR_SREV)", srev));
        }
        reset_power_on(&io)?;
        wake(&io)?;
        pcie_setup(&io);
        chip_test(&io)?;
        rf_claim(&io)?;
        let eep = Eeprom::read(&io, chip)?;
        let mac = eep.mac();
        if mac == [0; 6] || mac[0] & 1 != 0 {
            return Err(Fail("no MAC address in the EEPROM", u32::from_be_bytes([mac[0], mac[1], mac[2], mac[3]])));
        }
        if eep.op_flags() & r::AR5416_OPFLAGS_11G as u8 == 0 {
            return Err(Fail("the EEPROM does not allow 2.4 GHz", eep.op_flags() as u32));
        }
        let chip_mask = if chip == Chip::Ar9285 { 1 } else { 3 };
        let (tx, rx) = eep.chain_masks();
        let (tx, rx) = (tx & chip_mask, rx & chip_mask);
        if tx == 0 || rx == 0 {
            return Err(Fail("no radio chain in the EEPROM", ((tx as u32) << 8) | rx as u32));
        }
        let silent = eep.rf_silent();
        let rfkill = (silent as u32 & r::EEP_RFSILENT_ENABLED != 0)
            .then(|| (crate::ms(silent as u32, r::EEP_RFSILENT_GPIO_SEL), crate::ms(silent as u32, r::EEP_RFSILENT_POLARITY)));
        let ath = Ath {
            io,
            chip,
            rev,
            eep,
            mac,
            tx_chainmask: tx,
            rx_chainmask: rx,
            rfkill,
            freq: 0,
            nf: NfHistory::new(chip),
            cal: calib::Cal::new(),
            rx_filter: r::ATH9K_RX_FILTER_UCAST
                | r::ATH9K_RX_FILTER_MCAST
                | r::ATH9K_RX_FILTER_BCAST
                | r::ATH9K_RX_FILTER_BEACON
                | r::ATH9K_RX_FILTER_COMP_BAR,
            bssid: [0; 6],
            aid: 0,
            power_on_done: true,
            clockrate: 44,
        };
        clear_keys(&ath.io);
        Ok(ath)
    }

    /// The AR9287 1.3 and later run the MAC at 117 MHz through a FIFO.
    fn async_fifo(&self) -> bool {
        self.chip == Chip::Ar9287 && self.rev >= r::AR_SREV_REVISION_9287_13
    }

    /// Whether the kill switch is off.
    pub fn killed(&self) -> bool {
        let Some((gpio, off)) = self.rfkill else { return false };
        let mask = match self.chip {
            Chip::Ar9285 => r::AR9285_GPIO_IN_VAL,
            Chip::Ar9287 => r::AR9287_GPIO_IN_VAL,
        };
        let level = (crate::ms(self.io.read(r::AR_GPIO_IN_OUT), mask) >> gpio) & 1;
        level == off
    }

    fn chip_reset(&mut self) -> Res<()> {
        let cold = self.io.read(r::AR_Q_TXE) != 0 || self.io.read(r::AR_CR) & r::AR_CR_RXE != 0;
        self.io.write(r::AR_RTC_FORCE_WAKE, r::AR_RTC_FORCE_WAKE_EN | r::AR_RTC_FORCE_WAKE_ON_INT);
        if !self.power_on_done {
            reset_power_on(&self.io)?;
            self.power_on_done = true;
        } else {
            set_reset(&self.io, cold)?;
        }
        wake(&self.io)?;
        init_pll(&self.io);
        Ok(())
    }

    /// The transmit power of every rate and the power detector tables for
    /// `freq` (`ath9k_hw_apply_txpower`).
    fn apply_txpower(&self, freq: u32) -> Res<()> {
        let chains = self.tx_chainmask.count_ones() as usize;
        let powers = self.eep.rate_powers(freq, chains, crate::eeprom::REGULATORY_LIMIT);
        self.eep.write_power_cal(&self.io, freq, self.tx_chainmask);
        for (reg, value) in power_registers(&powers) {
            self.io.write(reg, value);
        }
        // Power per packet is off: the descriptors' power is the ceiling.
        self.io.write(r::AR_PHY_POWER_TX_RATE_MAX, r::MAX_RATE_POWER);
        Ok(())
    }

    /// The initialisation tables for 2.4 GHz at 20 MHz
    /// (`ar5008_hw_process_ini`).
    fn process_ini(&mut self) -> Res<()> {
        let io = &self.io;
        io.write(phy(0), 7);
        io.write(r::AR_PHY_ADC_SERIAL_CTL, r::AR_PHY_SEL_EXTERNAL_RADIO);
        io.write(r::AR_PHY_ADC_SERIAL_CTL, r::AR_PHY_SEL_INTERNAL_ADDAC);
        match self.chip {
            Chip::Ar9285 => {
                write_table(io, &tables::AR9285MODES_9285_1_2, MODES_2G20);
                let xe = io.read(r::AR_AN_SYNTH9) & 7 == 1;
                let high = self.eep.tx_gain_high_power();
                let gain: &[[u32; 5]] = match (high, xe) {
                    (true, true) => &tables::AR9285MODES_XE2_0_HIGH_POWER,
                    (true, false) => &tables::AR9285MODES_HIGH_POWER_TX_GAIN_9285_1_2,
                    (false, true) => &tables::AR9285MODES_XE2_0_NORMAL_POWER,
                    (false, false) => &tables::AR9285MODES_ORIGINAL_TX_GAIN_9285_1_2,
                };
                write_table(io, gain, MODES_2G20);
                write_table(io, &tables::AR9285COMMON_9285_1_2, 1);
            }
            Chip::Ar9287 => {
                write_table(io, &tables::AR9287MODES_9287_1_1, MODES_2G20);
                write_table(io, &tables::AR9287MODES_RX_GAIN_9287_1_1, MODES_2G20);
                write_table(io, &tables::AR9287MODES_TX_GAIN_9287_1_1, MODES_2G20);
                write_table(io, &tables::AR9287COMMON_9287_1_1, 1);
            }
        }
        // ar5008_hw_override_ini.
        set_bit(io, r::AR_DIAG_SW, r::AR_DIAG_RX_DIS | r::AR_DIAG_RX_ABORT);
        let mut misc = io.read(r::AR_PCU_MISC_MODE2) & !r::AR_ADHOC_MCAST_KEYID_ENABLE & !r::AR_PCU_MISC_MODE2_HWWAR1;
        if self.chip == Chip::Ar9287 {
            misc &= !r::AR_PCU_MISC_MODE2_HWWAR2;
        }
        io.write(r::AR_PCU_MISC_MODE2, misc | r::AR_PCU_MISC_MODE2_CFP_IGNORE);
        self.set_channel_regs();
        self.init_chain_masks();
        self.olc_init();
        Ok(())
    }

    /// `ar5008_hw_set_channel_regs`, 20 MHz.
    fn set_channel_regs(&self) {
        let io = &self.io;
        let fifo = io.read(r::AR_PHY_TURBO) & r::AR_PHY_FC_ENABLE_DAC_FIFO;
        let mode = r::AR_PHY_FC_HT_EN | r::AR_PHY_FC_SHORT_GI_40 | r::AR_PHY_FC_SINGLE_HT_LTF1 | r::AR_PHY_FC_WALSH | fifo;
        io.write(r::AR_PHY_TURBO, mode);
        io.write(r::AR_2040_MODE, 0);
        io.write(r::AR_GTXTO, sm(25, r::AR_GTXTO_TIMEOUT_LIMIT));
        io.write(r::AR_CST, sm(0xf, r::AR_CST_TIMEOUT_LIMIT));
    }

    fn init_chain_masks(&self) {
        let io = &self.io;
        io.write(r::AR_PHY_RX_CHAINMASK, self.rx_chainmask as u32);
        io.write(r::AR_PHY_CAL_CHAINMASK, self.rx_chainmask as u32);
        io.write(r::AR_SELFGEN_MASK, self.tx_chainmask as u32);
    }

    /// Open-loop power control of the AR9287 (`ar9002_olc_init`).
    fn olc_init(&self) {
        if self.chip == Chip::Ar9287 {
            set_bit(&self.io, r::AR_PHY_TX_PWRCTRL9, r::AR_PHY_TX_PWRCTRL9_RES_DC_REMOVAL);
            field(&self.io, r::AR9287_AN_TXPC0, r::AR9287_AN_TXPC0_TXPCMODE, r::AR9287_AN_TXPC0_TXPCMODE_TEMPSENSE);
            self.io.delay_us(100);
        }
    }

    fn set_delta_slope(&self, freq: u32) {
        let coef = 0x6400_0000 / freq;
        let (man, exp) = delta_slope(coef);
        field(&self.io, r::AR_PHY_TIMING3, r::AR_PHY_TIMING3_DSC_MAN, man);
        field(&self.io, r::AR_PHY_TIMING3, r::AR_PHY_TIMING3_DSC_EXP, exp);
        let (man, exp) = delta_slope(9 * coef / 10);
        field(&self.io, r::AR_PHY_HALFGI, r::AR_PHY_HALFGI_DSC_MAN, man);
        field(&self.io, r::AR_PHY_HALFGI, r::AR_PHY_HALFGI_DSC_EXP, exp);
    }

    /// The spurs the EEPROM lists (`ar9002_hw_spur_mitigate`).
    fn spur_mitigate(&self, freq: u32) {
        let io = &self.io;
        let spur = self.eep.spur_offset(freq);
        clr_bit(io, r::AR_PHY_FORCE_CLKEN_CCK, r::AR_PHY_FORCE_CLKEN_CCK_MRC_MUX);
        let Some(spur) = spur else { return };
        set_bit(
            io,
            TIMING_CTRL4_0,
            r::AR_PHY_TIMING_CTRL4_ENABLE_SPUR_RSSI
                | r::AR_PHY_TIMING_CTRL4_ENABLE_SPUR_FILTER
                | r::AR_PHY_TIMING_CTRL4_ENABLE_CHAN_MASK
                | r::AR_PHY_TIMING_CTRL4_ENABLE_PILOT_MASK,
        );
        io.write(
            r::AR_PHY_SPUR_REG,
            r::AR_PHY_SPUR_REG_MASK_RATE_CNTL
                | r::AR_PHY_SPUR_REG_ENABLE_MASK_PPM
                | r::AR_PHY_SPUR_REG_MASK_RATE_SELECT
                | r::AR_PHY_SPUR_REG_ENABLE_VIT_SPUR_RSSI
                | sm(r::SPUR_RSSI_THRESH, r::AR_PHY_SPUR_REG_SPUR_RSSI_THRESH),
        );
        let delta_phase = ((spur * 524_288) / 10) as u32 & r::AR_PHY_TIMING11_SPUR_DELTA_PHASE;
        let freq_sd = ((spur * 2048) / 44) as u32 & 0x3ff;
        io.write(
            r::AR_PHY_TIMING11,
            r::AR_PHY_TIMING11_USE_SPUR_IN_AGC
                | sm(freq_sd, r::AR_PHY_TIMING11_SPUR_FREQ_SD)
                | sm(delta_phase, r::AR_PHY_TIMING11_SPUR_DELTA_PHASE),
        );
        io.write(r::AR_PHY_SFCORR_EXT, 0);
        spur_masks(io, spur * 320);
    }

    fn set_frequency(&self, freq: u32) {
        let old = self.io.read(r::AR_PHY_SYNTH_CONTROL);
        match self.chip {
            Chip::Ar9287 => {
                let fir: &[[u32; 2]] = if freq == 2484 {
                    &tables::AR9287COMMON_JAPAN_2484_CCK_FIR_COEFF_9287_1_1
                } else {
                    &tables::AR9287COMMON_NORMAL_CCK_FIR_COEFF_9287_1_1
                };
                write_table(&self.io, fir, 1);
            }
            Chip::Ar9285 => {
                let ctl = self.io.read(r::AR_PHY_CCK_TX_CTRL) & !r::AR_PHY_CCK_TX_CTRL_JAPAN;
                let japan = if freq == 2484 { r::AR_PHY_CCK_TX_CTRL_JAPAN } else { 0 };
                self.io.write(r::AR_PHY_CCK_TX_CTRL, ctl | japan);
            }
        }
        self.io.write(r::AR_PHY_SYNTH_CONTROL, synth_word(old, freq));
    }

    fn set_clockrate(&mut self) {
        self.clockrate = if self.async_fifo() { 117 } else { 44 };
    }

    /// Waits for the synthesizer and starts the baseband
    /// (`ar5008_hw_init_bb`).
    fn init_bb(&self) {
        let delay = self.io.read(r::AR_PHY_RX_DELAY) & r::AR_PHY_RX_DELAY_DELAY;
        self.io.write(r::AR_PHY_ACTIVE, r::AR_PHY_ACTIVE_EN);
        self.io.delay_us(delay / 10 + r::BASE_ACTIVATE_DELAY);
    }

    pub fn set_bssid(&mut self, bssid: [u8; 6], aid: u16) {
        self.bssid = bssid;
        self.aid = aid & 0x3fff;
        write_addresses(&self.io, self.mac, self.bssid, self.aid);
    }

    fn set_dma(&self) {
        let io = &self.io;
        set_bit(io, r::AR_AHB_MODE, r::AR_AHB_PREFETCH_RD_EN);
        rmw(io, r::AR_TXCFG, r::AR_TXCFG_DMASZ_128B, r::AR_TXCFG_DMASZ_MASK);
        let trigger = if self.chip == Chip::Ar9285 { r::AR_FTRIG_256B } else { r::AR_FTRIG_512B };
        rmw(io, r::AR_TXCFG, trigger, r::AR_FTRIG);
        rmw(io, r::AR_RXCFG, r::AR_RXCFG_DMASZ_128B, r::AR_RXCFG_DMASZ_MASK);
        io.write(r::AR_RXFIFO_CFG, 0x200);
        let buf = if self.chip == Chip::Ar9285 { r::AR_9285_PCU_TXBUF_CTRL_USABLE_SIZE } else { r::AR_PCU_TXBUF_CTRL_USABLE_SIZE };
        io.write(r::AR_PCU_TXBUF_CTRL, buf);
    }

    /// Everything from the reset to the calibration (`ath9k_hw_reset`). The
    /// caller starts receiving afterwards.
    pub fn reset(&mut self, freq: u32) -> Res<()> {
        wake(&self.io)?;
        if self.freq != 0 {
            self.read_nf();
        }
        let antenna = match self.io.read(r::AR_DEF_ANTENNA) {
            0 => 1,
            a => a,
        };
        let sta_id1 = self.io.read(r::AR_STA_ID1) & r::AR_STA_ID1_BASE_RATE_11B;
        let led_mask = r::AR_CFG_LED_ASSOC_CTL | r::AR_CFG_LED_MODE_SEL | r::AR_CFG_LED_BLINK_THRESH_SEL | r::AR_CFG_LED_BLINK_SLOW;
        let led = self.io.read(r::AR_CFG_LED) & led_mask;
        self.io.write(r::AR_PHY_ACTIVE, r::AR_PHY_ACTIVE_DIS);
        self.chip_reset()?;
        set_bit(&self.io, r::AR_GPIO_INPUT_EN_VAL, r::AR_GPIO_JTAG_DISABLE);
        if self.async_fifo() {
            set_bit(&self.io, r::AR_MAC_PCU_ASYNC_FIFO_REG3, r::AR_MAC_PCU_ASYNC_FIFO_REG3_DATAPATH_SEL);
            set_bit(&self.io, r::AR_PHY_MODE, r::AR_PHY_MODE_ASYNCFIFO);
            clr_bit(&self.io, r::AR_MAC_PCU_ASYNC_FIFO_REG3, r::AR_MAC_PCU_ASYNC_FIFO_REG3_SOFT_RESET);
            set_bit(&self.io, r::AR_MAC_PCU_ASYNC_FIFO_REG3, r::AR_MAC_PCU_ASYNC_FIFO_REG3_SOFT_RESET);
        }
        self.process_ini()?;
        self.apply_txpower(freq)?;
        self.io.write(r::AR_PHY_MODE, r::AR_PHY_MODE_DYNAMIC);
        field(&self.io, r::AR_AES_MUTE_MASK1, r::AR_AES_MUTE_MASK1_FC_MGMT, 0xc7ff);
        self.set_delta_slope(freq);
        self.spur_mitigate(freq);
        self.eep.set_board_values(&self.io);

        station_mode(&self.io, sta_id1, antenna);
        write_addresses(&self.io, self.mac, self.bssid, self.aid);

        self.set_frequency(freq);
        self.freq = freq;
        self.set_clockrate();
        crate::mac::init_queues(&self.io);
        crate::mac::init_interrupt_masks(&self.io);
        init_qos(&self.io);
        if let Some((gpio, _)) = self.rfkill {
            // The pin is an input.
            rmw(&self.io, r::AR_GPIO_OE_OUT, 0, r::AR_GPIO_OE_OUT_DRV << (gpio * 2));
        }
        set_bit(&self.io, r::AR_PCU_MISC, r::AR_PCU_MIC_NEW_LOC_ENA);
        global_settings(&self.io, self.clockrate, self.async_fifo());
        if self.async_fifo() {
            set_bit(&self.io, r::AR_MAC_PCU_LOGIC_ANALYZER, r::AR_MAC_PCU_LOGIC_ANALYZER_DISBUG20768);
            field(&self.io, r::AR_AHB_MODE, r::AR_AHB_CUSTOM_BURST_EN, r::AR_AHB_CUSTOM_BURST_ASYNC_FIFO_VAL);
            set_bit(&self.io, r::AR_PCU_MISC_MODE2, r::AR_PCU_MISC_MODE2_ENABLE_AGGWEP);
        }
        set_bit(&self.io, r::AR_STA_ID1, r::AR_STA_ID1_PRESERVE_SEQNUM);
        self.set_dma();
        self.io.write(r::AR_OBS, 8);
        // Interrupt mitigation.
        field(&self.io, r::AR_RIMT, r::AR_RIMT_LAST, 250);
        field(&self.io, r::AR_RIMT, r::AR_RIMT_FIRST, 700);
        self.init_bb();
        self.init_cal()?;
        self.io.write(r::AR_CFG_LED, led | r::AR_CFG_SCLK_32KHZ);
        Ok(())
    }

    /// Another 2.4 GHz channel without a reset (`ath9k_hw_channel_change`).
    /// The caller has stopped receiving and sending.
    pub fn change_channel(&mut self, freq: u32) -> Res<()> {
        self.io.write(r::AR_PHY_RFBUS_REQ, r::AR_PHY_RFBUS_REQ_EN);
        if !wait(&self.io, r::AR_PHY_RFBUS_GRANT, r::AR_PHY_RFBUS_GRANT_EN, r::AR_PHY_RFBUS_GRANT_EN) {
            return Err(Fail("the baseband does not stop for a channel change", freq));
        }
        self.read_nf();
        self.set_channel_regs();
        self.set_frequency(freq);
        self.freq = freq;
        self.set_clockrate();
        self.apply_txpower(freq)?;
        self.set_delta_slope(freq);
        self.spur_mitigate(freq);
        self.init_bb();
        let delay = self.io.read(r::AR_PHY_RX_DELAY) & r::AR_PHY_RX_DELAY_DELAY;
        self.io.delay_us(delay / 10 + r::BASE_ACTIVATE_DELAY);
        self.io.write(r::AR_PHY_RFBUS_REQ, 0);
        self.nf.reset();
        self.load_nf()?;
        calib::start_nf(&self.io, r::AR9002_PHY_AGC_CONTROL, true);
        Ok(())
    }
}
