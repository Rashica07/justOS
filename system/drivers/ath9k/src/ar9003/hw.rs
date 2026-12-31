//! Reset, clocks, channels and initialisation of the AR9485 and AR9565
//! (`hw.c`, `ar9003_hw.c`, `ar9003_phy.c`), 2.4 GHz at 20 MHz.

use super::eeprom::Eeprom;
use super::{board, calib, mac, regs as a, tables, templates as t, Model};
use crate::calib::NfHistory;
use crate::eeprom::REGULATORY_LIMIT;
use crate::hw::{clear_keys, delta_slope, global_settings, init_qos, station_mode, write_addresses, write_table, MODES_2G20};
use crate::{clr_bit, field, ms, r, revisions, rmw, set_bit, sm, wait, Fail, Io, Res};

/// The latencies of PCIe's power saving, in the window on the configuration space.
const ASPM_LATENCY: u32 = 0x570c;

/// Ticks of the MAC clock in a microsecond.
const CLOCKRATE: u32 = 44;
/// A spur farther than this from the channel, in MHz, does no harm.
const SPUR_RANGE: i32 = 10;

/// An initialised card.
pub struct Ath<I> {
    pub io: I,
    pub model: Model,
    pub eep: Eeprom,
    pub mac: [u8; 6],
    pub tx_chainmask: u8,
    pub rx_chainmask: u8,
    /// GPIO and level that means "radio off".
    rfkill: Option<(u32, u32)>,
    /// MHz, 0 before the first reset.
    pub freq: u32,
    pub nf: NfHistory,
    iq_running: bool,
    pub rx_filter: u32,
    bssid: [u8; 6],
    aid: u16,
    /// What `AR_WA` holds: the chip forgets it at every reset.
    wa: u32,
}

fn write_wa(io: &impl Io, wa: u32) {
    io.write(a::AR_WA, wa);
    io.delay_us(10);
}

fn set_reset(io: &impl Io, wa: u32, cold: bool) -> Res<()> {
    write_wa(io, wa);
    io.write(r::AR_RTC_FORCE_WAKE, r::AR_RTC_FORCE_WAKE_EN | r::AR_RTC_FORCE_WAKE_ON_INT);
    let stuck = io.read(r::AR_INTR_SYNC_CAUSE) & (r::AR_INTR_SYNC_LOCAL_TIMEOUT | r::AR_INTR_SYNC_RADM_CPL_TIMEOUT);
    if stuck != 0 {
        io.write(r::AR_INTR_SYNC_ENABLE, 0);
        io.write(r::AR_RC, r::AR_RC_HOSTIF);
    }
    io.write(r::AR_RTC_RC, r::AR_RTC_RC_MAC_WARM | if cold { r::AR_RTC_RC_MAC_COLD } else { 0 });
    io.delay_us(50);
    io.write(r::AR_RTC_RC, 0);
    if !wait(io, r::AR_RTC_RC, r::AR_RTC_RC_M, 0) {
        return Err(Fail("the MAC reset does not end", io.read(r::AR_RTC_RC)));
    }
    io.write(r::AR_RC, 0);
    Ok(())
}

fn reset_power_on(io: &impl Io, wa: u32) -> Res<()> {
    write_wa(io, wa);
    io.write(r::AR_RTC_FORCE_WAKE, r::AR_RTC_FORCE_WAKE_EN | r::AR_RTC_FORCE_WAKE_ON_INT);
    io.write(r::AR_RTC_RESET, 0);
    io.delay_us(2);
    io.write(r::AR_RTC_RESET, 1);
    if !wait(io, r::AR_RTC_STATUS, r::AR_RTC_STATUS_M, r::AR_RTC_STATUS_ON) {
        return Err(Fail("the chip does not wake from reset", io.read(r::AR_RTC_STATUS)));
    }
    set_reset(io, wa, false)
}

fn wake(io: &impl Io, wa: u32) -> Res<()> {
    write_wa(io, wa);
    if io.read(r::AR_RTC_STATUS) & r::AR_RTC_STATUS_M == r::AR_RTC_STATUS_SHUTDOWN {
        reset_power_on(io, wa)?;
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

/// `ath9k_hw_init_pll`, from the 40 MHz crystal all these cards have.
fn init_pll(io: &impl Io, model: Model) {
    // The AR9462 sets the baseband's PLL up from its tables.
    if !model.is_9462() {
        init_baseband_pll(io);
    }
    let more = if model.is_9565() { 0x40000 } else { 0 };
    io.write(r::AR_RTC_PLL_CONTROL, sm(5, a::AR_RTC_9300_PLL_REFDIV) | sm(0x2c, a::AR_RTC_9300_PLL_DIV) | more);
    io.delay_us(1000 + a::RTC_PLL_SETTLE_DELAY);
    io.write(r::AR_RTC_SLEEP_CLK, r::AR_RTC_FORCE_DERIVED_CLK);
}

fn init_baseband_pll(io: &impl Io) {
    field(io, a::AR_CH0_BB_DPLL2, a::AR_CH0_BB_DPLL2_PLL_PWD, 1);
    field(io, a::AR_CH0_BB_DPLL2, a::AR_CH0_DPLL2_KD, 0x40);
    field(io, a::AR_CH0_BB_DPLL2, a::AR_CH0_DPLL2_KI, 4);
    field(io, a::AR_CH0_BB_DPLL1, a::AR_CH0_BB_DPLL1_REFDIV, 5);
    field(io, a::AR_CH0_BB_DPLL1, a::AR_CH0_BB_DPLL1_NINI, 0x58);
    field(io, a::AR_CH0_BB_DPLL1, a::AR_CH0_BB_DPLL1_NFRAC, 0);
    field(io, a::AR_CH0_BB_DPLL2, a::AR_CH0_BB_DPLL2_OUTDIV, 1);
    field(io, a::AR_CH0_BB_DPLL2, a::AR_CH0_BB_DPLL2_LOCAL_PLL, 1);
    field(io, a::AR_CH0_BB_DPLL2, a::AR_CH0_BB_DPLL2_EN_NEGTRIG, 1);
    field(io, a::AR_CH0_BB_DPLL3, a::AR_CH0_BB_DPLL3_PHASE_SHIFT, 6);
    field(io, a::AR_CH0_BB_DPLL2, a::AR_CH0_BB_DPLL2_PLL_PWD, 0);
    io.delay_us(1000);
}

/// The registers keep what is written (`ath9k_hw_chip_test`).
fn chip_test(io: &impl Io) -> Res<()> {
    let hold = io.read(r::AR_STA_ID0);
    for v in (0..0x100u32).map(|j| (j << 16) | j).chain([0x5555_5555, 0xaaaa_aaaa, 0x6666_6666, 0x9999_9999]) {
        io.write(r::AR_STA_ID0, v);
        if io.read(r::AR_STA_ID0) != v {
            return Err(Fail("register test failed at", r::AR_STA_ID0));
        }
    }
    io.write(r::AR_STA_ID0, hold);
    io.delay_us(100);
    Ok(())
}

/// The synthesizer's channel word, in units of 2^-17 of 30 MHz: three
/// quarters of the crystal's 40 MHz (`ar9003_hw_set_channel`).
pub fn channel_word(freq: u32) -> u32 {
    let (sel, rest) = (freq * 4 / 120, freq * 4 % 120);
    (sel << 17) | (rest * 0x20000 / 120)
}

/// What removes a spur `d` MHz from the channel for CCK: its frequency in
/// 20 bits (`ar9003_hw_spur_mitigate_mrc_cck`).
pub fn cck_spur(d: i32) -> u32 {
    let f = (d.abs() << 19) / 11;
    (if d < 0 { -f } else { f }) as u32 & 0xfffff
}

/// The same for OFDM: frequency, phase step and tone
/// (`ar9003_hw_spur_ofdm_work`).
pub fn ofdm_spur(d: i32) -> (u32, u32, u32) {
    let mut tone = (d << 4) / 5;
    if tone < 0 {
        tone -= 1;
    }
    (((d << 9) / 11) as u32 & 0x3ff, ((d << 18) / 5) as u32 & 0xfffff, tone as u32 & 0x7f)
}

impl<I: Io> Ath<I> {
    /// Wakes the chip and reads its EEPROM (`__ath9k_hw_init`).
    /// `pll_powersave` lets the PCIe side stop its PLL: the cards of
    /// [`super::NO_PLL_POWERSAVE`] do not stand it.
    pub fn attach(io: I, pll_powersave: bool) -> Res<Ath<I>> {
        let srev = io.read(r::AR_SREV);
        let model = match revisions(srev) {
            _ if srev == u32::MAX => return Err(Fail("the card does not answer (AR_SREV)", srev)),
            (a::AR_SREV_VERSION_9485, rev) if rev >= a::AR_SREV_REVISION_9485_11 => Model::Ar9485,
            (a::AR_SREV_VERSION_9462, rev) if rev >= a::AR_SREV_REVISION_9462_20 => Model::Ar9462 { later: rev >= a::AR_SREV_REVISION_9462_21 },
            (a::AR_SREV_VERSION_9565, rev) => Model::Ar9565 { later: rev >= a::AR_SREV_REVISION_9565_11 },
            _ => return Err(Fail("chip revision not supported (AR_SREV)", srev)),
        };
        let mut wa = io.read(a::AR_WA) | a::AR_WA_D3_L1_DISABLE | a::AR_WA_ASPM_TIMER_BASED_DISABLE;
        reset_power_on(&io, wa)?;
        if model.has_bluetooth() {
            wa |= a::AR_WA_BIT22;
            io.write(a::AR_WA, wa);
        }
        wake(&io, wa)?;
        chip_test(&io)?;

        set_bit(&io, a::AR_PCIE_PM_CTRL, a::AR_PCIE_PM_CTRL_ENA);
        io.write(a::AR_WA, wa);
        let serdes: &[[u32; 2]] = match model {
            Model::Ar9462 { .. } => &tables::AR9462_2P0_PCIEPHY_CLKREQ_DISABLE_L1,
            Model::Ar9565 { .. } => &tables::AR9565_1P0_PCIEPHY_CLKREQ_DISABLE_L1,
            Model::Ar9485 if pll_powersave => &tables::AR9485_1_1_PLL_ON_CDR_ON_CLKREQ_DISABLE_L1,
            Model::Ar9485 => &tables::AR9485_1_1_PCIE_PHY_CLKREQ_DISABLE_L1,
        };
        write_table(&io, serdes, 1);
        if model.is_9462() {
            // Some boards enter the L1 state of PCIe too soon
            // (`aspm_l1_fix` of Linux, which reads this word over PCI, at
            // 0x70c of the configuration space).
            let latency = io.read(ASPM_LATENCY);
            if latency >> 24 == 0x17 {
                io.write(ASPM_LATENCY, latency & 0x00ff_ffff | 0x2700_0000);
            }
        }

        let eep = Eeprom::read(&io, model.max_block())?;
        let mac = eep.mac();
        if mac == [0; 6] || mac[0] & 1 != 0 {
            return Err(Fail("no MAC address in the EEPROM", u32::from_be_bytes([mac[0], mac[1], mac[2], mac[3]])));
        }
        let (tx_chainmask, rx_chainmask) = board::chain_masks(&eep, model);
        if tx_chainmask == 0 || rx_chainmask == 0 {
            return Err(Fail("no radio chain in the EEPROM", ((tx_chainmask as u32) << 8) | rx_chainmask as u32));
        }
        let silent = eep.u8(t::RF_SILENT) as u32;
        let rfkill = (silent & a::EEP_RFSILENT_ENABLED != 0).then(|| (ms(silent, model.layout().rfsilent_gpio), ms(silent, a::EEP_RFSILENT_POLARITY)));
        clear_keys(&io);
        let wrapped = if model.has_bluetooth() { a::ATH9K_RX_FILTER_CONTROL_WRAPPER } else { 0 };
        Ok(Ath {
            io,
            model,
            eep,
            mac,
            tx_chainmask,
            rx_chainmask,
            rfkill,
            freq: 0,
            nf: NfHistory::with(calib::nf_limits(model)),
            iq_running: false,
            rx_filter: r::ATH9K_RX_FILTER_UCAST
                | r::ATH9K_RX_FILTER_MCAST
                | r::ATH9K_RX_FILTER_BCAST
                | r::ATH9K_RX_FILTER_BEACON
                | r::ATH9K_RX_FILTER_COMP_BAR
                | wrapped,
            bssid: [0; 6],
            aid: 0,
            wa,
        })
    }

    /// Whether the laptop's radio switch is off.
    pub fn killed(&self) -> bool {
        self.rfkill.is_some_and(|(gpio, off)| (self.io.read(a::AR_GPIO_IN) >> gpio) & 1 == off)
    }

    pub fn set_bssid(&mut self, bssid: [u8; 6], aid: u16) {
        self.bssid = bssid;
        self.aid = aid & 0x3fff;
        write_addresses(&self.io, self.mac, self.bssid, self.aid);
    }

    fn chip_reset(&self) -> Res<()> {
        let io = &self.io;
        let cold = io.read(r::AR_Q_TXE) != 0 || io.read(a::AR_CR) & a::AR_CR_RXE != 0;
        set_reset(io, self.wa, cold)?;
        wake(io, self.wa)?;
        init_pll(io, self.model);
        Ok(())
    }

    fn tables_9485(&self) {
        let io = &self.io;
        write_table(io, &tables::AR9485_1_1_SOC_PREAMBLE, 1);
        write_table(io, &tables::AR9485_1_1, 1);
        write_table(io, &tables::AR9485_1_1_MAC_CORE, 1);
        write_table(io, &tables::AR9485_1_1_BASEBAND_CORE, 1);
        write_table(io, &tables::AR9485_1_1_RADIO_CORE, 1);
        write_table(io, &tables::AR9331_1P1_MAC_POSTAMBLE, MODES_2G20);
        write_table(io, &tables::AR9485_1_1_BASEBAND_POSTAMBLE, MODES_2G20);
        write_table(io, &tables::AR9485_1_1_RADIO_POSTAMBLE, 1);

        let (tx, rx) = self.eep.gain_tables();
        match rx {
            0 => write_table(io, &tables::AR9485_COMMON_RX_GAIN_1_1, 1),
            _ => write_table(io, &tables::AR9485COMMON_WO_XLNA_RX_GAIN_1_1, 1),
        }
        let gain: &[[u32; 5]] = match tx {
            1 => &tables::AR9485MODES_HIGH_OB_DB_TX_GAIN_1_1,
            3 => &tables::AR9485MODES_HIGH_POWER_TX_GAIN_1_1,
            5 => &tables::AR9485MODES_GREEN_OB_DB_TX_GAIN_1_1,
            6 => &tables::AR9485MODES_GREEN_SPUR_OB_DB_TX_GAIN_1_1,
            _ => &tables::AR9485MODES_LOW_OB_DB_TX_GAIN_1_1,
        };
        write_table(io, gain, MODES_2G20);
    }

    fn tables_9565(&self, later: bool) {
        let io = &self.io;
        write_table(io, &tables::AR9565_1P0_SOC_PREAMBLE, 1);
        write_table(io, &tables::AR9565_1P0_MAC_CORE, 1);
        write_table(io, &tables::AR9565_1P0_BASEBAND_CORE, 1);
        write_table(io, &tables::AR9565_1P0_RADIO_CORE, 1);
        write_table(io, &tables::AR9565_1P0_SOC_POSTAMBLE, MODES_2G20);
        write_table(io, &tables::AR9331_1P1_MAC_POSTAMBLE, MODES_2G20);
        write_table(io, &tables::AR9565_1P0_BASEBAND_POSTAMBLE, MODES_2G20);
        let radio: &[[u32; 5]] = if later { &tables::AR9565_1P1_RADIO_POSTAMBLE } else { &tables::AR9565_1P0_RADIO_POSTAMBLE };
        write_table(io, radio, MODES_2G20);

        let (tx, rx) = self.eep.gain_tables();
        // Only 1 has another table; the others keep the first.
        match rx {
            1 => write_table(io, &tables::AR9565_1P0_COMMON_WO_XLNA_RX_GAIN_TABLE, 1),
            _ => write_table(io, &tables::AR9565_1P0_COMMON_RX_GAIN_TABLE, 1),
        }
        let gain: &[[u32; 5]] = match tx {
            1 => &tables::AR9565_1P0_MODES_HIGH_OB_DB_TX_GAIN_TABLE,
            3 => &tables::AR9565_1P0_MODES_HIGH_POWER_TX_GAIN_TABLE,
            _ => &tables::AR9565_1P0_MODES_LOW_OB_DB_TX_GAIN_TABLE,
        };
        write_table(io, gain, MODES_2G20);
        write_table(io, &tables::AR9565_1P0_MODES_FAST_CLOCK, 1);
    }

    fn tables_9462(&self, later: bool) {
        let io = &self.io;
        let (soc, mac): (&[[u32; 2]], &[[u32; 2]]) = match later {
            true => (&tables::AR9462_2P1_SOC_PREAMBLE, &tables::AR9462_2P1_MAC_CORE),
            false => (&tables::AR9462_2P0_SOC_PREAMBLE, &tables::AR9462_2P0_MAC_CORE),
        };
        write_table(io, soc, 1);
        write_table(io, mac, 1);
        write_table(io, &tables::AR9462_2P0_BASEBAND_CORE, 1);
        write_table(io, &tables::AR9462_2P0_RADIO_CORE, 1);
        write_table(io, &tables::AR9462_2P0_SOC_POSTAMBLE, MODES_2G20);
        write_table(io, &tables::AR9331_1P1_MAC_POSTAMBLE, MODES_2G20);
        let baseband: &[[u32; 5]] = if later { &tables::AR9462_2P1_BASEBAND_POSTAMBLE } else { &tables::AR9462_2P0_BASEBAND_POSTAMBLE };
        write_table(io, baseband, MODES_2G20);
        write_table(io, &tables::AR9462_2P0_RADIO_POSTAMBLE, MODES_2G20);
        write_table(io, &tables::AR9462_2P0_RADIO_POSTAMBLE_SYS2ANT, MODES_2G20);

        let (tx, rx) = self.eep.gain_tables();
        match rx {
            1 => write_table(io, &tables::AR9300COMMON_WO_XLNA_RX_GAIN_TABLE_2P2, 1),
            2 | 3 => write_table(io, &tables::AR9462_2P0_COMMON_MIXED_RX_GAIN, 1),
            _ => write_table(io, &tables::AR9462_2P0_COMMON_RX_GAIN, 1),
        }
        if rx == 2 {
            write_table(io, &tables::AR9462_2P0_BASEBAND_CORE_MIX_RXGAIN, 1);
            write_table(io, &tables::AR9462_2P0_BASEBAND_POSTAMBLE_MIX_RXGAIN, MODES_2G20);
        }
        if rx == 2 || rx == 3 {
            write_table(io, &tables::AR9462_2P0_BASEBAND_POSTAMBLE_5G_XLNA, MODES_2G20);
        }
        let gain: &[[u32; 5]] = match tx {
            1 => &tables::AR9462_2P0_MODES_HIGH_OB_DB_TX_GAIN,
            4 => &tables::AR9462_2P0_MODES_MIX_OB_DB_TX_GAIN,
            _ => &tables::AR9462_2P0_MODES_LOW_OB_DB_TX_GAIN,
        };
        write_table(io, gain, MODES_2G20);
    }

    /// The initialisation tables (`ar9003_hw_process_ini`).
    fn process_ini(&self) {
        let io = &self.io;
        match self.model {
            Model::Ar9485 => self.tables_9485(),
            Model::Ar9462 { later } => self.tables_9462(later),
            Model::Ar9565 { later } => self.tables_9565(later),
        }

        // ar9003_hw_override_ini.
        set_bit(io, r::AR_DIAG_SW, r::AR_DIAG_RX_DIS | r::AR_DIAG_RX_ABORT);
        let wep = a::AR_AGG_WEP_ENABLE_FIX | a::AR_AGG_WEP_ENABLE | a::AR_PCU_MISC_MODE2_CFP_IGNORE;
        rmw(io, r::AR_PCU_MISC_MODE2, wep, a::AR_ADHOC_MCAST_KEYID_ENABLE);
        if self.model.has_bluetooth() {
            io.write(a::AR_GLB_SWREG_DISCONT_MODE, a::AR_GLB_SWREG_DISCONT_EN_BT_WLAN);
        }

        self.set_channel_regs();
        io.write(a::AR_PHY_RX_CHAINMASK, self.rx_chainmask as u32);
        io.write(a::AR_PHY_CAL_CHAINMASK, self.rx_chainmask as u32);
        io.write(r::AR_SELFGEN_MASK, self.tx_chainmask as u32);
    }

    /// `ar9003_hw_set_channel_regs`.
    fn set_channel_regs(&self) {
        let io = &self.io;
        let mode = a::AR_PHY_GC_HT_EN | a::AR_PHY_GC_SHORT_GI_40 | a::AR_PHY_GC_SINGLE_HT_LTF1;
        rmw(io, a::AR_PHY_GEN_CTRL, mode, a::AR_PHY_GC_GF_DETECT_EN);
        io.write(r::AR_2040_MODE, 0);
        io.write(r::AR_GTXTO, sm(25, r::AR_GTXTO_TIMEOUT_LIMIT));
        io.write(r::AR_CST, sm(0xf, r::AR_CST_TIMEOUT_LIMIT));
    }

    fn set_power(&self, freq: u32) {
        board::set_power(&self.io, &self.eep, self.model, freq, REGULATORY_LIMIT);
    }

    fn set_delta_slope(&self, freq: u32) {
        let io = &self.io;
        let coef = 0x6400_0000 / freq;
        let (man, exp) = delta_slope(coef);
        field(io, a::AR_PHY_TIMING3, a::AR_PHY_TIMING3_DSC_MAN, man);
        field(io, a::AR_PHY_TIMING3, a::AR_PHY_TIMING3_DSC_EXP, exp);
        // The short guard interval: nine tenths.
        let (man, exp) = delta_slope(9 * coef / 10);
        field(io, a::AR_PHY_SGI_DELTA, a::AR_PHY_SGI_DSC_MAN, man);
        field(io, a::AR_PHY_SGI_DELTA, a::AR_PHY_SGI_DSC_EXP, exp);
    }

    /// `ar9003_hw_spur_mitigate`: the EEPROM lists the board's spurs.
    fn spur_mitigate(&self, freq: u32) {
        let io = &self.io;
        if self.model.is_9462() {
            // Its own spurs, the same on all boards.
            let own = [2440, 2464].map(|s| s - freq as i32).into_iter().find(|d| d.abs() < 5);
            self.cck_spur_mitigate(own);
        }
        if self.eep.spurs().next().is_none() {
            return;
        }
        let near = |s: i32| Some(s - freq as i32).filter(|d| d.abs() < SPUR_RANGE);
        let mut spurs = self.eep.spurs().skip_while(|&s| near(s).is_none());
        let spur = spurs.next().and_then(near);
        // The AR9565 also takes the one after it.
        let second = spurs.next().and_then(near).filter(|_| self.model.is_9565());

        if self.model == Model::Ar9485 {
            self.cck_spur_mitigate(spur);
        }
        // Everything off, then on for the spur.
        let on = spur.is_some() as u32;
        let (step, phase, tone) = spur.map_or((0, 0, 0), ofdm_spur);
        for f in [a::AR_PHY_TIMING4_ENABLE_SPUR_FILTER, a::AR_PHY_TIMING4_ENABLE_SPUR_RSSI, a::AR_PHY_TIMING4_ENABLE_PILOT_MASK, a::AR_PHY_TIMING4_ENABLE_CHAN_MASK] {
            field(io, a::AR_PHY_TIMING4, f, on);
        }
        field(io, a::AR_PHY_TIMING11, a::AR_PHY_TIMING11_SPUR_FREQ_SD, step);
        field(io, a::AR_PHY_TIMING11, a::AR_PHY_TIMING11_SPUR_DELTA_PHASE, phase);
        field(io, a::AR_PHY_TIMING11, a::AR_PHY_TIMING11_USE_SPUR_FILTER_IN_AGC, on);
        field(io, a::AR_PHY_TIMING11, a::AR_PHY_TIMING11_USE_SPUR_FILTER_IN_SELFCOR, if self.model.is_9565() && freq == 2437 { 0 } else { on });
        field(io, a::AR_PHY_SFCORR_EXT, a::AR_PHY_SFCORR_EXT_SPUR_SUBCHANNEL_SD, 0);
        if on != 0 {
            field(io, a::AR_PHY_SPUR_REG, a::AR_PHY_SPUR_REG_SPUR_RSSI_THRESH, 34);
        }
        field(io, a::AR_PHY_SPUR_REG, a::AR_PHY_SPUR_REG_EN_VIT_SPUR_RSSI, on);
        // The baseband is always in dynamic CCK/OFDM mode here.
        field(io, a::AR_PHY_SPUR_REG, a::AR_PHY_SPUR_REG_ENABLE_NF_RSSI_SPUR_MIT, on);
        field(io, a::AR_PHY_SPUR_REG, a::AR_PHY_SPUR_REG_ENABLE_MASK_PPM, on);
        field(io, a::AR_PHY_SPUR_REG, a::AR_PHY_SPUR_REG_MASK_RATE_CNTL, 0xff * on);
        field(io, a::AR_PHY_PILOT_SPUR_MASK, a::AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_A, tone);
        field(io, a::AR_PHY_SPUR_MASK_A, a::AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_IDX_A, tone);
        field(io, a::AR_PHY_CHAN_SPUR_MASK, a::AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_IDX_A, tone);
        field(io, a::AR_PHY_PILOT_SPUR_MASK, a::AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_A, 0xc * on);
        field(io, a::AR_PHY_CHAN_SPUR_MASK, a::AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_A, 0xc * on);
        field(io, a::AR_PHY_SPUR_MASK_A, a::AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_A, 0xa0 * on);

        // `ar9003_hw_spur_ofdm_9565`.
        if let Some(d) = second {
            let (_, _, tone) = ofdm_spur(d);
            field(io, a::AR_PHY_PILOT_SPUR_MASK, a::AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_B, tone);
            field(io, a::AR_PHY_SPUR_MASK_B, a::AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_IDX_A, tone);
            field(io, a::AR_PHY_CHAN_SPUR_MASK, a::AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_IDX_B, tone);
            field(io, a::AR_PHY_PILOT_SPUR_MASK, a::AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_B, 0xe);
            field(io, a::AR_PHY_CHAN_SPUR_MASK, a::AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_B, 0xe);
            field(io, a::AR_PHY_SPUR_MASK_B, a::AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_A, 0xa0);
        }
    }

    fn cck_spur_mitigate(&self, spur: Option<i32>) {
        let io = &self.io;
        field(io, a::AR_PHY_AGC_CONTROL, a::AR_PHY_AGC_CONTROL_YCOK_MAX, if spur.is_some() { 7 } else { 5 });
        if spur.is_some() {
            field(io, a::AR_PHY_CCK_SPUR_MIT, a::AR_PHY_CCK_SPUR_MIT_SPUR_RSSI_THR, 0x7f);
            field(io, a::AR_PHY_CCK_SPUR_MIT, a::AR_PHY_CCK_SPUR_MIT_SPUR_FILTER_TYPE, 2);
        }
        field(io, a::AR_PHY_CCK_SPUR_MIT, a::AR_PHY_CCK_SPUR_MIT_USE_CCK_SPUR_MIT, spur.is_some() as u32);
        field(io, a::AR_PHY_CCK_SPUR_MIT, a::AR_PHY_CCK_SPUR_MIT_CCK_SPUR_FREQ, spur.map_or(0, cck_spur));
    }

    fn set_frequency(&self, freq: u32) {
        let io = &self.io;
        // CCK rates at 2.4 GHz.
        io.write(a::AR_PHY_SYNTH_CONTROL, 1 << 29);
        field(io, a::AR_PHY_65NM_CH0_SYNTH4, self.model.layout().long_shift, 1);
        let word = (channel_word(freq) << 2) | (1 << 30);
        io.write(a::AR_PHY_65NM_CH0_SYNTH7, word);
        io.write(a::AR_PHY_65NM_CH0_SYNTH7, word | (1 << 31));
    }

    fn init_bb(&self) {
        let delay = self.io.read(a::AR_PHY_RX_DELAY) & a::AR_PHY_RX_DELAY_DELAY;
        self.io.write(a::AR_PHY_ACTIVE, a::AR_PHY_ACTIVE_EN);
        self.io.delay_us(delay / 10 + r::BASE_ACTIVATE_DELAY);
    }

    fn set_dma(&self) {
        let io = &self.io;
        rmw(io, r::AR_TXCFG, r::AR_TXCFG_DMASZ_128B, r::AR_TXCFG_DMASZ_MASK);
        rmw(io, r::AR_RXCFG, r::AR_RXCFG_DMASZ_128B, r::AR_RXCFG_DMASZ_MASK);
        io.write(r::AR_RXFIFO_CFG, 0x200);
        field(io, a::AR_RXBP_THRESH, a::AR_RXBP_THRESH_HP, 1);
        field(io, a::AR_RXBP_THRESH, a::AR_RXBP_THRESH_LP, 1);
        io.write(r::AR_PCU_TXBUF_CTRL, r::AR_PCU_TXBUF_CTRL_USABLE_SIZE);
    }

    /// Everything from the reset to the calibration (`ath9k_hw_reset`). The
    /// caller sets the buffer size and the status ring again, then starts
    /// receiving.
    pub fn reset(&mut self, freq: u32) -> Res<()> {
        wake(&self.io, self.wa)?;
        if self.freq != 0 {
            calib::read_nf(&self.io, &mut self.nf, self.rx_chainmask);
        }
        let io = &self.io;
        let antenna = io.read(r::AR_DEF_ANTENNA).max(1);
        let sta_id1 = io.read(r::AR_STA_ID1) & r::AR_STA_ID1_BASE_RATE_11B;
        let led_mask = r::AR_CFG_LED_ASSOC_CTL | r::AR_CFG_LED_MODE_SEL | r::AR_CFG_LED_BLINK_THRESH_SEL | r::AR_CFG_LED_BLINK_SLOW;
        let led = io.read(r::AR_CFG_LED) & led_mask;
        io.write(a::AR_PHY_ACTIVE, a::AR_PHY_ACTIVE_DIS);
        self.chip_reset()?;
        set_bit(io, a::AR_GPIO_INPUT_EN_VAL, a::AR_GPIO_JTAG_DISABLE);
        self.process_ini();
        self.set_power(freq);
        io.write(a::AR_PHY_MODE, a::AR_PHY_MODE_DYNAMIC);
        field(io, r::AR_AES_MUTE_MASK1, r::AR_AES_MUTE_MASK1_FC_MGMT, 0xc7ff);
        self.set_delta_slope(freq);
        self.spur_mitigate(freq);
        board::apply(io, &self.eep, self.model)?;
        station_mode(io, sta_id1, antenna);
        write_addresses(io, self.mac, self.bssid, self.aid);

        self.set_frequency(freq);
        self.freq = freq;
        let io = &self.io;
        mac::init_queues(io);
        mac::init_interrupt_masks(io);
        init_qos(io);
        if let Some((gpio, _)) = self.rfkill {
            // The pin is an input.
            rmw(io, a::AR_GPIO_OE_OUT, 0, a::AR_GPIO_OE_OUT_DRV << (gpio * 2));
        }
        set_bit(io, r::AR_PCU_MISC, r::AR_PCU_MIC_NEW_LOC_ENA);
        global_settings(io, CLOCKRATE, false);
        set_bit(io, r::AR_STA_ID1, r::AR_STA_ID1_PRESERVE_SEQNUM);
        self.set_dma();
        io.write(a::AR_OBS, 8);
        // Interrupt mitigation.
        field(io, r::AR_RIMT, r::AR_RIMT_LAST, 500);
        field(io, r::AR_RIMT, r::AR_RIMT_FIRST, 2000);
        self.init_bb();
        calib::init_cal(io, self.model, self.tx_chainmask, self.rx_chainmask)?;
        self.iq_running = true;
        let io = &self.io;
        io.write(r::AR_CFG_LED, led | r::AR_CFG_SCLK_32KHZ);
        calib::load_nf(io, &self.nf, self.rx_chainmask)?;
        calib::start_nf(io, true);
        Ok(())
    }

    /// Another 2.4 GHz channel, always through a whole reset: the fast change
    /// of Linux leaves in the receive FIFO buffers whose fate the public
    /// sources do not tell. The caller does the same as after [`Self::reset`].
    pub fn change_channel(&mut self, freq: u32) -> Res<()> {
        // The noise floor belongs to the old channel.
        self.freq = 0;
        self.nf.reset();
        self.reset(freq)
    }

    /// The periodic calibration (`ar9003_hw_calibrate`), as
    /// [`crate::hw::Ath::periodic`].
    pub fn periodic(&mut self, long: bool, iq: bool) -> Res<()> {
        if self.iq_running && calib::finish_iq(&self.io, self.model, self.rx_chainmask) {
            self.iq_running = false;
        }
        if long && calib::read_nf(&self.io, &mut self.nf, self.rx_chainmask) {
            calib::load_nf(&self.io, &self.nf, self.rx_chainmask)?;
            calib::start_nf(&self.io, false);
        }
        if iq && !self.iq_running {
            calib::start_iq(&self.io);
            self.iq_running = true;
        }
        Ok(())
    }
}
