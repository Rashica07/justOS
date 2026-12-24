//! The calibration EEPROM: reading and checking it, the board values, the
//! target powers and band-edge limits, and the power detector tables
//! (eeprom.c, eeprom_4k.c for the AR9285, eeprom_9287.c).

use alloc::vec::Vec;

use crate::{field, ms, r, rmw, set_bit, sm, Chip, Fail, Io, Res};

/// The most the driver ever asks for, in half dBm (20 dBm, the ETSI limit of
/// the 2.4 GHz band), before the antenna gain is taken off.
pub const REGULATORY_LIMIT: u32 = 40;

/// ath9k's `AR5416_BCHAN_UNUSED`.
const UNUSED: u8 = 0xff;

/// Where the fields of the two layouts are (byte offsets of the packed C
/// structures).
struct Layout {
    /// First EEPROM word and size in bytes.
    start: u32,
    size: usize,
    modal: usize,
    piers: usize,
    pier_size: usize,
    cck: usize,
    ofdm: usize,
    ht20: usize,
    ctl_index: usize,
    ctl_data: usize,
    ctl_chains: usize,
}

const LAYOUT_4K: Layout = Layout {
    start: 64,
    size: 376,
    modal: 52,
    piers: 120,
    pier_size: 20,
    cck: 183,
    ofdm: 198,
    ht20: 213,
    ctl_index: 267,
    ctl_data: 279,
    ctl_chains: 1,
};

const LAYOUT_9287: Layout = Layout {
    start: 128,
    size: 727,
    modal: 96,
    piers: 195,
    pier_size: 40,
    cck: 438,
    ofdm: 453,
    ht20: 468,
    ctl_index: 522,
    ctl_data: 534,
    ctl_chains: 2,
};

fn layout(chip: Chip) -> &'static Layout {
    match chip {
        Chip::Ar9285 => &LAYOUT_4K,
        Chip::Ar9287 => &LAYOUT_9287,
    }
}

/// The first EEPROM word and the number of words of a chip's layout.
pub fn extent(chip: Chip) -> (u32, usize) {
    let l = layout(chip);
    (l.start, l.size.div_ceil(2))
}

/// The checked contents, as bytes.
#[derive(Debug)]
pub struct Eeprom {
    pub chip: Chip,
    b: Vec<u8>,
    big: bool,
}

/// The power of each rate in half dBm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RatePowers {
    /// 6-24, 36, 48 and 54 Mbit/s.
    pub ofdm: [u8; 4],
    /// 1, 2, 5.5 and 11 Mbit/s.
    pub cck: [u8; 4],
    /// MCS 0 to 7.
    pub ht20: [u8; 8],
}

/// Linear interpolation (`ath9k_hw_interpolate`).
fn interpolate(target: i32, left: i32, right: i32, at_left: i32, at_right: i32) -> i32 {
    if right == left {
        at_left
    } else {
        ((target - left) * at_right + (right - target) * at_left) / (right - left)
    }
}

/// The two entries of an ascending list around `target`, and whether it is
/// one of them (`ath9k_hw_get_lower_upper_index`).
pub fn lower_upper(target: u8, list: &[u8]) -> (usize, usize, bool) {
    let n = list.len();
    if n == 0 || target <= list[0] {
        return (0, 0, true);
    }
    if target >= list[n - 1] {
        return (n - 1, n - 1, true);
    }
    for i in 0..n - 1 {
        if list[i] == target {
            return (i, i, true);
        }
        if list[i + 1] > target {
            return (i, i + 1, false);
        }
    }
    (n - 1, n - 1, true)
}

/// The detector voltage for every half dBm step between `min` and `max`
/// (`ath9k_hw_fill_vpd_table`).
fn vpd_table(min: u8, max: u8, pwr: &[u8], vpd: &[u8]) -> Vec<u8> {
    let n = pwr.len();
    let mut out = Vec::new();
    let mut p = min as i32;
    for _ in 0..=((max as i32 - min as i32) / 2).max(0) {
        let (mut left, mut right, _) = lower_upper(p.clamp(0, 255) as u8, pwr);
        right = right.max(1);
        if left == n - 1 {
            left = n - 2;
        }
        let v = if pwr[left] == pwr[right] {
            vpd[left] as i32
        } else {
            ((p - pwr[left] as i32) * vpd[right] as i32 + (pwr[right] as i32 - p) * vpd[left] as i32)
                / (pwr[right] as i32 - pwr[left] as i32)
        };
        out.push(v as u16 as u8);
        p += 2;
    }
    out
}

impl Eeprom {
    /// Checks the words read from the card: magic (swapping the words of a
    /// byte-swapped part), checksum and layout version.
    pub fn parse(chip: Chip, magic: u16, words: &[u16]) -> Res<Eeprom> {
        let swapped = match magic as u32 {
            m if m == r::AR5416_EEPROM_MAGIC => false,
            m if m == r::AR5416_EEPROM_MAGIC.swap_bytes() >> 16 => true,
            _ => return Err(Fail("EEPROM magic wrong", magic as u32)),
        };
        let l = layout(chip);
        if words.len() < l.size.div_ceil(2) {
            return Err(Fail("EEPROM short", words.len() as u32));
        }
        let b: Vec<u8> = words.iter().flat_map(|&w| if swapped { w.swap_bytes() } else { w }.to_le_bytes()).collect();
        let mut e = Eeprom { chip, b, big: false };
        e.big = e.b[7] as u32 & r::AR5416_EEPMISC_BIG_ENDIAN != 0;
        let length = (e.u16(0) as usize).min(l.size);
        if length < 4 {
            return Err(Fail("EEPROM length wrong", length as u32));
        }
        // The XOR is the same whatever the byte order of the words.
        let sum = e.b.as_chunks::<2>().0.iter().take(length / 2).fold(0u16, |a, &w| a ^ u16::from_le_bytes(w));
        if sum != 0xffff {
            return Err(Fail("EEPROM checksum wrong", sum as u32));
        }
        let version = e.u16(4);
        if (version >> 12) as u32 != r::AR5416_EEP_VER || e.minor() < r::AR5416_EEP_NO_BACK_VER {
            return Err(Fail("EEPROM version not supported", version as u32));
        }
        if chip == Chip::Ar9287 && !e.open_loop() {
            return Err(Fail("AR9287 board with closed-loop power control is not handled", e.b[31] as u32));
        }
        Ok(e)
    }

    /// Reads the card (`ath9k_hw_nvram_read` through the EEPROM window).
    pub fn read(io: &impl Io, chip: Chip) -> Res<Eeprom> {
        let word = |off: u32| -> Res<u16> {
            let _ = io.read(r::AR5416_EEPROM_OFFSET + (off << r::AR5416_EEPROM_S));
            for _ in 0..r::AH_WAIT_TIMEOUT / r::AH_TIME_QUANTUM {
                let status = io.read(r::AR_EEPROM_STATUS_DATA);
                if status & (r::AR_EEPROM_STATUS_DATA_BUSY | r::AR_EEPROM_STATUS_DATA_PROT_ACCESS) == 0 {
                    return Ok(ms(status, r::AR_EEPROM_STATUS_DATA_VAL) as u16);
                }
                io.delay_us(r::AH_TIME_QUANTUM);
            }
            Err(Fail("EEPROM read does not end", off))
        };
        let magic = word(r::AR5416_EEPROM_MAGIC_OFFSET)?;
        let (start, count) = extent(chip);
        let mut words = Vec::with_capacity(count);
        for i in 0..count as u32 {
            words.push(word(start + i)?);
        }
        Eeprom::parse(chip, magic, &words)
    }

    fn u16(&self, at: usize) -> u16 {
        let v = [self.b[at], self.b[at + 1]];
        if self.big {
            u16::from_be_bytes(v)
        } else {
            u16::from_le_bytes(v)
        }
    }

    fn u32(&self, at: usize) -> u32 {
        let v = [self.b[at], self.b[at + 1], self.b[at + 2], self.b[at + 3]];
        if self.big {
            u32::from_be_bytes(v)
        } else {
            u32::from_le_bytes(v)
        }
    }

    pub fn minor(&self) -> u32 {
        (self.u16(4) & 0x0fff) as u32
    }

    pub fn op_flags(&self) -> u8 {
        self.b[6]
    }

    pub fn mac(&self) -> [u8; 6] {
        let mut m = [0; 6];
        m.copy_from_slice(&self.b[12..18]);
        m
    }

    /// Transmit and receive chain masks.
    pub fn chain_masks(&self) -> (u8, u8) {
        (self.b[19], self.b[18])
    }

    pub fn rf_silent(&self) -> u16 {
        self.u16(20)
    }

    /// AR9285: the board has the high-power amplifier.
    pub fn tx_gain_high_power(&self) -> bool {
        self.chip == Chip::Ar9285 && self.b[31] as u32 == r::AR5416_EEP_TXGAIN_HIGH_POWER
    }

    /// AR9287: the power is closed by the temperature sensor, not by the
    /// power detector.
    pub fn open_loop(&self) -> bool {
        self.chip == Chip::Ar9287 && self.b[31] != 0
    }

    pub fn temp_sense_slope(&self) -> i8 {
        if self.chip == Chip::Ar9287 && self.minor() >= r::AR9287_EEP_MINOR_VER_2 {
            self.b[33] as i8
        } else {
            0
        }
    }

    /// The detector reading at calibration time, for the open-loop
    /// temperature compensation.
    pub fn init_pdadc(&self) -> u32 {
        if self.open_loop() {
            self.b[layout(self.chip).piers + 10] as u32
        } else {
            0
        }
    }

    /// The antenna gain of the board in half dBi.
    pub fn antenna_gain(&self) -> u32 {
        let m = layout(self.chip).modal;
        match self.chip {
            Chip::Ar9285 => self.b[m + 8] as u32,
            Chip::Ar9287 => self.b[m + 12].max(self.b[m + 13]) as u32,
        }
    }

    /// The distance in units of 100 kHz of a spur the board lists from
    /// `freq`, if one is inside the channel (`ar9002_hw_spur_mitigate`).
    pub fn spur_offset(&self, freq: u32) -> Option<i32> {
        let at = layout(self.chip).modal
            + match self.chip {
                Chip::Ar9285 => 48,
                Chip::Ar9287 => 79,
            };
        for i in 0..r::AR_EEPROM_MODAL_SPURS as usize {
            let spur = self.u16(at + 4 * i) as u32;
            if spur == r::AR_NO_SPUR {
                break;
            }
            let diff = (spur / 10) as i32 + r::AR_BASE_FREQ_2GHZ as i32 - freq as i32;
            if diff.unsigned_abs() < r::AR_SPUR_FEEQ_BOUND_HT20 {
                return Some(diff);
            }
        }
        None
    }

    // ------------------------------------------------------------------ power

    /// One table of target powers (`count` entries of a frequency bin and `N`
    /// powers), interpolated at `freq` (`ath9k_hw_get_target_powers`).
    fn targets<const N: usize>(&self, at: usize, count: usize, freq: u32) -> [u8; N] {
        let bin = |i: usize| self.b[at + i * (N + 1)];
        let at_freq = |i: usize| 2300 + bin(i) as i32;
        let row = |i: usize| core::array::from_fn::<u8, N, _>(|j| self.b[at + i * (N + 1) + 1 + j]);
        let f = freq as i32;
        if f <= at_freq(0) {
            return row(0);
        }
        let mut i = 0;
        while i < count && bin(i) != UNUSED {
            if f == at_freq(i) {
                return row(i);
            }
            if f < at_freq(i) && i > 0 && f > at_freq(i - 1) {
                let (lo, hi) = (row(i - 1), row(i));
                return core::array::from_fn(|j| interpolate(f, at_freq(i - 1), at_freq(i), lo[j] as i32, hi[j] as i32) as u8);
            }
            i += 1;
        }
        row(i.saturating_sub(1))
    }

    /// The most a band-edge table allows at `freq` (`ath9k_hw_get_max_edge_power`).
    fn edge_power(&self, edges: usize, freq: u32) -> u32 {
        let mut max = r::MAX_RATE_POWER;
        let f = freq as i32;
        for i in 0..4 {
            let bin = self.b[edges + 2 * i];
            if bin == UNUSED {
                break;
            }
            if f == 2300 + bin as i32 {
                return (self.b[edges + 2 * i + 1] & 0x3f) as u32;
            }
            if i > 0 && f < 2300 + bin as i32 {
                let below = self.b[edges + 2 * i - 2] as i32;
                let flags = self.b[edges + 2 * i - 1] >> 6;
                if 2300 + below < f && flags != 0 {
                    max = (self.b[edges + 2 * i - 1] & 0x3f) as u32;
                }
                break;
            }
        }
        max
    }

    /// The lowest limit any regulatory domain's table in the EEPROM puts on
    /// this mode: the driver does not map the card's domain code to one
    /// table, so it obeys them all.
    fn ctl_limit(&self, mode: u32, freq: u32, chains: usize) -> u32 {
        let l = layout(self.chip);
        let chain = chains.clamp(1, l.ctl_chains) - 1;
        let size = l.ctl_chains * 8;
        let mut max = r::MAX_RATE_POWER;
        for i in 0..12 {
            let index = self.b[l.ctl_index + i];
            if index == 0 {
                break;
            }
            if index as u32 & r::CTL_MODE_M == mode {
                max = max.min(self.edge_power(l.ctl_data + i * size + chain * 8, freq));
            }
        }
        max
    }

    /// The power of each rate at `freq` with `chains` transmit chains, never
    /// above `limit` (half dBm of the whole card).
    pub fn rate_powers(&self, freq: u32, chains: usize, limit: u32) -> RatePowers {
        let l = layout(self.chip);
        let mut reduction = self.antenna_gain();
        if chains == 2 {
            reduction += r::POWER_CORRECTION_FOR_TWO_CHAIN;
        }
        let scaled = limit.saturating_sub(reduction).min(r::MAX_RATE_POWER);
        let cap = |v: u8, mode: u32| (v as u32).min(scaled).min(self.ctl_limit(mode, freq, chains)) as u8;
        let cck: [u8; 4] = self.targets(l.cck, 3, freq);
        let ofdm: [u8; 4] = self.targets(l.ofdm, 3, freq);
        let ht20: [u8; 8] = self.targets(l.ht20, 3, freq);
        RatePowers {
            ofdm: ofdm.map(|v| cap(v, r::CTL_11G)),
            cck: cck.map(|v| cap(v, r::CTL_11B)),
            ht20: ht20.map(|v| cap(v, r::CTL_2GHT20)),
        }
    }

    /// The gain boundaries and the 128 detector values of one chain of an
    /// AR9285 (`ath9k_hw_get_gain_boundaries_pdadcs`).
    pub fn pdadcs(&self, freq: u32, overlap: u32, gains: usize) -> ([u32; 4], [u8; 128]) {
        const ICEPTS: usize = 5;
        let l = layout(self.chip);
        // calFreqPier2G is the three bytes before the pier data.
        let bins = &self.b[l.piers - 3..l.piers];
        let piers = bins.iter().position(|&b| b == UNUSED).unwrap_or(bins.len());
        let (left, right, exact) = lower_upper((freq - 2300) as u8, &bins[..piers]);
        let slice = |pier: usize, gain: usize, part: usize| {
            let at = l.piers + pier * l.pier_size + part * 2 * ICEPTS + gain * ICEPTS;
            &self.b[at..at + ICEPTS]
        };
        let fbin = (freq - 2300) as i32;
        let mut tables = Vec::new();
        for g in 0..gains.min(2) {
            let (pl, vl) = (slice(left, g, 0), slice(left, g, 1));
            if exact {
                let (min, max) = (pl[0], pl[ICEPTS - 1]);
                tables.push((min, max, vpd_table(min, max, pl, vl)));
            } else {
                let (pr, vr) = (slice(right, g, 0), slice(right, g, 1));
                let (min, max) = (pl[0].max(pr[0]), pl[ICEPTS - 1].min(pr[ICEPTS - 1]));
                let (a, b) = (vpd_table(min, max, pl, vl), vpd_table(min, max, pr, vr));
                let mixed = a
                    .iter()
                    .zip(&b)
                    .map(|(&a, &b)| interpolate(fbin, bins[left] as i32, bins[right] as i32, a as i32, b as i32) as u8)
                    .collect();
                tables.push((min, max, mixed));
            }
        }
        let mut bounds = [0i32; 4];
        let mut out = [0u8; 128];
        let mut k = 0usize;
        for (i, (min, max, v)) in tables.iter().enumerate() {
            let (min, max) = (*min as i32, *max as i32);
            bounds[i] = if i + 1 == tables.len() { max / 2 } else { (max + tables[i + 1].0 as i32) / 4 };
            bounds[i] = bounds[i].min(r::MAX_RATE_POWER as i32);
            let mut ss = if i == 0 { -(min / 2) } else { bounds[i - 1] - min / 2 - overlap as i32 + 1 };
            let size = v.len() as i32;
            let step = if size > 1 { (v[1] as i32 - v[0] as i32).max(1) } else { 1 };
            while ss < 0 && k < 127 {
                out[k] = (v[0] as i32 + ss * step).clamp(0, 255) as u8;
                k += 1;
                ss += 1;
            }
            let target = bounds[i] + overlap as i32 - min / 2;
            let last = target.min(size);
            while ss < last && k < 127 {
                out[k] = v[ss.max(0) as usize];
                k += 1;
                ss += 1;
            }
            let n = v.len();
            let step = if n > 1 { (v[n - 1] as i32 - v[n - 2] as i32).max(1) } else { 1 };
            if target >= last {
                while ss <= target && k < 127 {
                    out[k] = (v[n - 1] as i32 + (ss - last + 1) * step).clamp(0, 255) as u8;
                    k += 1;
                    ss += 1;
                }
            }
        }
        // AR9285: unused boundaries are 58.
        for b in bounds.iter_mut().skip(tables.len()) {
            *b = 58;
        }
        let fill = if k > 0 { out[k - 1] } else { 0 };
        out[k..].fill(fill);
        (bounds.map(|b| b as u32), out)
    }

    /// The detector gains in use, highest first (`xpdMask`).
    pub fn xpd_gains(&self) -> Vec<u32> {
        let m = layout(self.chip).modal;
        let mask = match self.chip {
            Chip::Ar9285 => self.b[m + 20],
            Chip::Ar9287 => self.b[m + 26],
        };
        (1..=4).filter(|i| (mask >> (4 - i)) & 1 != 0).map(|i| 4 - i).take(if self.chip == Chip::Ar9285 { 2 } else { 4 }).collect()
    }

    fn set_gain_fields(io: &impl Io, gains: &[u32]) {
        let get = |i: usize| gains.get(i).copied().unwrap_or(0);
        field(io, r::AR_PHY_TPCRG1, r::AR_PHY_TPCRG1_NUM_PD_GAIN, (gains.len() as u32).wrapping_sub(1) & 3);
        field(io, r::AR_PHY_TPCRG1, r::AR_PHY_TPCRG1_PD_GAIN_1, get(0));
        field(io, r::AR_PHY_TPCRG1, r::AR_PHY_TPCRG1_PD_GAIN_2, get(1));
        field(io, r::AR_PHY_TPCRG1, r::AR_PHY_TPCRG1_PD_GAIN_3, get(2));
    }

    /// The power detector settings for `freq`.
    pub fn write_power_cal(&self, io: &impl Io, freq: u32, tx_mask: u8) {
        let l = layout(self.chip);
        let gains = self.xpd_gains();
        Self::set_gain_fields(io, &gains);
        match self.chip {
            Chip::Ar9285 => {
                if tx_mask & 1 == 0 {
                    return;
                }
                let overlap = if self.minor() >= r::AR5416_EEP_MINOR_VER_2 {
                    self.b[l.modal + 24] as u32
                } else {
                    ms(io.read(r::AR_PHY_TPCRG5), r::AR_PHY_TPCRG5_PD_GAIN_OVERLAP)
                };
                let (bounds, pdadc) = self.pdadcs(freq, overlap, gains.len());
                io.write(
                    r::AR_PHY_TPCRG5,
                    sm(overlap, r::AR_PHY_TPCRG5_PD_GAIN_OVERLAP)
                        | sm(bounds[0], r::AR_PHY_TPCRG5_PD_GAIN_BOUNDARY_1)
                        | sm(bounds[1], r::AR_PHY_TPCRG5_PD_GAIN_BOUNDARY_2)
                        | sm(bounds[2], r::AR_PHY_TPCRG5_PD_GAIN_BOUNDARY_3)
                        | sm(bounds[3], r::AR_PHY_TPCRG5_PD_GAIN_BOUNDARY_4),
                );
                for (j, &w) in pdadc.as_chunks::<4>().0.iter().enumerate() {
                    io.write(r::AR_PHY_BASE + ((672 + j as u32) << 2), u32::from_le_bytes(w));
                }
            }
            Chip::Ar9287 => {
                // Open loop only: the detector offset of each chain.
                let bins = &self.b[l.piers - 3..l.piers];
                let piers = bins.iter().position(|&b| b == UNUSED).unwrap_or(bins.len());
                let (left, right, exact) = lower_upper((freq - 2300) as u8, &bins[..piers]);
                for chain in 0..2u32 {
                    if tx_mask & (1 << chain) == 0 {
                        continue;
                    }
                    let base = l.piers + chain as usize * 3 * l.pier_size;
                    let at = |pier: usize| self.b[base + pier * l.pier_size] as i8 as i32;
                    let power = if exact { at(left) } else { (at(left) + at(right)) / 2 };
                    for reg in [0xa270, 0xb270] {
                        rmw(io, reg, 3 << 24, 3 << 24);
                    }
                    rmw(io, 0xa398 + chain * 0x1000, (power as u32 & 0xff) << 16, 0x00ff_0000);
                }
            }
        }
    }

    // ----------------------------------------------------------- board values

    /// What the board maker measured: antenna switch, gains, timings and the
    /// bias of the amplifiers (`set_board_values`).
    pub fn set_board_values(&self, io: &impl Io) {
        match self.chip {
            Chip::Ar9285 => self.board_4k(io),
            Chip::Ar9287 => self.board_9287(io),
        }
    }

    /// The two antenna paths' gains, IQ correction and attenuators, common to
    /// both layouts.
    fn set_iq(io: &impl Io, offset: u32, i: u8, q: u8) {
        let mask = r::AR_PHY_TIMING_CTRL4_IQCORR_Q_I_COFF | r::AR_PHY_TIMING_CTRL4_IQCORR_Q_Q_COFF;
        let value = sm(i as u32, r::AR_PHY_TIMING_CTRL4_IQCORR_Q_I_COFF) | sm(q as u32, r::AR_PHY_TIMING_CTRL4_IQCORR_Q_Q_COFF);
        rmw(io, crate::hw::TIMING_CTRL4_0 + offset, value, mask);
    }

    fn board_4k(&self, io: &impl Io) {
        let m = &self.b[LAYOUT_4K.modal..];
        io.write(r::AR_PHY_SWITCH_COM, self.u32(LAYOUT_4K.modal + 4));
        set_bit(io, r::AR_PHY_SWITCH_CHAIN_0, self.u32(LAYOUT_4K.modal));
        Self::set_iq(io, 0, m[22], m[23]);
        let mut atten = 23;
        if self.minor() >= r::AR5416_EEP_MINOR_VER_3 {
            atten = m[10] as u32;
            for off in [0, 0x1000] {
                let reg = r::AR_PHY_GAIN_2GHZ + off;
                field(io, reg, r::AR_PHY_GAIN_2GHZ_XATTEN1_MARGIN, m[32] as u32);
                field(io, reg, r::AR_PHY_GAIN_2GHZ_XATTEN1_DB, m[31] as u32);
                field(io, reg, r::AR_PHY_GAIN_2GHZ_XATTEN2_MARGIN, m[35] as u32);
                field(io, reg, r::AR_PHY_GAIN_2GHZ_XATTEN2_DB, m[34] as u32);
            }
        }
        for off in [0, 0x1000] {
            field(io, r::AR_PHY_RXGAIN + off, r::AR9280_PHY_RXGAIN_TXRX_ATTEN, atten);
            field(io, r::AR_PHY_RXGAIN + off, r::AR9280_PHY_RXGAIN_TXRX_MARGIN, m[11] as u32);
        }
        let version = m[37];
        if version >= 3 {
            let (c1, c2) = ((m[39] >> 4) as u32, (m[41] >> 4) as u32);
            let mut v = io.read(r::AR_PHY_MULTICHAIN_GAIN_CTL) & !r::AR_PHY_9285_ANT_DIV_CTL_ALL;
            v |= sm(c1, r::AR_PHY_9285_ANT_DIV_CTL);
            v |= sm(c2, r::AR_PHY_9285_ANT_DIV_ALT_LNACONF);
            v |= sm(c2 >> 2, r::AR_PHY_9285_ANT_DIV_MAIN_LNACONF);
            v |= sm(c1 >> 1, r::AR_PHY_9285_ANT_DIV_ALT_GAINTB);
            v |= sm(c1 >> 2, r::AR_PHY_9285_ANT_DIV_MAIN_GAINTB);
            io.write(r::AR_PHY_MULTICHAIN_GAIN_CTL, v);
            field(io, r::AR_PHY_CCK_DETECT, r::AR_PHY_CCK_DETECT_BB_ENABLE_ANT_FAST_DIV, c1 >> 3);
        }
        // Output and driver bias of the power amplifier, per modulation.
        let lo = |b: u8| (b & 0x0f) as u32;
        let hi = |b: u8| (b >> 4) as u32;
        let five = [lo(m[25]), hi(m[25]), lo(m[38]), hi(m[38]), lo(m[39])];
        let db1_all = [lo(m[26]), hi(m[26]), lo(m[40]), hi(m[40]), lo(m[41])];
        let db2_all = [lo(m[36]), hi(m[36]), lo(m[42]), hi(m[42]), lo(m[43])];
        let repeat = |a: [u32; 5]| [a[0], a[1], a[1], a[1], a[1]];
        let (ob, db1, db2) = match version {
            0 => ([five[0]; 5], [db1_all[0]; 5], [db1_all[0]; 5]),
            1 => (repeat(five), repeat(db1_all), repeat(db2_all)),
            _ => (five, db1_all, db2_all),
        };
        let shift = |reg: u32, mask: u32, value: u32| {
            field(io, reg, mask, value);
            io.delay_us(100);
        };
        let ob_fields =
            [r::AR9285_AN_RF2G3_OB_0, r::AR9285_AN_RF2G3_OB_1, r::AR9285_AN_RF2G3_OB_2, r::AR9285_AN_RF2G3_OB_3, r::AR9285_AN_RF2G3_OB_4];
        for (mask, v) in ob_fields.into_iter().zip(ob) {
            shift(r::AR9285_AN_RF2G3, mask, v);
        }
        shift(r::AR9285_AN_RF2G3, r::AR9285_AN_RF2G3_DB1_0, db1[0]);
        shift(r::AR9285_AN_RF2G3, r::AR9285_AN_RF2G3_DB1_1, db1[1]);
        shift(r::AR9285_AN_RF2G3, r::AR9285_AN_RF2G3_DB1_2, db1[2]);
        shift(r::AR9285_AN_RF2G4, r::AR9285_AN_RF2G4_DB1_3, db1[3]);
        shift(r::AR9285_AN_RF2G4, r::AR9285_AN_RF2G4_DB1_4, db1[4]);
        let db2_fields = [
            r::AR9285_AN_RF2G4_DB2_0,
            r::AR9285_AN_RF2G4_DB2_1,
            r::AR9285_AN_RF2G4_DB2_2,
            r::AR9285_AN_RF2G4_DB2_3,
            r::AR9285_AN_RF2G4_DB2_4,
        ];
        for (mask, v) in db2_fields.into_iter().zip(db2) {
            shift(r::AR9285_AN_RF2G4, mask, v);
        }
        field(io, r::AR_PHY_SETTLING, r::AR_PHY_SETTLING_SWITCH, m[9] as u32);
        field(io, r::AR_PHY_DESIRED_SZ, r::AR_PHY_DESIRED_SZ_ADC, m[12] as u32);
        let (off, on) = (m[15] as u32, m[17] as u32);
        set_bit(
            io,
            r::AR_PHY_RF_CTL4,
            sm(off, r::AR_PHY_RF_CTL4_TX_END_XPAA_OFF)
                | sm(off, r::AR_PHY_RF_CTL4_TX_END_XPAB_OFF)
                | sm(on, r::AR_PHY_RF_CTL4_FRAME_XPAA_ON)
                | sm(on, r::AR_PHY_RF_CTL4_FRAME_XPAB_ON),
        );
        field(io, r::AR_PHY_RF_CTL3, r::AR_PHY_TX_END_TO_A2_RX_ON, m[16] as u32);
        field(io, r::AR_PHY_CCA, r::AR9280_PHY_CCA_THRESH62, m[18] as u32);
        field(io, r::AR_PHY_EXT_CCA0, r::AR_PHY_EXT_CCA0_THRESH62, m[18] as u32);
        if self.minor() >= r::AR5416_EEP_MINOR_VER_2 {
            field(io, r::AR_PHY_RF_CTL2, r::AR_PHY_TX_END_DATA_START, m[28] as u32);
            field(io, r::AR_PHY_RF_CTL2, r::AR_PHY_TX_END_PA_ON, m[29] as u32);
        }
        let scale = (m[46] & 0x1f) as u32;
        if !self.tx_gain_high_power() && self.b[31] == 0 && scale != 0 {
            let spread = |mask: u32, reg: u32| rmw(io, reg, mask * scale, mask * 0x1f);
            let six = 1 | 1 << 5 | 1 << 10 | 1 << 15 | 1 << 20 | 1 << 25;
            spread(six, r::AR_PHY_TX_PWRCTRL8);
            spread(six, r::AR_PHY_TX_PWRCTRL10);
            spread(six, r::AR_PHY_CH0_TX_PWRCTRL12);
            spread(1 | 1 << 5 | 1 << 15, r::AR_PHY_TX_PWRCTRL9);
            spread(1 | 1 << 5, r::AR_PHY_CH0_TX_PWRCTRL11);
            spread(1 | 1 << 5, r::AR_PHY_CH0_TX_PWRCTRL13);
        }
    }

    fn board_9287(&self, io: &impl Io) {
        let at = LAYOUT_9287.modal;
        let m = &self.b[at..];
        io.write(r::AR_PHY_SWITCH_COM, self.u32(at + 8));
        for chain in 0..2usize {
            let off = chain as u32 * 0x1000;
            io.write(r::AR_PHY_SWITCH_CHAIN_0 + off, self.u32(at + 4 * chain));
            Self::set_iq(io, off, m[28 + chain], m[30 + chain]);
            let reg = r::AR_PHY_GAIN_2GHZ + off;
            field(io, reg, r::AR_PHY_GAIN_2GHZ_XATTEN1_MARGIN, m[39 + chain] as u32);
            field(io, reg, r::AR_PHY_GAIN_2GHZ_XATTEN1_DB, m[37 + chain] as u32);
            field(io, r::AR_PHY_RXGAIN + off, r::AR9280_PHY_RXGAIN_TXRX_ATTEN, m[15 + chain] as u32);
            field(io, r::AR_PHY_RXGAIN + off, r::AR9280_PHY_RXGAIN_TXRX_MARGIN, m[17 + chain] as u32);
        }
        field(io, r::AR_PHY_SETTLING, r::AR_PHY_SETTLING_SWITCH, m[14] as u32);
        field(io, r::AR_PHY_DESIRED_SZ, r::AR_PHY_DESIRED_SZ_ADC, m[19] as u32);
        let (off, on) = (m[20] as u32, m[22] as u32);
        io.write(
            r::AR_PHY_RF_CTL4,
            sm(off, r::AR_PHY_RF_CTL4_TX_END_XPAA_OFF)
                | sm(off, r::AR_PHY_RF_CTL4_TX_END_XPAB_OFF)
                | sm(on, r::AR_PHY_RF_CTL4_FRAME_XPAA_ON)
                | sm(on, r::AR_PHY_RF_CTL4_FRAME_XPAB_ON),
        );
        field(io, r::AR_PHY_RF_CTL3, r::AR_PHY_TX_END_TO_A2_RX_ON, m[21] as u32);
        field(io, r::AR_PHY_CCA, r::AR9280_PHY_CCA_THRESH62, m[23] as u32);
        field(io, r::AR_PHY_EXT_CCA0, r::AR_PHY_EXT_CCA0_THRESH62, m[23] as u32);
        let bias = [
            (r::AR9287_AN_RF2G3_DB1, m[43]),
            (r::AR9287_AN_RF2G3_DB2, m[44]),
            (r::AR9287_AN_RF2G3_OB_CCK, m[45]),
            (r::AR9287_AN_RF2G3_OB_PSK, m[46]),
            (r::AR9287_AN_RF2G3_OB_QAM, m[47]),
            (r::AR9287_AN_RF2G3_OB_PAL_OFF, m[48]),
        ];
        for reg in [r::AR9287_AN_RF2G3_CH0, r::AR9287_AN_RF2G3_CH1] {
            let (mask, value) = bias.iter().fold((0, 0), |(m, v), &(f, x)| (m | f, v | sm(x as u32, f)));
            rmw(io, reg, value, mask);
            io.delay_us(100);
        }
        field(io, r::AR_PHY_RF_CTL2, r::AR_PHY_TX_END_DATA_START, m[34] as u32);
        field(io, r::AR_PHY_RF_CTL2, r::AR_PHY_TX_END_PA_ON, m[35] as u32);
        field(io, r::AR9287_AN_TOP2, r::AR9287_AN_TOP2_XPABIAS_LVL, m[33] as u32);
        io.delay_us(100);
    }
}
