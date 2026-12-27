//! The rate of data frames. The firmware walks down a table by itself when a
//! frame is not acknowledged; this chooses where the table begins, from how
//! often that was needed (the AMRR scheme).

/// (500 kb/s units, PLCP code, CCK), slowest first. 6 and 9 Mb/s are left
/// out: 5.5 and 11 reach further.
pub const RATES: [(u8, u8, bool); 10] = [
    (2, 10, true),
    (4, 20, true),
    (11, 55, true),
    (22, 110, true),
    (24, 0x5, false),
    (36, 0x7, false),
    (48, 0x9, false),
    (72, 0xb, false),
    (96, 0x1, false),
    (108, 0x3, false),
];
const FIRST: usize = 6;
/// Frames needed before judging.
const ENOUGH: u32 = 10;

#[derive(Debug, Clone)]
pub struct Control {
    index: usize,
    frames: u32,
    retries: u32,
    good: u32,
    /// Good periods to see before trying faster.
    patience: u32,
    /// The last change was a try.
    trying: bool,
}

impl Default for Control {
    fn default() -> Self {
        Control { index: FIRST, frames: 0, retries: 0, good: 0, patience: 1, trying: false }
    }
}

impl Control {
    pub fn index(&self) -> usize {
        self.index
    }

    pub fn sent(&mut self, retries: u8, acknowledged: bool) {
        self.frames += 1;
        self.retries += u32::from(retries) + u32::from(!acknowledged);
    }

    /// Called at regular times; true if the rate changed.
    pub fn judge(&mut self) -> bool {
        if self.frames < ENOUGH {
            return false;
        }
        let (frames, retries) = (self.frames, self.retries);
        (self.frames, self.retries) = (0, 0);
        let before = self.index;
        if retries > frames / 3 {
            self.patience = if self.trying { (self.patience * 2).min(16) } else { 1 };
            self.good = 0;
            self.index = self.index.saturating_sub(1);
            self.trying = false;
        } else {
            if retries < frames / 10 {
                self.good += 1;
            }
            self.trying = false;
            if self.good >= self.patience && self.index + 1 < RATES.len() {
                self.good = 0;
                self.index += 1;
                self.trying = true;
            }
        }
        self.index != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn period(c: &mut Control, retries: u8) -> bool {
        for _ in 0..20 {
            c.sent(retries, true);
        }
        c.judge()
    }

    #[test]
    fn climbs_and_falls() {
        let mut c = Control::default();
        for _ in 0..10 {
            period(&mut c, 0);
        }
        assert_eq!(c.index(), RATES.len() - 1);
        for _ in 0..20 {
            period(&mut c, 2);
        }
        assert_eq!(c.index(), 0);
        c.sent(9, false);
        assert!(!c.judge());
    }

    #[test]
    fn a_failed_try_is_repeated_less_often() {
        let mut c = Control::default();
        let mut tries = 0;
        for _ in 0..60 {
            // One step above the first rate nothing works.
            let bad = if c.index() > FIRST { 3 } else { 0 };
            period(&mut c, bad);
            tries += u32::from(c.index() > FIRST);
        }
        assert!((3..=8).contains(&tries), "{tries}");
    }
}
