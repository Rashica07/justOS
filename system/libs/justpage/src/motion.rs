//! Animations and transitions: what CSS says of them, how a value goes into
//! another, and those that are running.

use crate::css::Decl;
use crate::style::{Fit, Fx, Line, Move, Prop, Shadow, Style};
use crate::value::{self, split, words, Calc, Len};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// How fast it goes, along the way.
#[derive(Clone, Debug, PartialEq)]
pub enum Ease {
    Curve(f32, f32, f32, f32),
    /// How many, whether there is one at the start and one at the end.
    Steps(f32, bool, bool),
    /// Points: how far along, and where it is there.
    Line(Vec<(f32, f32)>),
}

const EASE: Ease = Ease::Curve(0.25, 0.1, 0.25, 1.0);

impl Ease {
    fn says(&self) -> String {
        for name in ["linear", "ease", "ease-in", "ease-out", "ease-in-out"] {
            if Ease::read(name).as_ref() == Some(self) {
                return String::from(name);
            }
        }
        match self {
            Ease::Curve(a, b, c, d) => alloc::format!("cubic-bezier({a}, {b}, {c}, {d})"),
            Ease::Steps(n, start, end) => alloc::format!("steps({n}{})", if *start && !end { ", start" } else { "" }),
            Ease::Line(_) => String::from("linear"),
        }
    }

    pub fn read(s: &str) -> Option<Ease> {
        Some(match s {
            "ease" => EASE,
            "linear" => Ease::Curve(0.0, 0.0, 1.0, 1.0),
            "ease-in" => Ease::Curve(0.42, 0.0, 1.0, 1.0),
            "ease-out" => Ease::Curve(0.0, 0.0, 0.58, 1.0),
            "ease-in-out" => Ease::Curve(0.42, 0.0, 0.58, 1.0),
            "step-start" => Ease::Steps(1.0, true, false),
            "step-end" => Ease::Steps(1.0, false, true),
            _ => {
                let (name, args) = value::call(s)?;
                let a = split(args, b',');
                match name {
                    "cubic-bezier" => {
                        let n = |i: usize| a.get(i).and_then(|v| value::num(v));
                        Ease::Curve(n(0)?.clamp(0.0, 1.0), n(1)?, n(2)?.clamp(0.0, 1.0), n(3)?)
                    }
                    "steps" => {
                        let n = value::num(a.first()?)?.max(1.0);
                        match a.get(1).copied().unwrap_or("end") {
                            "start" | "jump-start" => Ease::Steps(n, true, false),
                            "jump-both" => Ease::Steps(n, true, true),
                            "jump-none" => Ease::Steps(n, false, false),
                            _ => Ease::Steps(n, false, true),
                        }
                    }
                    "linear" => {
                        let mut all: Vec<(f32, f32)> = Vec::new();
                        for p in &a {
                            let mut to = 0.0;
                            let mut at = Vec::new();
                            for w in words(p) {
                                match w.strip_suffix('%') {
                                    Some(x) => at.push(value::num(x)? / 100.0),
                                    None => to = value::num(w)?,
                                }
                            }
                            if at.is_empty() {
                                at.push(f32::NAN);
                            }
                            all.extend(at.into_iter().map(|x| (x, to)));
                        }
                        let last = all.len().checked_sub(1)?;
                        if all[0].0.is_nan() {
                            all[0].0 = 0.0;
                        }
                        if all[last].0.is_nan() {
                            all[last].0 = 1.0;
                        }
                        // Those that don't say where they are, evenly.
                        let mut i = 1;
                        while i < last {
                            if all[i].0.is_nan() {
                                let end = (i..=last).find(|j| !all[*j].0.is_nan()).unwrap_or(last);
                                let (from, to) = (all[i - 1].0, all[end].0);
                                let parts = (end - i + 1) as f32;
                                for j in i..end {
                                    all[j].0 = from + (to - from) * (j - i + 1) as f32 / parts;
                                }
                                i = end;
                            }
                            i += 1;
                        }
                        Ease::Line(all)
                    }
                    _ => return None,
                }
            }
        })
    }

    pub fn at(&self, t: f32) -> f32 {
        match self {
            Ease::Curve(x1, y1, x2, y2) => {
                if x1 == y1 && x2 == y2 || t <= 0.0 || t >= 1.0 {
                    return t.clamp(0.0, 1.0);
                }
                let along = |a: f32, b: f32, s: f32| ((1.0 - 3.0 * b + 3.0 * a) * s + 3.0 * b - 6.0 * a) * s * s + 3.0 * a * s;
                let (mut lo, mut hi) = (0.0f32, 1.0f32);
                for _ in 0..16 {
                    let mid = (lo + hi) / 2.0;
                    if along(*x1, *x2, mid) < t { lo = mid } else { hi = mid }
                }
                along(*y1, *y2, (lo + hi) / 2.0)
            }
            Ease::Steps(n, start, end) => {
                let all = (n - 1.0 + f32::from(u8::from(*start)) + f32::from(u8::from(*end))).max(1.0);
                ((value::floor(t * n) + f32::from(u8::from(*start))).min(all) / all).clamp(0.0, 1.0)
            }
            Ease::Line(p) => {
                let i = p.iter().position(|q| q.0 > t).unwrap_or(p.len()).clamp(1, p.len().max(2) - 1);
                let (Some(a), Some(b)) = (p.get(i - 1), p.get(i)) else { return t };
                if b.0 <= a.0 { b.1 } else { a.1 + (b.1 - a.1) * ((t - a.0) / (b.0 - a.0)).min(1.0) }
            }
        }
    }
}

/// `1.5s` or `200ms`, in milliseconds.
fn time(s: &str) -> Option<f32> {
    let (n, unit) = value::number(s)?;
    match unit {
        "s" => Some(n * 1000.0),
        "ms" => Some(n),
        _ => None,
    }
}

/// What a style says of its animations and of its transitions: lists that
/// start again when they are too short.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Motion {
    pub names: Vec<String>,
    lasts: Vec<f32>,
    delays: Vec<f32>,
    eases: Vec<Ease>,
    counts: Vec<f32>,
    /// Runs backwards 1, every other time 2.
    ways: Vec<u8>,
    /// Holds its start before 1, its end after 2.
    fills: Vec<u8>,
    paused: Vec<bool>,
    props: Vec<String>,
    p_lasts: Vec<f32>,
    p_delays: Vec<f32>,
    p_eases: Vec<Ease>,
}

fn nth<T: Clone>(v: &[T], i: usize, otherwise: T) -> T {
    if v.is_empty() { otherwise } else { v[i % v.len()].clone() }
}

fn way(s: &str) -> Option<u8> {
    Some(match s {
        "normal" => 0,
        "reverse" => 1,
        "alternate" => 2,
        "alternate-reverse" => 3,
        _ => return None,
    })
}

fn fill(s: &str) -> Option<u8> {
    Some(match s {
        "none" => 0,
        "backwards" => 1,
        "forwards" => 2,
        "both" => 3,
        _ => return None,
    })
}

fn count(s: &str) -> Option<f32> {
    if s == "infinite" { Some(f32::INFINITY) } else { value::num(s) }
}

impl Motion {
    /// What `getComputedStyle()` gives for a property of these.
    pub fn says(&self, name: &str) -> Option<String> {
        fn all<T>(v: &[T], none: &str, f: impl Fn(&T) -> String) -> String {
            if v.is_empty() { String::from(none) } else { v.iter().map(f).collect::<Vec<_>>().join(", ") }
        }
        let time = |t: &f32| alloc::format!("{}s", t / 1000.0);
        let own = |s: &String| s.clone();
        Some(match name {
            "animation-name" => all(&self.names, "none", own),
            "animation-duration" => all(&self.lasts, "0s", time),
            "animation-delay" => all(&self.delays, "0s", time),
            "animation-timing-function" => all(&self.eases, "ease", Ease::says),
            "animation-iteration-count" => all(&self.counts, "1", |c| if *c == f32::INFINITY { String::from("infinite") } else { alloc::format!("{c}") }),
            "animation-direction" => all(&self.ways, "normal", |w| String::from(["normal", "reverse", "alternate", "alternate-reverse"][usize::from(*w & 3)])),
            "animation-fill-mode" => all(&self.fills, "none", |w| String::from(["none", "backwards", "forwards", "both"][usize::from(*w & 3)])),
            "animation-play-state" => all(&self.paused, "running", |p| String::from(if *p { "paused" } else { "running" })),
            "transition-property" => all(&self.props, "all", own),
            "transition-duration" => all(&self.p_lasts, "0s", time),
            "transition-delay" => all(&self.p_delays, "0s", time),
            "transition-timing-function" => all(&self.p_eases, "ease", Ease::says),
            _ => return None,
        })
    }

    pub fn set(&mut self, p: Prop, v: &str) {
        let all = split(v, b',');
        let each = || all.iter().map(|s| s.trim());
        match p {
            Prop::Animation => {
                (self.names, self.lasts, self.delays, self.eases) = Default::default();
                (self.counts, self.ways, self.fills, self.paused) = Default::default();
                for one in each() {
                    let (mut name, mut times, mut ease, mut many, mut w, mut f, mut still) = (None, Vec::new(), None, None, None, None, false);
                    for s in words(one) {
                        if let Some(t) = time(s) {
                            times.push(t);
                        } else if ease.is_none() && Ease::read(s).is_some() {
                            ease = Ease::read(s);
                        } else if many.is_none() && count(s).is_some() {
                            many = count(s);
                        } else if w.is_none() && way(s).is_some() {
                            w = way(s);
                        } else if f.is_none() && fill(s).is_some() {
                            f = fill(s);
                        } else if matches!(s, "running" | "paused") {
                            still = s == "paused";
                        } else if name.is_none() {
                            name = Some(value::unquote(s));
                        }
                    }
                    self.names.push(name.unwrap_or_else(|| String::from("none")));
                    self.lasts.push(times.first().copied().unwrap_or(0.0));
                    self.delays.push(times.get(1).copied().unwrap_or(0.0));
                    self.eases.push(ease.unwrap_or(EASE));
                    self.counts.push(many.unwrap_or(1.0));
                    self.ways.push(w.unwrap_or(0));
                    self.fills.push(f.unwrap_or(0));
                    self.paused.push(still);
                }
            }
            Prop::AnimationName => self.names = each().map(value::unquote).collect(),
            Prop::AnimationDuration => self.lasts = each().filter_map(time).collect(),
            Prop::AnimationDelay => self.delays = each().filter_map(time).collect(),
            Prop::AnimationEase => self.eases = each().filter_map(Ease::read).collect(),
            Prop::AnimationCount => self.counts = each().filter_map(count).collect(),
            Prop::AnimationWay => self.ways = each().filter_map(way).collect(),
            Prop::AnimationFill => self.fills = each().filter_map(fill).collect(),
            Prop::AnimationState => self.paused = each().map(|s| s == "paused").collect(),
            Prop::Transition => {
                (self.props, self.p_lasts, self.p_delays, self.p_eases) = Default::default();
                for one in each() {
                    let (mut name, mut times, mut ease) = (None, Vec::new(), None);
                    for s in words(one) {
                        if let Some(t) = time(s) {
                            times.push(t);
                        } else if ease.is_none() && Ease::read(s).is_some() {
                            ease = Ease::read(s);
                        } else if s != "allow-discrete" {
                            name = Some(s.to_ascii_lowercase());
                        }
                    }
                    self.props.push(name.unwrap_or_else(|| String::from("all")));
                    self.p_lasts.push(times.first().copied().unwrap_or(0.0));
                    self.p_delays.push(times.get(1).copied().unwrap_or(0.0));
                    self.p_eases.push(ease.unwrap_or(EASE));
                }
            }
            Prop::TransitionProperty => self.props = each().map(str::to_ascii_lowercase).collect(),
            Prop::TransitionDuration => self.p_lasts = each().filter_map(time).collect(),
            Prop::TransitionDelay => self.p_delays = each().filter_map(time).collect(),
            Prop::TransitionEase => self.p_eases = each().filter_map(Ease::read).collect(),
            _ => {}
        }
    }

    /// Whether any change takes time.
    pub fn fades(&self) -> bool {
        self.p_lasts.iter().enumerate().any(|(i, l)| l + nth(&self.p_delays, i, 0.0) > 0.0)
    }

    pub fn runs(&self) -> bool {
        self.names.iter().any(|n| n != "none")
    }

    /// How `p` changes: how long, after how much, how.
    fn fade(&self, p: Prop) -> Option<(f32, f32, Ease)> {
        let one = |i: usize| (nth(&self.p_lasts, i, 0.0), nth(&self.p_delays, i, 0.0), nth(&self.p_eases, i, EASE));
        if self.props.is_empty() {
            return Some(one(0));
        }
        // The last that names it.
        let i = self.props.iter().rposition(|n| n == "all" || Prop::named(n).is_some_and(|q| q == p || parts(q).contains(&p)))?;
        Some(one(i))
    }

    fn timing(&self, i: usize) -> Timing {
        Timing {
            last: f64::from(nth(&self.lasts, i, 0.0).max(0.0)),
            delay: f64::from(nth(&self.delays, i, 0.0)),
            ease: nth(&self.eases, i, EASE),
            count: f64::from(nth(&self.counts, i, 1.0).max(0.0)),
            way: nth(&self.ways, i, 0),
            fill: nth(&self.fills, i, 0),
            whole: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub last: f64,
    pub delay: f64,
    /// Between one keyframe and the next, when they don't say.
    pub ease: Ease,
    pub count: f64,
    pub way: u8,
    pub fill: u8,
    /// How time goes in each turn, whatever the keyframes say (scripts).
    pub whole: Option<Ease>,
}

/// Where an animation is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Before,
    /// Which time it is, and how far.
    In(f64, f32),
    After(f32),
}

impl Timing {
    fn phase(&self, since: f64) -> Phase {
        let t = since - self.delay;
        if t < 0.0 {
            return Phase::Before;
        }
        let whole = if self.last <= 0.0 || self.count <= 0.0 { 0.0 } else { self.last * self.count };
        let turned = |n: f64, p: f32| {
            let back = match self.way {
                0 => false,
                1 => true,
                w => (n % 2.0 != 0.0) == (w == 2),
            };
            let p = if back { 1.0 - p } else { p };
            self.whole.as_ref().map_or(p, |e| e.at(p))
        };
        if t >= whole {
            // Whole times end at the end of the last, not at the start of
            // another.
            if self.count == f64::INFINITY {
                return Phase::After(turned(0.0, 1.0));
            }
            let n = justmath::floor(self.count);
            let part = (self.count - n) as f32;
            return Phase::After(if part == 0.0 && self.count > 0.0 { turned(n - 1.0, 1.0) } else { turned(n, part) });
        }
        let n = justmath::floor(t / self.last);
        Phase::In(n, turned(n, ((t - n * self.last) / self.last) as f32))
    }
}

/// A keyframe: where it is, how it goes on from there, what it says.
pub struct Stop {
    pub at: f32,
    pub ease: Option<Ease>,
    pub decls: Vec<Decl>,
}

pub type Frames = Rc<Vec<Stop>>;

/// Puts together what is said of the same places, in order.
pub fn sorted(mut all: Vec<Stop>) -> Vec<Stop> {
    all.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut out: Vec<Stop> = Vec::new();
    for s in all {
        match out.last_mut().filter(|l| l.at == s.at) {
            Some(l) => {
                l.decls.extend(s.decls);
                l.ease = s.ease.or(l.ease.take());
            }
            None => out.push(s),
        }
    }
    out
}

// ------------------------------------------------------ one into another

trait Blend: Clone + PartialEq {
    /// Between two values; the nearer of them when there is no between.
    fn blend(&self, to: &Self, t: f32) -> Self {
        if t < 0.5 { self.clone() } else { to.clone() }
    }
}

impl Blend for f32 {
    fn blend(&self, to: &f32, t: f32) -> f32 {
        if self == to { *self } else { self + (to - self) * t }
    }
}

impl Blend for bool {}
impl Blend for crate::style::Img {}

/// A color, by how much of it there is.
fn tint(a: u32, b: u32, t: f32) -> u32 {
    if a == b {
        return a;
    }
    let part = |c: u32, s: u32| (c >> s & 0xFF) as f32;
    let (x, y) = (part(a, 24), part(b, 24));
    let alpha = (x + (y - x) * t).clamp(0.0, 255.0);
    if alpha < 0.5 {
        return 0;
    }
    let one = |s: u32| {
        let (p, q) = (part(a, s) * x, part(b, s) * y);
        (((p + (q - p) * t) / alpha).clamp(0.0, 255.0) + 0.5) as u32
    };
    ((alpha + 0.5) as u32) << 24 | one(16) << 16 | one(8) << 8 | one(0)
}

impl Blend for u32 {
    fn blend(&self, to: &u32, t: f32) -> u32 {
        tint(*self, *to, t)
    }
}

impl Blend for Len {
    fn blend(&self, to: &Len, t: f32) -> Len {
        let calc = |l: &Len| match l {
            Len::Lin(a, b) => Some(Calc::Lin(*a, *b)),
            Len::Calc(c) => Some((**c).clone()),
            _ => None,
        };
        match (self, to) {
            (a, b) if a == b => a.clone(),
            (Len::Lin(a, p), Len::Lin(b, q)) => Len::Lin(a.blend(b, t), p.blend(q, t)),
            _ => match (calc(self), calc(to)) {
                (Some(a), Some(b)) => Len::Calc(Rc::new(Calc::Sum(Box::new(Calc::Mul(Box::new(a), 1.0 - t)), Box::new(Calc::Mul(Box::new(b), t)), 1.0))),
                _ => if t < 0.5 { self.clone() } else { to.clone() },
            },
        }
    }
}

impl<A: Blend, B: Blend> Blend for (A, B) {
    fn blend(&self, to: &Self, t: f32) -> Self {
        (self.0.blend(&to.0, t), self.1.blend(&to.1, t))
    }
}

impl<T: Blend, const N: usize> Blend for [T; N] {
    fn blend(&self, to: &Self, t: f32) -> Self {
        core::array::from_fn(|i| self[i].blend(&to[i], t))
    }
}

impl<T: Blend> Blend for Option<T> {
    fn blend(&self, to: &Self, t: f32) -> Self {
        match (self, to) {
            (Some(a), Some(b)) => Some(a.blend(b, t)),
            _ => if t < 0.5 { self.clone() } else { to.clone() },
        }
    }
}

impl Blend for i32 {
    fn blend(&self, to: &i32, t: f32) -> i32 {
        value::round((*self as f32).blend(&(*to as f32), t))
    }
}

impl Blend for Line {
    fn blend(&self, to: &Line, t: f32) -> Line {
        match (self, to) {
            (Line::Px(a), Line::Px(b)) => Line::Px(a.blend(b, t)),
            (Line::By(a), Line::By(b)) => Line::By(a.blend(b, t)),
            _ => if t < 0.5 { *self } else { *to },
        }
    }
}

impl Blend for Fit {
    fn blend(&self, to: &Fit, t: f32) -> Fit {
        match (self, to) {
            (Fit::Size(a, b), Fit::Size(c, d)) => Fit::Size(a.blend(c, t), b.blend(d, t)),
            _ => if t < 0.5 { self.clone() } else { to.clone() },
        }
    }
}

impl Blend for Shadow {
    fn blend(&self, to: &Shadow, t: f32) -> Shadow {
        Shadow { x: self.x.blend(&to.x, t), y: self.y.blend(&to.y, t), blur: self.blur.blend(&to.blur, t).max(0.0), spread: self.spread.blend(&to.spread, t), color: tint(self.color, to.color, t), inset: self.inset }
    }
}

/// What does nothing, of the kind of another.
trait Still: Blend {
    fn still(&self) -> Self;
    fn alike(&self, _: &Self) -> bool {
        true
    }
}

impl Still for Shadow {
    fn still(&self) -> Shadow {
        Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: self.color & 0xFF_FFFF, inset: self.inset }
    }
    fn alike(&self, o: &Shadow) -> bool {
        self.inset == o.inset
    }
}

impl Blend for Fx {
    fn blend(&self, to: &Fx, t: f32) -> Fx {
        use Fx::*;
        match (self, to) {
            (Blur(a), Blur(b)) => Blur(a.blend(b, t).max(0.0)),
            (Bright(a), Bright(b)) => Bright(a.blend(b, t)),
            (Contrast(a), Contrast(b)) => Contrast(a.blend(b, t)),
            (Saturate(a), Saturate(b)) => Saturate(a.blend(b, t)),
            (Sepia(a), Sepia(b)) => Sepia(a.blend(b, t)),
            (Invert(a), Invert(b)) => Invert(a.blend(b, t)),
            (Hue(a), Hue(b)) => Hue(a.blend(b, t)),
            (Opacity(a), Opacity(b)) => Opacity(a.blend(b, t)),
            (Shadow(a), Shadow(b)) => Shadow(a.blend(b, t)),
            _ => if t < 0.5 { *self } else { *to },
        }
    }
}

impl Still for Fx {
    fn still(&self) -> Fx {
        use Fx::*;
        match self {
            Blur(_) => Blur(0.0),
            Bright(_) => Bright(1.0),
            Contrast(_) => Contrast(1.0),
            Saturate(_) => Saturate(1.0),
            Sepia(_) => Sepia(0.0),
            Invert(_) => Invert(0.0),
            Hue(_) => Hue(0.0),
            Opacity(_) => Opacity(1.0),
            Shadow(s) => Shadow(s.still()),
        }
    }
    fn alike(&self, o: &Fx) -> bool {
        core::mem::discriminant(self) == core::mem::discriminant(o)
    }
}

impl Blend for Move {
    fn blend(&self, to: &Move, t: f32) -> Move {
        match (self, to) {
            (Move::By(a, b), Move::By(c, d)) => Move::By(a.blend(c, t), b.blend(d, t)),
            (Move::Turn(a), Move::Turn(b)) => Move::Turn(a.blend(b, t)),
            (Move::Matrix(a), Move::Matrix(b)) => Move::Matrix(a.blend(b, t)),
            _ => if t < 0.5 { self.clone() } else { to.clone() },
        }
    }
}

impl Still for Move {
    fn still(&self) -> Move {
        match self {
            Move::By(..) => Move::By(value::ZERO, value::ZERO),
            Move::Turn(_) => Move::Turn(0.0),
            Move::Matrix(_) => Move::Matrix([1.0, 0.0, 0.0, 1.0]),
        }
    }
    fn alike(&self, o: &Move) -> bool {
        core::mem::discriminant(self) == core::mem::discriminant(o)
    }
}

/// One by one, those that miss doing nothing; `None` when they can't.
fn paired<T: Still>(a: &[T], b: &[T], t: f32) -> Option<Vec<T>> {
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) if x.alike(y) => x.blend(y, t),
            (Some(x), None) => x.blend(&x.still(), t),
            (None, Some(y)) => y.still().blend(y, t),
            _ => return None,
        });
    }
    Some(out)
}

macro_rules! lists {
    ($($t:ty)*) => {$(impl Blend for Vec<$t> {
        fn blend(&self, to: &Self, t: f32) -> Self {
            if self == to { return self.clone(); }
            paired(self, to, t).unwrap_or_else(|| if t < 0.5 { self.clone() } else { to.clone() })
        }
    })*};
}

lists! { Shadow Fx }

impl Blend for Vec<Move> {
    fn blend(&self, to: &Self, t: f32) -> Self {
        if self == to {
            return self.clone();
        }
        paired(self, to, t).unwrap_or_else(|| {
            // Different ways to move: what they come to.
            let sum = |m: &Vec<Move>| Style { moves: m.clone(), ..Style::default() }.transform(0.0, 0.0);
            let ((a, ax, ay), (b, bx, by)) = (sum(self), sum(to));
            Vec::from([Move::By(Len::Lin(ax.blend(&bx, t), 0.0), Len::Lin(ay.blend(&by, t), 0.0)), Move::Matrix(a.blend(&b, t))])
        })
    }
}

macro_rules! each {
    ($($t:ty)*) => {$(impl Blend for Vec<$t> {
        fn blend(&self, to: &Self, t: f32) -> Self {
            if self.len() != to.len() { return if t < 0.5 { self.clone() } else { to.clone() }; }
            self.iter().zip(to).map(|(a, b)| a.blend(b, t)).collect()
        }
    })*};
}

each! { (Len, Len) Fit crate::style::Img }

macro_rules! blends {
    ($($P:ident $($f:ident $([$i:literal])?)+;)*) => {
        impl Style {
            /// Takes `p` from between two styles.
            fn mix(&mut self, p: Prop, a: &Style, b: &Style, t: f32) {
                match p {
                    // It is there all along.
                    Prop::Visibility => self.visible = if t <= 0.0 { a.visible } else if t >= 1.0 { b.visible } else { a.visible || b.visible },
                    $(Prop::$P => { $(self.$f$([$i])? = a.$f$([$i])?.blend(&b.$f$([$i])?, t);)+ })*
                    _ => {}
                }
            }

            fn differs(&self, p: Prop, o: &Style) -> bool {
                match p {
                    Prop::Visibility => self.visible != o.visible,
                    $(Prop::$P => $(self.$f$([$i])? != o.$f$([$i])?)||+,)*
                    _ => false,
                }
            }
        }

        const ALL: &[Prop] = &[Prop::Visibility, $(Prop::$P),*];
    };
}

blends! {
    Opacity opacity; Transform moves; Translate translate; Scale scale; Rotate rotate; TransformOrigin origin;
    Color color; BackgroundColor bg; BackgroundImage bg_images; BackgroundPosition bg_pos; BackgroundSize bg_size;
    BoxShadow shadows; TextShadow text_shadow; Filter filter; BackdropFilter behind;
    Width w; Height h; MinWidth min_w; MinHeight min_h; MaxWidth max_w; MaxHeight max_h;
    MarginTop margin[0]; MarginRight margin[1]; MarginBottom margin[2]; MarginLeft margin[3];
    PaddingTop padding[0]; PaddingRight padding[1]; PaddingBottom padding[2]; PaddingLeft padding[3];
    Top inset[0]; Right inset[1]; Bottom inset[2]; Left inset[3];
    BorderTopWidth border[0]; BorderRightWidth border[1]; BorderBottomWidth border[2]; BorderLeftWidth border[3];
    BorderTopColor border_color[0]; BorderRightColor border_color[1]; BorderBottomColor border_color[2]; BorderLeftColor border_color[3];
    BorderStyle border_on;
    RadiusTopLeft radius[0]; RadiusTopRight radius[1]; RadiusBottomRight radius[2]; RadiusBottomLeft radius[3];
    OutlineWidth outline; OutlineStyle outline_on; OutlineColor outline_color; OutlineOffset outline_offset; TextDecorationColor line_color;
    FontSize size; LetterSpacing letter; WordSpacing word; LineHeight line; TextIndent indent;
    FlexGrow grow; FlexShrink shrink; FlexBasis basis; RowGap row_gap; ColumnGap col_gap;
    Fill fill; Stroke stroke; ZIndex z; ObjectPosition object_pos; MaskPosition mask_pos; MaskSize mask_size;
}

/// What a property that stands for others stands for; none for itself.
fn parts(p: Prop) -> &'static [Prop] {
    use Prop::*;
    match p {
        Background => &[BackgroundColor, BackgroundImage, BackgroundPosition, BackgroundSize],
        BackgroundPositionX | BackgroundPositionY => &[BackgroundPosition],
        Mask => &[MaskPosition, MaskSize],
        Margin => &[MarginTop, MarginRight, MarginBottom, MarginLeft],
        MarginInline => &[MarginLeft, MarginRight],
        MarginBlock => &[MarginTop, MarginBottom],
        Padding => &[PaddingTop, PaddingRight, PaddingBottom, PaddingLeft],
        PaddingInline => &[PaddingLeft, PaddingRight],
        PaddingBlock => &[PaddingTop, PaddingBottom],
        Inset => &[Top, Right, Bottom, Left],
        InsetInline => &[Left, Right],
        InsetBlock => &[Top, Bottom],
        Border => &[BorderStyle, BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth, BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor],
        BorderWidth => &[BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth],
        BorderColor => &[BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor],
        BorderTop => &[BorderStyle, BorderTopWidth, BorderTopColor],
        BorderRight => &[BorderStyle, BorderRightWidth, BorderRightColor],
        BorderBottom => &[BorderStyle, BorderBottomWidth, BorderBottomColor],
        BorderLeft => &[BorderStyle, BorderLeftWidth, BorderLeftColor],
        BorderTopStyle | BorderRightStyle | BorderBottomStyle | BorderLeftStyle => &[BorderStyle],
        BorderRadius => &[RadiusTopLeft, RadiusTopRight, RadiusBottomRight, RadiusBottomLeft],
        Outline => &[OutlineStyle, OutlineWidth, OutlineColor],
        TextDecoration => &[TextDecorationColor],
        TextFillColor => &[Color],
        Flex => &[FlexGrow, FlexShrink, FlexBasis],
        Gap => &[RowGap, ColumnGap],
        Font => &[FontSize, LineHeight],
        _ => &[],
    }
}

/// Whether going from one to the other has a between.
fn gradual(p: Prop, a: &Style, b: &Style) -> bool {
    let mut s = a.clone();
    s.mix(p, a, b, 0.25);
    if !s.differs(p, a) {
        return false;
    }
    s.mix(p, a, b, 0.75);
    p == Prop::Visibility || s.differs(p, b)
}

/// With no color that follows the text's.
fn solid(s: &Style) -> Style {
    let mut s = s.clone();
    let ink = s.color;
    let own = |c: &mut u32| {
        if value::is_current(*c) {
            *c = value::settle(*c, ink);
        }
    };
    own(&mut s.bg);
    s.border_color.iter_mut().for_each(own);
    own(&mut s.outline_color);
    own(&mut s.line_color);
    s.shadows.iter_mut().for_each(|x| own(&mut x.color));
    s
}

// ---------------------------------------------------------- those that run

struct Anim {
    /// Its keyframes, or `#` and the number a script gave it.
    name: String,
    frames: Frames,
    timing: Timing,
    start: f64,
    /// How far it was when it was stopped.
    held: Option<f64>,
    /// Which time around was told of; before the first, less than none.
    told: f64,
    over: bool,
    /// The style at each keyframe, and for each property where they are.
    looks: Vec<Style>,
    tracks: Vec<(Prop, Vec<usize>)>,
}

struct Fade {
    prop: Prop,
    from: Rc<Style>,
    start: f64,
    last: f64,
    delay: f64,
    ease: Ease,
    began: bool,
}

/// What moves of an element, or of what is before or after it.
struct Known {
    /// Its style when nothing moves.
    base: Rc<Style>,
    shown: Rc<Style>,
    anims: Vec<Anim>,
    fades: Vec<Fade>,
}

/// Something that happened to an animation.
pub struct Told {
    pub key: u32,
    pub part: u8,
    /// `animationstart`, `transitionend`, …
    pub what: &'static str,
    pub name: String,
    /// How long it has run, in seconds.
    pub after: f64,
}

/// How to get the style at a keyframe from the element's own.
pub type Said<'a> = &'a dyn Fn(&Style, &[Decl]) -> Style;

#[derive(Default)]
pub struct Motions {
    /// Milliseconds; without a clock everything is where it ends.
    pub now: Option<f64>,
    /// The page has been seen: from now on changes take time.
    pub shown: bool,
    known: BTreeMap<(u32, u8), Known>,
    pub told: Vec<Told>,
}

impl Anim {
    fn since(&self, now: f64) -> f64 {
        self.held.unwrap_or(now - self.start)
    }

    fn learn(&mut self, base: &Style, said: Said<'_>) {
        let base = solid(base);
        self.looks = self.frames.iter().map(|s| solid(&said(&base, &s.decls))).collect();
        self.looks.push(base);
        self.tracks.clear();
        for (i, s) in self.frames.iter().enumerate() {
            for d in &s.decls {
                let own = [d.prop];
                let all = parts(d.prop);
                for p in if all.is_empty() { &own[..] } else { all } {
                    match self.tracks.iter_mut().find(|t| t.0 == *p) {
                        Some(t) if t.1.last() == Some(&i) => {}
                        Some(t) => t.1.push(i),
                        None => self.tracks.push((*p, Vec::from([i]))),
                    }
                }
            }
        }
    }

    fn put(&self, s: &mut Style, at: f32) {
        let base = self.frames.len();
        for (p, stops) in &self.tracks {
            // Where nothing is said it is as it would be by itself.
            let place = |i: usize| self.frames[i].at;
            let next = stops.iter().position(|i| place(*i) > at);
            let (a, from) = match next.unwrap_or(stops.len()).checked_sub(1) {
                Some(k) => (stops[k], place(stops[k])),
                None => (base, 0.0),
            };
            let (b, to) = next.map_or((if from >= 1.0 { a } else { base }, 1.0), |k| (stops[k], place(stops[k])));
            let ease = self.frames.get(a).and_then(|s| s.ease.as_ref()).unwrap_or(&self.timing.ease);
            let t = if to > from { ease.at((at - from) / (to - from)) } else { 1.0 };
            let (a, b) = (&self.looks[a], &self.looks[b]);
            if ALL.contains(p) {
                s.mix(*p, a, b, t);
            } else {
                s.copy(*p, if t < 0.5 { a } else { b });
            }
        }
    }
}

impl Known {
    /// The style as it is at `now`.
    fn at(&self, now: Option<f64>) -> Style {
        let mut s = (*self.base).clone();
        for f in &self.fades {
            let Some(now) = now else { break };
            let t = ((now - f.start - f.delay) / f.last.max(0.001)).clamp(0.0, 1.0) as f32;
            s.mix(f.prop, &f.from, &solid(&self.base), f.ease.at(t));
        }
        for a in &self.anims {
            let phase = now.map_or_else(
                || if a.timing.count == f64::INFINITY { Phase::Before } else { a.timing.phase(f64::MAX) },
                |n| a.timing.phase(a.since(n)),
            );
            match phase {
                Phase::Before if now.is_some() && a.timing.fill & 1 != 0 => a.put(&mut s, if a.timing.way & 1 != 0 { 1.0 } else { 0.0 }),
                Phase::Before => {}
                Phase::In(_, t) => a.put(&mut s, t),
                Phase::After(t) if a.timing.fill & 2 != 0 => a.put(&mut s, t),
                Phase::After(_) => {}
            }
        }
        s.moving = self.busy();
        s.lift();
        s
    }

    fn busy(&self) -> bool {
        !self.fades.is_empty() || self.anims.iter().any(|a| !a.over && a.held.is_none())
    }
}

impl Motions {
    /// The style of an element styled as `own`: what it is on its way to.
    pub fn settle(&mut self, key: u32, part: u8, own: Style, frames: &BTreeMap<String, Frames>, said: Said<'_>) -> Rc<Style> {
        let id = (key, part);
        let motion = own.motion.clone();
        let own = Rc::new(own);
        let wants = key != 0 && motion.as_ref().is_some_and(|m| m.fades() || m.runs());
        if !wants && !self.known.contains_key(&id) {
            return own;
        }
        let now = self.now.unwrap_or(0.0);
        let shown = self.shown && self.now.is_some();
        let old = self.known.remove(&id);
        let mut told = Vec::new();
        let mut k = Known { base: own.clone(), shown: own.clone(), anims: Vec::new(), fades: Vec::new() };
        let mut had = Vec::new();
        if let Some(o) = old {
            k.fades = o.fades;
            had = o.anims;
            if shown {
                let mut from: Option<Rc<Style>> = None;
                for &p in ALL.iter().filter(|p| own.differs(**p, &o.base)) {
                    let was = k.fades.iter().position(|f| f.prop == p).map(|i| k.fades.remove(i));
                    let Some((last, delay, ease)) = motion.as_ref().and_then(|m| m.fade(p)).filter(|f| f.0.max(0.0) + f.1 > 0.0) else { continue };
                    let from = from.get_or_insert_with(|| Rc::new(solid(&o.shown))).clone();
                    if !from.differs(p, &solid(&own)) || !gradual(p, &from, &own) {
                        continue;
                    }
                    let mut last = f64::from(last.max(0.0));
                    if let Some(w) = was.filter(|w| w.delay >= 0.0 && !w.from.differs(p, &solid(&own))) {
                        // Back where it came from: as long as it took so far.
                        last *= ((now - w.start - w.delay) / w.last.max(1.0)).clamp(0.0, 1.0);
                    }
                    told.push((p, 0.0));
                    k.fades.push(Fade { prop: p, from, start: now, last, delay: f64::from(delay), ease, began: false });
                }
            } else {
                k.fades.clear();
            }
        }
        if let Some(m) = &motion {
            for (i, name) in m.names.iter().enumerate() {
                let Some(f) = frames.get(name) else { continue };
                let timing = m.timing(i);
                let still = nth(&m.paused, i, false);
                let mut a = match had.iter().position(|a| a.name == *name) {
                    Some(j) => had.remove(j),
                    None => Anim { name: name.clone(), frames: f.clone(), timing: timing.clone(), start: now, held: None, told: -1.0, over: false, looks: Vec::new(), tracks: Vec::new() },
                };
                if a.timing != timing {
                    a.over = false;
                }
                (a.timing, a.frames) = (timing, f.clone());
                if !shown {
                    a.start = now;
                }
                match (still, a.held) {
                    (true, None) => a.held = Some(now - a.start),
                    (false, Some(h)) => (a.start, a.held) = (now - h, None),
                    _ => {}
                }
                a.learn(&own, said);
                k.anims.push(a);
            }
        }
        for mut a in had.into_iter().filter(|a| a.name.starts_with('#')) {
            a.learn(&own, said);
            k.anims.push(a);
        }
        for (p, after) in told {
            self.told.push(Told { key, part, what: "transitionrun", name: String::from(p.name()), after });
        }
        k.shown = Rc::new(k.at(self.now));
        let out = k.shown.clone();
        self.known.insert(id, k);
        out
    }

    /// What is not shown does not move, and begins again when it is.
    pub fn forget(&mut self, key: u32) {
        for part in 0..3 {
            if let Some(k) = self.known.get_mut(&(key, part)) {
                k.anims.retain(|a| a.name.starts_with('#'));
                k.fades.clear();
                if k.anims.is_empty() {
                    self.known.remove(&(key, part));
                }
            }
        }
    }

    pub fn none(&self) -> bool {
        self.known.is_empty()
    }

    /// Keeps what is still in the page.
    pub fn keep(&mut self, there: impl Fn(u32) -> bool) {
        self.known.retain(|k, _| there(k.0));
    }

    /// The page is seen for the first time: now they start.
    pub fn begin(&mut self) {
        if self.shown {
            return;
        }
        self.shown = true;
        let now = self.now.unwrap_or(0.0);
        self.known.values_mut().flat_map(|k| &mut k.anims).for_each(|a| a.start = now);
    }

    /// Since when something is to be drawn again, or from when.
    pub fn next(&self) -> f64 {
        if self.now.is_none() || !self.shown {
            return f64::INFINITY;
        }
        let mut at = f64::INFINITY;
        for k in self.known.values() {
            let anims = k.anims.iter().filter(|a| !a.over && a.held.is_none()).map(|a| a.start + a.timing.delay);
            for t in anims.chain(k.fades.iter().map(|f| f.start + f.delay)) {
                at = at.min(t);
            }
        }
        at
    }

    /// What looks different now: the element, its part, and how it looks.
    pub fn step(&mut self) -> Vec<((u32, u8), Rc<Style>)> {
        let mut out = Vec::new();
        let Some(now) = self.now.filter(|_| self.shown) else { return out };
        for (id, k) in &mut self.known {
            if !k.busy() {
                continue;
            }
            let told = &mut self.told;
            let mut tell = |what, name: &str, after: f64| told.push(Told { key: id.0, part: id.1, what, name: String::from(name), after: after / 1000.0 });
            for a in k.anims.iter_mut().filter(|a| !a.over && a.held.is_none()) {
                let own = !a.name.starts_with('#');
                let (n, end) = match a.timing.phase(a.since(now)) {
                    Phase::Before => continue,
                    Phase::In(n, _) => (n, false),
                    Phase::After(_) => (a.told.max(0.0), true),
                };
                if own && a.told < 0.0 {
                    tell("animationstart", &a.name, 0.0);
                } else if own && n > a.told {
                    tell("animationiteration", &a.name, n * a.timing.last);
                }
                a.told = n;
                if end {
                    a.over = true;
                    if own {
                        tell("animationend", &a.name, a.timing.last * a.timing.count);
                    }
                }
            }
            for f in &mut k.fades {
                if !f.began && now >= f.start + f.delay {
                    f.began = true;
                    tell("transitionstart", f.prop.name(), 0.0);
                }
            }
            let mut ended = Vec::new();
            k.fades.retain(|f| {
                let on = now < f.start + f.delay + f.last;
                if !on {
                    ended.push((f.prop, f.last));
                }
                on
            });
            for (p, last) in ended {
                tell("transitionend", p.name(), last);
            }
            let s = k.at(self.now);
            if s != *k.shown {
                k.shown = Rc::new(s);
                out.push((*id, k.shown.clone()));
            }
        }
        out
    }

    /// An animation a script asked for, `at` milliseconds from its start.
    pub fn play(&mut self, key: u32, n: i64, own: &Rc<Style>, frames: Frames, timing: Timing, at: f64, held: bool, said: Said<'_>) -> Rc<Style> {
        let now = self.now.unwrap_or(0.0);
        let k = self.known.entry((key, 0)).or_insert_with(|| Known { base: own.clone(), shown: own.clone(), anims: Vec::new(), fades: Vec::new() });
        let name = alloc::format!("#{n}");
        k.anims.retain(|a| a.name != name);
        let mut a = Anim { name, frames, timing, start: now - at, held: held.then_some(at), told: 0.0, over: false, looks: Vec::new(), tracks: Vec::new() };
        a.learn(&k.base, said);
        k.anims.push(a);
        k.shown = Rc::new(k.at(self.now));
        k.shown.clone()
    }

    /// Without the animation `n` of a script.
    pub fn stop(&mut self, key: u32, n: i64) -> Option<Rc<Style>> {
        let k = self.known.get_mut(&(key, 0))?;
        let name = alloc::format!("#{n}");
        k.anims.retain(|a| a.name != name);
        k.shown = Rc::new(k.at(self.now));
        Some(k.shown.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases() {
        assert_eq!(Ease::read("linear").unwrap().at(0.25), 0.25);
        let e = Ease::read("ease-in-out").unwrap();
        assert!((e.at(0.5) - 0.5).abs() < 0.001 && e.at(0.2) < 0.1);
        // Chromium gives the same for these.
        assert!((Ease::read("ease").unwrap().at(0.5) - 0.8024).abs() < 0.001);
        assert!((Ease::read("cubic-bezier(0.4, 0, 0.2, 1)").unwrap().at(0.5) - 0.7756).abs() < 0.002);
        let s = Ease::read("steps(4)").unwrap();
        assert_eq!([0.0, 0.24, 0.26, 1.0].map(|t| s.at(t)), [0.0, 0.0, 0.25, 1.0]);
        assert_eq!(Ease::read("step-start").unwrap().at(0.0), 1.0);
        assert!(Ease::read("wrong(1)").is_none());
    }

    #[test]
    fn times() {
        assert_eq!((time("1.5s"), time("200ms"), time("3px")), (Some(1500.0), Some(200.0), None));
    }

    #[test]
    fn turns() {
        let mut m = Motion::default();
        m.set(Prop::Animation, "a 1s linear 2 alternate");
        let t = m.timing(0);
        let at = |x: f64| match t.phase(x) {
            Phase::Before => -1.0,
            Phase::In(_, p) => p,
            Phase::After(p) => 10.0 + p,
        };
        assert_eq!([-1.0, 250.0, 1250.0, 2000.0].map(at), [-1.0, 0.25, 0.75, 10.0]);
    }

    #[test]
    fn half_way() {
        let (a, mut b) = (Style::default(), Style::default());
        b.opacity = 0.0;
        b.moves = Vec::from([Move::Turn(90.0)]);
        let mut s = a.clone();
        s.mix(Prop::Opacity, &a, &b, 0.5);
        s.mix(Prop::Transform, &a, &b, 0.5);
        assert_eq!(s.opacity, 0.5);
        assert_eq!(s.moves, [Move::Turn(45.0)]);
    }
}
