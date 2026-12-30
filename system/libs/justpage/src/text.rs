//! How wide text is, and which face draws it.

use crate::style::{Family, Style};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use core::cell::RefCell;
use justgfx::Fonts;

/// The style bits of a face in the atlas of web pages.
const BOLD: i32 = 0x1000;
const MONO: i32 = 0x2000;
const SERIF: i32 = 0x4000;

/// A face at a size, with the widths of the letters used most.
pub struct Face {
    pub index: usize,
    /// How much wider the text is than the face draws it.
    pub scale: f32,
    pub ascent: f32,
    pub descent: f32,
    ascii: [f32; 128],
}

pub struct Meter {
    pub fonts: Option<&'static Fonts>,
    faces: RefCell<BTreeMap<(i32, u32), Rc<Face>>>,
}

impl Meter {
    pub fn new(fonts: Option<&'static Fonts>) -> Meter {
        Meter { fonts, faces: RefCell::new(BTreeMap::new()) }
    }

    pub fn face(&self, s: &Style) -> Rc<Face> {
        let kind = match s.family {
            Family::Mono => MONO,
            Family::Serif => SERIF | if s.bold { BOLD } else { 0 },
            _ => i32::from(s.bold) * BOLD,
        };
        let size = s.size.max(1.0);
        if let Some(f) = self.faces.borrow().get(&(kind, size.to_bits())) {
            return f.clone();
        }
        let mut face = Face { index: 0, scale: 1.0, ascent: size * 0.95, descent: size * 0.25, ascii: [size * 0.5; 128] };
        if let Some(fonts) = self.fonts {
            let near = (0..fonts.face_count())
                .filter(|&f| fonts.face_size(f) & 0xF000 == kind)
                .min_by_key(|&f| ((fonts.face_size(f) & 0x0FFF) as f32 * 8.0 - size * 8.0).abs() as i32);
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
        let face = Rc::new(face);
        self.faces.borrow_mut().insert((kind, size.to_bits()), face.clone());
        face
    }

    pub fn letter(&self, f: &Face, c: char) -> f32 {
        if (c as u32) < 128 {
            return f.ascii[c as usize];
        }
        self.fonts.map_or(f.ascii[b'x' as usize], |fonts| fonts.face_advance(f.index, c) as f32 * f.scale)
    }

    pub fn width(&self, f: &Face, s: &Style, text: &str) -> f32 {
        let mut w = 0.0;
        let mut n = 0;
        if text.is_ascii() {
            for b in text.bytes() {
                w += f.ascii[b as usize & 127];
            }
            n = text.len();
        } else if let Some(fonts) = self.fonts.filter(|_| text.chars().any(|c| ('\u{590}'..='\u{8FF}').contains(&c))) {
            // Letters that join are as wide as they look together.
            w = fonts.face_width(f.index, text) as f32 * f.scale;
        } else {
            for c in text.chars() {
                w += self.letter(f, c);
                n += 1;
            }
        }
        w + n as f32 * s.letter
    }
}

/// How tall a line of text of this style is.
pub fn line_height(s: &Style, f: &Face) -> f32 {
    match s.line {
        crate::style::Line::Normal => f.ascent + f.descent,
        crate::style::Line::Px(v) => v,
        crate::style::Line::By(k) => k * s.size,
    }
}
