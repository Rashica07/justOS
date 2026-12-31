//! Timing curves (CSS cubic-beziers and springs) and tweens that can be
//! interrupted: a new target starts from the value shown now, never from
//! the old target.

use crate::fabs;
use core::sync::atomic::{AtomicBool, Ordering};

/// Less motion, as the user chose: see [`set_reduced`].
static REDUCED: AtomicBool = AtomicBool::new(false);

/// With less motion, what moves or changes shape is there at once; only the
/// fades ([`LINEAR`]) take their time.
pub fn set_reduced(on: bool) {
    REDUCED.store(on, Ordering::Relaxed);
}

/// Is less motion chosen?
pub fn reduced() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

/// A timing curve: a CSS `cubic-bezier(x1, y1, x2, y2)`, or a spring that
/// goes past its target and settles on it, as glass that is liquid would.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    ax: f32,
    bx: f32,
    cx: f32,
    ay: f32,
    by: f32,
    cy: f32,
    /// A spring's damping (below 1: it bounces); 0 for a bezier.
    zeta: f32,
    /// A spring's stiffness: its frequency, in radians over the whole run.
    omega: f32,
}

impl Curve {
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        let cx = 3.0 * x1;
        let bx = 3.0 * (x2 - x1) - cx;
        let ax = 1.0 - cx - bx;
        let cy = 3.0 * y1;
        let by = 3.0 * (y2 - y1) - cy;
        let ay = 1.0 - cy - by;
        Self { ax, bx, cx, ay, by, cy, zeta: 0.0, omega: 0.0 }
    }

    /// A spring with damping `zeta` (0..1: the lower, the more it bounces)
    /// and `omega` radians of swing over the whole run.
    pub const fn spring(zeta: f32, omega: f32) -> Self {
        Self { ax: 0.0, bx: 0.0, cx: 0.0, ay: 0.0, by: 0.0, cy: 0.0, zeta, omega }
    }

    /// A damped spring let go at 0 towards 1, at time `t` of its run.
    fn swing(&self, t: f32) -> f32 {
        let (z, w) = (self.zeta as f64, self.omega as f64);
        let wd = w * justmath::sqrt((1.0 - z * z).max(0.0));
        let at = |t: f64| {
            if z >= 1.0 {
                // Critically damped: there as fast as it can, never past.
                1.0 - justmath::exp(-w * t) * (1.0 + w * t)
            } else {
                1.0 - justmath::exp(-z * w * t) * (justmath::cos(wd * t) + z * w / wd * justmath::sin(wd * t))
            }
        };
        // What is left at the end is taken out along the way, so that it
        // ends exactly there.
        (at(t as f64) + (1.0 - at(1.0)) * t as f64) as f32
    }

    fn x(&self, t: f32) -> f32 {
        ((self.ax * t + self.bx) * t + self.cx) * t
    }

    fn y(&self, t: f32) -> f32 {
        ((self.ay * t + self.by) * t + self.cy) * t
    }

    fn dx(&self, t: f32) -> f32 {
        (3.0 * self.ax * t + 2.0 * self.bx) * t + self.cx
    }

    /// Time progress 0..1 to value 0..1 (above 1 for a curve that
    /// overshoots).
    pub fn eval(&self, x: f32) -> f32 {
        self.eval_for(x, reduced())
    }

    fn eval_for(&self, x: f32, reduced: bool) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 || (reduced && *self != LINEAR) {
            return 1.0;
        }
        if self.omega > 0.0 {
            return self.swing(x);
        }
        // Newton first, bisection if it does not settle.
        let mut t = x;
        for _ in 0..8 {
            let e = self.x(t) - x;
            if fabs(e) < 1e-5 {
                return self.y(t);
            }
            let d = self.dx(t);
            if fabs(d) < 1e-6 {
                break;
            }
            t -= e / d;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        t = x;
        for _ in 0..24 {
            let v = self.x(t);
            if fabs(v - x) < 1e-5 {
                break;
            }
            if v < x {
                lo = t;
            } else {
                hi = t;
            }
            t = 0.5 * (lo + hi);
        }
        self.y(t)
    }
}

/// General movement, windows.
pub const EASE: Curve = Curve::new(0.25, 1.0, 0.5, 1.0);
/// The bar changing shape (a slight overshoot).
pub const MORPH: Curve = Curve::new(0.3, 1.04, 0.42, 1.0);
pub const LINEAR: Curve = Curve::new(0.0, 0.0, 1.0, 1.0);
/// Every change of shape: one spring for all of it (width, height, place,
/// at once), quick at first, a touch past where it goes (about 4%, at 45%
/// of its run) and back, once.
pub const SPRING: Curve = Curve::spring(0.72, 10.0);
/// The same spring without going past: for closing, going back in.
pub const SETTLE: Curve = Curve::spring(1.0, 10.0);

/// A drop of liquid glass leaving a surface (the bar) and taking its shape,
/// or going back into it: it rises and widens at once, on one spring, and
/// what it holds comes into focus once it has its shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    /// 0 in the surface .. 1 at its place (a little past it on the way).
    pub lift: f32,
    /// 0 a round drop .. 1 its whole width (a little past it on the way).
    pub widen: f32,
    /// What it holds: 0 hidden (and out of focus) .. 1 there.
    pub show: f32,
}

/// The drop's way out, and back in.
pub const DROP_MS: u32 = 600;
/// What it holds comes in from this far into the way out...
const SHOW_AT: u32 = DROP_MS * 3 / 10;
/// ...taking this long, and goes at once on the way back.
const SHOW_MS: u32 = DROP_MS * 6 / 10;
const HIDE_MS: u32 = 150;

impl Drop {
    pub const IN: Drop = Drop { lift: 0.0, widen: 0.0, show: 0.0 };

    /// `t` ms on its way out.
    pub fn out(t: u32) -> Drop {
        let s = SPRING.eval(t as f32 / DROP_MS as f32);
        let show = EASE.eval((t as f32 - SHOW_AT as f32) / SHOW_MS as f32);
        Drop { lift: s, widen: s, show }
    }

    /// `t` ms on its way back in, from where it was (`from`): without going
    /// past, what it holds first.
    pub fn back(t: u32, from: Drop) -> Drop {
        let s = SETTLE.eval(t as f32 / DROP_MS as f32);
        let hide = (t as f32 / HIDE_MS as f32).min(1.0);
        Drop { lift: from.lift * (1.0 - s), widen: from.widen * (1.0 - s), show: from.show * (1.0 - hide) }
    }
}

/// A value moving from where it was towards a target along a curve.
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    start: u64,
    ms: u32,
    curve: Curve,
}

impl Tween {
    /// Resting at `v`; later moves take `ms` along `curve`.
    pub const fn at(v: f32, ms: u32, curve: Curve) -> Tween {
        Tween { from: v, to: v, start: 0, ms, curve }
    }

    /// The value at time `now`.
    pub fn value(&self, now: u64) -> f32 {
        if self.ms == 0 || now >= self.start + self.ms as u64 {
            return self.to;
        }
        if now <= self.start {
            return self.from;
        }
        let t = (now - self.start) as f32 / self.ms as f32;
        self.from + (self.to - self.from) * self.curve.eval(t)
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// Moves towards `to` from the value at `now`; false if that was the
    /// target already.
    pub fn set(&mut self, now: u64, to: f32) -> bool {
        self.set_after(now, 0, to)
    }

    /// Like [`set`](Self::set), starting `delay` ms from now.
    pub fn set_after(&mut self, now: u64, delay: u32, to: f32) -> bool {
        if to == self.to {
            return false;
        }
        self.from = self.value(now);
        self.to = to;
        self.start = now + delay as u64;
        true
    }

    /// Like [`set_after`](Self::set_after), taking `ms` this time (and
    /// from now on).
    pub fn set_timed(&mut self, now: u64, delay: u32, ms: u32, to: f32) -> bool {
        if to == self.to {
            return false;
        }
        self.from = self.value(now);
        self.ms = ms;
        self.to = to;
        self.start = now + delay as u64;
        true
    }

    /// Like [`set_after`](Self::set_after), along `curve` this time (and
    /// from now on).
    pub fn set_along(&mut self, now: u64, delay: u32, to: f32, curve: Curve) -> bool {
        if to == self.to {
            return false;
        }
        self.from = self.value(now);
        self.curve = curve;
        self.to = to;
        self.start = now + delay as u64;
        true
    }

    /// There at once.
    pub fn jump(&mut self, v: f32) {
        self.from = v;
        self.to = v;
    }

    pub fn moving(&self, now: u64) -> bool {
        self.from != self.to && now < self.start + self.ms as u64
    }

    /// When it arrives.
    pub fn end(&self) -> u64 {
        self.start + self.ms as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_are_fixed() {
        for c in [EASE, MORPH, LINEAR] {
            assert_eq!(c.eval(0.0), 0.0);
            assert_eq!(c.eval(1.0), 1.0);
            assert_eq!(c.eval(-1.0), 0.0);
            assert_eq!(c.eval(2.0), 1.0);
        }
    }

    #[test]
    fn less_motion_leaves_only_the_fades() {
        for c in [EASE, MORPH, SPRING, SETTLE] {
            assert_eq!((c.eval_for(0.0, true), c.eval_for(0.01, true)), (0.0, 1.0));
        }
        assert_eq!(LINEAR.eval_for(0.25, true), LINEAR.eval_for(0.25, false));
    }

    #[test]
    fn ease_is_monotonic_and_fast_at_first() {
        let mut last = 0.0;
        for i in 1..=200 {
            let v = EASE.eval(i as f32 / 200.0);
            assert!(v >= last - 1e-4, "EASE goes back at {i}");
            assert!(v <= 1.0 + 1e-4);
            last = v;
        }
        assert!(EASE.eval(0.25) > 0.6);
    }

    #[test]
    fn morph_overshoots() {
        let peak = (1..200).map(|i| MORPH.eval(i as f32 / 200.0)).fold(0.0f32, f32::max);
        assert!(peak > 1.0, "MORPH peak {peak}");
        assert!(peak < 1.02);
    }

    #[test]
    fn springs_go_past_a_little_once() {
        for (c, hi) in [(SPRING, 1.045), (SETTLE, 1.0005)] {
            assert_eq!(c.eval(0.0), 0.0);
            assert_eq!(c.eval(1.0), 1.0);
            let v: [f32; 201] = core::array::from_fn(|i| c.eval(i as f32 / 200.0));
            let peak = v.iter().cloned().fold(0.0f32, f32::max);
            assert!(peak < hi, "peak {peak}");
            // Once past, it never comes back under where it goes.
            let top = v.iter().position(|&x| x == peak).unwrap();
            assert!(v[top..].iter().all(|&x| x > 0.995), "{c:?}");
            // Quick at first: nearly there a third of the way in.
            assert!(c.eval(0.33) > 0.8, "{}", c.eval(0.33));
            assert!(fabs(c.eval(0.85) - 1.0) < 0.01, "{}", c.eval(0.85));
        }
        // The spring goes past by about 4%, near the middle of its run.
        let peak = (1..200).map(|i| SPRING.eval(i as f32 / 200.0)).fold(0.0f32, f32::max);
        assert!(peak > 1.03, "{peak}");
        assert!(SPRING.eval(0.45) > 1.03);
    }

    #[test]
    fn a_drop_rises_and_widens_at_once() {
        assert_eq!(Drop::out(0), Drop::IN);
        let mut last = Drop::out(0);
        for t in (10..DROP_MS / 3).step_by(10) {
            let d = Drop::out(t);
            assert!(d.lift > last.lift && d.widen > last.widen, "still at {t} ms");
            last = d;
        }
        let d = Drop::out(DROP_MS);
        assert_eq!((d.lift, d.widen, d.show), (1.0, 1.0, 1.0));
        // What it holds waits until it has nearly its shape.
        assert_eq!(Drop::out(DROP_MS / 4).show, 0.0);
        assert!(Drop::out(DROP_MS / 4).widen > 0.6);
    }

    #[test]
    fn a_drop_goes_back_from_where_it_is() {
        for from in [Drop::out(DROP_MS), Drop::out(300), Drop::out(60)] {
            let d = Drop::back(0, from);
            assert!(fabs(d.lift - from.lift) < 1e-4 && fabs(d.widen - from.widen) < 1e-4);
            let mut last = d;
            for t in (10..DROP_MS).step_by(10) {
                let d = Drop::back(t, from);
                // Only ever in, never past.
                assert!(d.lift <= last.lift + 1e-5 && d.widen <= last.widen + 1e-5 && d.lift >= 0.0);
                last = d;
            }
            let d = Drop::back(DROP_MS, from);
            assert!(d.lift < 0.01 && d.widen < 0.01, "{d:?}");
        }
        // What it holds goes first.
        assert_eq!(Drop::back(200, Drop::out(DROP_MS)).show, 0.0);
    }

    #[test]
    fn linear_is_identity() {
        for i in 0..=10 {
            let x = i as f32 / 10.0;
            assert!(fabs(LINEAR.eval(x) - x) < 1e-3);
        }
    }

    #[test]
    fn tween_interrupted_starts_from_current_value() {
        let mut t = Tween::at(0.0, 500, EASE);
        t.set(1000, 100.0);
        let mid = t.value(1200);
        assert!(mid > 0.0 && mid < 100.0);
        t.set(1200, -50.0);
        assert!(fabs(t.value(1200) - mid) < 1e-3, "no jump when interrupted");
        assert_eq!(t.value(1700), -50.0);
        assert!(!t.moving(1700));
        assert!(t.moving(1300));
    }

    #[test]
    fn tween_delay() {
        let mut t = Tween::at(1.0, 200, LINEAR);
        t.set_after(0, 80, 0.0);
        assert_eq!(t.value(50), 1.0);
        assert!(fabs(t.value(180) - 0.5) < 1e-3);
        assert_eq!(t.value(280), 0.0);
    }

    #[test]
    fn same_target_is_not_a_move() {
        let mut t = Tween::at(3.0, 100, EASE);
        assert!(!t.set(10, 3.0));
        assert!(!t.moving(20));
    }
}
