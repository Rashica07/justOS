//! Calibration: the offsets and carrier leak of the radio, the power
//! amplifier of the AR9285, the noise floor, I/Q mismatch and the
//! temperature compensation (calib.c and ar9002_calib.c).
//!
//! The ADC gain and DC calibrations of ath9k run only on 40 MHz channels,
//! which the driver does not use.

use crate::hw::{Ath, TIMING_CTRL4_0};
use crate::{clr_bit, field, ms, r, rmw, set_bit, sm, wait, Chip, Fail, Io, Res};

/// Entries of the noise floor history (`ATH9K_NF_CAL_HIST_MAX`).
const HIST: usize = 5;

/// AR_PHY_CAL_MEAS_n(chain) of ar9002_phy.h.
const fn cal_meas(n: u32, chain: u32) -> u32 {
    0x9c10 + n * 4 + (chain << 12)
}

/// The acceptable noise floor readings of a chip at 2.4 GHz, in dBm.
#[derive(Debug, Clone, Copy)]
pub struct NfLimits {
    pub min: i16,
    pub max: i16,
    pub nominal: i16,
}

pub fn nf_limits(chip: Chip) -> NfLimits {
    match chip {
        Chip::Ar9285 => NfLimits { min: -127, max: -108, nominal: -118 },
        Chip::Ar9287 => NfLimits { min: -127, max: -97, nominal: -112 },
    }
}

#[derive(Debug, Clone, Copy)]
struct Chain {
    buffer: [i16; HIST],
    next: usize,
    value: i16,
    /// Readings taken as they come before the median is used.
    unfiltered: u8,
}

/// The median-filtered noise floor of both chains, for one channel.
#[derive(Debug, Clone, Copy)]
pub struct NfHistory {
    limits: NfLimits,
    chains: [Chain; 2],
}

impl NfHistory {
    pub fn new(chip: Chip) -> NfHistory {
        NfHistory::with(nf_limits(chip))
    }

    pub fn with(limits: NfLimits) -> NfHistory {
        let chain = Chain { buffer: [limits.nominal; HIST], next: 0, value: limits.nominal, unfiltered: 5 };
        NfHistory { limits, chains: [chain; 2] }
    }

    pub fn reset(&mut self) {
        *self = NfHistory::with(self.limits);
    }

    /// Takes a reading of one chain: out of range readings are corrected
    /// (`ath9k_hw_nf_sanitize`), then filtered.
    pub fn add(&mut self, chain: usize, reading: i16) {
        let l = self.limits;
        let v = if reading > l.max {
            l.max
        } else if reading < l.min {
            l.nominal
        } else {
            reading
        };
        let c = &mut self.chains[chain];
        c.buffer[c.next] = v;
        c.next = (c.next + 1) % HIST;
        c.value = if c.unfiltered > 0 {
            c.unfiltered -= 1;
            v
        } else {
            let mut sorted = c.buffer;
            sorted.sort_unstable();
            sorted[HIST / 2]
        };
        c.value = c.value.min(l.max);
    }

    pub fn value(&self, chain: usize) -> i16 {
        self.chains[chain].value
    }
}

/// The I/Q calibration in progress.
#[derive(Debug, Clone, Copy, Default)]
pub struct Cal {
    pub iq_running: bool,
    /// The last offset the AR9285 amplifier calibration found.
    pa_offset: Option<u32>,
    pa_skip: u32,
    pa_skip_max: u32,
}

impl Cal {
    pub fn new() -> Cal {
        Cal { pa_skip_max: 1, ..Cal::default() }
    }
}

/// A reading of `MINCCA_PWR` is a signed 9-bit number.
pub fn sign_extend9(v: u32) -> i16 {
    ((v << 23) as i32 >> 23) as i16
}

/// The register value that makes the hardware use `nf` dBm.
pub fn nf_register(nf: i16) -> u32 {
    ((nf as i32 as u32) << 1) & 0x1ff
}

/// The I/Q correction coefficients from the measured powers and correlation
/// (`ar9002_hw_iqcalibrate`): `(q_i, q_q)` field values.
pub fn iq_coefficients(power_i: u32, power_q: u32, corr: u32) -> Option<(u32, u32)> {
    let negative = corr > 0x8000_0000;
    let corr = if negative { corr.wrapping_neg() } else { corr };
    let i_den = (power_i / 2 + power_q / 2) / 128;
    let q_den = power_q / 64;
    if power_q == 0 || i_den == 0 || q_den == 0 {
        return None;
    }
    let mut i = (corr / i_den) & 0x3f;
    if !negative {
        i = 0x40u32.wrapping_sub(i);
    }
    let q = ((power_i / q_den) as i32 - 64).clamp(-16, 15);
    Some((i, q as u32))
}

fn nf_regs(chain: u32) -> u32 {
    if chain == 0 {
        r::AR_PHY_CCA
    } else {
        r::AR_PHY_CH1_CCA
    }
}

/// `ath9k_hw_start_nfcal`.
pub fn start_nf(io: &impl Io, reg: u32, update: bool) {
    set_bit(io, reg, r::AR_PHY_AGC_CONTROL_ENABLE_NF);
    if update {
        clr_bit(io, reg, r::AR_PHY_AGC_CONTROL_NO_UPDATE_NF);
    } else {
        set_bit(io, reg, r::AR_PHY_AGC_CONTROL_NO_UPDATE_NF);
    }
    set_bit(io, reg, r::AR_PHY_AGC_CONTROL_NF);
}

/// Tells the baseband the noise floor to use (`ath9k_hw_loadnf`).
pub fn load_nf(io: &impl Io, agc: u32, chains: &[(u32, i16)]) -> Res<()> {
    let before = io.read(agc);
    for &(reg, nf) in chains {
        rmw(io, reg, nf_register(nf), 0x1ff);
    }
    if before & r::AR_PHY_AGC_CONTROL_NF != 0 {
        clr_bit(io, agc, r::AR_PHY_AGC_CONTROL_NF);
    }
    clr_bit(io, agc, r::AR_PHY_AGC_CONTROL_ENABLE_NF);
    clr_bit(io, agc, r::AR_PHY_AGC_CONTROL_NO_UPDATE_NF);
    set_bit(io, agc, r::AR_PHY_AGC_CONTROL_NF);
    // Up to 222 ms, as ath9k waits.
    let mut loaded = false;
    for _ in 0..22200 {
        if io.read(agc) & r::AR_PHY_AGC_CONTROL_NF == 0 {
            loaded = true;
            break;
        }
        io.delay_us(10);
    }
    if before & r::AR_PHY_AGC_CONTROL_NF != 0 {
        let keep = before & (r::AR_PHY_AGC_CONTROL_ENABLE_NF | r::AR_PHY_AGC_CONTROL_NO_UPDATE_NF);
        set_bit(io, agc, keep);
        set_bit(io, agc, r::AR_PHY_AGC_CONTROL_NF);
    }
    if !loaded {
        return Err(Fail("the noise floor does not load", io.read(agc)));
    }
    for &(reg, _) in chains {
        rmw(io, reg, nf_register(-50), 0x1ff);
    }
    Ok(())
}

/// Starts an I/Q measurement.
fn start_iq(io: &impl Io) {
    field(io, TIMING_CTRL4_0, r::AR_PHY_TIMING_CTRL4_IQCAL_LOG_COUNT_MAX, r::PER_MAX_LOG_COUNT);
    io.write(r::AR_PHY_CALMODE, r::AR_PHY_CALMODE_IQ);
    set_bit(io, TIMING_CTRL4_0, r::AR_PHY_TIMING_CTRL4_DO_CAL);
}

/// Runs one AGC/offset calibration and waits for it.
fn run_agc_cal(io: &impl Io) -> Res<()> {
    let reg = r::AR9002_PHY_AGC_CONTROL;
    set_bit(io, reg, r::AR_PHY_AGC_CONTROL_CAL);
    if !wait(io, reg, r::AR_PHY_AGC_CONTROL_CAL, 0) {
        return Err(Fail("offset calibration does not end", io.read(reg)));
    }
    Ok(())
}

/// `ar9285_hw_cl_cal` for a 20 MHz channel: offsets and carrier leak.
fn cl_cal_9285(io: &impl Io) -> Res<()> {
    let agc = r::AR9002_PHY_AGC_CONTROL;
    set_bit(io, r::AR_PHY_CL_CAL_CTL, r::AR_PHY_CL_CAL_ENABLE);
    set_bit(io, r::AR_PHY_CL_CAL_CTL, r::AR_PHY_PARALLEL_CAL_ENABLE);
    set_bit(io, r::AR_PHY_TURBO, r::AR_PHY_FC_DYN2040_EN);
    clr_bit(io, agc, r::AR_PHY_AGC_CONTROL_FLTR_CAL);
    clr_bit(io, r::AR_PHY_TPCRG1, r::AR_PHY_TPCRG1_PD_CAL_ENABLE);
    run_agc_cal(io)?;
    clr_bit(io, r::AR_PHY_TURBO, r::AR_PHY_FC_DYN2040_EN);
    clr_bit(io, r::AR_PHY_CL_CAL_CTL, r::AR_PHY_PARALLEL_CAL_ENABLE);
    clr_bit(io, r::AR_PHY_CL_CAL_CTL, r::AR_PHY_CL_CAL_ENABLE);
    clr_bit(io, r::AR_PHY_ADC_CTL, r::AR_PHY_ADC_CTL_OFF_PWDADC);
    set_bit(io, agc, r::AR_PHY_AGC_CONTROL_FLTR_CAL);
    set_bit(io, r::AR_PHY_TPCRG1, r::AR_PHY_TPCRG1_PD_CAL_ENABLE);
    run_agc_cal(io)?;
    set_bit(io, r::AR_PHY_ADC_CTL, r::AR_PHY_ADC_CTL_OFF_PWDADC);
    clr_bit(io, r::AR_PHY_CL_CAL_CTL, r::AR_PHY_CL_CAL_ENABLE);
    clr_bit(io, agc, r::AR_PHY_AGC_CONTROL_FLTR_CAL);
    Ok(())
}

/// `ar9285_hw_clc`: redoes the carrier leak calibration with another bias if
/// too many of its results are zero.
fn carrier_leak_9285(io: &impl Io) -> Res<()> {
    cl_cal_9285(io)?;
    let max = ms(io.read(r::AR_PHY_TX_PWRCTRL7), r::AR_PHY_TX_PWRCTRL_TX_GAIN_TAB_MAX);
    let mut seen = 0u32;
    for i in 0..=max {
        seen |= 1 << ms(io.read(r::AR_PHY_TX_GAIN_TBL1 + (i << 2)), r::AR_PHY_TX_GAIN_CLC);
    }
    let zeros: u32 = (0..seen.count_ones())
        .map(|i| {
            let v = io.read(r::AR_PHY_CLC_TBL1 + (i << 2));
            (v & r::AR_PHY_CLC_I0 == 0) as u32 + (v & r::AR_PHY_CLC_Q0 == 0) as u32
        })
        .sum();
    if zeros > r::AR9285_CLCAL_REDO_THRESH {
        let org = io.read(r::AR9285_RF2G5);
        let bias = if io.read(r::AR_AN_SYNTH9) & 7 == 1 { r::AR9285_RF2G5_IC50TX_XE_SET } else { r::AR9285_RF2G5_IC50TX_SET };
        io.write(r::AR9285_RF2G5, (org & r::AR9285_RF2G5_IC50TX) | bias);
        let done = cl_cal_9285(io);
        io.write(r::AR9285_RF2G5, org);
        done?;
    }
    Ok(())
}

impl<I: Io> Ath<I> {
    /// `ar9285_hw_pa_cal`: the offset of the power amplifier. Not run on
    /// boards with the high-power amplifier.
    fn pa_cal(&mut self, reset: bool) {
        if self.chip != Chip::Ar9285 || self.eep.tx_gain_high_power() {
            return;
        }
        if !reset && self.cal.pa_skip > 0 {
            self.cal.pa_skip -= 1;
            return;
        }
        let io = &self.io;
        const SAVED: [u32; 7] = [0x786c, 0x7854, 0x7820, 0x7824, 0x7868, 0x783c, 0x7838];
        let saved = SAVED.map(|reg| io.read(reg));
        clr_bit(io, 0x7834, 1);
        set_bit(io, 0x9808, 1 << 27);
        field(io, r::AR9285_AN_TOP3, r::AR9285_AN_TOP3_PWDDAC, 1);
        field(io, r::AR9285_AN_RXTXBB1, r::AR9285_AN_RXTXBB1_PDRXTXBB1, 1);
        field(io, r::AR9285_AN_RXTXBB1, r::AR9285_AN_RXTXBB1_PDV2I, 1);
        field(io, r::AR9285_AN_RXTXBB1, r::AR9285_AN_RXTXBB1_PDDACIF, 1);
        field(io, r::AR9285_AN_RF2G2, r::AR9285_AN_RF2G2_OFFCAL, 0);
        field(io, r::AR9285_AN_RF2G7, r::AR9285_AN_RF2G7_PWDDB, 0);
        field(io, r::AR9285_AN_RF2G1, r::AR9285_AN_RF2G1_ENPACAL, 0);
        field(io, r::AR9285_AN_RF2G1, r::AR9285_AN_RF2G1_PDPADRV1, 0);
        field(io, r::AR9285_AN_RF2G1, r::AR9285_AN_RF2G1_PDPADRV2, 0);
        field(io, r::AR9285_AN_RF2G1, r::AR9285_AN_RF2G1_PDPAOUT, 0);
        field(io, r::AR9285_AN_RF2G8, r::AR9285_AN_RF2G8_PADRVGN2TAB0, 7);
        field(io, r::AR9285_AN_RF2G7, r::AR9285_AN_RF2G7_PADRVGN2TAB0, 0);
        let ccomp = ms(io.read(r::AR9285_AN_RF2G6), r::AR9285_AN_RF2G6_CCOMP);
        field(io, r::AR9285_AN_RF2G6, r::AR9285_AN_RF2G6_CCOMP, 0xf);
        io.write(r::AR9285_AN_TOP2, 0xca03_58a0);
        io.delay_us(30);
        field(io, r::AR9285_AN_RF2G6, r::AR9285_AN_RF2G6_OFFS, 0);
        field(io, r::AR9285_AN_RF2G3, r::AR9285_AN_RF2G3_PDVCCOMP, 0);
        for i in (1..=6).rev() {
            set_bit(io, 0x7834, 1 << (19 + i));
            io.delay_us(1);
            let v = io.read(0x7834) & !(1 << (19 + i));
            let spare = ms(io.read(0x7840), r::AR9285_AN_RXTXBB1_SPARE9);
            io.write(0x7834, v | (spare << (19 + i)));
        }
        field(io, r::AR9285_AN_RF2G3, r::AR9285_AN_RF2G3_PDVCCOMP, 1);
        io.delay_us(1);
        let spare = ms(io.read(r::AR9285_AN_RF2G9), r::AR9285_AN_RXTXBB1_SPARE9);
        field(io, r::AR9285_AN_RF2G3, r::AR9285_AN_RF2G3_PDVCCOMP, spare);
        let high = ms(io.read(r::AR9285_AN_RF2G6), r::AR9285_AN_RF2G6_OFFS);
        let low = ms(io.read(r::AR9285_AN_RF2G3), r::AR9285_AN_RF2G3_PDVCCOMP);
        let offset = (high << 1) | low;
        // A stable result is measured less and less often.
        if !reset && self.cal.pa_offset == Some(offset) {
            if self.cal.pa_skip_max < r::MAX_PACAL_SKIPCOUNT {
                self.cal.pa_skip_max *= 2;
            }
            self.cal.pa_skip = self.cal.pa_skip_max;
        } else {
            self.cal.pa_skip_max = 1;
            self.cal.pa_skip = 0;
            self.cal.pa_offset = Some(offset);
        }
        field(io, r::AR9285_AN_RF2G6, r::AR9285_AN_RF2G6_OFFS, offset >> 1);
        field(io, r::AR9285_AN_RF2G3, r::AR9285_AN_RF2G3_PDVCCOMP, offset & 1);
        set_bit(io, 0x7834, 1);
        clr_bit(io, 0x9808, 1 << 27);
        for (reg, value) in SAVED.into_iter().zip(saved) {
            io.write(reg, value);
        }
        field(io, r::AR9285_AN_RF2G6, r::AR9285_AN_RF2G6_CCOMP, ccomp);
    }

    /// The calibrations that follow a reset (`ar9002_hw_init_cal`).
    pub(crate) fn init_cal(&mut self) -> Res<()> {
        match self.chip {
            Chip::Ar9285 => carrier_leak_9285(&self.io)?,
            Chip::Ar9287 => {
                let agc = r::AR9002_PHY_AGC_CONTROL;
                set_bit(&self.io, agc, r::AR_PHY_AGC_CONTROL_FLTR_CAL);
                run_agc_cal(&self.io)?;
                clr_bit(&self.io, agc, r::AR_PHY_AGC_CONTROL_FLTR_CAL);
            }
        }
        self.pa_cal(true);
        self.nf.reset();
        self.load_nf()?;
        start_nf(&self.io, r::AR9002_PHY_AGC_CONTROL, true);
        self.cal.iq_running = false;
        Ok(())
    }

    /// Takes the noise floor the hardware measured, if it finished
    /// (`ath9k_hw_getnf`).
    pub(crate) fn read_nf(&mut self) -> bool {
        if self.io.read(r::AR9002_PHY_AGC_CONTROL) & r::AR_PHY_AGC_CONTROL_NF != 0 {
            return false;
        }
        let chain0 = sign_extend9(ms(self.io.read(r::AR_PHY_CCA), r::AR9280_PHY_MINCCA_PWR));
        self.nf.add(0, chain0);
        if self.rx_chainmask & 2 != 0 {
            let chain1 = sign_extend9(ms(self.io.read(r::AR_PHY_CH1_CCA), r::AR9280_PHY_CH1_MINCCA_PWR));
            self.nf.add(1, chain1);
        }
        true
    }

    /// Tells the baseband the noise floor to use (`ath9k_hw_loadnf`).
    pub(crate) fn load_nf(&mut self) -> Res<()> {
        let values = [(nf_regs(0), self.nf.value(0)), (nf_regs(1), self.nf.value(1))];
        let from = if self.rx_chainmask & 1 != 0 { 0 } else { 1 };
        let to = if self.rx_chainmask & 2 != 0 { 2 } else { 1 };
        load_nf(&self.io, r::AR9002_PHY_AGC_CONTROL, &values[from..to])
    }

    /// The periodic calibration (`ar9002_hw_calibrate`). `long` is asked
    /// about every 30 seconds, `iq` starts an I/Q measurement.
    pub fn periodic(&mut self, long: bool, iq: bool) -> Res<()> {
        if self.cal.iq_running && self.io.read(TIMING_CTRL4_0) & r::AR_PHY_TIMING_CTRL4_DO_CAL == 0 {
            self.finish_iq();
        }
        if long {
            if self.read_nf() {
                self.load_nf()?;
            }
            start_nf(&self.io, r::AR9002_PHY_AGC_CONTROL, false);
            self.pa_cal(false);
            self.temp_compensation();
        }
        if iq && !self.cal.iq_running {
            start_iq(&self.io);
            self.cal.iq_running = true;
        }
        Ok(())
    }

    fn finish_iq(&mut self) {
        let io = &self.io;
        self.cal.iq_running = false;
        for chain in 0..2u32 {
            if self.rx_chainmask & (1 << chain) == 0 {
                continue;
            }
            let [i, q, corr] = [0, 1, 2].map(|n| io.read(cal_meas(n, chain)));
            if let Some((qi, qq)) = iq_coefficients(i, q, corr) {
                let reg = TIMING_CTRL4_0 + (chain << 12);
                field(io, reg, r::AR_PHY_TIMING_CTRL4_IQCORR_Q_I_COFF, qi);
                field(io, reg, r::AR_PHY_TIMING_CTRL4_IQCORR_Q_Q_COFF, qq);
            }
        }
        set_bit(io, TIMING_CTRL4_0, r::AR_PHY_TIMING_CTRL4_IQCORR_ENABLE);
    }

    /// Open-loop power of the AR9287: follows the temperature sensor
    /// (`ar9287_hw_olc_temp_compensation`).
    fn temp_compensation(&self) {
        if !self.eep.open_loop() {
            return;
        }
        let io = &self.io;
        let now = ms(io.read(r::AR_PHY_TX_PWRCTRL4), r::AR_PHY_TX_PWRCTRL_PD_AVG_OUT);
        let init = self.eep.init_pdadc();
        if init == 0 || now == 0 {
            return;
        }
        let slope = self.eep.temp_sense_slope() as i32;
        let delta = if slope == 0 { 0 } else { (now as i32 - init as i32) * 4 / slope };
        let value = sm(delta as u32, r::AR_PHY_TX_PWRCTRL_OLPC_TEMP_COMP);
        for reg in [r::AR_PHY_CH0_TX_PWRCTRL11, r::AR_PHY_CH1_TX_PWRCTRL11] {
            rmw(io, reg, value, r::AR_PHY_TX_PWRCTRL_OLPC_TEMP_COMP);
        }
    }
}
