//! `clip-path`: the shapes an element is cut to.

use alloc::vec::Vec;

use justgfx::Canvas;

use crate::style::position;
use crate::value::{Len, Units, call, len, split, words};

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// How far inside each side, and how round the corners are.
    Inset([Len; 4], [Len; 4]),
    /// The two radii and the middle.
    Round(Reach, Reach, (Len, Len)),
    Polygon(Vec<(Len, Len)>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reach {
    Near,
    Far,
    By(Len),
}

const HALF: Len = Len::Lin(0.0, 50.0);

fn four(v: &str, u: &Units) -> Option<[Len; 4]> {
    let l: Vec<Len> = words(v).iter().map(|w| len(w, u)).collect::<Option<_>>()?;
    let n = l.len();
    if n == 0 {
        return None;
    }
    let at = |i: usize| l[if i < n { i } else if i == 3 && n > 1 { 1 } else { 0 }].clone();
    Some([at(0), at(1), at(2), at(3)])
}

/// Reads a shape: `None` for `none` and for what is not known.
pub fn shape(v: &str, u: &Units) -> Option<Shape> {
    // A box to measure from may stand beside it.
    let (name, args) = words(v).into_iter().find_map(call)?;
    match name {
        "inset" => {
            let (a, r) = args.split_once("round").unwrap_or((args, "0"));
            Some(Shape::Inset(four(a, u)?, four(r.split('/').next().unwrap_or("0"), u)?))
        }
        "circle" | "ellipse" => {
            let (r, at) = match args.split_once("at ") {
                Some((r, at)) => (r, position(at, u)),
                None => (args, (HALF, HALF)),
            };
            let reach = |s: &str| match s {
                "closest-side" => Some(Reach::Near),
                "farthest-side" => Some(Reach::Far),
                s => len(s, u).map(Reach::By),
            };
            let w = words(r);
            let a = w.first().map_or(Some(Reach::Near), |s| reach(s))?;
            let b = if name == "circle" { a.clone() } else { w.get(1).map_or(Some(Reach::Near), |s| reach(s))? };
            // Both sides of a circle are as far as the nearer.
            Some(Shape::Round(a, b, at)).filter(|_| name == "circle" || w.len() != 1)
        }
        "polygon" => {
            let mut out = Vec::new();
            for p in split(args, b',') {
                let w = words(p);
                if matches!(w.first(), Some(&("nonzero" | "evenodd"))) {
                    continue;
                }
                out.push((len(w.first()?, u)?, len(w.get(1)?, u)?));
            }
            Some(Shape::Polygon(out))
        }
        _ => None,
    }
}

impl Shape {
    /// Its outline in a box `w` by `h`.
    pub fn outline(&self, w: f32, h: f32) -> Vec<(f32, f32)> {
        match self {
            Shape::Polygon(p) => p.iter().map(|(x, y)| (x.px(w), y.px(h))).collect(),
            Shape::Inset(d, r) => {
                let (t, rr, b, l) = (d[0].px(h), w - d[1].px(w), h - d[2].px(h), d[3].px(w));
                if rr <= l || b <= t {
                    return Vec::new();
                }
                let most = ((rr - l) / 2.0).min((b - t) / 2.0);
                let k = [0, 1, 2, 3].map(|i| r[i].px(w).clamp(0.0, most));
                let mut out = Vec::new();
                for (i, (x, y)) in [(l + k[0], t + k[0]), (rr - k[1], t + k[1]), (rr - k[2], b - k[2]), (l + k[3], b - k[3])].into_iter().enumerate() {
                    arc(&mut out, (x, y), (k[i], k[i]), 2 + i as i32, if k[i] > 0.0 { 12 } else { 0 }, 48);
                }
                out
            }
            Shape::Round(a, b, at) => {
                let (x, y) = (at.0.px(w), at.1.px(h));
                let (nx, ny, fx, fy) = (x.min(w - x), y.min(h - y), x.max(w - x), y.max(h - y));
                let circle = a == b;
                let of = |r: &Reach, near: f32, far: f32, base: f32| match r {
                    Reach::Near => if circle { nx.min(ny) } else { near },
                    Reach::Far => if circle { fx.max(fy) } else { far },
                    Reach::By(l) => l.px(base),
                };
                let base = if circle { justmath::sqrt(f64::from((w * w + h * h) / 2.0)) as f32 } else { w };
                let rx = of(a, nx, fx, base).max(0.0);
                let ry = of(b, ny, fy, if circle { base } else { h }).max(0.0);
                let mut out = Vec::new();
                arc(&mut out, (x, y), (rx, ry), 0, 96, 96);
                out
            }
        }
    }
}

/// Points around `c`, from the quarter `from`, `n` steps of `of` to the turn.
fn arc(out: &mut Vec<(f32, f32)>, c: (f32, f32), r: (f32, f32), from: i32, n: i32, of: i32) {
    for i in 0..=n {
        let a = (f64::from(from) / 4.0 + f64::from(i) / f64::from(of)) * core::f64::consts::TAU;
        out.push((c.0 + r.0 * justmath::cos(a) as f32, c.1 + r.1 * justmath::sin(a) as f32));
    }
}

/// Keeps of `sheet` what is inside `line`, with smooth edges.
pub fn cut(sheet: &mut Canvas, line: &[(f32, f32)]) {
    const ROWS: i32 = 4;
    let k = sheet.scale() as f32;
    let (w, h) = (sheet.pixel_width(), sheet.pixel_height());
    let mut cover = alloc::vec![0.0f32; w as usize];
    let mut at: Vec<(f32, i32)> = Vec::new();
    for y in 0..h {
        cover.fill(0.0);
        for row in 0..ROWS {
            let v = (y as f32 + (row as f32 + 0.5) / ROWS as f32) / k;
            at.clear();
            for i in 0..line.len() {
                let (a, b) = (line[i], line[(i + 1) % line.len()]);
                if (a.1 <= v) != (b.1 <= v) {
                    at.push(((a.0 + (v - a.1) * (b.0 - a.0) / (b.1 - a.1)) * k, if b.1 > a.1 { 1 } else { -1 }));
                }
            }
            at.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut turns = 0;
            for p in at.windows(2) {
                turns += p[0].1;
                if turns == 0 {
                    continue;
                }
                let (from, to) = (p[0].0.clamp(0.0, w as f32), p[1].0.clamp(0.0, w as f32));
                let mut x = from as i32;
                while (x as f32) < to {
                    cover[x as usize] += (to.min(x as f32 + 1.0) - from.max(x as f32)) / ROWS as f32;
                    x += 1;
                }
            }
        }
        for x in 0..w {
            let c = (cover[x as usize].min(1.0) * 255.0 + 0.5) as u32;
            if c < 255 {
                let p = sheet.pixel(x, y);
                sheet.set_pixel(x, y, (p & 0xFF_FFFF) | ((p >> 24) * c / 255) << 24);
            }
        }
    }
}

#[test]
fn shapes() {
    let u = Units { em: 16.0, rem: 16.0, vw: 10.0, vh: 7.0, px: 1.0, cw: 10.0, ch: 7.0 };
    let line = |v: &str| shape(v, &u).map(|s| s.outline(100.0, 50.0)).unwrap_or_default();
    assert_eq!(line("polygon(50% 0, 100% 100%, 0 10px)"), [(50.0, 0.0), (100.0, 50.0), (0.0, 10.0)]);
    let r = line("inset(10% 20px)");
    assert!(r.iter().all(|p| p.0 == 20.0 || p.0 == 80.0) && r.iter().all(|p| p.1 == 5.0 || p.1 == 45.0), "{r:?}");
    assert!(line("circle()").iter().all(|p| p.0 > 24.9 && p.0 < 75.1));
    assert!(line("circle(10px at 0 0)").iter().all(|p| p.0 < 10.1));
    assert!(shape("none", &u).is_none() && shape("url(#a)", &u).is_none());
    assert!(line("inset(0 100% 0 0)").is_empty());
    let mut c = Canvas::new_layer_at(10, 10, 1);
    c.fill(justgfx::Rect::new(0, 0, 10, 10), 0xFF00_0000);
    cut(&mut c, &[(0.0, 0.0), (5.5, 0.0), (5.5, 10.0), (0.0, 10.0)]);
    assert_eq!([4, 5, 6].map(|x| c.pixel(x, 5) >> 24), [255, 128, 0]);
}
