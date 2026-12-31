//! The type of just UI: Allo, the system font, at the sizes
//! and weights the system's atlas holds (`tools/assets/gen_fonts.py`).

use alloc::string::String;
use justgfx::{Canvas, Font, Fonts};

/// How heavy the type is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    /// 400.
    Regular,
    /// 450–500.
    Medium,
    /// 560–600 (just UI's 600, 700 and 800 all come here).
    Bold,
}

impl Weight {
    /// From the names of justScript's `weight`.
    pub fn named(name: &str) -> Weight {
        match name {
            "regular" | "normal" | "light" | "thin" => Weight::Regular,
            "medium" => Weight::Medium,
            _ => Weight::Bold,
        }
    }

    fn rank(self) -> i32 {
        match self {
            Weight::Regular => 0,
            Weight::Medium => 1,
            Weight::Bold => 2,
        }
    }
}

/// The faces of the atlas by weight: (size, face).
const FACES: [(Weight, i32, Font); 20] = [
    (Weight::Regular, 12, Font::Small),
    (Weight::Regular, 14, Font::Body),
    (Weight::Regular, 16, Font::Text16),
    (Weight::Regular, 17, Font::Text17),
    (Weight::Regular, 20, Font::Text20),
    (Weight::Regular, 24, Font::Text24),
    (Weight::Regular, 30, Font::Text30),
    (Weight::Medium, 13, Font::Label13),
    (Weight::Medium, 15, Font::Title15),
    (Weight::Medium, 18, Font::Heading),
    (Weight::Medium, 22, Font::Display),
    (Weight::Medium, 32, Font::Title),
    (Weight::Bold, 11, Font::Caps),
    (Weight::Bold, 13, Font::Strong13),
    (Weight::Bold, 14, Font::Strong),
    (Weight::Bold, 15, Font::Strong15),
    (Weight::Bold, 16, Font::Strong16),
    (Weight::Bold, 18, Font::Strong18),
    (Weight::Bold, 20, Font::Strong20),
    (Weight::Bold, 22, Font::Strong22),
];

/// The face nearest to `size` units in `weight`: a face of the next weight
/// wins when it is much closer in size (there is no bold at 32).
pub fn font(size: i32, weight: Weight) -> Font {
    let mut best = (i32::MAX, Font::Body);
    for (w, s, f) in FACES {
        // Twice the size difference, plus 5 for each step of weight; on a
        // tie the larger face.
        let score = 2 * (s - size).abs() + 5 * (w.rank() - weight.rank()).abs() - i32::from(s > size);
        if score < best.0 {
            best = (score, f);
        }
    }
    best.1
}

/// Draws `s` with `spacing` extra units after each letter (the uppercase
/// captions of just UI); returns the width.
pub fn draw_spaced(fonts: &Fonts, c: &mut Canvas, font: Font, x: i32, y: i32, s: &str, spacing: i32, color: u32) -> i32 {
    // Arabic letters join their neighbours: a word is not spaced out.
    if justgfx::rtl::has(s) {
        fonts.draw(c, font, x, y, s, color);
        return fonts.width(font, s);
    }
    let mut pen = x;
    let mut buf = [0u8; 4];
    for ch in s.chars() {
        fonts.draw(c, font, pen, y, ch.encode_utf8(&mut buf), color);
        pen += fonts.advance(font, ch) + spacing;
    }
    (pen - x - spacing).max(0)
}

/// The width of [`draw_spaced`]'s text.
pub fn spaced_width(fonts: &Fonts, font: Font, s: &str, spacing: i32) -> i32 {
    let n = if justgfx::rtl::has(s) { 1 } else { s.chars().count() as i32 };
    (fonts.width(font, s) + spacing * (n - 1)).max(0)
}

/// `s` in capitals.
pub fn upper(s: &str) -> String {
    s.chars().flat_map(char::to_uppercase).collect()
}

/// The line height of a face.
pub fn line(fonts: &Fonts, font: Font) -> i32 {
    fonts.metrics(font).0
}
