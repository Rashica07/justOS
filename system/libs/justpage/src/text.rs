//! How wide text is, and which face draws it: those the page brings, then
//! the system's own.

use crate::css::FontFace;
use crate::style::{Family, Style};
use crate::value;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use justfont::{Font, Mask, Place};
use justgfx::{Canvas, Fonts};

/// The style bits of a face in the atlas of web pages.
const BOLD: i32 = 0x1000;
const MONO: i32 = 0x2000;
const SERIF: i32 = 0x4000;

/// The typefaces of the system, read when a page needs them.
pub struct Own {
    read: fn(&str) -> Option<Vec<u8>>,
    kept: RefCell<BTreeMap<&'static str, Option<Rc<Font>>>>,
}

impl Own {
    /// `read` gives the file of `sans`, `serif`, `serif-bold` or `mono`.
    pub fn new(read: fn(&str) -> Option<Vec<u8>>) -> Own {
        Own { read, kept: RefCell::default() }
    }

    fn get(&self, name: &'static str) -> Option<Rc<Font>> {
        self.kept.borrow_mut().entry(name).or_insert_with(|| (self.read)(name).and_then(|d| Font::open(&d)).map(Rc::new)).clone()
    }
}

/// A letter of a typeface: which glyph, and how wide it is.
type Glyph = (u16, f32);

/// Not one of the first letters, which are kept in a row.
const LATER: Glyph = (u16::MAX, 0.0);

/// A typeface at a size and a weight.
struct Cut {
    font: Rc<Font>,
    place: Place,
    /// Pixels in a unit.
    k: f32,
    lean: f32,
    bold: f32,
    /// The letters it is for; none for all.
    ranges: Rc<[(u32, u32)]>,
    ascii: RefCell<[Glyph; 128]>,
    others: RefCell<BTreeMap<char, Glyph>>,
    masks: RefCell<BTreeMap<(u16, u8), Rc<Mask>>>,
}

fn among(ranges: &[(u32, u32)], c: char) -> bool {
    ranges.is_empty() || ranges.iter().any(|(a, b)| (*a..=*b).contains(&(c as u32)))
}

impl Cut {
    fn new(font: Rc<Font>, s: &Style, leans: bool, most: f32, ranges: Rc<[(u32, u32)]>) -> Cut {
        let mut want = Vec::new();
        let weight = f32::from(s.weight);
        want.push((*b"wght", weight));
        want.push((*b"opsz", s.size));
        for v in value::split(&s.variations, b',') {
            let mut w = v.split_whitespace();
            if let (Some(tag), Some(n)) = (w.next(), w.next().and_then(value::num)) {
                if let Ok(tag) = <[u8; 4]>::try_from(value::unquote(tag).as_bytes()) {
                    want.push((tag, n));
                }
            }
        }
        let most = font.axis(b"wght").map_or(most, |a| a.1);
        Cut {
            place: font.place(&want),
            k: s.size / font.units,
            lean: if s.italic && !leans { 0.2 } else { 0.0 },
            bold: if weight >= 600.0 && most < 600.0 { s.size / (24.0 + (s.size - 9.0).clamp(0.0, 27.0) * 0.3) } else { 0.0 },
            ranges,
            ascii: RefCell::new([LATER; 128]),
            others: RefCell::default(),
            masks: RefCell::default(),
            font,
        }
    }

    /// The glyph of `c`, if it has one.
    fn glyph(&self, c: char) -> Option<Glyph> {
        if !among(&self.ranges, c) {
            return None;
        }
        let at = c as usize;
        let known = if at < 128 { self.ascii.borrow()[at] } else { self.others.borrow().get(&c).copied().unwrap_or(LATER) };
        let g = if known.0 == u16::MAX {
            let mut n = self.font.glyph(c);
            if n == 0 && c == '\u{A0}' {
                n = self.font.glyph(' ');
            }
            let g = (n, if n == 0 { 0.0 } else { self.advance(n) });
            if at < 128 {
                self.ascii.borrow_mut()[at] = g;
            } else {
                self.others.borrow_mut().insert(c, g);
            }
            g
        } else {
            known
        };
        (g.0 != 0).then_some(g)
    }

    fn advance(&self, g: u16) -> f32 {
        self.font.advance(g, &self.place) * self.k
    }

    /// A glyph with its origin `x` pixels in, at `k` pixels per unit: how it
    /// covers them, and where its own first one is.
    fn mask(&self, g: u16, x: f32, k: i32) -> (Rc<Mask>, i32) {
        let whole = near_down(x);
        // A quarter of a pixel is as fine as the eye tells.
        let part = ((x - whole as f32) * 4.0) as u8 & 3;
        let key = (g, part | (k as u8) << 2);
        let mut masks = self.masks.borrow_mut();
        if masks.len() > 1500 {
            masks.clear();
        }
        let m = masks.entry(key).or_insert_with(|| Rc::new(justfont::mask(&self.font.outline(g, &self.place), self.k * k as f32, f32::from(part) / 4.0, self.lean, self.bold * k as f32)));
        (m.clone(), whole + m.x)
    }

    /// Draws a glyph with its origin at (`x`, `y`).
    fn draw(&self, c: &mut Canvas, g: u16, x: f32, y: i32, color: u32) {
        let k = c.scale();
        let (m, x) = self.mask(g, x * k as f32, k);
        if m.w > 0 {
            c.draw_mask_px(&m.cover, m.w, m.h, x, y * k + m.y, color);
        }
    }
}

fn near_down(v: f32) -> i32 {
    let i = v as i32;
    i - i32::from(v < i as f32)
}

/// A typeface of the page that a style asks for.
enum Piece {
    Here(Cut),
    /// Not fetched yet: where it is, and the letters it is for.
    Coming(Rc<str>, Rc<[(u32, u32)]>),
}

/// A face at a size, with the widths of the letters used most.
pub struct Face {
    pub index: usize,
    /// How much wider the text is than the face draws it.
    pub scale: f32,
    pub ascent: f32,
    pub descent: f32,
    /// Space between lines the typeface wants.
    gap: f32,
    ascii: [f32; 128],
    pieces: Vec<Piece>,
    /// The page has typefaces for it.
    pub brought: bool,
}

/// A part of a text: a glyph of a typeface, or a letter of the atlas.
enum Part<'a> {
    Glyph(&'a Cut, u16),
    Letter(char),
}

/// What a face is made for: kind, size, weight, slant, names, variations.
type Key = (i32, u32, u16, bool, Rc<str>, Rc<str>);

pub struct Meter {
    pub fonts: Option<&'static Fonts>,
    pub own: Option<Rc<Own>>,
    web: Vec<FontFace>,
    /// The typefaces of the page that came: none for those that are broken.
    files: BTreeMap<Rc<str>, Option<Rc<Font>>>,
    missing: RefCell<Vec<Rc<str>>>,
    faces: RefCell<BTreeMap<Key, Rc<Face>>>,
}

impl Meter {
    pub fn new(fonts: Option<&'static Fonts>) -> Meter {
        Meter { fonts, own: None, web: Vec::new(), files: BTreeMap::new(), missing: RefCell::default(), faces: RefCell::default() }
    }

    /// The typefaces the stylesheets bring. True when they are others than
    /// before.
    pub fn typefaces(&mut self, web: Vec<FontFace>) -> bool {
        let new = web != self.web;
        if new {
            self.web = web;
            self.faces.borrow_mut().clear();
        }
        new
    }

    /// The files of typefaces that text needed and are not here.
    pub fn wanted(&self) -> Vec<String> {
        core::mem::take(&mut *self.missing.borrow_mut()).iter().map(|u| String::from(&**u)).collect()
    }

    pub fn put(&mut self, url: &str, data: &[u8]) {
        self.files.insert(Rc::from(url), Font::open(data).map(Rc::new));
        self.faces.borrow_mut().clear();
    }

    /// The typefaces of the page for `s`, best first; and whether it has
    /// any of these names.
    fn pieces(&self, s: &Style) -> (Vec<Piece>, bool) {
        let mut out = Vec::new();
        let mut brought = false;
        if self.web.is_empty() {
            return (out, false);
        }
        for name in value::split(&s.fonts, b',') {
            let name = value::unquote(name).to_ascii_lowercase();
            let far = |f: &FontFace| {
                let w = s.weight;
                let off = if (f.weight.0..=f.weight.1).contains(&w) {
                    0
                } else if w < 400 || w > 500 {
                    // Lighter for light text, heavier for heavy.
                    let (near, other) = if w < 400 { (f.weight.1 < w, 1000) } else { (f.weight.0 > w, 1000) };
                    f.weight.0.abs_diff(w).min(f.weight.1.abs_diff(w)) + if near { 0 } else { other }
                } else if (400..=500).contains(&f.weight.0) {
                    f.weight.0.abs_diff(w)
                } else if f.weight.1 < w {
                    500 + w - f.weight.1
                } else {
                    1500 + f.weight.0 - w
                };
                (f.italic != s.italic, off)
            };
            let Some(best) = self.web.iter().filter(|f| f.name == name).min_by_key(|f| far(f)) else { continue };
            let (best, italic) = (best.weight, best.italic);
            // Later ones come before.
            for f in self.web.iter().rev().filter(|f| f.name == name && f.weight == best && f.italic == italic) {
                brought = true;
                for url in &f.urls {
                    match self.files.get(url) {
                        Some(Some(font)) => out.push(Piece::Here(Cut::new(font.clone(), s, italic, f32::from(best.1), f.ranges.clone()))),
                        Some(None) => continue,
                        None => out.push(Piece::Coming(url.clone(), f.ranges.clone())),
                    }
                    break;
                }
            }
        }
        (out, brought)
    }

    fn system(&self, s: &Style) -> Option<Cut> {
        let own = self.own.as_ref()?;
        let bold = s.weight >= 600;
        let (name, most) = match s.family {
            Family::Mono => ("mono", 400.0),
            Family::Serif if bold => ("serif-bold", 700.0),
            Family::Serif => ("serif", 400.0),
            _ => ("sans", 400.0),
        };
        Some(Cut::new(own.get(name)?, s, false, most, Rc::from([])))
    }

    pub fn face(&self, s: &Style) -> Rc<Face> {
        let kind = match s.family {
            Family::Mono => MONO,
            Family::Serif => SERIF | if s.bold { BOLD } else { 0 },
            _ => i32::from(s.bold) * BOLD,
        };
        let size = s.size.max(1.0);
        let key = (kind, size.to_bits(), s.weight, s.italic, if self.web.is_empty() { Rc::default() } else { s.fonts.clone() }, s.variations.clone());
        if let Some(f) = self.faces.borrow().get(&key) {
            return f.clone();
        }
        let mut face = Face { index: 0, scale: 1.0, ascent: size * 0.95, descent: size * 0.25, gap: 0.0, ascii: [size * 0.5; 128], pieces: Vec::new(), brought: false };
        if let Some(fonts) = self.fonts {
            let far = |f: usize| ((fonts.face_size(f) & 0x0FFF) as f32 * 8.0 - size * 8.0).abs() as i32;
            let near = (0..fonts.face_count()).min_by_key(|&f| (fonts.face_size(f) & 0xF000 != kind, far(f)));
            if let Some(f) = near {
                let drawn = (fonts.face_size(f) & 0x0FFF) as f32;
                let (line, ascent) = fonts.face_metrics(f);
                let k = size / drawn;
                face.index = f;
                // Close sizes are drawn with the widths of the face.
                face.scale = if (size - drawn).abs() < 0.75 { 1.0 } else { k };
                face.ascent = ascent as f32 * k;
                face.descent = (line - ascent) as f32 * k;
                for (i, w) in face.ascii.iter_mut().enumerate() {
                    *w = if i < 32 { 0.0 } else { fonts.face_advance(f, i as u8 as char) as f32 * face.scale };
                }
            }
        }
        (face.pieces, face.brought) = self.pieces(s);
        face.pieces.extend(self.system(s).map(Piece::Here));
        // The first that has a space says how tall lines are.
        let first = face.pieces.iter().find_map(|p| match p {
            Piece::Here(c) if among(&c.ranges, ' ') => Some(c),
            _ => None,
        });
        if let Some(c) = first {
            let round = |v: f32| near_down(v * c.k + 0.5) as f32;
            (face.ascent, face.descent, face.gap) = (round(c.font.ascent), round(c.font.descent), round(c.font.gap));
        }
        let face = Rc::new(face);
        let mut faces = self.faces.borrow_mut();
        if faces.len() > 300 {
            faces.clear();
        }
        faces.insert(key, face.clone());
        face
    }

    /// The typeface that has `c`; one that is not here is asked for.
    fn find<'a>(&self, f: &'a Face, c: char) -> Option<(&'a Cut, Glyph)> {
        for p in &f.pieces {
            match p {
                Piece::Here(cut) => {
                    if let Some(g) = cut.glyph(c) {
                        return Some((cut, g));
                    }
                }
                Piece::Coming(url, ranges) if among(ranges, c) => {
                    let mut m = self.missing.borrow_mut();
                    if !m.contains(url) {
                        m.push(url.clone());
                    }
                }
                Piece::Coming(..) => {}
            }
        }
        None
    }

    fn atlas(&self, f: &Face, c: char) -> f32 {
        if (c as u32) < 128 {
            return f.ascii[c as usize];
        }
        self.fonts.map_or(f.ascii[b'x' as usize], |fonts| fonts.face_advance(f.index, c) as f32 * f.scale)
    }

    pub fn letter(&self, f: &Face, c: char) -> f32 {
        if c < ' ' {
            return 0.0;
        }
        self.find(f, c).map_or_else(|| self.atlas(f, c), |(_, g)| g.1)
    }

    /// Goes through `text` part by part, telling where each goes; how wide
    /// it is all together.
    fn shape<'a>(&self, f: &'a Face, s: &Style, text: &str, word: f32, mut each: impl FnMut(f32, Part<'a>)) -> f32 {
        let mut at = 0.0;
        let mut row: Vec<(u16, f32)> = Vec::new();
        let mut of: Option<&Cut> = None;
        let mut flush = |cut: Option<&'a Cut>, row: &mut Vec<(u16, f32)>, at: &mut f32| {
            let Some(cut) = cut else { return };
            let ids: Vec<u16> = if s.letter == 0.0 && cut.font.joins() { row.iter().map(|g| g.0).collect() } else { Vec::new() };
            let kerns = cut.font.kerns();
            let (mut i, mut last) = (0, 0);
            while i < row.len() {
                let (mut g, mut w) = row[i];
                let mut n = 1;
                if let Some((joined, k)) = ids.get(i..).and_then(|r| cut.font.join(r)) {
                    (g, n) = (joined, k);
                    w = cut.advance(joined);
                }
                if kerns && last != 0 {
                    *at += cut.font.kern(last, g) * cut.k;
                }
                each(*at, Part::Glyph(cut, g));
                *at += w + s.letter;
                last = g;
                i += n;
            }
            row.clear();
        };
        // Those the atlas draws, when the rest is done.
        let mut letters: Vec<(f32, char)> = Vec::new();
        for c in text.chars().filter(|c| *c >= ' ') {
            match self.find(f, c) {
                Some((cut, g)) => {
                    if !of.is_some_and(|o| core::ptr::eq(o, cut)) {
                        flush(of, &mut row, &mut at);
                        of = Some(cut);
                    }
                    row.push((g.0, g.1 + if c == ' ' { word } else { 0.0 }));
                }
                None => {
                    flush(of.take(), &mut row, &mut at);
                    letters.push((at, c));
                    at += self.atlas(f, c) + s.letter;
                }
            }
        }
        flush(of, &mut row, &mut at);
        for (x, c) in letters {
            each(x, Part::Letter(c));
        }
        at
    }

    pub fn width(&self, f: &Face, s: &Style, text: &str) -> f32 {
        // Letters that join are as wide as they look together.
        if let Some(fonts) = self.fonts.filter(|_| !text.is_ascii() && text.chars().any(|c| ('\u{590}'..='\u{8FF}').contains(&c))) {
            return fonts.face_width(f.index, text) as f32 * f.scale + text.chars().count() as f32 * s.letter;
        }
        if !f.pieces.is_empty() {
            return self.shape(f, s, text, 0.0, |_, _| {});
        }
        text.chars().map(|c| self.atlas(f, c) + s.letter).sum()
    }

    /// The letters of `text` as they cover pixels, from `x` on: each with
    /// where it goes, from the baseline. Those of the atlas, and where they
    /// start, come back.
    pub fn masks(&self, s: &Style, f: &Face, text: &str, x: f32, mut each: impl FnMut(Rc<Mask>, i32)) -> Vec<(f32, char)> {
        let mut rest = Vec::new();
        self.shape(f, s, text, s.word, |at, p| match p {
            Part::Glyph(cut, g) => {
                let (m, x) = cut.mask(g, x + at, 1);
                each(m, x);
            }
            Part::Letter(c) => rest.push((x + at, c)),
        });
        rest
    }

    /// The outlines of `text`: each with where it starts, pixels in a unit
    /// of it, how it leans and how much thicker it is to be.
    pub fn outlines(&self, s: &Style, f: &Face, text: &str, mut each: impl FnMut(&[justfont::Op], f32, f32, f32, f32)) -> Vec<(f32, char)> {
        let mut rest = Vec::new();
        self.shape(f, s, text, s.word, |at, p| match p {
            Part::Glyph(cut, g) => each(&cut.font.outline(g, &cut.place), at, cut.k, cut.lean, cut.bold),
            Part::Letter(c) => rest.push((at, c)),
        });
        rest
    }

    /// Draws one letter of the atlas, its baseline at `y`.
    pub fn letter_on(&self, c: &mut Canvas, f: &Face, (x, y): (i32, i32), letter: char, color: u32) {
        if let Some(fonts) = self.fonts {
            fonts.face_draw(c, f.index, x, y - fonts.face_metrics(f.index).1, letter.encode_utf8(&mut [0; 4]), color);
        }
    }

    /// Draws `text` with its baseline at `y`.
    pub fn draw(&self, c: &mut Canvas, s: &Style, f: &Face, text: &str, (x, y): (f32, f32), color: u32) {
        let base = near_down(y + 0.5);
        let atlas = |c: &mut Canvas, x: f32, t: &str| {
            let Some(fonts) = self.fonts else { return };
            let (x, top) = (near_down(x + 0.5), base - fonts.face_metrics(f.index).1);
            if s.italic {
                fonts.face_draw_slanted(c, f.index, x, top, t, color);
            } else {
                fonts.face_draw(c, f.index, x, top, t, color);
            }
        };
        let joined = !text.is_ascii() && text.chars().any(|ch| matches!(ch, '\u{590}'..='\u{8FF}' | '\u{200D}' | '\u{FE0F}'));
        if joined || f.pieces.is_empty() && f.scale == 1.0 && s.letter == 0.0 && s.word == 0.0 {
            atlas(c, x, text);
            return;
        }
        let mut one = [0; 4];
        self.shape(f, s, text, s.word, |at, p| match p {
            Part::Glyph(cut, g) => cut.draw(c, g, x + at, base, color),
            Part::Letter(ch) => atlas(c, x + at, ch.encode_utf8(&mut one)),
        });
    }
}

/// How tall a line of text of this style is.
pub fn line_height(s: &Style, f: &Face) -> f32 {
    match s.line {
        crate::style::Line::Normal => f.ascent + f.descent + f.gap,
        crate::style::Line::Px(v) => v,
        crate::style::Line::By(k) => k * s.size,
    }
}
