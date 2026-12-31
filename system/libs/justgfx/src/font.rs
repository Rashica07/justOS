//! Text, drawn from an anti-aliased glyph atlas (`fonts.bin`, rendered at
//! build time by `tools/assets/gen_fonts.py`).
//!
//! The atlas: "JFNT", a version, the number of faces, then for each face its
//! line height, ascent and glyph table (code point, size, offset, advance,
//! where its coverage mask starts); the masks follow, one byte per pixel.
//!
//! On a canvas with two pixels per unit, text is drawn from sharper faces
//! rendered at twice the size (`fonts@2x.bin`, the same faces in the same
//! order, or for the faces of web pages the face of twice the size in the
//! same atlas). Where each letter goes still comes from the normal faces,
//! so text measures the same at any scale.
//!
//! Persian and Arabic are put in the order and the shapes they are seen in
//! by [`crate::rtl`], from an atlas of their own; the letters of other
//! languages come from [`crate::extra`].

use crate::extra;
use crate::gfx::Canvas;
use crate::rtl;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

/// The fonts in the atlas, in its order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Font {
    Body = 0,
    Strong = 1,
    Small = 2,
    Heading = 3,
    Title = 4,
    Clock = 5,
    Mono = 6,
    Display = 7,
    /// Small bold capitals, spaced out ("OGGI", "SPAZI").
    Caps = 8,
    /// Large plain text in the regular weight, 16 to 30 units (the control
    /// centre, after the justOS design).
    Text16 = 9,
    Text20 = 10,
    Text24 = 11,
    Text30 = 12,
    /// The dynamic bar and the windows (docs/design/dynamic-bar).
    Label13 = 13,
    Title15 = 14,
    Strong15 = 15,
    Strong16 = 16,
    Text17 = 17,
    Strong18 = 18,
    Strong20 = 19,
    Strong22 = 20,
    /// The desktop clock (22, weight 450).
    Clock22 = 21,
    /// The PIN keypad's digits (26).
    Key26 = 22,
    /// The lock screen's clock (120, light; digits and ':' only).
    LockClock = 23,
    /// The bar's slider values (13, 600).
    Strong13 = 24,
}

#[derive(Clone, Copy)]
struct Glyph {
    code: u32,
    w: u8,
    h: u8,
    x: i8,
    y: i16,
    advance: u8,
    data: u32,
    /// Not in the face: a picture of [`crate::emoji`].
    emoji: bool,
}

struct Face {
    size: u16,
    line: u16,
    ascent: i16,
    glyphs: Vec<Glyph>,
}

/// A face of another atlas.
type Place = (&'static Fonts, usize);

/// A parsed atlas.
pub struct Fonts {
    bytes: &'static [u8],
    faces: Vec<Face>,
    data: usize,
    sharp: Sharp,
}

/// Where the faces for two pixels per unit are.
enum Sharp {
    None,
    /// Another atlas, face for face.
    Atlas(Box<Fonts>),
    /// In this one: the face of twice the size and the same style.
    Doubled,
}

impl Fonts {
    /// Reads an atlas; `None` if it is not one.
    pub fn parse(bytes: &'static [u8]) -> Option<Fonts> {
        let u16_at = |o: usize| bytes.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let u32_at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        if bytes.get(..4)? != b"JFNT" {
            return None;
        }
        let count = u16_at(6)? as usize;
        let mut at = 8;
        let mut faces = Vec::new();
        for _ in 0..count {
            let size = u16_at(at)?;
            let line = u16_at(at + 2)?;
            let ascent = u16_at(at + 4)? as i16;
            let n = u16_at(at + 6)? as usize;
            at += 8;
            let mut glyphs = Vec::with_capacity(n);
            for _ in 0..n {
                let b = bytes.get(at..at + 14)?;
                glyphs.push(Glyph {
                    code: u32_at(at)?,
                    w: b[4],
                    h: b[5],
                    x: b[6] as i8,
                    y: b[7] as i8 as i16 - b[9] as i16,
                    advance: b[8],
                    data: u32_at(at + 10)?,
                    emoji: false,
                });
                at += 14;
            }
            glyphs.sort_by_key(|g| g.code);
            faces.push(Face { size, line, ascent, glyphs });
        }
        Some(Fonts { bytes, faces, data: at, sharp: Sharp::None })
    }

    /// Text on canvases with two pixels per unit comes from `atlas`, which
    /// holds the same faces rendered at twice the size.
    pub fn set_sharp(&mut self, atlas: Fonts) {
        self.sharp = Sharp::Atlas(Box::new(atlas));
    }

    /// Text on canvases with two pixels per unit comes from the face of
    /// twice the size in this atlas (the faces of web pages, whose size
    /// field is the size with the style in its high bits).
    pub fn double_sizes(&mut self) {
        self.sharp = Sharp::Doubled;
    }

    /// Are there faces for two pixels per unit?
    pub fn has_sharp(&self) -> bool {
        !matches!(self.sharp, Sharp::None)
    }

    /// The face that draws face number `face` on a canvas of `scale`.
    fn sharp_face(&self, face: usize, scale: i32) -> Option<(&Fonts, &Face)> {
        if scale != 2 {
            return None;
        }
        match &self.sharp {
            Sharp::None => None,
            Sharp::Atlas(a) => a.faces.get(face).map(|f| (&**a, f)),
            Sharp::Doubled => {
                let tag = self.faces.get(face)?.size;
                let want = (tag & 0xF000) | ((tag & 0x0FFF) * 2);
                self.faces.iter().find(|f| f.size == want).map(|f| (self, f))
            }
        }
    }

    fn index(&self, font: Font) -> usize {
        (font as usize).min(self.faces.len() - 1)
    }

    fn face(&self, font: Font) -> &Face {
        &self.faces[self.index(font)]
    }

    /// How many faces the atlas holds (an atlas of web faces is addressed
    /// by number rather than by [`Font`]).
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// The pixel size a face was rendered at.
    pub fn face_size(&self, face: usize) -> i32 {
        self.faces.get(face).map_or(0, |f| f.size as i32)
    }

    /// Line height and ascent of a face by number.
    pub fn face_metrics(&self, face: usize) -> (i32, i32) {
        self.faces.get(face).map_or((0, 0), |f| (f.line as i32, f.ascent as i32))
    }

    /// Width of one character in a face by number.
    pub fn face_advance(&self, face: usize, c: char) -> i32 {
        if face < self.faces.len() {
            self.glyph_width(face, self.letters(face, rtl::ours(c)), rtl::alone(c))
        } else {
            0
        }
    }

    /// Width of `s` in a face by number.
    pub fn face_width(&self, face: usize, s: &str) -> i32 {
        if face < self.faces.len() {
            self.measure(face, s)
        } else {
            0
        }
    }

    fn measure(&self, face: usize, s: &str) -> i32 {
        if rtl::has(s) {
            let letters = self.letters(face, true);
            rtl::line(s).iter().map(|x| self.glyph_width(face, letters, x.ch)).sum()
        } else {
            s.chars().map(|c| self.glyph_width(face, None, c)).sum()
        }
    }

    /// Where the Persian and Arabic letters that go with face `index` are
    /// (if `needed`).
    fn letters(&self, index: usize, needed: bool) -> Option<Place> {
        if !needed {
            return None;
        }
        self.beside(rtl::LETTERS.get()?, index)
    }

    /// The face of `f` that goes with face `index`: the same or the nearest
    /// in size.
    fn beside(&self, f: &'static Fonts, index: usize) -> Option<Place> {
        if f.faces.len() == self.faces.len() && !f.faces[index].glyphs.is_empty() {
            return Some((f, index));
        }
        let size = Self::emoji_size(&self.faces[index]);
        let filled = f.faces.iter().enumerate().filter(|(_, x)| !x.glyphs.is_empty());
        filled.min_by_key(|(_, x)| (x.size as i32 - size).abs()).map(|(i, _)| (f, i))
    }

    /// The glyph of `ch` in face `index`, or in another atlas and where:
    /// that of the `letters`, or [`extra::WORLD`] for what neither the face
    /// nor the emoji have.
    fn glyph_in(&self, index: usize, letters: Option<Place>, ch: char) -> Option<(Glyph, Option<Place>)> {
        if let Some((f, i)) = letters.filter(|_| rtl::ours(ch)) {
            return Self::find(&f.faces[i], ch).map(|g| (g, letters));
        }
        let face = &self.faces[index];
        let other = extra::of(ch).filter(|_| Self::exact(face, ch).is_none() && !crate::emoji::invisible(ch) && !crate::emoji::has(ch));
        if let Some(other) = other {
            let place = other.get().and_then(|f| self.beside(f, index));
            if let Some(g) = place.and_then(|(f, i)| Self::exact(&f.faces[i], ch)) {
                return Some((g, place));
            }
        }
        Self::find(face, ch).map(|g| (g, None))
    }

    fn glyph_width(&self, index: usize, letters: Option<Place>, ch: char) -> i32 {
        self.glyph_in(index, letters, ch).map_or(0, |(g, _)| g.advance as i32)
    }

    /// Draws `s` in a face by number, its top-left corner at (`x`, `y`).
    pub fn face_draw(&self, c: &mut Canvas, face: usize, x: i32, y: i32, s: &str, color: u32) -> i32 {
        if face >= self.faces.len() {
            return 0;
        }
        self.draw_face(c, face, x, y, s, color, false)
    }

    /// [`Fonts::face_draw`] leaning to the right: the italic of faces that
    /// have none of their own. Advances stay as they are.
    pub fn face_draw_slanted(&self, c: &mut Canvas, face: usize, x: i32, y: i32, s: &str, color: u32) -> i32 {
        if face >= self.faces.len() {
            return 0;
        }
        self.draw_face(c, face, x, y, s, color, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_face(&self, c: &mut Canvas, index: usize, x: i32, y: i32, s: &str, color: u32, slant: bool) -> i32 {
        let face = &self.faces[index];
        let base = y + face.ascent as i32;
        let sharp = self.sharp_face(index, c.scale());
        let mut pen = x;
        // How wide the last letter was: a vowel or an accent goes over its
        // middle.
        let mut last = 0;
        let rtl_text = rtl::has(s);
        let letters = self.letters(index, rtl_text);
        let mut letter = |ch: char| {
            let Some((g, place)) = self.glyph_in(index, letters, ch) else { return };
            if let Some((f, i)) = place {
                let sharp = f.sharp_face(i, c.scale());
                if rtl::mark(ch) || extra::accent(ch) {
                    f.glyph(c, sharp, ch, &g, (pen - last / 2 - g.x as i32 - g.w as i32 / 2, base), color, slant);
                    return;
                }
                f.glyph(c, sharp, ch, &g, (pen, base), color, slant);
                last = g.advance as i32;
                pen += last;
                return;
            }
            if g.emoji {
                let size = Self::emoji_size(face);
                if let Some(e) = crate::emoji::get() {
                    e.draw(c, ch, pen + 1, y + (face.line as i32 - size) / 2, size);
                }
            } else {
                self.glyph(c, sharp, ch, &g, (pen, base), color, slant);
            }
            last = g.advance as i32;
            pen += last;
        };
        if rtl_text {
            rtl::line(s).iter().for_each(|x| letter(x.ch));
        } else {
            s.chars().for_each(&mut letter);
        }
        pen - x
    }

    /// Draws one letter with its origin at `at` (in units): from the sharp
    /// face if there is one, else `g`.
    #[allow(clippy::too_many_arguments)]
    fn glyph(&self, c: &mut Canvas, sharp: Option<(&Fonts, &Face)>, ch: char, g: &Glyph, at: (i32, i32), color: u32, slant: bool) {
        let (pen, base) = at;
        if let Some((atlas, hi)) = sharp {
            if let Some(h) = Self::find(hi, ch) {
                if h.w > 0 {
                    if let Some(mask) = atlas.mask(&h) {
                        let k = c.scale();
                        let (x, top) = (pen * k + h.x as i32, base * k + h.y as i32);
                        if slant {
                            for (row, line) in mask.chunks_exact(h.w as usize).enumerate() {
                                let y = top + row as i32;
                                c.draw_mask_px(line, h.w as i32, 1, x + (base * k - y) / 5, y, color);
                            }
                        } else {
                            c.draw_mask_px(mask, h.w as i32, h.h as i32, x, top, color);
                        }
                    }
                }
                return;
            }
        }
        if g.w > 0 {
            if let Some(mask) = self.mask(g) {
                let (x, top) = (pen + g.x as i32, base + g.y as i32);
                if slant {
                    for (row, line) in mask.chunks_exact(g.w as usize).enumerate() {
                        let y = top + row as i32;
                        c.draw_mask(line, g.w as i32, 1, x + (base - y) / 5, y, color);
                    }
                } else {
                    c.draw_mask(mask, g.w as i32, g.h as i32, x, top, color);
                }
            }
        }
    }

    /// How big an emoji is in `face`: its pixel size (the size field of a
    /// web face keeps the style in its high bits).
    fn emoji_size(face: &Face) -> i32 {
        (face.size & 0x0FFF) as i32
    }

    /// The glyph the face itself has for `c`.
    fn exact(face: &Face, c: char) -> Option<Glyph> {
        face.glyphs.binary_search_by_key(&(c as u32), |g| g.code).ok().map(|i| face.glyphs[i])
    }

    fn find(face: &Face, c: char) -> Option<Glyph> {
        let c = match c {
            '\u{a0}' => ' ',
            c => c,
        };
        let pic = |advance: i32, emoji: bool| Glyph { code: c as u32, w: 0, h: 0, x: 0, y: 0, advance: advance.clamp(0, 255) as u8, data: 0, emoji };
        if crate::emoji::invisible(c) {
            return Some(pic(0, false));
        }
        Self::exact(face, c).or_else(|| crate::emoji::has(c).then(|| pic(Self::emoji_size(face) + 2, true))).or_else(|| {
            // A missing letter: try without its accent, else a question mark.
            let plain = match c {
                'á' | 'â' | 'ä' => 'a',
                'ê' | 'ë' => 'e',
                'í' | 'î' | 'ï' => 'i',
                'ó' | 'ô' | 'ö' => 'o',
                'ú' | 'û' | 'ü' => 'u',
                _ => '?',
            };
            Self::exact(face, plain)
        })
    }

    fn mask(&self, g: &Glyph) -> Option<&'static [u8]> {
        let start = self.data + g.data as usize;
        self.bytes.get(start..start + g.w as usize * g.h as usize)
    }

    /// Width of `s` in pixels.
    pub fn width(&self, font: Font, s: &str) -> i32 {
        let s = &*justlang::tr(s);
        self.measure(self.index(font), s)
    }

    /// Where the caret before the byte `at` of `s` is (after its last
    /// letter, at the end), from the left edge of `s`. In text from right
    /// to left that is the letter's right side.
    pub fn caret(&self, font: Font, s: &str, at: usize) -> i32 {
        if !rtl::has(s) {
            return self.width(font, &s[..at]);
        }
        let index = self.index(font);
        let letters = self.letters(index, true);
        let mut pen = 0;
        // The letter at `at`, or else the one before it: where it starts
        // and ends on the screen, and its direction.
        let mut best: Option<(usize, i32, i32, bool)> = None;
        for x in rtl::line(s) {
            let w = self.glyph_width(index, letters, x.ch);
            if x.at <= at && !rtl::mark(x.ch) && best.is_none_or(|b| x.at >= b.0) {
                best = Some((x.at, pen, pen + w, x.rtl));
            }
            pen += w;
        }
        match best {
            None => 0,
            // Before that letter or after it, on its left or its right.
            Some((i, left, right, rtl)) => {
                if (i == at) != rtl {
                    left
                } else {
                    right
                }
            }
        }
    }

    /// The byte of `s` whose [`caret`](Self::caret) is nearest to `x`.
    pub fn nearest(&self, font: Font, s: &str, x: i32) -> usize {
        let ends = s.char_indices().map(|(i, _)| i).chain(core::iter::once(s.len()));
        ends.min_by_key(|&i| (self.caret(font, s, i) - x).abs()).unwrap_or(0)
    }

    /// Width of one character.
    pub fn advance(&self, font: Font, c: char) -> i32 {
        self.face_advance(self.index(font), c)
    }

    /// Line height and ascent (distance from the top of a line to its
    /// baseline).
    pub fn metrics(&self, font: Font) -> (i32, i32) {
        let face = self.face(font);
        (face.line as i32, face.ascent as i32)
    }

    /// Draws `s` with its top-left corner at (`x`, `y`). Returns the width.
    pub fn draw(&self, c: &mut Canvas, font: Font, x: i32, y: i32, s: &str, color: u32) -> i32 {
        let s = &*justlang::tr(s);
        self.draw_face(c, self.index(font), x, y, s, color, false)
    }

    /// Draws `s` centred horizontally on `cx`.
    pub fn draw_centered(&self, c: &mut Canvas, font: Font, cx: i32, y: i32, s: &str, color: u32) {
        let s = &*justlang::tr(s);
        let w = self.width(font, s);
        self.draw(c, font, cx - w / 2, y, s, color);
    }

    /// `s` shortened with "…" to fit `max` pixels.
    pub fn fit(&self, font: Font, s: &str, max: i32) -> String {
        let s = &*justlang::tr(s);
        if self.width(font, s) <= max {
            return s.into();
        }
        let ell = self.width(font, "…");
        let mut out = String::new();
        let mut w = 0;
        for ch in s.chars() {
            let a = self.advance(font, ch);
            if w + a + ell > max {
                break;
            }
            w += a;
            out.push(ch);
        }
        out.push('…');
        out
    }

    /// Splits `s` into lines that fit `max` pixels, breaking at spaces
    /// (and inside words longer than a line).
    pub fn wrap(&self, font: Font, s: &str, max: i32) -> Vec<String> {
        let s = &*justlang::tr(s);
        let mut lines = Vec::new();
        for para in s.split('\n') {
            let mut line = String::new();
            let mut w = 0;
            for word in para.split(' ') {
                let ww = self.width(font, word);
                let space = if line.is_empty() { 0 } else { self.advance(font, ' ') };
                if w + space + ww <= max {
                    if !line.is_empty() {
                        line.push(' ');
                    }
                    line.push_str(word);
                    w += space + ww;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(core::mem::take(&mut line));
                    w = 0;
                }
                for ch in word.chars() {
                    let a = self.advance(font, ch);
                    if w + a > max && !line.is_empty() {
                        lines.push(core::mem::take(&mut line));
                        w = 0;
                    }
                    line.push(ch);
                    w += a;
                }
            }
            lines.push(line);
        }
        lines
    }

    /// Draws one glyph of the terminal font in a cell; false if the font
    /// lacks it.
    pub fn draw_cell_glyph(&self, c: &mut Canvas, x: i32, y: i32, ch: char, color: u32) -> bool {
        let index = self.index(Font::Mono);
        let base = y + self.faces[index].ascent as i32;
        // A Persian letter by itself: a cell knows nothing of its neighbours.
        let place = if rtl::ours(ch) {
            self.letters(index, true)
        } else if let Some(other) = extra::of(ch).filter(|_| Self::exact(&self.faces[index], ch).is_none()) {
            other.get().and_then(|f| self.beside(f, index))
        } else {
            None
        };
        let (from, index): (&Fonts, usize) = place.unwrap_or((self, index));
        let ch = if rtl::ours(ch) { rtl::alone(ch) } else { ch };
        let Some(g) = Self::exact(&from.faces[index], ch) else { return false };
        from.glyph(c, from.sharp_face(index, c.scale()), ch, &g, (x, base), color, false);
        true
    }
}
