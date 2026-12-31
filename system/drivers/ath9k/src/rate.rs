//! The rates and a small rate control of the driver's own, fed by the
//! transmit status of each frame (it is not ath9k's algorithm). The hardware
//! rate codes are those of common-init.c.

use crate::mac::{airtime, Series, TxStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phy {
    Cck,
    Ofdm,
    Ht,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    /// The code the hardware takes.
    pub code: u8,
    pub phy: Phy,
    pub kbps: u32,
}

const fn cck(code: u8, kbps: u32) -> Rate {
    Rate { code, phy: Phy::Cck, kbps }
}
const fn ofdm(code: u8, kbps: u32) -> Rate {
    Rate { code, phy: Phy::Ofdm, kbps }
}
const fn ht(mcs: u8, kbps: u32) -> Rate {
    Rate { code: 0x80 | mcs, phy: Phy::Ht, kbps }
}

/// 1, 2, 5.5 and 11 Mbit/s, then 6 to 54.
pub const LEGACY: [Rate; 12] = [
    cck(0x1b, 1000),
    cck(0x1a, 2000),
    cck(0x19, 5500),
    cck(0x18, 11000),
    ofdm(0x0b, 6000),
    ofdm(0x0f, 9000),
    ofdm(0x0a, 12000),
    ofdm(0x0e, 18000),
    ofdm(0x09, 24000),
    ofdm(0x0d, 36000),
    ofdm(0x08, 48000),
    ofdm(0x0c, 54000),
];

/// MCS 0 to 15 at 20 MHz, long guard interval.
pub const HT: [Rate; 16] = [
    ht(0, 6500),
    ht(1, 13000),
    ht(2, 19500),
    ht(3, 26000),
    ht(4, 39000),
    ht(5, 52000),
    ht(6, 58500),
    ht(7, 65000),
    ht(8, 13000),
    ht(9, 26000),
    ht(10, 39000),
    ht(11, 52000),
    ht(12, 78000),
    ht(13, 104_000),
    ht(14, 117_000),
    ht(15, 130_000),
];

/// The most rates one link chooses between.
const MAX_RATES: usize = 24;
/// One frame in this many tries the next rate up.
const PROBE_EVERY: u32 = 16;
/// Success probability scale.
const ONE: u32 = 1024;

/// Which rates a link uses and how well each has been doing.
#[derive(Debug, Clone, Copy)]
pub struct Control {
    rates: [Rate; MAX_RATES],
    /// Smoothed delivery probability, out of [`ONE`].
    success: [u32; MAX_RATES],
    len: usize,
    frames: u32,
}

impl Control {
    /// For an access point with these MCS (none: 802.11b/g) and a card with
    /// `chains` transmit chains.
    pub fn new(mcs: Option<[u8; 2]>, chains: u32) -> Control {
        let mut c = Control { rates: [LEGACY[0]; MAX_RATES], success: [ONE / 2; MAX_RATES], len: 0, frames: 0 };
        match mcs {
            Some(m) => {
                // 1 Mbit/s stays as the last resort.
                c.push(LEGACY[0]);
                let both = [m[0], if chains >= 2 { m[1] } else { 0 }];
                for (i, &r) in HT.iter().enumerate() {
                    if both[i / 8] & (1 << (i % 8)) != 0 {
                        c.push(r);
                    }
                }
            }
            None => {
                for &r in &LEGACY {
                    c.push(r);
                }
            }
        }
        // In order of speed, so that "next rate up" means something.
        let len = c.len;
        c.rates[..len].sort_unstable_by_key(|r| (r.kbps, r.phy == Phy::Ht));
        c
    }

    fn push(&mut self, r: Rate) {
        self.rates[self.len] = r;
        self.len += 1;
    }

    pub fn rates(&self) -> &[Rate] {
        &self.rates[..self.len]
    }

    /// Expected throughput: delivered bits per microsecond of airtime.
    fn score(&self, i: usize) -> u64 {
        let p = self.success[i] as u64;
        // A rate that hardly ever gets through is not worth its retries.
        if p < ONE as u64 / 8 {
            return 0;
        }
        p * 12_000 / airtime(self.rates[i], 1536) as u64
    }

    fn best(&self) -> usize {
        (0..self.len).max_by_key(|&i| (self.score(i), core::cmp::Reverse(i))).unwrap_or(0)
    }

    /// The retry chain for the next frame: a probe now and then, the best
    /// rate, the one below, and the slowest.
    pub fn choose(&mut self) -> [Series; 4] {
        self.frames = self.frames.wrapping_add(1);
        let best = self.best();
        let first = if self.frames.is_multiple_of(PROBE_EVERY) && best + 1 < self.len {
            Series { rate: self.rates[best + 1], tries: 1 }
        } else {
            Series { rate: self.rates[best], tries: 3 }
        };
        let below = best.saturating_sub(1);
        [
            first,
            Series { rate: self.rates[best], tries: 2 },
            Series { rate: self.rates[below], tries: 3 },
            Series { rate: self.rates[0], tries: 4 },
        ]
    }

    /// Management and group frames: the slowest rate, several tries.
    pub fn slow(&self) -> [Series; 4] {
        let s = Series { rate: self.rates[0], tries: 4 };
        let none = Series { rate: self.rates[0], tries: 0 };
        [s, none, none, none]
    }

    fn sample(&mut self, rate: Rate, ok: bool) {
        if let Some(i) = self.rates().iter().position(|&r| r == rate) {
            let new = if ok { ONE } else { 0 };
            self.success[i] = (self.success[i] * 7 + new) / 8;
        }
    }

    /// Learns from what became of a frame sent with `series`.
    pub fn done(&mut self, series: &[Series; 4], status: TxStatus) {
        let last = status.series.min(3);
        for s in &series[..last] {
            if s.tries > 0 {
                self.sample(s.rate, false);
            }
        }
        let rate = series[last].rate;
        for _ in 0..status.failures.min(4) {
            self.sample(rate, false);
        }
        if status.acked {
            self.sample(rate, true);
        }
    }
}
