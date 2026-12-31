//! The AR9003 family's EEPROM or one-time memory: compressed blocks over one
//! of five reference contents (after ath9k's ar9003_eeprom.c, ISC). Only the
//! 2.4 GHz half is used.

use alloc::vec::Vec;

use super::regs as a;
use super::templates as t;
use crate::{ms, Fail, Io, Res};

const HEADER: u32 = 4;
const CHECKSUM: u32 = 2;
const NUM_CTLS: usize = 12;
const EDGES: usize = 4;
const PIERS: usize = 3;

pub struct Eeprom {
    b: [u8; t::SIZE],
}

/// The powers per rate, in half dBm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Powers {
    /// 6–24, 36, 48 and 54 Mbit/s.
    pub ofdm: [u8; 4],
    /// 1–5.5 long, 5.5 short, 11 long, 11 short.
    pub cck: [u8; 4],
    /// MCS 0/8/16, 1–3/9–11/17–19, 4–7, 12–15, 20–23.
    pub ht20: [u8; 14],
}

/// What was measured in the factory near a channel, for one chain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pier {
    pub correction: i32,
    pub temperature: i32,
}

fn frequency(bin: u8) -> i32 {
    if bin as u32 == a::AR5416_BCHAN_UNUSED {
        bin as i32
    } else {
        2300 + bin as i32
    }
}

fn between(x: i32, xa: i32, xb: i32, ya: i32, yb: i32) -> i32 {
    let bf = 2 * (yb - ya) * (x - xa) / (xb - xa);
    ya + bf / 2 + bf % 2
}

/// The value at `x` from the nearest points on both sides
/// (`ar9003_hw_power_interpolate`).
fn interpolate(x: i32, points: impl Iterator<Item = (i32, i32)> + Clone) -> i32 {
    // The first of equally near points wins.
    let below = points.clone().filter(|p| p.0 <= x).min_by_key(|p| x - p.0);
    let above = points.filter(|p| p.0 >= x).min_by_key(|p| p.0 - x);
    match (below, above) {
        (Some(l), Some(h)) if l.0 == h.0 => l.1,
        (Some(l), Some(h)) => between(x, l.0, h.0, l.1, h.1),
        (Some(p), None) | (None, Some(p)) => p.1,
        (None, None) => 0,
    }
}

/// Applies the changes in `block` to `out` (`ar9300_uncompress_block`).
fn uncompress(out: &mut [u8], block: &[u8]) -> bool {
    let (mut at, mut spot) = (0, 0);
    while at + 2 <= block.len() {
        let length = block[at + 1] as usize;
        spot += block[at] as usize;
        if length > 0 {
            let (Some(to), Some(from)) = (out.get_mut(spot..spot + length), block.get(at + 2..at + 2 + length)) else {
                return false;
            };
            to.copy_from_slice(from);
            spot += length;
        }
        at += length + 2;
    }
    true
}

fn eeprom_byte(io: &impl Io, address: u32) -> Res<u8> {
    let _ = io.read(a::AR5416_EEPROM_OFFSET + ((address / 2) << a::AR5416_EEPROM_S));
    for _ in 0..a::AH_WAIT_TIMEOUT / a::AH_TIME_QUANTUM {
        let status = io.read(a::AR_EEPROM_STATUS_DATA);
        if status & (a::AR_EEPROM_STATUS_DATA_BUSY | a::AR_EEPROM_STATUS_DATA_PROT_ACCESS) == 0 {
            return Ok((ms(status, a::AR_EEPROM_STATUS_DATA_VAL) >> (8 * (address % 2))) as u8);
        }
        io.delay_us(a::AH_TIME_QUANTUM);
    }
    Err(Fail("EEPROM read does not end", address))
}

pub(crate) fn otp_byte(io: &impl Io, address: u32) -> Res<u8> {
    let _ = io.read(a::AR9300_OTP_BASE + (address & !3));
    for _ in 0..100 {
        if io.read(a::AR9300_OTP_STATUS) & a::AR9300_OTP_STATUS_TYPE == a::AR9300_OTP_STATUS_VALID {
            return Ok((io.read(a::AR9300_OTP_READ_DATA) >> (8 * (address % 4))) as u8);
        }
        io.delay_us(a::AH_TIME_QUANTUM);
    }
    Err(Fail("one-time memory read does not end", address))
}

/// Rebuilds the contents from the blocks written downwards from `start`
/// (`ar9300_eeprom_restore_internal`). `None` if there is no usable block.
pub fn restore(mut start: u32, max_block: u32, byte: impl Fn(u32) -> Res<u8>) -> Res<Option<Eeprom>> {
    let mut b = t::TEMPLATES[0];
    let mut used = false;
    // `count` bytes from `at` downwards.
    let read = |at: u32, count: u32| -> Res<Vec<u8>> { (0..count).map(|i| byte(at - i)).collect() };
    for _ in 0..100 {
        if start < HEADER {
            break;
        }
        let h = read(start, HEADER)?;
        if h == [0; 4] || h == [0xff; 4] {
            break;
        }
        let code = h[0] >> 5;
        let reference = h[0] & 0x1f | h[1] >> 2 & 0x20;
        let length = (h[1] as u32) << 4 & 0x7f0 | h[2] as u32 >> 4;
        let whole = HEADER + length + CHECKSUM;
        if length > max_block || whole > start + 1 {
            start -= HEADER;
            continue;
        }
        let block = read(start - HEADER, length + CHECKSUM)?;
        let (data, sum) = block.split_at(length as usize);
        let checksum = data.iter().fold(0u16, |s, &v| s.wrapping_add(v as u16));
        if checksum == u16::from_le_bytes([sum[0], sum[1]]) {
            match code {
                // Not compressed.
                0 if data.len() == t::SIZE => {
                    b.copy_from_slice(data);
                    used = true;
                }
                // Changes to a reference, or to what there is so far.
                3 => {
                    let base = t::TEMPLATES.iter().find(|x| x[t::TEMPLATE_VERSION] == reference);
                    let mut new = match (reference, base) {
                        (0, _) => b,
                        (_, Some(base)) => *base,
                        _ => return Err(Fail("EEPROM reference unknown", reference as u32)),
                    };
                    if uncompress(&mut new, data) {
                        b = new;
                        used = true;
                    }
                }
                _ => {}
            }
        }
        if whole > start {
            break;
        }
        start -= whole;
    }
    Ok(used.then_some(Eeprom { b }))
}

impl Eeprom {
    pub fn read(io: &impl Io, max_block: u32) -> Res<Eeprom> {
        for start in [a::AR9300_BASE_ADDR_4K, a::AR9300_BASE_ADDR_512] {
            // A card with one-time memory has nothing that answers here.
            if let Ok(Some(e)) = restore(start, max_block, |at| eeprom_byte(io, at)) {
                return Ok(e);
            }
        }
        for start in [a::AR9300_BASE_ADDR, a::AR9300_BASE_ADDR_512] {
            if let Some(e) = restore(start, max_block, |at| otp_byte(io, at))? {
                return Ok(e);
            }
        }
        Err(Fail("no calibration data on the card", 0))
    }

    pub fn u8(&self, at: usize) -> u8 {
        self.b[at]
    }

    pub fn i8(&self, at: usize) -> i32 {
        self.b[at] as i8 as i32
    }

    pub fn u16(&self, at: usize) -> u32 {
        u16::from_le_bytes([self.b[at], self.b[at + 1]]) as u32
    }

    pub fn u32(&self, at: usize) -> u32 {
        self.u16(at) | self.u16(at + 2) << 16
    }

    pub fn mac(&self) -> [u8; 6] {
        core::array::from_fn(|i| self.b[t::MAC_ADDR + i])
    }

    /// Transmit and receive chains.
    pub fn chain_masks(&self) -> (u8, u8) {
        let m = self.b[t::TXRX_MASK];
        (m >> 4, m & 0xf)
    }

    /// Which gain tables the card wants, transmit and receive.
    pub fn gain_tables(&self) -> (u8, u8) {
        let v = self.b[t::TXRXGAIN];
        (v >> 4, v & 0xf)
    }

    /// The frequencies, in MHz, where the card hears itself.
    pub fn spurs(&self) -> impl Iterator<Item = i32> + '_ {
        self.b[t::SPUR_CHANS..t::SPUR_CHANS + 5].iter().take_while(|&&v| v != 0).map(|&v| frequency(v))
    }

    fn targets<const N: usize>(&self, bins: usize, count: usize, powers: usize, freq: u32) -> [u8; N] {
        core::array::from_fn(|rate| {
            let points = (0..count).map(|i| (frequency(self.b[bins + i]), self.b[powers + i * N + rate] as i32));
            interpolate(freq as i32, points) as u8
        })
    }

    /// The limit of one conformance table at `freq`
    /// (`ar9003_hw_get_max_edge_power`).
    fn edge_power(&self, table: usize, freq: u32) -> u32 {
        let bins = &self.b[t::CTL_FREQBIN_2G + table * EDGES..][..EDGES];
        let edges = &self.b[t::CTL_POWER_DATA_2G + table * EDGES..][..EDGES];
        let mut max = a::MAX_RATE_POWER;
        for (i, &bin) in bins.iter().enumerate() {
            if bin as u32 == a::AR5416_BCHAN_UNUSED {
                break;
            }
            let at = frequency(bin) as u32;
            if at == freq {
                max = edges[i] as u32 & 0x3f;
                break;
            }
            if i > 0 && freq < at {
                if (frequency(bins[i - 1]) as u32) < freq && edges[i - 1] >> 6 != 0 {
                    max = edges[i - 1] as u32 & 0x3f;
                }
                break;
            }
        }
        if max == 0 {
            60
        } else {
            max
        }
    }

    /// The lowest limit of any regulatory domain, since the driver does not
    /// know where the computer is.
    fn ctl_limit(&self, mode: u32, freq: u32) -> u32 {
        let index = &self.b[t::CTL_INDEX_2G..][..NUM_CTLS];
        let tables = index.iter().take_while(|&&v| v != 0).enumerate();
        let limits = tables.filter(|(_, &v)| v as u32 & a::CTL_MODE_M == mode).map(|(i, _)| self.edge_power(i, freq));
        limits.min().unwrap_or(a::MAX_RATE_POWER)
    }

    /// The power for every rate on `freq`, never above `limit` (half dBm).
    pub fn powers(&self, freq: u32, limit: u32) -> Powers {
        let gain = self.i8(t::ANTENNA_GAIN).max(0) as u32;
        let limit = limit.saturating_sub(gain);
        let cap = |v: u8, mode: u32| (v as u32).min(limit).min(self.ctl_limit(mode, freq)) as u8;
        let ofdm: [u8; 4] = self.targets(t::CAL_TARGET_FREQBIN_2G, 3, t::CAL_TARGET_POWER_2G, freq);
        let cck: [u8; 4] = self.targets(t::CAL_TARGET_FREQBIN_CCK, 2, t::CAL_TARGET_POWER_CCK, freq);
        let ht20: [u8; 14] = self.targets(t::CAL_TARGET_FREQBIN_2GHT20, 3, t::CAL_TARGET_POWER_2GHT20, freq);
        Powers {
            ofdm: ofdm.map(|v| cap(v, a::CTL_11G)),
            cck: cck.map(|v| cap(v, a::CTL_11B)),
            ht20: ht20.map(|v| cap(v, a::CTL_2GHT20)),
        }
    }

    /// The factory's correction for `chain` on `freq`
    /// (`ar9003_hw_calibration_apply`).
    pub fn pier(&self, chain: usize, freq: u32) -> Pier {
        let point = |i: usize| (frequency(self.b[t::CAL_FREQ_PIER_2G + i]), t::CAL_PIER_DATA_2G + (chain * PIERS + i) * 6);
        Pier {
            correction: interpolate(freq as i32, (0..PIERS).map(|i| (point(i).0, self.i8(point(i).1)))),
            temperature: interpolate(freq as i32, (0..PIERS).map(|i| (point(i).0, self.b[point(i).1 + 2] as i32))),
        }
    }
}
