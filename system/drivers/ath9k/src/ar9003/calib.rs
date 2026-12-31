//! Calibration of the AR9485, AR9462 and AR9565 (`ar9003_calib.c`): receive
//! offsets and peak detector, transmit and receive I/Q mismatch, noise floor.
//!
//! PAPRD, the predistortion of the power amplifier, is not here: without it
//! the amplifier is only less linear at the highest power.

use super::{chains, of_chain, of_radio, regs as a, Layout, Model};
use crate::calib::{sign_extend9, NfHistory, NfLimits};
use crate::{field, ms, set_bit, sm, wait, Fail, Io, Res};

pub fn nf_limits(model: Model) -> NfLimits {
    let (min, nominal) = match model {
        Model::Ar9485 => (a::AR_PHY_CCA_MIN_GOOD_VAL_9300_2GHZ, a::AR_PHY_CCA_NOM_VAL_9300_2GHZ),
        Model::Ar9462 { .. } | Model::Ar9565 { .. } => (a::AR_PHY_CCA_MIN_GOOD_VAL_9462_2GHZ, a::AR_PHY_CCA_NOM_VAL_9462_2GHZ),
    };
    NfLimits { min: min as i16, max: a::AR_PHY_CCA_MAX_GOOD_VAL_9300_2GHZ as i16, nominal: nominal as i16 }
}

const DELPT: i32 = 32;
const MAX_MEASUREMENT: usize = 8;
const MAX_MAG_DELTA: i32 = 11;
const MAX_PHS_DELTA: i32 = 10;

// The registers of chain 0 that the headers write as macros.
const GAINSTAGES: u32 = a::AR_PHY_65NM_BASE + 0x8;
const RXRF_AGC: u32 = a::AR_PHY_65NM_BASE + 0xc;
const RXTX2: u32 = a::AR_PHY_65NM_BASE + 0x104;

/// `ar9003_hw_find_mag_approx`: |re, im| without a square root.
fn magnitude(re: i32, im: i32) -> i32 {
    let (x, y) = (re.wrapping_abs(), im.wrapping_abs());
    let (max, min) = if x > y { (x, y) } else { (y, x) };
    max - max / 32 + min / 8 + min / 4
}

/// The least and the most a 7-bit coefficient of the correction holds.
fn quantise(mag: i32, phs: i32) -> i32 {
    let q = (mag.wrapping_mul(128) / S).clamp(-63, 63);
    let i = (phs.wrapping_mul(256) / S).clamp(-63, 63);
    q * 128 + (i & 0x7f)
}

const S: i32 = 1 << 15;

/// `ar9003_hw_calc_iq_corr`: the transmit coefficient from the six words of a
/// loopback measurement, magnitude in bits 7–13 and phase in 0–6.
pub fn tx_correction(w: &[u32; 6]) -> Option<i32> {
    let low = |n: usize| (w[n] & 0xfff) as i32;
    let middle = |n: usize| (w[n] >> 12 & 0xfff) as i32;
    let across = |n: usize| ((w[n] >> 24 & 0xff) | (w[n + 1] & 0xf) << 8) as i32;
    let high = |n: usize| (w[n] >> 4 & 0xfff) as i32;
    let signed = |v: i32| if v > 0x800 { v - 0x1000 } else { v };

    // Attenuation 0 and 1, with and without the phase shift: I²−Q², I²+Q²
    // and the correlation.
    let a0d0 = (signed(low(0)), signed(middle(0)), signed(across(0)));
    let a0d1 = (signed(high(1)), low(2), signed(middle(2)));
    let a1d0 = (signed(across(2)), signed(high(3)), signed(low(4)));
    let a1d1 = (signed(middle(4)), signed(across(4)), signed(high(5)));
    let all = [a0d0, a0d1, a1d0, a1d1];
    if all.iter().any(|&(m, p, c)| p <= 0 || p <= m || p <= c) || !(1024..=2047).contains(&a0d0.1) {
        return None;
    }

    let [(mag00, phs00), (mag01, phs01), (mag10, phs10), (mag11, phs11)] = all.map(|(m, p, c)| (m * S / p, c * S / p));
    let shift = |v: i32| v.wrapping_mul(256) / DELPT;
    let (sin1, cos1) = (shift(mag00 - mag01), shift(phs01 - phs00));
    let (sin2, cos2) = (shift(mag10 - mag11), shift(phs11 - phs10));
    let (m1, m2) = (magnitude(cos1, sin1), magnitude(cos2, sin2));
    if m1 == 0 || m2 == 0 {
        return None;
    }
    let (sin1, cos1) = (sin1.wrapping_mul(S) / m1, cos1.wrapping_mul(S) / m1);
    let (sin2, cos2) = (sin2.wrapping_mul(S) / m2, cos2.wrapping_mul(S) / m2);

    // ar9003_hw_solve_iq_cal.
    let (f1, f3) = (cos1 - cos2, sin1 - sin2);
    let f2 = ((f1 >> 3).wrapping_mul(f1 >> 3).wrapping_add((f3 >> 3).wrapping_mul(f3 >> 3))) >> 9;
    if f2 == 0 {
        return None;
    }
    let mag_tx = f1.wrapping_mul(mag00 - mag10).wrapping_add(f3.wrapping_mul(phs00 - phs10)).wrapping_div(f2);
    let phs_tx = f3.wrapping_mul(mag10 - mag00).wrapping_add(f1.wrapping_mul(phs00 - phs10)).wrapping_div(f2);
    let mag_rx = mag00.wrapping_sub(cos1.wrapping_mul(mag_tx).wrapping_add(sin1.wrapping_mul(phs_tx)) / S);
    if mag_tx == S || mag_rx == -S {
        return None;
    }
    let mag = mag_tx.wrapping_mul(S).wrapping_div(S.wrapping_sub(mag_tx));
    Some(quantise(mag, phs_tx.wrapping_neg()))
}

/// `ar9003_hw_detect_outlier`: if the values spread too much, the farthest
/// one becomes the average of the others.
pub fn replace_outlier(v: &mut [i32], max_delta: i32) {
    let (mut max, mut min, mut max_at, mut min_at) = (-64, 63, 0, 0);
    for (n, &x) in v.iter().enumerate() {
        if x > max {
            (max, max_at) = (x, n);
        } else if x < min {
            (min, min_at) = (x, n);
        }
    }
    let inside = |x: &&i32| x.abs() < max.abs() || x.abs() < min.abs();
    let count = v.iter().filter(inside).count() as i32;
    let average = if count > 0 { v.iter().filter(inside).sum::<i32>() / count } else { v.last().copied().unwrap_or(0) };
    if (max - min).abs() > max_delta {
        v[if (max - average).abs() > (min - average).abs() { max_at } else { min_at }] = average;
    }
}

/// The receive coefficients from the powers and the correlation
/// (`ar9003_hw_iqcalibrate`): `(q_i, q_q)` field values.
pub fn rx_coefficients(power_i: u32, power_q: u32, corr: u32) -> Option<(u32, u32)> {
    let negative = corr > 0x8000_0000;
    let corr = if negative { corr.wrapping_neg() } else { corr };
    let i_den = (power_i / 2 + power_q / 2) / 256;
    let q_den = power_q / 64;
    if i_den == 0 || q_den == 0 {
        return None;
    }
    let i = (corr / i_den).min(63) as i32;
    let i = if negative { i } else { -i };
    let q = ((power_i / q_den) as i32).wrapping_sub(64).clamp(-63, 63);
    Some((i as u32 & 0x7f, q as u32 & 0x7f))
}

/// `ar9003_hw_manual_peak_cal`: searches the peak detector's threshold by
/// halves, with the receiver off.
fn peak_detector(io: &impl Io, chain: usize) {
    let [gainstages, agc, rxtx2] = [GAINSTAGES, RXRF_AGC, RXTX2].map(|reg| of_radio(reg, chain));
    field(io, gainstages, a::AR_PHY_65NM_RXRF_GAINSTAGES_RX_OVERRIDE, 1);
    field(io, gainstages, a::AR_PHY_65NM_RXRF_GAINSTAGES_LNAON_CALDC, 0);
    field(io, gainstages, a::AR_PHY_65NM_RXRF_GAINSTAGES_LNA2G_GAIN_OVR, 0);
    field(io, rxtx2, a::AR_PHY_65NM_RXTX2_RXON_OVR, 1);
    field(io, rxtx2, a::AR_PHY_65NM_RXTX2_RXON, 0);
    field(io, agc, a::AR_PHY_65NM_RXRF_AGC_AGC_OVERRIDE, 1);
    field(io, agc, a::AR_PHY_65NM_RXRF_AGC_AGC_ON_OVR, 1);
    field(io, agc, a::AR_PHY_65NM_RXRF_AGC_AGC_CAL_OVR, 1);
    field(io, agc, a::AR_PHY_65NM_RXRF_AGC_AGC2G_DBDAC_OVR, 0);
    let mut total = 0;
    for bit in (0..6).rev() {
        field(io, agc, a::AR_PHY_65NM_RXRF_AGC_AGC2G_CALDAC_OVR, total | 1 << bit);
        io.delay_us(100);
        if ms(io.read(agc), a::AR_PHY_65NM_RXRF_AGC_AGC_OUT) == 0 {
            total |= 1 << bit;
        }
    }
    field(io, agc, a::AR_PHY_65NM_RXRF_AGC_AGC2G_CALDAC_OVR, total);
    field(io, gainstages, a::AR_PHY_65NM_RXRF_GAINSTAGES_RX_OVERRIDE, 0);
    field(io, rxtx2, a::AR_PHY_65NM_RXTX2_RXON_OVR, 0);
    field(io, agc, a::AR_PHY_65NM_RXRF_AGC_AGC_CAL_OVR, 0);
}

/// Which part of the 64-bit words of the channel memory is read.
fn half(io: &impl Io, upper: bool) {
    field(io, a::AR_PHY_CHAN_INFO_MEMORY, a::AR_PHY_CHAN_INFO_TAB_S2_READ, upper as u32);
}

/// The magnitude and phase corrections of a chain for the `n` gains measured.
fn tx_iq_of(io: &impl Io, l: &Layout, chain: usize, n: usize) -> Option<[[i32; MAX_MEASUREMENT]; 2]> {
    let [mut mag, mut phs] = [[0i32; MAX_MEASUREMENT]; 2];
    for im in 0..n {
        if io.read(of_chain(l.tx_iq_status, chain)) & a::AR_PHY_TX_IQCAL_STATUS_FAILED != 0 {
            return None;
        }
        let mut words = [0; 6];
        for j in 0..3 {
            let at = of_chain(a::AR_PHY_CHAN_INFO_TAB_0, chain) + 4 * (3 * im + j) as u32;
            half(io, false);
            words[2 * j] = io.read(at);
            half(io, true);
            words[2 * j + 1] = io.read(at) & 0xffff;
        }
        let c = tx_correction(&words)?;
        let signed = |v: i32| if v > 63 { v - 128 } else { v };
        mag[im] = signed(c >> 7 & 0x7f);
        phs[im] = signed(c & 0x7f);
    }
    if n > 1 {
        replace_outlier(&mut mag[..n], MAX_MAG_DELTA);
        replace_outlier(&mut phs[..n], MAX_PHS_DELTA);
    }
    Some([mag, phs])
}

/// `ar9003_hw_tx_iq_cal_post_proc`: the transmit correction of every gain the
/// hardware measured. With a measurement that failed the correction stays as
/// it was, on all chains, as in Linux.
fn tx_iq(io: &impl Io, l: &Layout, tx: u8) {
    let status = io.read(l.tx_iq_status);
    let n = (ms(status, a::AR_PHY_CALIBRATED_GAINS_0) as usize).min(MAX_MEASUREMENT);
    let mut found = [[[0; MAX_MEASUREMENT]; 2]; 2];
    for chain in chains(tx) {
        let Some(c) = tx_iq_of(io, l, chain, n) else { return };
        found[chain] = c;
    }
    for chain in chains(tx) {
        let [mag, phs] = found[chain];
        for im in 0..n {
            let part = if im % 2 == 0 { a::AR_PHY_TX_IQCAL_CORR_COEFF_00_COEFF_TABLE } else { a::AR_PHY_TX_IQCAL_CORR_COEFF_01_COEFF_TABLE };
            let reg = of_chain(l.tx_iq_coefficients, chain) + 4 * (im / 2) as u32;
            field(io, reg, part, (phs[im] & 0x7f | (mag[im] & 0x7f) << 7) as u32);
        }
    }
    field(io, a::AR_PHY_TX_IQCAL_CONTROL_3, a::AR_PHY_TX_IQCAL_CONTROL_3_IQCORR_EN, 1);
    field(io, a::AR_PHY_RX_IQCAL_CORR_B0, a::AR_PHY_RX_IQCAL_CORR_B0_LOOPBACK_IQCORR_EN, 1);
}

/// Has the radio of the AR9462 keep what the calibration finds, starting from
/// nothing (`ar9003_hw_rtt_enable`, `ar9003_hw_rtt_clear_hist`).
fn keep_radio(io: &impl Io, rx: u8) {
    const TABLE: u32 = a::AR_SM_BASE + 0x384;
    const DATA: u32 = a::AR_SM_BASE + 0x388;
    io.write(a::AR_PHY_RTT_CTRL, 1);
    field(io, a::AR_PHY_RTT_CTRL, a::AR_PHY_RTT_CTRL_RESTORE_MASK, 0);
    let access = a::AR_PHY_RTT_SW_RTT_TABLE_ACCESS;
    for chain in chains(rx) {
        let table = of_chain(TABLE, chain);
        for entry in 0..a::MAX_RTT_TABLE_ENTRY {
            io.write(of_chain(DATA, chain), 0);
            let at = sm(entry, a::AR_PHY_RTT_SW_RTT_TABLE_ADDR);
            let write = at | a::AR_PHY_RTT_SW_RTT_TABLE_WRITE;
            io.write(table, write);
            io.delay_us(1);
            for value in [write | access, at | access] {
                io.write(table, value);
                io.delay_us(1);
                if !wait(io, table, access, 0) {
                    // The next entry, as Linux does.
                    break;
                }
            }
        }
    }
}

/// The calibration after a reset (`ar9003_hw_init_cal_pcoem`), leaving a
/// receive I/Q measurement running. `tx` and `rx` are the masks of the chains.
pub fn init_cal(io: &impl Io, model: Model, tx: u8, rx: u8) -> Res<()> {
    let l = model.layout();
    if model.is_9462() {
        keep_radio(io, rx);
    }
    // The carrier leak calibration, if the tables enable it.
    let leak = io.read(a::AR_PHY_CL_CAL_CTL) & a::AR_PHY_CL_CAL_ENABLE != 0;
    // On the newer chips the tables decide about the transmit I/Q one, too.
    let iq = a::AR_PHY_TX_IQCAL_CONTROL_0_ENABLE_TXIQ_CAL;
    let transmit = !model.has_bluetooth() || io.read(l.tx_iq_control_0) & iq != 0;
    if transmit {
        field(io, l.tx_iq_control_1, a::AR_PHY_TX_IQCAL_CONTROL_1_IQCORR_I_Q_COFF_DELPT, DELPT as u32);
        set_bit(io, l.tx_iq_control_0, iq);
    }
    let rx_delay = io.read(a::AR_PHY_RX_DELAY);
    if leak {
        io.write(a::AR_PHY_ACTIVE, a::AR_PHY_ACTIVE_DIS);
        io.delay_us(5);
        io.write(a::AR_PHY_RX_DELAY, a::AR_PHY_RX_DELAY_DELAY);
        io.write(a::AR_PHY_ACTIVE, a::AR_PHY_ACTIVE_EN);
    }
    set_bit(io, a::AR_PHY_AGC_CONTROL, a::AR_PHY_AGC_CONTROL_CAL);
    let done = wait(io, a::AR_PHY_AGC_CONTROL, a::AR_PHY_AGC_CONTROL_CAL, 0);
    chains(rx).for_each(|chain| peak_detector(io, chain));
    if leak {
        io.write(a::AR_PHY_RX_DELAY, rx_delay);
        io.delay_us(5);
    }
    if model.is_9462() {
        io.write(a::AR_PHY_RTT_CTRL, 0);
    }
    if !done {
        return Err(Fail("offset calibration does not end", io.read(a::AR_PHY_AGC_CONTROL)));
    }
    if transmit {
        tx_iq(io, l, tx);
    }
    start_iq(io);
    Ok(())
}

/// Starts a receive I/Q measurement.
pub fn start_iq(io: &impl Io) {
    field(io, a::AR_PHY_TIMING4, a::AR_PHY_TIMING4_IQCAL_LOG_COUNT_MAX, a::PER_MAX_LOG_COUNT);
    io.write(a::AR_PHY_CALMODE, a::AR_PHY_CALMODE_IQ);
    set_bit(io, a::AR_PHY_TIMING4, a::AR_PHY_TIMING4_DO_CAL);
}

/// Applies the measurement [`start_iq`] began: false while it runs.
pub fn finish_iq(io: &impl Io, model: Model, rx: u8) -> bool {
    if io.read(a::AR_PHY_TIMING4) & a::AR_PHY_TIMING4_DO_CAL != 0 {
        return false;
    }
    for chain in chains(rx) {
        let measured = [a::AR_PHY_IQ_ADC_MEAS_0_B0, a::AR_PHY_IQ_ADC_MEAS_1_B0, a::AR_PHY_IQ_ADC_MEAS_2_B0];
        let [i, q, corr] = measured.map(|m| io.read(of_chain(m, chain)));
        let Some((qi, qq)) = rx_coefficients(i, q, corr) else { continue };
        // At the end of the range the AR9565 keeps what it had.
        if model.is_9565() && [qi, qq].iter().any(|v| matches!(v & 0x7f, 0x3f | 0x41)) {
            return true;
        }
        let reg = of_chain(a::AR_PHY_RX_IQCAL_CORR_B0, chain);
        field(io, reg, a::AR_PHY_RX_IQCAL_CORR_IQCORR_Q_I_COFF, qi);
        field(io, reg, a::AR_PHY_RX_IQCAL_CORR_IQCORR_Q_Q_COFF, qq);
    }
    set_bit(io, a::AR_PHY_RX_IQCAL_CORR_B0, a::AR_PHY_RX_IQCAL_CORR_IQCORR_ENABLE);
    true
}

/// Takes the noise floor the hardware measured, if it finished.
pub fn read_nf(io: &impl Io, nf: &mut NfHistory, rx: u8) -> bool {
    if io.read(a::AR_PHY_AGC_CONTROL) & a::AR_PHY_AGC_CONTROL_NF != 0 {
        return false;
    }
    for chain in chains(rx) {
        nf.add(chain, sign_extend9(ms(io.read(of_chain(a::AR_PHY_CCA_0, chain)), a::AR_PHY_MINCCA_PWR)));
    }
    true
}

pub fn load_nf(io: &impl Io, nf: &NfHistory, rx: u8) -> Res<()> {
    let floors = [0, 1].map(|chain| (of_chain(a::AR_PHY_CCA_0, chain), nf.value(chain)));
    // Bit n of the mask is chain n.
    let of_rx = match rx {
        3 => &floors[..],
        2 => &floors[1..],
        _ => &floors[..1],
    };
    crate::calib::load_nf(io, a::AR_PHY_AGC_CONTROL, of_rx)
}

pub fn start_nf(io: &impl Io, update: bool) {
    crate::calib::start_nf(io, a::AR_PHY_AGC_CONTROL, update);
}
