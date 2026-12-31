//! The choice of the 802.11n rate, which the firmwares up to the 9000
//! family leave to the driver: a ladder of rates, a step up when nearly
//! everything arrives (kept only if more gets through), a step down when
//! too much is lost.
//!
//! The layout of the table (LQ_CMD) follows the Linux iwlwifi driver
//! (fw/api/rs.h, mvm/rs.c), Copyright(C) 2012-2024 Intel Corporation, used
//! under BSD-3-Clause; the algorithm is not that driver's.

use crate::legacy::rate_ofdm;
use alloc::vec::Vec;

pub const LQ_CMD: u8 = 0x4E;

/// rate_n_flags, version 1.
const HT: u32 = 1 << 8;
const SGI: u32 = 1 << 13;
const ANT_AB: u32 = 3 << 14;

/// Frames before a judgement.
const SAMPLE: u32 = 32;
/// The wait after a failed step up, doubled each time (ms).
const RETRY_MIN: u64 = 100;
const RETRY_MAX: u64 = 6400;

/// Tenths of Mb/s of one stream on 20 MHz.
const MBPS: [u32; 8] = [65, 130, 195, 260, 390, 520, 585, 650];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    mcs: u8,
    sgi: bool,
}

impl Step {
    fn speed(&self) -> u32 {
        let one = MBPS[self.mcs as usize & 7] * (1 + (self.mcs as u32 >> 3));
        if self.sgi { one * 10 / 9 } else { one }
    }
    fn word(&self, ant: u8) -> u32 {
        let ant = if self.mcs >= 8 { ANT_AB } else { ((ant as u32) & 3) << 14 };
        HT | self.mcs as u32 | ant | if self.sgi { SGI } else { 0 }
    }
}

pub struct Rates {
    /// The antenna of one stream.
    ant: u8,
    ladder: Vec<Step>,
    at: usize,
    sent: u32,
    acked: u32,
    /// What got through one step below, while a step up is on trial.
    trial: Option<u32>,
    wait: u64,
    not_before: u64,
}

impl Rates {
    /// For an access point receiving `mcs` (a bit each), with its capability
    /// field; None without a rate in common.
    pub fn new(tx_ant: u8, ht_info: u16, mcs: [u8; 2]) -> Option<Rates> {
        let mut ladder = Vec::new();
        let have = |m: u8| mcs[m as usize >> 3] >> (m & 7) & 1 != 0;
        let two = tx_ant & 3 == 3;
        // Two streams only where they beat the fastest single one.
        for m in (0..8).chain(12..16) {
            if have(m) && (m < 8 || two) {
                ladder.push(Step { mcs: m, sgi: false });
            }
        }
        let last = *ladder.last()?;
        if ht_info & 1 << 5 != 0 {
            ladder.push(Step { sgi: true, ..last });
        }
        let at = ladder.iter().rposition(|s| s.mcs <= 3).unwrap_or(0);
        Some(Rates { ant: crate::tx::first_antenna(tx_ant), ladder, at, sent: 0, acked: 0, trial: None, wait: RETRY_MIN, not_before: 0 })
    }

    /// The rate in use, as the card names it.
    pub fn word(&self) -> u32 {
        self.ladder[self.at].word(self.ant)
    }

    /// Tenths of Mb/s of the rate in use.
    pub fn speed(&self) -> u32 {
        self.ladder[self.at].speed()
    }

    fn go(&mut self, at: usize) -> bool {
        self.at = at;
        (self.sent, self.acked) = (0, 0);
        true
    }

    /// `acked` of `sent` tries at `rate` arrived; true if the table must
    /// change. Reports about an earlier rate do not count.
    pub fn report(&mut self, rate: u32, sent: u32, acked: u32, now: u64) -> bool {
        if rate != self.word() {
            return false;
        }
        self.sent += sent;
        self.acked += acked.min(sent);
        if self.sent < SAMPLE {
            return false;
        }
        let through = self.speed() * self.acked / self.sent;
        if let Some(before) = self.trial.take() {
            if through <= before {
                self.not_before = now + self.wait;
                self.wait = (self.wait * 2).min(RETRY_MAX);
                return self.go(self.at - 1);
            }
            self.wait = RETRY_MIN;
        }
        // Down when even three quarters of the rate below would be more.
        if self.at > 0 && through < self.ladder[self.at - 1].speed() * 3 / 4 {
            self.not_before = now + self.wait;
            return self.go(self.at - 1);
        }
        if self.at + 1 < self.ladder.len() && self.acked * 100 >= self.sent * 85 && now >= self.not_before {
            self.trial = Some(through);
            return self.go(self.at + 1);
        }
        (self.sent, self.acked) = (0, 0);
        false
    }

    /// The 16 tries of a frame, and how many of them use two streams: three
    /// rates twice each, after two streams three of a single one, then the
    /// old rates down to 6 Mb/s.
    fn table(&self, tx_ant: u8) -> ([u32; 16], u8) {
        let mut t = [rate_ofdm(0, self.ant); 16];
        let mut n = 0;
        let mut ant = self.ant;
        let mut other = || {
            if tx_ant & 3 == 3 {
                ant ^= 3;
            }
            ant
        };
        let top = self.ladder[self.at];
        let below = |max: u8, min: u8, many: usize| self.ladder[..=self.at].iter().rev().filter(move |s| s.mcs <= max && s.mcs >= min).take(many);
        let mimo = top.mcs >= 8;
        for s in below(15, if mimo { 8 } else { 0 }, 3) {
            t[n] = s.word(self.ant);
            t[n + 1] = t[n];
            n += 2;
        }
        let delim = if mimo { n as u8 } else { 0 };
        if mimo {
            for s in below(7, 0, 3) {
                t[n] = s.word(other());
                n += 1;
            }
        }
        for (i, w) in t[n..].iter_mut().enumerate() {
            *w = rate_ofdm(4usize.saturating_sub(i), other());
        }
        (t, delim)
    }

    /// LQ_CMD: the table, and aggregates of up to `frames`.
    pub fn command(&self, sta: u8, tx_ant: u8, frames: u8) -> Vec<u8> {
        let (table, delim) = self.table(tx_ant);
        let mut v = alloc::vec![0u8; 88];
        v[0] = sta;
        v[5] = delim;
        v[6] = self.ant;
        v[7] = 3;
        v[12..14].copy_from_slice(&4000u16.to_le_bytes());
        v[14] = 3;
        v[15] = frames.clamp(1, 63);
        for (i, w) in table.iter().enumerate() {
            v[20 + i * 4..24 + i * 4].copy_from_slice(&w.to_le_bytes());
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `n` samples where a rate loses what `loss` (percent) says.
    fn run(r: &mut Rates, from: u64, n: u64, loss: impl Fn(u8) -> u32) -> u64 {
        for i in 0..n {
            let l = loss(r.ladder[r.at].mcs);
            r.report(r.word(), 100, 100 - l, from + i * 10);
        }
        from + n * 10
    }

    #[test]
    fn ladders() {
        let mcs = |r: &Rates| r.ladder.iter().map(|s| s.mcs).collect::<Vec<_>>();
        let two = Rates::new(3, 1 << 5, [0xFF, 0xFF]).unwrap();
        assert_eq!(mcs(&two), [0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 15]);
        assert_eq!((two.word(), two.speed()), (HT | 3 | 1 << 14, 260));
        assert!(two.ladder.windows(2).all(|w| w[0].speed() < w[1].speed()));
        assert_eq!(two.ladder[12].speed(), 1444);
        // One antenna, or an access point with one.
        assert_eq!(mcs(&Rates::new(2, 0, [0xFF, 0xFF]).unwrap()), [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(Rates::new(2, 0, [0xFF, 0]).unwrap().word(), HT | 3 | 2 << 14);
        assert_eq!(mcs(&Rates::new(3, 0, [0xFF, 0]).unwrap()).len(), 8);
        assert!(Rates::new(3, 0, [0, 0]).is_none());
    }

    #[test]
    fn climbs_and_falls() {
        let mut r = Rates::new(3, 1 << 5, [0xFF, 0xFF]).unwrap();
        let now = run(&mut r, 0, 20, |_| 0);
        assert_eq!((r.at, r.speed()), (12, 1444));
        // Far away: only the lowest arrives.
        let now = run(&mut r, now, 40, |m| if m == 0 { 0 } else { 95 });
        assert!(r.at <= 1);
        // Back near.
        run(&mut r, now, 2000, |_| 0);
        assert_eq!(r.at, 12);
    }

    #[test]
    fn steps_down_only_for_more() {
        let mut r = Rates::new(3, 0, [0xFF, 0xFF]).unwrap();
        r.at = 5; // 52 Mb/s; below, 39
        // Half lost: 26 Mb/s, less than three quarters of 39.
        assert!(r.report(r.word(), 100, 50, 0));
        assert_eq!(r.at, 4);
        r.at = 5;
        assert!(!r.report(r.word(), 100, 60, 0));
        assert_eq!(r.at, 5);
    }

    #[test]
    fn failed_steps_wait_longer() {
        let mut r = Rates::new(3, 0, [0xFF, 0xFF]).unwrap();
        // MCS 7 carries less than MCS 6: tried ever more seldom.
        let loss = |m: u8| if m >= 7 { 40 } else { 0 };
        let mut tries = Vec::new();
        for i in 0..2000u64 {
            let l = loss(r.ladder[r.at].mcs);
            if r.ladder[r.at].mcs == 7 {
                tries.push(i * 10);
            }
            r.report(r.word(), 100, 100 - l, i * 10);
        }
        assert!((6..=10).contains(&tries.len()), "{tries:?}");
        assert!(tries[2] - tries[1] > tries[1] - tries[0]);
        assert_eq!(r.ladder[r.at].mcs, 6);
    }

    #[test]
    fn reports() {
        let mut r = Rates::new(1, 0, [0xFF, 0]).unwrap();
        let old = r.word();
        assert!(!r.report(old, 31, 31, 0));
        assert!(!r.report(old + 1, 50, 50, 0));
        assert!(r.report(old, 1, 1, 0));
        assert_eq!(r.word(), old + 1);
        assert!(!r.report(old, 50, 0, 0));
    }

    #[test]
    fn tables() {
        let w = |v: &[u8], i: usize| u32::from_le_bytes(v[20 + i * 4..24 + i * 4].try_into().unwrap());
        let mut r = Rates::new(3, 1 << 5, [0xFF, 0xFF]).unwrap();
        r.at = 12;
        let c = r.command(0, 3, 64);
        assert_eq!((c.len(), &c[..16]), (88, &[0, 0, 0, 0, 0, 6, 1, 3, 0, 0, 0, 0, 0xA0, 0x0F, 3, 63][..]));
        assert_eq!([w(&c, 0), w(&c, 2), w(&c, 4)], [HT | SGI | ANT_AB | 15, HT | ANT_AB | 15, HT | ANT_AB | 14]);
        assert_eq!(w(&c, 1), w(&c, 0));
        assert_eq!([w(&c, 6), w(&c, 7), w(&c, 8)], [HT | 2 << 14 | 7, HT | 1 << 14 | 6, HT | 2 << 14 | 5]);
        assert_eq!([w(&c, 9), w(&c, 13), w(&c, 15)], [rate_ofdm(4, 1), rate_ofdm(0, 1), rate_ofdm(0, 1)]);
        // The lowest rate, one antenna.
        let mut r = Rates::new(2, 0, [0xFF, 0]).unwrap();
        r.at = 0;
        let c = r.command(0, 2, 8);
        assert_eq!((c[5], c[6], c[15]), (0, 2, 8));
        assert_eq!([w(&c, 0), w(&c, 1), w(&c, 2), w(&c, 15)], [HT | 2 << 14, HT | 2 << 14, rate_ofdm(4, 2), rate_ofdm(0, 2)]);
    }
}
