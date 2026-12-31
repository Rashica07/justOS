//! The letters that are not in the system's atlas, for all text: gzipped
//! font atlases in `sys:/system/gui` with the faces of the system's (made
//! by `tools/assets/gen_fonts.py`), each read the first time a text needs
//! it ([`Extra::wanted`], [`Extra::on_need`]).

use alloc::boxed::Box;
use alloc::vec::Vec;
use justgfx::extra::{Extra, ASIA, WORLD};
use justgfx::rtl::LETTERS;
use justgfx::Fonts;

/// One of the atlases.
pub struct Set {
    /// Where it is, without the volume.
    pub path: &'static str,
    /// The same at twice the size, for screens with two pixels per unit.
    pub sharp_path: &'static str,
    pub extra: &'static Extra,
}

/// Persian and Arabic.
pub static PERSIAN: Set = Set { path: "/system/gui/persian.bin", sharp_path: "/system/gui/persian@2x.bin", extra: &LETTERS };
/// Latin with any accent, Greek, Cyrillic, common signs.
pub static OTHERS: Set = Set { path: "/system/gui/world.bin", sharp_path: "/system/gui/world@2x.bin", extra: &WORLD };

/// Chinese, Japanese, Korean, Hebrew, Thai, Hindi and Bengali. There is no
/// sharper file: on screens with two pixels per unit it is stretched.
pub static EAST: Set = Set { path: "/system/gui/asia.bin", sharp_path: "/system/gui/asia@2x.bin", extra: &ASIA };

impl Set {
    /// Installs the letters from the two files, as `file` reads them;
    /// without the second they are stretched. False if the first is not an
    /// atlas.
    pub fn load(&self, file: impl Fn(&str) -> Option<Vec<u8>>) -> bool {
        let read =
            |path: &str| file(path).and_then(|gz| justzip::gunzip(&gz)).and_then(|raw| Fonts::parse(Box::leak(raw.into_boxed_slice())));
        let Some(mut fonts) = read(self.path) else { return false };
        if let Some(sharp) = read(self.sharp_path) {
            fonts.set_sharp(sharp);
        }
        self.extra.install(fonts);
        true
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use justgfx::{Canvas, Font};

    /// The pixels of `text` as the system draws it.
    fn drawn(fonts: &Fonts, font: Font, text: &str) -> Vec<u32> {
        let mut c = Canvas::new(120, 60, 0);
        fonts.draw(&mut c, font, 4, 4, text, 0xFFFF_FFFF);
        c.px
    }

    #[test]
    fn east_asian_letters_and_shaped_syllables_are_drawn() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
        let read = |path: &str| std::fs::read(path).ok();
        let fonts = Fonts::parse(include_bytes!("../../../kernel/assets/fonts.bin")).expect("the system's atlas");
        assert!(EAST.load(|p| read(&std::format!("{root}/rootfs{p}"))));
        // Chinese, kana, Hangul, Hebrew, and Thai's first syllable.
        for font in [Font::Body, Font::Small, Font::Title, Font::Caps] {
            for l in ["中", "語", "あ", "한", "ש", "\u{100000}"] {
                assert!(drawn(&fonts, font, l) != drawn(&fonts, font, "?"), "{l}, {}", font as u32);
            }
        }
    }

    #[test]
    fn letters_the_system_lacks_come_from_the_other_atlas() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
        let read = |path: &str| std::fs::read(path).ok();
        let fonts = Fonts::parse(include_bytes!("../../../kernel/assets/fonts.bin")).expect("the system's atlas");
        let letters = ["Ж", "д", "Ω", "λ", "ń", "ř", "ğ", "ệ"];
        for font in [Font::Body, Font::Strong, Font::Title, Font::Mono] {
            for l in letters {
                assert!(drawn(&fonts, font, l) == drawn(&fonts, font, "?"), "{l} before, {}", font as u32);
            }
        }
        let e = fonts.width(Font::Body, "e");
        assert!(OTHERS.extra.wanted());
        assert!(OTHERS.load(|p| read(&std::format!("{root}/rootfs{p}"))));
        for font in [Font::Body, Font::Strong, Font::Title, Font::Mono] {
            for l in letters {
                assert!(drawn(&fonts, font, l) != drawn(&fonts, font, "?"), "{l} after, {}", font as u32);
            }
        }
        // An accent after its letter goes over it, and takes no room.
        assert_eq!(fonts.width(Font::Body, "e\u{301}"), e);
        assert!(drawn(&fonts, Font::Body, "e\u{301}") != drawn(&fonts, Font::Body, "e"));
    }
}
