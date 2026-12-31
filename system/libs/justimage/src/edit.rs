//! Changes to a photo: turned, mirrored, cropped, its light and colours.
//! They are kept as numbers ([`Edit`]) and made on the pixels at the end,
//! on a small copy for the screen and on the whole picture for the file.

use justgfx::{Canvas, Rect};

/// `img` turned as the Exif orientation `o` asks: 2 mirrored, 3 upside
/// down, 6 a quarter turn clockwise, 8 a quarter turn back, 4, 5 and 7
/// those and mirrored; anything else as it is.
pub fn oriented(img: Canvas, o: u8) -> Canvas {
    let (w, h) = (img.pixel_width() as usize, img.pixel_height() as usize);
    if !(2..=8).contains(&o) || w == 0 || h == 0 {
        return img;
    }
    // Where the pixel at (x, y) of the result was.
    let from = |x: usize, y: usize| match o {
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (y, h - 1 - x),
        7 => (w - 1 - y, h - 1 - x),
        _ => (w - 1 - y, x),
    };
    let (nw, nh) = if o >= 5 { (h, w) } else { (w, h) };
    let mut out = Canvas::new_at(nw as i32 / img.scale(), nh as i32 / img.scale(), 0, img.scale());
    for (y, row) in out.px.chunks_exact_mut(nw).enumerate() {
        for (x, p) in row.iter_mut().enumerate() {
            let (sx, sy) = from(x, y);
            *p = img.px[sy * w + sx];
        }
    }
    out
}

/// Light and colours, each -100 to 100 (0: as they are).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Look {
    pub light: i32,
    pub contrast: i32,
    /// -100: black and white.
    pub colour: i32,
    /// Towards orange, or (negative) towards blue.
    pub warmth: i32,
}

impl Look {
    /// What each value of a channel becomes; `warm` is how much warmth adds
    /// to it.
    fn curve(&self, warm: i32) -> [u8; 256] {
        core::array::from_fn(|i| {
            let v = i as i32;
            // Light moves the middle and leaves black and white where they
            // are, so nothing in the picture is lost.
            let v = v + (self.light + warm) * v * (255 - v) / (255 * 100);
            // Contrast turns about the middle: half as much, up to double.
            let k = if self.contrast < 0 { 200 + self.contrast } else { 200 + self.contrast * 2 };
            (128 + (v - 128) * k / 200).clamp(0, 255) as u8
        })
    }

    /// Changes the pixels of `img` (alpha stays).
    pub fn apply(&self, img: &mut Canvas) {
        if *self == Look::default() {
            return;
        }
        let (r, g, b) = (self.curve(self.warmth / 2), self.curve(0), self.curve(-self.warmth / 2));
        // Colour: how far each channel is from the grey of the same light.
        let k = 256 + self.colour * 256 / 100;
        for p in img.px.iter_mut() {
            let (pr, pg, pb) = (r[(*p >> 16) as usize & 0xFF] as i32, g[(*p >> 8) as usize & 0xFF] as i32, b[*p as usize & 0xFF] as i32);
            let grey = (pr * 77 + pg * 150 + pb * 29) >> 8;
            let c = |v: i32| (grey + (((v - grey) * k) >> 8)).clamp(0, 255) as u32;
            *p = *p & 0xFF00_0000 | c(pr) << 16 | c(pg) << 8 | c(pb);
        }
    }
}

/// The shape a crop keeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Free,
    /// Width to height.
    Ratio(i32, i32),
}

/// What a crop is moved by: the whole of it, or its sides (-1 the left or
/// the top one, 1 the right or the bottom one, 0 neither).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Grip(pub i32, pub i32);

/// The smallest side of a crop, in pixels (or the picture's, if smaller).
const LEAST: i32 = 16;

/// All the changes to a picture of a given size.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Edit {
    /// The picture's own size, in pixels.
    size: (i32, i32),
    /// Quarter turns clockwise, then mirrored left to right.
    turns: u8,
    mirrored: bool,
    /// What stays, in pixels of the picture turned and mirrored.
    crop: Rect,
    pub look: Look,
}

impl Edit {
    pub fn new(w: i32, h: i32) -> Edit {
        Edit { size: (w, h), turns: 0, mirrored: false, crop: Rect::new(0, 0, w, h), look: Look::default() }
    }

    /// The picture's own size.
    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    /// The same without its crop.
    pub fn uncropped(&self) -> Edit {
        let (w, h) = self.turned_size();
        Edit { crop: Rect::new(0, 0, w, h), ..*self }
    }

    /// Would the picture stay as it is?
    pub fn is_nothing(&self) -> bool {
        *self == Edit::new(self.size.0, self.size.1)
    }

    /// The size of the picture turned, before the crop.
    pub fn turned_size(&self) -> (i32, i32) {
        if self.turns % 2 == 1 {
            (self.size.1, self.size.0)
        } else {
            self.size
        }
    }

    pub fn crop(&self) -> Rect {
        self.crop
    }

    /// A quarter turn, clockwise or back, of what is seen.
    pub fn turn(&mut self, clockwise: bool) {
        let ((w, h), c) = (self.turned_size(), self.crop);
        self.crop = if clockwise { Rect::new(h - c.bottom(), c.x, c.h, c.w) } else { Rect::new(c.y, w - c.right(), c.h, c.w) };
        // Seen in a mirror, a turn goes the other way.
        self.turns = (self.turns + if clockwise != self.mirrored { 1 } else { 3 }) % 4;
    }

    /// Left becomes right.
    pub fn mirror(&mut self) {
        self.crop.x = self.turned_size().0 - self.crop.right();
        self.mirrored = !self.mirrored;
    }

    /// The largest crop of `shape`, in the middle.
    pub fn shape(&mut self, shape: Shape) {
        let (w, h) = self.turned_size();
        let (cw, ch) = match shape {
            Shape::Free => (w, h),
            Shape::Ratio(a, b) => {
                let wide = (h as i64 * a as i64 / b as i64).min(w as i64) as i32;
                (wide.max(1), ((wide as i64 * b as i64 / a as i64) as i32).clamp(1, h))
            }
        };
        self.crop = Rect::new((w - cw) / 2, (h - ch) / 2, cw, ch);
    }

    /// The crop `from` with `grip` moved by (`dx`, `dy`) pixels, inside the
    /// picture and keeping `shape`.
    pub fn drag(&mut self, from: Rect, grip: Grip, dx: i32, dy: i32, shape: Shape) {
        let (w, h) = self.turned_size();
        if grip == Grip(0, 0) {
            self.crop = Rect::new((from.x + dx).clamp(0, w - from.w), (from.y + dy).clamp(0, h - from.h), from.w, from.h);
            return;
        }
        // One side of a pair: its length, and the room it has.
        let side = |g: i32, at: i32, len: i32, d: i32, all: i32| match g {
            -1 => ((len - d).clamp(LEAST.min(all).min(at + len), at + len), at + len),
            1 => ((len + d).clamp(LEAST.min(all).min(all - at), all - at), all - at),
            _ => (len, all),
        };
        let ((mut cw, room_w), (mut ch, room_h)) = (side(grip.0, from.x, from.w, dx, w), side(grip.1, from.y, from.h, dy, h));
        if let Shape::Ratio(a, b) = shape {
            // The side pulled further decides, as far as both have room.
            let by_h = |ch: i32| (ch as i64 * a as i64 / b as i64) as i32;
            let by_w = |cw: i32| (cw as i64 * b as i64 / a as i64) as i32;
            let wide = if grip.1 == 0 {
                cw
            } else if grip.0 == 0 {
                by_h(ch)
            } else {
                cw.max(by_h(ch))
            };
            cw = wide.min(room_w).min(by_h(room_h)).max(1);
            ch = by_w(cw).clamp(1, room_h);
        }
        // The other sides stay; with a shape, one that is not held grows
        // about its middle.
        let place = |g: i32, at: i32, was: i32, len: i32, all: i32| match g {
            -1 => at + was - len,
            1 => at,
            _ => (at + (was - len) / 2).clamp(0, all - len),
        };
        self.crop = Rect::new(place(grip.0, from.x, from.w, cw, w), place(grip.1, from.y, from.h, ch, h), cw, ch);
    }

    /// `img` (the picture, or a smaller copy of it) only turned and mirrored.
    pub fn turned(&self, img: Canvas) -> Canvas {
        let o = match (self.turns, self.mirrored) {
            (0, false) => 1,
            (1, false) => 6,
            (2, false) => 3,
            (_, false) => 8,
            (0, true) => 2,
            (1, true) => 5,
            (2, true) => 4,
            (_, true) => 7,
        };
        oriented(img, o)
    }

    /// The whole picture with all the changes.
    pub fn made(&self, img: Canvas) -> Canvas {
        let (w, h) = self.turned_size();
        let mut out = self.turned(img);
        if self.crop != Rect::new(0, 0, w, h) {
            out = cut(&out, self.crop);
        }
        self.look.apply(&mut out);
        out
    }
}

/// The pixels of `img` in `r`, alpha included.
fn cut(img: &Canvas, r: Rect) -> Canvas {
    let mut out = Canvas::new(r.w, r.h, 0);
    let w = img.pixel_width() as usize;
    for (y, row) in out.px.chunks_exact_mut(r.w.max(1) as usize).enumerate() {
        let at = (r.y as usize + y) * w + r.x as usize;
        row.copy_from_slice(&img.px[at..at + r.w as usize]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// 3 x 2 pixels: 1 2 3 / 4 5 6.
    fn six() -> Canvas {
        let mut c = Canvas::new(3, 2, 0);
        c.px = (1..=6).collect();
        c
    }

    fn made(f: impl Fn(&mut Edit)) -> (i32, Vec<u32>) {
        let mut e = Edit::new(3, 2);
        f(&mut e);
        let c = e.made(six());
        (c.w, c.px)
    }

    #[test]
    fn turns_and_mirrors_are_of_what_is_seen() {
        assert_eq!(made(|e| e.turn(true)), (2, [4, 1, 5, 2, 6, 3].into()));
        assert_eq!(made(|e| e.turn(false)), (2, [3, 6, 2, 5, 1, 4].into()));
        assert_eq!(made(|e| e.mirror()), (3, [3, 2, 1, 6, 5, 4].into()));
        // Mirrored, then turned: the second row's mirror image comes first.
        let turned = |e: &mut Edit| {
            e.mirror();
            e.turn(true);
        };
        assert_eq!(made(turned), (2, [6, 3, 5, 2, 4, 1].into()));
        for clockwise in [true, false] {
            let round = |e: &mut Edit| {
                e.mirror();
                (0..4).for_each(|_| e.turn(clockwise));
                e.mirror();
            };
            assert_eq!(made(round), (3, (1..=6).collect()));
            let mut e = Edit::new(3, 2);
            round(&mut e);
            assert!(e.is_nothing());
        }
    }

    #[test]
    fn the_crop_follows_the_picture() {
        // The pixel 3 (top right) stays the one kept, however it is turned.
        let mut e = Edit::new(3, 2);
        e.crop = Rect::new(2, 0, 1, 1);
        for step in 0..12 {
            if step % 3 == 2 {
                e.mirror()
            } else {
                e.turn(step % 2 == 0)
            }
            assert_eq!(e.made(six()).px, [3], "step {step}");
        }
    }

    #[test]
    fn a_crop_stays_inside_and_keeps_its_shape() {
        let mut e = Edit::new(4000, 3000);
        let grips = (-1..=1).flat_map(|x| (-1..=1).map(move |y| Grip(x, y)));
        for grip in grips {
            for shape in [Shape::Free, Shape::Ratio(1, 1), Shape::Ratio(16, 9), Shape::Ratio(3, 4)] {
                e.shape(shape);
                e.drag(e.crop, Grip(1, 1), -1500, -1500, shape);
                e.drag(e.crop, Grip(0, 0), 300, 200, shape);
                let from = e.crop;
                for (dx, dy) in [(0, 0), (90, -70), (-9000, 9000), (9000, 9000), (-9000, -9000), (5, 4000)] {
                    e.drag(from, grip, dx, dy, shape);
                    let c = e.crop;
                    assert!(
                        c.x >= 0 && c.y >= 0 && c.right() <= 4000 && c.bottom() <= 3000 && c.w > 0 && c.h > 0,
                        "{grip:?} {shape:?} {c:?}"
                    );
                    if let Shape::Ratio(a, b) = shape {
                        assert!((c.w * b - c.h * a).abs() <= a.max(b) * 2, "{grip:?} {shape:?} {c:?}");
                    }
                }
            }
        }
        // A side pulled moves alone.
        e.shape(Shape::Free);
        e.drag(e.crop, Grip(-1, 0), 1000, 77, Shape::Free);
        assert_eq!(e.crop, Rect::new(1000, 0, 3000, 3000));
    }

    #[test]
    fn light_and_colours() {
        let px = [0xFF00_0000, 0xFFFF_FFFF, 0x80C0_4020, 0xFF80_8080];
        let with = |look: Look| {
            let mut c = Canvas::new(4, 1, 0);
            c.px = px.into();
            look.apply(&mut c);
            c.px
        };
        assert_eq!(with(Look::default()), px);
        let light = with(Look { light: 60, ..Look::default() });
        assert_eq!((light[0], light[1]), (px[0], px[1]), "black and white stay");
        assert!(light[3] & 0xFF > 0x80 && light[2] >> 24 == 0x80);
        let grey = with(Look { colour: -100, ..Look::default() })[2];
        assert!((grey >> 16) & 0xFF == grey & 0xFF && (grey >> 8) & 0xFF == grey & 0xFF);
        let flat = with(Look { contrast: -100, ..Look::default() });
        assert!(flat[0] & 0xFF > 0x30 && flat[1] & 0xFF < 0xD0);
        let warm = with(Look { warmth: 100, ..Look::default() })[3];
        assert!((warm >> 16) & 0xFF > 0x80 && warm & 0xFF < 0x80);
    }
}
