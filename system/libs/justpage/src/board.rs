//! What scripts draw on a `canvas`: a picture of its own, changed by the
//! commands the page sends, a line each.
//!
//! A command is a letter and what it needs, numbers divided by spaces. Paths
//! are those of SVG, already in pixels; `{a b c d e f|M…}` is a part that is
//! still to go through a matrix.

use crate::player::{Film, State};
use crate::shelf::Shelf;
use crate::style::{Ctx, Prop, Style};
use crate::text::Meter;
use crate::value;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use justfont::{Mask, Op};
use justgfx::{over, Canvas, Rect};
use justimage::svg::{dashes, scan, stroke, Cap, Join, Matrix, Path, Point, IDENTITY};
use justmath::{atan2, floor, hypot, round, sqrt};

/// The most pixels a board may have.
pub const MOST: i64 = 1 << 25;
/// How far a line may stray from its curve, in pixels.
const NEAR: f64 = 0.12;

/// A picture that scripts draw on.
pub struct Board {
    pic: RefCell<Rc<Canvas>>,
    /// The same, smaller: as it was last shown.
    small: RefCell<Option<Rc<Canvas>>>,
    /// Nothing shows through it.
    solid: bool,
    /// Of its own size, whatever that is; true where pixels are to be seen.
    pub sharp: Cell<bool>,
}

impl Board {
    fn new(w: i32, h: i32, solid: bool) -> Board {
        let mut c = Canvas::new_layer(w, h);
        if solid {
            c.px.fill(0xFF00_0000);
        }
        Board { pic: RefCell::new(Rc::new(c)), small: RefCell::default(), solid, sharp: Cell::new(false) }
    }

    pub fn picture(&self) -> Rc<Canvas> {
        self.pic.borrow().clone()
    }

    /// Lets `f` change the pixels.
    pub fn change<T>(&self, f: impl FnOnce(&mut Canvas) -> T) -> T {
        self.small.replace(None);
        let mut pic = self.pic.borrow_mut();
        if Rc::get_mut(&mut pic).is_none() {
            // Somebody is still showing the old one.
            let mut c = Canvas::new_layer(pic.w, pic.h);
            c.px.copy_from_slice(&pic.px);
            *pic = Rc::new(c);
        }
        match Rc::get_mut(&mut pic) {
            Some(c) => f(c),
            None => unreachable!("just made"),
        }
    }
}

impl Film for Board {
    fn state(&self) -> State {
        State { bare: true, ..State::default() }
    }

    fn size(&self) -> Option<(f32, f32)> {
        let p = self.pic.borrow();
        Some((p.w as f32, p.h as f32))
    }

    fn show(&self, w: i32, h: i32, scale: i32) -> Option<Rc<Canvas>> {
        let pic = self.picture();
        let (pw, ph) = (w * scale, h * scale);
        if pw >= pic.w && ph >= pic.h && (self.sharp.get() || pw == pic.w && ph == pic.h || pic.w * 8 < pw) {
            return Some(pic);
        }
        let mut small = self.small.borrow_mut();
        if let Some(s) = small.as_ref().filter(|s| s.w == pw && s.h == ph) {
            return Some(s.clone());
        }
        if pw <= 0 || ph <= 0 || i64::from(pw) * i64::from(ph) > 8 << 20 {
            return Some(pic);
        }
        let made = Rc::new(pic.scaled(pw, ph));
        *small = Some(made.clone());
        Some(made)
    }
}

// ------------------------------------------------------------------ paint

const SHADES: usize = 512;

enum Slope {
    Linear([f64; 4]),
    /// Two circles.
    Radial([f64; 6]),
    /// Around a point, from an angle.
    Conic([f64; 3]),
}

#[derive(Clone)]
struct Pic {
    img: Rc<Canvas>,
    /// What is used of it, in its pixels.
    area: [i32; 4],
    /// Beyond it: the same again, or its last pixels, or nothing.
    again: (bool, bool),
    hold: bool,
    smooth: bool,
}

#[derive(Clone)]
enum Ink {
    Solid(u32),
    Slope(Rc<(Slope, Vec<u32>)>),
    Pic(Pic),
}

/// An ink, and the way from pixels back to its own space.
#[derive(Clone)]
struct Paint {
    ink: Ink,
    back: Matrix,
}

/// Between two colours, by how much of each there is.
fn between(p: u32, q: u32, t: u32) -> u32 {
    let (a, b) = (p >> 24, q >> 24);
    if a == 255 && b == 255 {
        let rb = ((p & 0xFF_00FF) * (256 - t) + (q & 0xFF_00FF) * t) >> 8 & 0xFF_00FF;
        let g = ((p >> 8 & 0xFF) * (256 - t) + (q >> 8 & 0xFF) * t) & 0xFF00;
        return 0xFF00_0000 | rb | g;
    }
    let (x, y) = (a * (256 - t), b * t);
    let all = x + y;
    if all < 128 {
        return 0;
    }
    let mix = |i: u32| ((p >> i & 255) * x + (q >> i & 255) * y) / all;
    (all + 128) >> 8 << 24 | mix(16) << 16 | mix(8) << 8 | mix(0)
}

impl Pic {
    fn spot(&self, x: i32, y: i32) -> u32 {
        let [x0, y0, x1, y1] = self.area;
        let one = |v: i32, a: i32, b: i32, again: bool| {
            if v >= a && v < b {
                Some(v)
            } else if again {
                Some(a + (v - a).rem_euclid(b - a))
            } else if self.hold {
                Some(v.clamp(a, b - 1))
            } else {
                None
            }
        };
        match (one(x, x0, x1, self.again.0), one(y, y0, y1, self.again.1)) {
            (Some(x), Some(y)) => self.img.px[(y * self.img.pixel_width() + x) as usize],
            _ => 0,
        }
    }

    fn line(&self, (mut u, mut v): Point, (du, dv): Point, out: &mut [u32]) {
        let [x0, y0, x1, y1] = self.area;
        if !self.smooth {
            if du == 1.0 && dv == 0.0 {
                let (x, y) = (floor(u + 1e-6) as i32, floor(v + 1e-6) as i32);
                if x >= x0 && x + out.len() as i32 <= x1 && y >= y0 && y < y1 {
                    let from = (y * self.img.pixel_width() + x) as usize;
                    out.copy_from_slice(&self.img.px[from..from + out.len()]);
                    return;
                }
            }
            for o in out {
                *o = self.spot(floor(u) as i32, floor(v) as i32);
                u += du;
                v += dv;
            }
            return;
        }
        // In 1/256 of a pixel, from the middle of the first.
        let wide = self.img.pixel_width();
        for o in out {
            let (x, y) = (floor((u - 0.5) * 256.0) as i64, floor((v - 0.5) * 256.0) as i64);
            let (i, j, tx, ty) = ((x >> 8) as i32, (y >> 8) as i32, (x & 255) as u32, (y & 255) as u32);
            let [p, q, r, s] = if i >= x0 && i + 1 < x1 && j >= y0 && j + 1 < y1 {
                let at = (j * wide + i) as usize;
                [self.img.px[at], self.img.px[at + 1], self.img.px[at + wide as usize], self.img.px[at + wide as usize + 1]]
            } else {
                [self.spot(i, j), self.spot(i + 1, j), self.spot(i, j + 1), self.spot(i + 1, j + 1)]
            };
            *o = if p == q && q == r && r == s { p } else { between(between(p, q, tx), between(r, s, tx), ty) };
            u += du;
            v += dv;
        }
    }
}

impl Paint {
    fn solid(c: u32) -> Paint {
        Paint { ink: Ink::Solid(c), back: IDENTITY }
    }

    fn moved(&self, dx: f64, dy: f64) -> Paint {
        Paint { ink: self.ink.clone(), back: self.back.then(Matrix { e: -dx, f: -dy, ..IDENTITY }) }
    }

    /// The colours of a row of pixels, from (`x`, `y`) on.
    fn line(&self, x: usize, y: usize, out: &mut [u32]) {
        let from = self.back.apply((x as f64 + 0.5, y as f64 + 0.5));
        let step = (self.back.a, self.back.b);
        match &self.ink {
            Ink::Solid(c) => out.fill(*c),
            Ink::Pic(p) => p.line(from, step, out),
            Ink::Slope(s) => {
                let (slope, shades) = &**s;
                let shade = |t: f64| shades[(t.clamp(0.0, 1.0) * (SHADES - 1) as f64 + 0.5) as usize];
                let at = |i: usize| (from.0 + step.0 * i as f64, from.1 + step.1 * i as f64);
                match slope {
                    Slope::Linear([a, b, c, d]) => {
                        let (dx, dy) = (c - a, d - b);
                        let long = dx * dx + dy * dy;
                        if long < 1e-12 {
                            return out.fill(0);
                        }
                        let mut t = ((from.0 - a) * dx + (from.1 - b) * dy) / long;
                        let by = (step.0 * dx + step.1 * dy) / long;
                        for o in out {
                            *o = shade(t);
                            t += by;
                        }
                    }
                    Slope::Radial([x0, y0, r0, x1, y1, r1]) => {
                        let (dx, dy, dr) = (x1 - x0, y1 - y0, r1 - r0);
                        let a = dx * dx + dy * dy - dr * dr;
                        for (i, o) in out.iter_mut().enumerate() {
                            let p = at(i);
                            let (px, py) = (p.0 - x0, p.1 - y0);
                            let b = px * dx + py * dy + r0 * dr;
                            let c = px * px + py * py - r0 * r0;
                            // The larger circle through it that is one.
                            let good = |t: f64| (r0 + t * dr >= 0.0).then_some(t);
                            let t = if a.abs() < 1e-9 {
                                if b.abs() < 1e-12 { None } else { good(c / (2.0 * b)) }
                            } else {
                                let under = b * b - a * c;
                                if under < 0.0 {
                                    None
                                } else {
                                    let q = sqrt(under);
                                    let (t0, t1) = ((b + q) / a, (b - q) / a);
                                    good(t0.max(t1)).or_else(|| good(t0.min(t1)))
                                }
                            };
                            *o = t.map_or(0, shade);
                        }
                    }
                    Slope::Conic([angle, x, y]) => {
                        for (i, o) in out.iter_mut().enumerate() {
                            let p = at(i);
                            let t = (atan2(p.1 - y, p.0 - x) - angle) / (2.0 * core::f64::consts::PI);
                            *o = shade(t - floor(t));
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------- how it mixes

#[derive(Clone, Copy, PartialEq)]
enum Mix {
    Over,
    In,
    Out,
    Atop,
    DstOver,
    DstIn,
    DstOut,
    DstAtop,
    Lighter,
    Copy,
    Xor,
    /// One of the blends, by its place in [`BLENDS`].
    Blend(usize),
}

const BLENDS: [&str; 15] = [
    "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity",
];

impl Mix {
    fn named(s: &str) -> Mix {
        match s {
            "source-in" => Mix::In,
            "source-out" => Mix::Out,
            "source-atop" => Mix::Atop,
            "destination-over" => Mix::DstOver,
            "destination-in" => Mix::DstIn,
            "destination-out" => Mix::DstOut,
            "destination-atop" => Mix::DstAtop,
            "lighter" => Mix::Lighter,
            "copy" => Mix::Copy,
            "xor" => Mix::Xor,
            _ => BLENDS.iter().position(|b| *b == s).map_or(Mix::Over, Mix::Blend),
        }
    }

    /// It changes what the shape does not cover too.
    fn whole(self) -> bool {
        matches!(self, Mix::In | Mix::Out | Mix::DstIn | Mix::DstAtop | Mix::Copy)
    }
}

fn light(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn with_light(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - light(c);
    let c = c.map(|v| v + d);
    let (l, n, x) = (light(c), c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    c.map(|v| {
        let v = if n < 0.0 { l + (v - l) * l / (l - n) } else { v };
        if x > 1.0 { l + (v - l) * (1.0 - l) / (x - l) } else { v }
    })
}

fn strength(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn with_strength(c: [f32; 3], s: f32) -> [f32; 3] {
    let (n, d) = (c[0].min(c[1]).min(c[2]), strength(c));
    if d <= 0.0 { [0.0; 3] } else { c.map(|v| (v - n) * s / d) }
}

/// `s` blended with `b` below it.
fn blend(how: usize, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    let hard = |b: f32, s: f32| if s <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) };
    let one = |b: f32, s: f32| match how {
        0 => b * s,
        1 => b + s - b * s,
        2 => hard(s, b),
        3 => b.min(s),
        4 => b.max(s),
        5 => if b <= 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) },
        6 => if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) },
        7 => hard(b, s),
        8 => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { sqrt(f64::from(b)) as f32 };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        9 => (b - s).abs(),
        _ => b + s - 2.0 * b * s,
    };
    match how {
        11 => with_light(with_strength(s, strength(b)), light(b)),
        12 => with_light(with_strength(b, strength(s)), light(b)),
        13 => with_light(s, light(b)),
        14 => with_light(b, light(s)),
        _ => [one(b[0], s[0]), one(b[1], s[1]), one(b[2], s[2])],
    }
}

/// `src`, there by `cover`, mixed with `dst`; as much of it as `clip` lets.
fn mixed(how: Mix, dst: u32, src: u32, cover: f32, clip: f32) -> u32 {
    let parts = |p: u32| [16, 8, 0].map(|i| (p >> i & 255) as f32 / 255.0);
    let (sa, da) = ((src >> 24) as f32 / 255.0 * cover, (dst >> 24) as f32 / 255.0);
    let (mut s, d) = (parts(src), parts(dst));
    let (fa, fb) = match how {
        Mix::Over | Mix::Blend(_) => (1.0, 1.0 - sa),
        Mix::In => (da, 0.0),
        Mix::Out => (1.0 - da, 0.0),
        Mix::Atop => (da, 1.0 - sa),
        Mix::DstOver => (1.0 - da, 1.0),
        Mix::DstIn => (0.0, sa),
        Mix::DstOut => (0.0, 1.0 - sa),
        Mix::DstAtop => (1.0 - da, sa),
        Mix::Lighter => (1.0, 1.0),
        Mix::Copy => (1.0, 0.0),
        Mix::Xor => (1.0 - da, 1.0 - sa),
    };
    if let Mix::Blend(b) = how {
        let both = blend(b, d, s);
        for i in 0..3 {
            s[i] = (1.0 - da) * s[i] + da * both[i];
        }
    }
    // Through the clip only a part of what changed.
    let (ka, kb) = (sa * fa * clip, da * (fb * clip + 1.0 - clip));
    let a = (ka + kb).min(1.0);
    if a < 0.002 {
        return 0;
    }
    let one = |i: usize| (((s[i] * ka + d[i] * kb) / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    ((a * 255.0 + 0.5) as u32) << 24 | one(0) << 16 | one(1) << 8 | one(2)
}

// -------------------------------------------------------- shapes on a sheet

#[derive(Clone)]
struct Clip {
    /// Left, top, right, bottom.
    area: [i32; 4],
    /// How much of every pixel of the board.
    part: Option<Rc<Vec<u8>>>,
}

enum Shape {
    Sides(Vec<Vec<Point>>, bool),
    Masks(Vec<(Rc<Mask>, i32, i32)>),
}

impl Shape {
    fn moved(&self, dx: f64, dy: f64) -> Shape {
        match self {
            Shape::Sides(p, even) => Shape::Sides(p.iter().map(|p| p.iter().map(|p| (p.0 + dx, p.1 + dy)).collect()).collect(), *even),
            Shape::Masks(m) => Shape::Masks(m.iter().map(|(m, x, y)| (m.clone(), x + round(dx) as i32, y + round(dy) as i32)).collect()),
        }
    }

    /// Left, top, right, bottom.
    fn around(&self) -> Option<[f64; 4]> {
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let mut see = |x: f64, y: f64| b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        match self {
            Shape::Sides(all, _) => all.iter().flatten().for_each(|p| see(p.0, p.1)),
            Shape::Masks(all) => {
                for (m, x, y) in all.iter().filter(|m| m.0.w > 0) {
                    see(f64::from(*x), f64::from(*y));
                    see(f64::from(x + m.w), f64::from(y + m.h));
                }
            }
        }
        (b[0] < b[2] && b.iter().all(|v| v.is_finite())).then_some(b)
    }

    /// How much of each pixel it covers, row by row.
    fn rows(&self, w: i32, h: i32, row: &mut dyn FnMut(usize, usize, &[u8])) {
        match self {
            Shape::Sides(all, even) => {
                let mut line = Vec::new();
                scan(w as usize, h as usize, all, *even, &mut |y, x, cover| {
                    line.clear();
                    line.extend(cover.iter().map(|c| (*c * 255.0 + 0.5) as u8));
                    row(y, x, &line);
                });
            }
            Shape::Masks(all) => {
                for (m, x, y) in all {
                    let (a, b) = ((-x).max(0), m.w.min(w - x));
                    if a >= b {
                        continue;
                    }
                    for j in (-y).max(0)..m.h.min(h - y) {
                        let from = (j * m.w) as usize;
                        row((y + j) as usize, (x + a) as usize, &m.cover[from + a as usize..from + b as usize]);
                    }
                }
            }
        }
    }
}

/// How a shape goes on a sheet.
struct How<'a> {
    mix: Mix,
    /// 0 to 255.
    alpha: u32,
    clip: Option<&'a Clip>,
}

struct Sheet<'a> {
    px: &'a mut [u32],
    w: i32,
    h: i32,
}

fn part(a: u32, b: u32) -> u32 {
    (a * b + 127) / 255
}

impl Sheet<'_> {
    fn row(&mut self, y: usize, x: usize, cover: &[u8], paint: &Paint, how: &How<'_>, colours: &mut Vec<u32>) {
        let w = self.w as usize;
        let (mut from, mut to) = (x, x + cover.len());
        let mut slip = None;
        if let Some(c) = how.clip {
            if (y as i32) < c.area[1] || y as i32 >= c.area[3] {
                return;
            }
            from = from.max(c.area[0].max(0) as usize);
            to = to.min(c.area[2].max(0) as usize);
            slip = c.part.as_ref().map(|p| &p[y * w..(y + 1) * w]);
        }
        if from >= to {
            return;
        }
        let cover = &cover[from - x..to - x];
        let line = &mut self.px[y * w + from..y * w + to];
        let slip = slip.map(|s| &s[from..to]);
        if let (Mix::Over, Ink::Solid(c)) = (how.mix, &paint.ink) {
            let (a, rgb) = (part(c >> 24, how.alpha), c & 0xFF_FFFF);
            for (i, (p, k)) in line.iter_mut().zip(cover).enumerate() {
                let mut k = u32::from(*k);
                if let Some(s) = slip {
                    k = part(k, u32::from(s[i]));
                }
                let k = if a == 255 { k } else { part(k, a) };
                match k {
                    0 => {}
                    255 => *p = 0xFF00_0000 | rgb,
                    _ => *p = over(*p, rgb, k),
                }
            }
            return;
        }
        colours.resize(to - from, 0);
        paint.line(from, y, colours);
        for (i, ((p, k), c)) in line.iter_mut().zip(cover).zip(&*colours).enumerate() {
            let s = slip.map_or(255, |s| u32::from(s[i]));
            if how.mix == Mix::Over {
                let k = part(part(u32::from(*k), s), how.alpha);
                match part(k, c >> 24) {
                    0 => {}
                    255 => *p = *c,
                    a => *p = over(*p, *c, a),
                }
            } else if s != 0 && (*k != 0 || how.mix.whole()) {
                *p = mixed(how.mix, *p, *c, part(u32::from(*k), how.alpha) as f32 / 255.0, s as f32 / 255.0);
            }
        }
    }

    fn put(&mut self, shape: &Shape, paint: &Paint, how: &How<'_>) {
        let mut colours = Vec::new();
        if how.mix.whole() {
            let all = plane(shape, self.w, self.h);
            for (y, cover) in all.chunks_exact(self.w as usize).enumerate() {
                self.row(y, 0, cover, paint, how, &mut colours);
            }
            return;
        }
        let (w, h) = (self.w, self.h);
        shape.rows(w, h, &mut |y, x, cover| self.row(y, x, cover, paint, how, &mut colours));
    }

    /// The shadow of a shape: `blur` as the page says it, how far away, its
    /// colour.
    fn shade(&mut self, shape: &Shape, paint: &Paint, how: &How<'_>, (blur, dx, dy, colour): (f64, f64, f64, u32)) {
        let far = (blur * 1.5) as i32 + 2;
        let Some(b) = shape.around() else { return };
        let inside = |v: f64, most: i32| (v.clamp(-1.0e6, 1.0e6) as i32).clamp(-far, most + far);
        let (x0, y0) = (inside(b[0] + dx - f64::from(far), self.w), inside(b[1] + dy - f64::from(far), self.h));
        let (x1, y1) = (inside(b[2] + dx + f64::from(far) + 1.0, self.w), inside(b[3] + dy + f64::from(far) + 1.0, self.h));
        let (w, h) = (x1 - x0, y1 - y0);
        if w <= 0 || h <= 0 {
            return;
        }
        let (mx, my) = (dx - f64::from(x0), dy - f64::from(y0));
        let shape = shape.moved(mx, my);
        let mut cover = if let Ink::Solid(c) = &paint.ink {
            let mut all = plane(&shape, w, h);
            if c >> 24 != 255 {
                all.iter_mut().for_each(|a| *a = part(u32::from(*a), c >> 24) as u8);
            }
            all
        } else {
            let mut px = alloc::vec![0; (w * h) as usize];
            Sheet { px: &mut px, w, h }.put(&shape, &paint.moved(mx, my), &How { mix: Mix::Over, alpha: 255, clip: None });
            px.iter().map(|p| (p >> 24) as u8).collect()
        };
        soften(&mut cover, w as usize, h as usize, blur / 2.0);
        let paint = Paint::solid(colour);
        let mut colours = Vec::new();
        for y in y0.max(0)..y1.min(self.h) {
            let (a, b) = (x0.max(0), x1.min(self.w));
            if a < b {
                let from = ((y - y0) * w) as usize;
                self.row(y as usize, a as usize, &cover[from + (a - x0) as usize..from + (b - x0) as usize], &paint, how, &mut colours);
            }
        }
    }
}

/// How much of every pixel a shape covers.
fn plane(shape: &Shape, w: i32, h: i32) -> Vec<u8> {
    let mut all = alloc::vec![0u8; (w * h) as usize];
    shape.rows(w, h, &mut |y, x, cover| {
        let from = y * w as usize + x;
        for (a, c) in all[from..from + cover.len()].iter_mut().zip(cover) {
            // Two letters may be on the same pixel.
            *a = a.saturating_add(*c);
        }
    });
    all
}

/// Three averages, one after the other, are as good as the bell they stand
/// for.
fn soften(a: &mut [u8], w: usize, h: usize, sigma: f64) {
    let r = (sigma * 0.94 + 0.25) as usize;
    if r == 0 {
        return;
    }
    let mut line = Vec::new();
    let mut one = |a: &mut [u8], from: usize, step: usize, n: usize| {
        for _ in 0..3 {
            line.clear();
            line.extend((0..n).map(|i| u32::from(a[from + i * step])));
            let mut sum: u32 = line.iter().take(r + 1).sum();
            let all = (2 * r + 1) as u32;
            for i in 0..n {
                a[from + i * step] = ((sum + all / 2) / all) as u8;
                sum += line.get(i + r + 1).copied().unwrap_or(0);
                if i >= r {
                    sum -= line[i - r];
                }
            }
        }
    };
    for y in 0..h {
        one(a, y * w, 1, w);
    }
    for x in 0..w {
        one(a, x, w, h);
    }
}

// ------------------------------------------------------------ the commands

struct Letters {
    style: Style,
    /// start, center, right, …
    align: String,
    base: String,
    rtl: bool,
}

/// What a page has set for a board.
struct Pen {
    alpha: u32,
    mix: Mix,
    shadow: (f64, f64, f64, u32),
    m: Matrix,
    fill: Ink,
    fill_by: Matrix,
    line: Ink,
    line_by: Matrix,
    width: f64,
    cap: Cap,
    join: Join,
    dash: Vec<f64>,
    dash_from: f64,
    smooth: bool,
    letters: Option<Rc<Letters>>,
    clip: u32,
    clips: BTreeMap<u32, Clip>,
}

impl Default for Pen {
    fn default() -> Pen {
        Pen {
            alpha: 255,
            mix: Mix::Over,
            shadow: (0.0, 0.0, 0.0, 0),
            m: IDENTITY,
            fill: Ink::Solid(0xFF00_0000),
            fill_by: IDENTITY,
            line: Ink::Solid(0xFF00_0000),
            line_by: IDENTITY,
            width: 1.0,
            cap: Cap::Butt,
            join: Join::Miter(10.0),
            dash: Vec::new(),
            dash_from: 0.0,
            smooth: true,
            letters: None,
            clip: 0,
            clips: BTreeMap::new(),
        }
    }
}

#[derive(Default)]
pub struct Boards {
    pub all: BTreeMap<u32, Rc<Board>>,
    pens: BTreeMap<u32, Pen>,
    /// Drawn on since they were last taken.
    dirty: Vec<u32>,
    /// Thrown away, not told yet.
    pub gone: Vec<u32>,
    letters: BTreeMap<String, Rc<Letters>>,
}

fn numbers<const N: usize>(s: &str) -> [f64; N] {
    let mut out = [0.0; N];
    for (o, w) in out.iter_mut().zip(s.split(' ')) {
        *o = w.parse().ok().filter(|v: &f64| v.is_finite()).unwrap_or(0.0);
    }
    out
}

/// The numbers `n` words long, and what comes after them.
fn after(s: &str, n: usize) -> &str {
    s.splitn(n + 1, ' ').nth(n).unwrap_or("")
}

fn matrix(s: &str) -> Matrix {
    let [a, b, c, d, e, f] = numbers(s);
    Matrix { a, b, c, d, e, f }
}

fn outline(s: &str) -> Path {
    let mut path = Path::new(NEAR);
    for piece in s.split('}') {
        let (plain, more) = piece.split_once('{').unwrap_or((piece, ""));
        path.data(plain);
        if let Some((m, d)) = more.split_once('|') {
            let m = matrix(m);
            let mut p = Path::new(NEAR / m.stretch().max(1e-6));
            p.data(d);
            for mut sub in p.subs {
                for q in &mut sub.points {
                    *q = m.apply(*q);
                }
                path.subs.push(sub);
            }
        }
    }
    path
}

fn sides(m: &Matrix, x: f64, y: f64, w: f64, h: f64) -> Vec<Point> {
    [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|p| m.apply(p)).to_vec()
}

/// The rectangle of whole pixels that a shape is, if it is one.
fn exact(p: &[Point]) -> Option<[i32; 4]> {
    let whole = |v: f64| (v - round(v)).abs() < 1e-3 && v.abs() < 1.0e6;
    let p = if p.len() == 5 && p[0] == p[4] { &p[..4] } else { p };
    if p.len() != 4 || !p.iter().all(|q| whole(q.0) && whole(q.1)) {
        return None;
    }
    let q: Vec<(i32, i32)> = p.iter().map(|q| (round(q.0) as i32, round(q.1) as i32)).collect();
    let flat = q[0].1 == q[1].1 && q[1].0 == q[2].0 && q[2].1 == q[3].1 && q[3].0 == q[0].0;
    let tall = q[0].0 == q[1].0 && q[1].1 == q[2].1 && q[2].0 == q[3].0 && q[3].1 == q[0].1;
    (flat || tall).then(|| [q[0].0.min(q[2].0), q[0].1.min(q[2].1), q[0].0.max(q[2].0), q[0].1.max(q[2].1)])
}

impl Boards {
    /// Those drawn on since the last time.
    pub fn take_dirty(&mut self) -> Vec<u32> {
        core::mem::take(&mut self.dirty)
    }

    pub fn clear(&mut self) {
        *self = Boards::default();
    }

    fn drew(&mut self, id: u32) {
        if self.dirty.last() != Some(&id) && !self.dirty.contains(&id) {
            self.dirty.push(id);
        }
    }

    /// A new board; what was there with the same number is gone.
    pub fn make(&mut self, id: u32, w: i32, h: i32, solid: bool) -> Option<Rc<Board>> {
        self.pens.remove(&id);
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > MOST {
            self.all.remove(&id);
            return None;
        }
        let b = Rc::new(Board::new(w, h, solid));
        if let Some(old) = self.all.insert(id, b.clone()) {
            b.sharp.set(old.sharp.get());
        }
        self.pens.insert(id, Pen::default());
        self.drew(id);
        Some(b)
    }

    /// Does what the page's scripts said, line by line.
    pub fn run(&mut self, said: &str, meter: &Meter, shelf: &Shelf) {
        let mut id = 0;
        for line in said.split('\n') {
            let Some(c) = line.chars().next() else { continue };
            let rest = &line[c.len_utf8()..];
            match c {
                'B' => id = rest.parse().unwrap_or(0),
                'N' => {
                    let [n, w, h, solid] = numbers(rest);
                    id = n as u32;
                    self.make(id, w as i32, h as i32, solid != 0.0);
                }
                'X' => {
                    let id = rest.parse().unwrap_or(0);
                    self.all.remove(&id);
                    self.pens.remove(&id);
                    self.gone.push(id);
                }
                't' => {
                    let letters = self.letters(rest);
                    if let Some(p) = self.pens.get_mut(&id) {
                        p.letters = Some(letters);
                    }
                }
                'f' | 's' => {
                    if let Some(ink) = self.ink(rest, shelf) {
                        if let Some(p) = self.pens.get_mut(&id) {
                            let (ink, by) = ink;
                            if c == 'f' { (p.fill, p.fill_by) = (ink, by) } else { (p.line, p.line_by) = (ink, by) }
                        }
                    }
                }
                _ => {
                    // A picture may come from the board itself.
                    let source = if c == 'I' { self.source(after(rest, 8), &numbers(rest), shelf) } else { None };
                    let (Some(board), Some(pen)) = (self.all.get(&id).cloned(), self.pens.get_mut(&id)) else { continue };
                    if pen.set(c, rest, &board) {
                        continue;
                    }
                    board.change(|to| pen.draw(c, rest, to, board.solid, source, meter));
                    self.drew(id);
                }
            }
        }
    }

    /// A new board with a picture on it.
    pub fn put(&mut self, id: u32, c: &Canvas) -> Option<Rc<Board>> {
        let b = self.make(id, c.pixel_width(), c.pixel_height(), false)?;
        b.change(|to| to.px.copy_from_slice(&c.px));
        Some(b)
    }

    /// Whether a pixel is inside a path, "id F even x y path", or under the
    /// pen that goes along it, "id S 0 x y path".
    pub fn inside(&self, said: &str) -> Option<bool> {
        let mut w = said.splitn(6, ' ');
        let pen = self.pens.get(&w.next()?.parse().ok()?)?;
        let (line, even) = (w.next()? == "S", w.next()? == "1");
        let (x, y): (f64, f64) = (w.next()?.parse().ok()?, w.next()?.parse().ok()?);
        let path = outline(w.next()?);
        let all = if line { pen.pen(path) } else { path.subs.into_iter().map(|s| s.points).collect() };
        let (mut turns, mut edge) = (0i32, false);
        for p in &all {
            for (i, a) in p.iter().enumerate() {
                let b = p[(i + 1) % p.len()];
                let side = (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
                if (a.1 <= y) != (b.1 <= y) {
                    if (side > 0.0) == (b.1 > a.1) && side != 0.0 {
                        turns += if b.1 > a.1 { 1 } else { -1 };
                    }
                }
                // On its border is inside.
                edge |= side.abs() < 1e-6 && x >= a.0.min(b.0) && x <= a.0.max(b.0) && y >= a.1.min(b.1) && y <= a.1.max(b.1);
            }
        }
        Some(edge || if even { turns & 1 != 0 } else { turns != 0 })
    }

    fn letters(&mut self, s: &str) -> Rc<Letters> {
        if let Some(l) = self.letters.get(s) {
            return l.clone();
        }
        if self.letters.len() > 100 {
            self.letters.clear();
        }
        let l = Rc::new(letters(s));
        self.letters.insert(String::from(s), l.clone());
        l
    }

    /// The picture a page names: one of its own boards, a film, or one that
    /// was fetched; with its size as the page knows it.
    fn source(&self, name: &str, at: &[f64; 8], shelf: &Shelf) -> Option<(Rc<Canvas>, f64, f64)> {
        use crate::Pictures;
        let (kind, name) = name.split_at_checked(1)?;
        Some(match kind {
            "b" => {
                let p = self.all.get(&name.parse().ok()?)?.picture();
                let (w, h) = (f64::from(p.w), f64::from(p.h));
                (p, w, h)
            }
            "v" => {
                let f = shelf.films.get(&name.parse().ok()?)?;
                let (w, h) = f.size()?;
                (f.show(w as i32, h as i32, 1)?, f64::from(w), f64::from(h))
            }
            _ => {
                let (w, h) = shelf.size(name)?;
                // One without pixels, as large as it will be.
                let k = if at[2] > 0.0 && at[3] > 0.0 { (at[6] / at[2]).abs().max((at[7] / at[3]).abs()).clamp(1.0, 4.0) as f32 } else { 1.0 };
                (shelf.whole(name, value::round(w * k), value::round(h * k))?, f64::from(w), f64::from(h))
            }
        })
    }

    fn ink(&self, s: &str, shelf: &Shelf) -> Option<(Ink, Matrix)> {
        let (kind, rest) = s.split_at_checked(1)?;
        if kind == "c" {
            return Some((Ink::Solid(rest.parse().ok()?), IDENTITY));
        }
        if kind == "p" {
            let by = matrix(after(rest, 2));
            let [again_x, again_y] = numbers(rest);
            let (img, w, h) = self.source(after(rest, 8), &[0.0; 8], shelf)?;
            let area = [0, 0, img.pixel_width(), img.pixel_height()];
            let by = by.then(Matrix { a: w / f64::from(area[2]), d: h / f64::from(area[3]), ..IDENTITY });
            return Some((Ink::Pic(Pic { img, area, again: (again_x != 0.0, again_y != 0.0), hold: false, smooth: true }), by));
        }
        let mut parts = rest.split(';');
        let at = parts.next()?;
        let slope = match kind {
            "l" => Slope::Linear(numbers(at)),
            "r" => Slope::Radial(numbers(at)),
            _ => Slope::Conic(numbers(at)),
        };
        let mut stops: Vec<(f64, u32)> = Vec::new();
        for p in parts {
            let [t, c] = numbers(p);
            stops.push((t, c as u32));
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (Some(first), Some(last)) = (stops.first(), stops.last()) else { return Some((Ink::Solid(0), IDENTITY)) };
        let shades = (0..SHADES)
            .map(|i| {
                let t = i as f64 / (SHADES - 1) as f64;
                match stops.windows(2).find(|w| t >= w[0].0 && t < w[1].0) {
                    Some(w) => {
                        let k = (t - w[0].0) / (w[1].0 - w[0].0);
                        let one = |s: u32| {
                            let (a, b) = (f64::from(w[0].1 >> s & 255), f64::from(w[1].1 >> s & 255));
                            ((a + (b - a) * k + 0.5) as u32) << s
                        };
                        one(24) | one(16) | one(8) | one(0)
                    }
                    None if t < first.0 => first.1,
                    None => last.1,
                }
            })
            .collect();
        Some((Ink::Slope(Rc::new((slope, shades))), IDENTITY))
    }

    /// How large `text` is: its width, how far it goes left, right, up and
    /// down, and the same of the typeface.
    pub fn measure(&mut self, font: &str, text: &str, meter: &Meter) -> String {
        let l = self.letters(font);
        let s = &l.style;
        let face = meter.face(s);
        let w = meter.width(&face, s, text);
        let (mut left, mut right, mut top, mut low) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        let rest = meter.masks(s, &face, text, 0.0, |m, x| {
            if m.w > 0 {
                (left, right, top, low) = (left.min(x), right.max(x + m.w), top.min(m.y), low.max(m.y + m.h));
            }
        });
        if left > right || !rest.is_empty() {
            (left, right) = (left.min(0), right.max(value::round(w)));
            if !text.trim().is_empty() {
                (top, low) = (top.min(-value::round(face.ascent)), low.max(value::round(face.descent)));
            }
        }
        if top > low {
            (left, right, top, low) = (0, 0, 0, 0);
        }
        let from = match l.anchor() {
            1 => w / 2.0,
            2 => w,
            _ => 0.0,
        };
        let base = l.above(face.ascent, face.descent);
        format!(
            "[{w:.4},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2}]",
            from - left as f32,
            right as f32 - from,
            -(top as f32) - base,
            low as f32 + base,
            face.ascent - base,
            face.descent + base,
        )
    }

    /// The pixels of a part of a board, red first.
    pub fn read(&self, id: u32, r: Rect) -> Option<Vec<u8>> {
        let p = self.all.get(&id)?.picture();
        if r.w <= 0 || r.h <= 0 || i64::from(r.w) * i64::from(r.h) > MOST {
            return None;
        }
        let mut out = alloc::vec![0; (r.w * r.h * 4) as usize];
        let seen = r.intersect(&Rect::new(0, 0, p.w, p.h));
        for y in seen.y..seen.bottom() {
            let from = (y * p.w + seen.x) as usize;
            let to = (((y - r.y) * r.w + seen.x - r.x) * 4) as usize;
            for (o, p) in out[to..to + seen.w as usize * 4].as_chunks_mut::<4>().0.iter_mut().zip(&p.px[from..]) {
                let [a, r, g, b] = p.to_be_bytes();
                *o = if a == 0 { [0; 4] } else { [r, g, b, a] };
            }
        }
        Some(out)
    }

    /// Puts pixels `w` wide on a board at (`x`, `y`), as they are: of them
    /// only `part`.
    pub fn write(&mut self, id: u32, (x, y): (i32, i32), w: i32, part: Rect, data: &[u8]) {
        let Some(b) = self.all.get(&id).cloned() else { return };
        let h = data.len() as i32 / 4 / w.max(1);
        b.change(|c| {
            let seen = part.intersect(&Rect::new(0, 0, w, h)).offset(x, y).intersect(&Rect::new(0, 0, c.w, c.h));
            if seen.is_empty() {
                return;
            }
            for j in seen.y..seen.bottom() {
                let from = (((j - y) * w + seen.x - x) * 4) as usize;
                let to = (j * c.w + seen.x) as usize;
                for (p, o) in c.px[to..to + seen.w as usize].iter_mut().zip(data[from..].as_chunks::<4>().0) {
                    let [r, g, b, a] = *o;
                    *p = u32::from_be_bytes([a, r, g, b]);
                    if a != 255 && self.all.get(&id).is_some_and(|b| b.solid) {
                        *p = over(0xFF00_0000, *p, u32::from(a));
                    }
                }
            }
        });
        self.drew(id);
    }

    /// A board as a file: a JPEG, or else a PNG.
    pub fn file(&self, id: u32, kind: &str, quality: f64) -> Option<Vec<u8>> {
        let b = self.all.get(&id)?;
        let p = b.picture();
        if kind == "image/jpeg" {
            let px: Vec<u32> = p.px.iter().map(|c| over(0xFF00_0000, *c, c >> 24)).collect();
            let q = if (0.0..=1.0).contains(&quality) { (quality * 100.0) as u32 } else { 92 };
            return Some(justimage::encode_jpeg(&px, p.w as usize, p.h as usize, p.w as usize, q.clamp(1, 100)));
        }
        Some(justimage::encode_png(&p, !b.solid))
    }
}

/// `letter word align base rtl|font`
fn letters(s: &str) -> Letters {
    let (how, font) = s.split_once('|').unwrap_or(("", s));
    let mut w = how.split(' ');
    let mut num = || w.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    let (letter, word) = (num(), num());
    let base = Style::default();
    let mut style = Style::default();
    style.size = 10.0;
    style.apply(Prop::Font, font, &Ctx { parent: &base, ua: &base, root: 16.0, vw: 10.0, vh: 7.0, px: 1.0 });
    style.letter = letter;
    style.word = word;
    let mut next = || String::from(w.next().unwrap_or(""));
    Letters { style, align: next(), base: next(), rtl: next() == "rtl" }
}

impl Letters {
    /// Which part of the text is where the page says: its left, its middle,
    /// its right.
    fn anchor(&self) -> u8 {
        match (self.align.as_str(), self.rtl) {
            ("center", _) => 1,
            ("right", _) | ("end", false) | ("start", true) => 2,
            _ => 0,
        }
    }

    /// How far above the place the page says the letters stand.
    fn above(&self, ascent: f32, descent: f32) -> f32 {
        // The square of the letters, not the line, counts.
        let k = self.style.size / (ascent + descent).max(1.0);
        match self.base.as_str() {
            "top" => ascent * k,
            "hanging" => ascent * 0.8,
            "middle" => (ascent - descent) * k / 2.0,
            "bottom" => -descent * k,
            "ideographic" => -descent,
            _ => 0.0,
        }
    }
}

impl Pen {
    /// Changes how it draws. False when the command is another.
    fn set(&mut self, c: char, rest: &str, board: &Board) -> bool {
        match c {
            'a' => self.alpha = (numbers::<1>(rest)[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u32,
            'o' => self.mix = Mix::named(rest),
            'h' => {
                let [blur, x, y, c] = numbers(rest);
                self.shadow = (blur.clamp(0.0, 500.0), x, y, c as u32);
            }
            'm' => self.m = matrix(rest),
            'l' => {
                let [w, cap, join, most] = numbers(rest);
                self.width = w;
                self.cap = [Cap::Butt, Cap::Round, Cap::Square][(cap as usize).min(2)];
                self.join = [Join::Miter(most), Join::Round, Join::Bevel][(join as usize).min(2)];
            }
            'd' => {
                let mut all = rest.split(' ').filter_map(|w| w.parse::<f64>().ok());
                self.dash_from = all.next().unwrap_or(0.0);
                self.dash = all.collect();
            }
            'i' => self.smooth = rest != "0",
            'c' => self.clip = rest.parse().unwrap_or(0),
            'k' => {
                self.clips.remove(&rest.parse().unwrap_or(0));
            }
            'C' => {
                let id = numbers::<1>(rest)[0] as u32;
                let path = outline(after(rest, 2));
                let old = self.clips.get(&self.clip);
                let p = board.pic.borrow();
                let mut area = old.map_or([0, 0, p.w, p.h], |c| c.area);
                let mut part = old.and_then(|c| c.part.clone());
                let all: Vec<Vec<Point>> = path.subs.into_iter().map(|s| s.points).collect();
                let mut within = |b: [i32; 4]| area = [area[0].max(b[0]), area[1].max(b[1]), area[2].min(b[2]), area[3].min(b[3])];
                if let (1, Some(b)) = (all.len(), all.first().and_then(|p| exact(p))) {
                    within(b);
                } else {
                    let shape = Shape::Sides(all, after(rest, 1).starts_with('1'));
                    match shape.around() {
                        Some(b) => within([floor(b[0].max(-1.0)) as i32, floor(b[1].max(-1.0)) as i32, floor(b[2].min(1.0e6)) as i32 + 1, floor(b[3].min(1.0e6)) as i32 + 1]),
                        None => within([0; 4]),
                    }
                    let mut new = plane(&shape, p.w, p.h);
                    if let Some(old) = &part {
                        new.iter_mut().zip(&**old).for_each(|(n, o)| *n = crate::board::part(u32::from(*n), u32::from(*o)) as u8);
                    }
                    part = Some(Rc::new(new));
                }
                self.clips.insert(id, Clip { area, part });
                self.clip = id;
            }
            _ => return false,
        }
        true
    }

    fn inked(&self, line: bool) -> Option<Paint> {
        let (ink, by) = if line { (&self.line, &self.line_by) } else { (&self.fill, &self.fill_by) };
        if let Ink::Solid(c) = ink {
            return Some(Paint::solid(*c));
        }
        let mut ink = ink.clone();
        if let Ink::Pic(p) = &mut ink {
            p.smooth = self.smooth;
        }
        Some(Paint { ink, back: self.m.then(*by).invert()? })
    }

    fn put(&self, to: &mut Canvas, shape: &Shape, paint: &Paint) {
        let (w, h) = (to.w, to.h);
        let how = How { mix: self.mix, alpha: self.alpha, clip: self.clips.get(&self.clip) };
        let mut sheet = Sheet { px: &mut to.px, w, h };
        let s = self.shadow;
        if s.3 >> 24 != 0 && (s.0 > 0.0 || s.1 != 0.0 || s.2 != 0.0) {
            sheet.shade(shape, paint, &how, s);
        }
        sheet.put(shape, paint, &how);
    }

    fn draw(&self, c: char, rest: &str, to: &mut Canvas, solid: bool, source: Option<(Rc<Canvas>, f64, f64)>, meter: &Meter) {
        match c {
            'F' => {
                let Some(paint) = self.inked(false) else { return };
                let all = outline(after(rest, 1)).subs.into_iter().map(|s| s.points).collect();
                self.put(to, &Shape::Sides(all, rest.starts_with('1')), &paint);
            }
            'S' => {
                let Some(paint) = self.inked(true) else { return };
                self.put(to, &Shape::Sides(self.pen(outline(rest)), false), &paint);
            }
            'R' | 'Z' => {
                let [x, y, w, h] = numbers(rest);
                let p = sides(&self.m, x, y, w, h);
                let clip = self.clips.get(&self.clip);
                let plain = if c == 'Z' {
                    Some(if solid { 0xFF00_0000 } else { 0 })
                } else {
                    match self.fill {
                        Ink::Solid(f) if f >> 24 == 255 && self.alpha == 255 && self.mix == Mix::Over && self.shadow.3 >> 24 == 0 => Some(f),
                        _ => None,
                    }
                };
                if let (Some(f), Some(b), None) = (plain, exact(&p), clip.and_then(|c| c.part.as_ref())) {
                    let b = Rect::new(b[0], b[1], b[2] - b[0], b[3] - b[1]);
                    let a = clip.map_or([0, 0, to.w, to.h], |c| c.area);
                    let r = b.intersect(&Rect::new(a[0], a[1], (a[2] - a[0]).max(0), (a[3] - a[1]).max(0)));
                    for y in r.y..r.bottom() {
                        let from = (y * to.w + r.x) as usize;
                        to.px[from..from + r.w.max(0) as usize].fill(f);
                    }
                    return;
                }
                let shape = Shape::Sides(alloc::vec![p], false);
                if c == 'R' {
                    if let Some(paint) = self.inked(false) {
                        self.put(to, &shape, &paint);
                    }
                    return;
                }
                let (w, h) = (to.w, to.h);
                let how = How { mix: if solid { Mix::Over } else { Mix::DstOut }, alpha: 255, clip };
                Sheet { px: &mut to.px, w, h }.put(&shape, &Paint::solid(0xFF00_0000), &how);
            }
            'I' => {
                if let Some(s) = source {
                    self.image(to, s, numbers(rest));
                }
            }
            'T' | 'U' => {
                let [x, y, most] = numbers(rest);
                self.text(to, (x, y), most, after(rest, 3), c == 'U', meter);
            }
            _ => {}
        }
    }

    /// The area the pen goes over along a path that is in pixels.
    fn pen(&self, mut path: Path) -> Vec<Vec<Point>> {
        let m = &self.m;
        let k = hypot(m.a, m.b);
        let even = (m.a - m.d).abs() + (m.b + m.c).abs() < 1e-6 * k || (m.a + m.d).abs() + (m.b - m.c).abs() < 1e-6 * k;
        let back = if even { None } else { m.invert() };
        if !even && back.is_none() {
            return Vec::new();
        }
        let k = if even { k } else { 1.0 };
        if let Some(b) = back {
            path.near = NEAR / m.stretch().max(1e-6);
            path.subs.iter_mut().flat_map(|s| &mut s.points).for_each(|p| *p = b.apply(*p));
        }
        if !self.dash.is_empty() {
            let lens: Vec<f64> = self.dash.iter().map(|d| d * k).collect();
            path = dashes(&path, &lens, self.dash_from * k);
        }
        let mut all = stroke(&path, self.width * k, self.cap, self.join);
        if back.is_some() {
            all.iter_mut().flatten().for_each(|p| *p = m.apply(*p));
        }
        all
    }

    fn image(&self, to: &mut Canvas, (img, nw, nh): (Rc<Canvas>, f64, f64), at: [f64; 8]) {
        let [mut sx, mut sy, mut sw, mut sh, mut dx, mut dy, mut dw, mut dh] = at;
        if sw < 0.0 {
            (sx, sw) = (sx + sw, -sw);
        }
        if sh < 0.0 {
            (sy, sh) = (sy + sh, -sh);
        }
        if sw <= 0.0 || sh <= 0.0 || dw == 0.0 || dh == 0.0 {
            return;
        }
        if dw < 0.0 {
            (dx, dw) = (dx + dw, -dw);
        }
        if dh < 0.0 {
            (dy, dh) = (dy + dh, -dh);
        }
        // Only what there is of it.
        let (kx, ky) = (dw / sw, dh / sh);
        let (x0, y0, x1, y1) = (sx.max(0.0), sy.max(0.0), (sx + sw).min(nw), (sy + sh).min(nh));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let shape = Shape::Sides(alloc::vec![sides(&self.m, dx + (x0 - sx) * kx, dy + (y0 - sy) * ky, (x1 - x0) * kx, (y1 - y0) * ky)], false);
        // In the pixels it has.
        let (px, py) = (f64::from(img.pixel_width()) / nw, f64::from(img.pixel_height()) / nh);
        let mut by = self.m.then(Matrix { a: kx / px, b: 0.0, c: 0.0, d: ky / py, e: dx - sx * kx, f: dy - sy * ky });
        let (iw, ih) = (img.pixel_width(), img.pixel_height());
        let mut area = [floor(x0 * px) as i32, floor(y0 * py) as i32, (floor(x1 * px + 0.999) as i32).min(iw), (floor(y1 * py + 0.999) as i32).min(ih)];
        let (tx, ty) = (hypot(by.a, by.b), hypot(by.c, by.d));
        let mut img = img;
        let mut smooth = self.smooth;
        if smooth && (tx < 0.6 || ty < 0.6) {
            // Much smaller: every pixel of it counts.
            let (w, h) = (area[2] - area[0], area[3] - area[1]);
            let small = |v: i32, k: f64| ((f64::from(v) * k.min(1.0) + 0.5) as i32).clamp(1, v);
            let (nw, nh) = (small(w, tx), small(h, ty));
            let mut cut = Canvas::new_layer(w, h);
            for y in 0..h {
                let from = ((area[1] + y) * iw + area[0]) as usize;
                cut.px[(y * w) as usize..((y + 1) * w) as usize].copy_from_slice(&img.px[from..from + w as usize]);
            }
            img = Rc::new(cut.scaled(nw, nh));
            by = by.then(Matrix { a: f64::from(w) / f64::from(nw), b: 0.0, c: 0.0, d: f64::from(h) / f64::from(nh), e: f64::from(area[0]), f: f64::from(area[1]) });
            area = [0, 0, nw, nh];
        }
        let whole = |v: f64| (v - round(v)).abs() < 1e-3;
        let one = |v: f64| (v - 1.0).abs() < 1e-3;
        if by.b == 0.0 && by.c == 0.0 && one(by.a) && one(by.d) && whole(by.e) && whole(by.f) {
            smooth = false;
            by = Matrix { e: round(by.e), f: round(by.f), ..IDENTITY };
        }
        let Some(back) = by.invert() else { return };
        self.put(to, &shape, &Paint { ink: Ink::Pic(Pic { img, area, again: (false, false), hold: true, smooth }), back });
    }

    fn text(&self, to: &mut Canvas, (x, y): Point, most: f64, text: &str, line: bool, meter: &Meter) {
        let fresh;
        let l = match &self.letters {
            Some(l) => &**l,
            None => {
                fresh = letters("0 0 start alphabetic|10px sans-serif");
                &fresh
            }
        };
        let Some(paint) = self.inked(line) else { return };
        let face = meter.face(&l.style);
        let mut wide = f64::from(meter.width(&face, &l.style, text));
        let mut m = self.m.then(Matrix { e: x, f: y + f64::from(l.above(face.ascent, face.descent)), ..IDENTITY });
        if most > 0.0 && wide > most {
            m = m.then(Matrix { a: most / wide, ..IDENTITY });
        }
        wide *= f64::from(l.anchor()) / 2.0;
        m = m.then(Matrix { e: -wide, ..IDENTITY });
        let plain = m.b == 0.0 && m.c == 0.0 && m.a > 0.0 && (m.a - m.d).abs() < 1e-6 && f64::from(l.style.size) * m.a < 400.0;
        // Those that join are the atlas's work.
        let joined = !text.is_ascii() && text.chars().any(|c| matches!(c, '\u{590}'..='\u{8FF}'));
        if joined {
            let k = if plain { m.a } else { 1.0 };
            let mut s = l.style.clone();
            s.size *= k as f32;
            let face = meter.face(&s);
            let (w, h) = (value::round(meter.width(&face, &s, text)) + 4, value::round(face.ascent + face.descent) + 4);
            let colour = if let Ink::Solid(c) = paint.ink { c } else { 0xFF00_0000 };
            let mut c = Canvas::new_layer(w.clamp(1, 8000), h.clamp(1, 1000));
            let up = value::round(face.ascent) + 2;
            meter.draw(&mut c, &s, &face, text, (0.0, up as f32), colour);
            return self.stamp(to, &m, k, c, 0.0, up);
        }
        let mut masks = Vec::new();
        let mut rest;
        let mut k = 1.0;
        let mut face = face;
        let mut style = &l.style;
        let larger;
        if plain && !line {
            if m.a != 1.0 {
                let mut s = l.style.clone();
                s.size *= m.a as f32;
                s.letter *= m.a as f32;
                s.word *= m.a as f32;
                larger = s;
                style = &larger;
                face = meter.face(style);
                k = m.a;
            }
            let down = round(m.f) as i32;
            rest = meter.masks(style, &face, text, m.e as f32, |g, x| masks.push((g.clone(), x, down + g.y)));
            rest.iter_mut().for_each(|r| r.0 = (r.0 - m.e as f32) / k as f32);
            if !masks.is_empty() {
                self.put(to, &Shape::Masks(masks), &paint);
            }
        } else {
            let near = NEAR / m.stretch().max(1e-6);
            let mut path = Path::new(near);
            let mut thick = 0.0f32;
            rest = meter.outlines(style, &face, text, |ops, at, k, lean, bold| {
                thick = thick.max(bold);
                let p = |x: f32, y: f32| (f64::from((x + y * lean) * k + at), f64::from(-y * k));
                for o in ops {
                    match *o {
                        Op::Move(x, y) => {
                            if !path.subs.is_empty() {
                                path.close();
                            }
                            path.move_to(p(x, y));
                        }
                        Op::Line(x, y) => path.line_to(p(x, y)),
                        Op::Quad(a, b, x, y) => path.quad_to(p(a, b), p(x, y)),
                        Op::Cubic(a, b, c, d, x, y) => path.cubic_to(p(a, b), p(c, d), p(x, y)),
                    }
                }
                path.close();
            });
            let through = |all: Vec<Vec<Point>>| -> Vec<Vec<Point>> { all.into_iter().map(|p| p.into_iter().map(|p| m.apply(p)).collect()).collect() };
            if line {
                let mut path = path;
                path.subs.iter_mut().flat_map(|s| &mut s.points).for_each(|p| *p = m.apply(*p));
                self.put(to, &Shape::Sides(self.pen(path), false), &paint);
            } else {
                if thick > 0.0 {
                    let edge = stroke(&path, f64::from(thick), Cap::Butt, Join::Bevel);
                    self.put(to, &Shape::Sides(through(edge), false), &paint);
                }
                self.put(to, &Shape::Sides(through(path.subs.into_iter().map(|s| s.points).collect()), false), &paint);
            }
        }
        // What only the atlas has: emoji, letters of far away.
        for (at, c) in rest {
            let (w, h) = (value::round(meter.letter(&face, c)) + 6, value::round(face.ascent + face.descent) + 4);
            let mut one = Canvas::new_layer(w.clamp(1, 1000), h.clamp(1, 1000));
            let up = value::round(face.ascent) + 2;
            let colour = if let Ink::Solid(c) = paint.ink { c } else { 0xFF00_0000 };
            meter.letter_on(&mut one, &face, (2, up), c, colour);
            self.stamp(to, &m, k, one, f64::from(at) - 2.0 / k, up);
        }
    }

    /// Puts letters drawn `k` times as large, whose baseline is `up` down
    /// from the top, where `m` says.
    fn stamp(&self, to: &mut Canvas, m: &Matrix, k: f64, c: Canvas, x: f64, up: i32) {
        let (w, h) = (f64::from(c.w), f64::from(c.h));
        let mut by = m.then(Matrix { a: 1.0 / k, b: 0.0, c: 0.0, d: 1.0 / k, e: x, f: -f64::from(up) / k });
        if by.b == 0.0 && by.c == 0.0 && (by.a - 1.0).abs() < 1e-3 {
            (by.e, by.f) = (round(by.e), round(by.f));
        }
        let pen = Pen { m: by, alpha: self.alpha, mix: self.mix, shadow: self.shadow, clip: self.clip, clips: self.clips.clone(), ..Pen::default() };
        pen.image(to, (Rc::new(c), w, h), [0.0, 0.0, w, h, 0.0, 0.0, w, h]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(said: &str) -> Vec<u32> {
        let mut b = Boards::default();
        b.run(&format!("N1 4 4 0\nB1\n{said}"), &Meter::new(None), &Shelf::default());
        let p = b.all[&1].picture();
        p.px.clone()
    }

    #[test]
    fn rectangles_and_paths() {
        let p = drawn("fc4294901760\nR1 1 2 2");
        assert_eq!((p[0], p[5], p[10], p[15]), (0, 0xFFFF_0000, 0xFFFF_0000, 0));
        assert_eq!(p, drawn("fc4294901760\nF0 M1 1L3 1L3 3L1 3Z"));
        assert_eq!(drawn("R0 0 4 4\nZ0 0 4 4"), [0; 16]);
    }

    #[test]
    fn clips_come_and_go() {
        let p = drawn("C7 0 M0 0L2 0L2 4L0 4Z\nR0 0 4 1\nc0\nk7\nR0 3 4 1");
        assert_eq!((p[1], p[2]), (0xFF00_0000, 0));
        assert_eq!((p[13], p[14]), (0xFF00_0000, 0xFF00_0000));
    }

    #[test]
    fn a_picture_of_another() {
        let mut b = Boards::default();
        b.run("N1 2 2 0\nB1\nfc4278255360\nR0 0 1 2\nN2 4 4 0\nB2\ni0\nI0 0 2 2 0 0 4 4 b1", &Meter::new(None), &Shelf::default());
        assert_eq!(b.read(2, Rect::new(1, 3, 2, 1)), Some(alloc::vec![0, 255, 0, 255, 0, 0, 0, 0]));
        assert_eq!(b.inside("2 F 0 1 1 M0 0L2 0L2 2Z"), Some(true));
        assert_eq!(b.inside("2 F 0 3 1 M0 0L2 0L2 2Z"), Some(false));
        b.run("X1", &Meter::new(None), &Shelf::default());
        assert_eq!((b.gone.len(), b.all.len()), (1, 1));
    }

    #[test]
    fn nonsense_is_harmless() {
        for s in ["R", "F", "I1 1 1 1 1 1 1 1 b1", "T1 1 1 ", "m0 0 0 0 0 0\nR0 0 9 9\nS M0 0L9 9", "h9 1e300 0 4278190080\nR0 0 4 4", "l-1 9 9 0\nS M0 0L1 1", "C", "fz", "k9\nc9\nR0 0 1 1", "F0 M1e99 1L-1e99 5Z", "N1 99999 99999 0\nB1\nR0 0 1 1\nN1 4 4 0"] {
            drawn(s);
        }
    }
}
