//! Text, drawn from the anti-aliased glyph atlas in `assets/fonts.bin`
//! (rendered at build time by `tools/assets/gen_fonts.py`), through
//! [`justgfx::Fonts`].

use super::gfx::Canvas;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
pub use justgfx::Font;
use core::sync::atomic::{AtomicPtr, Ordering};
use justgfx::Fonts;

static ATLAS: &[u8] = include_bytes!("../../assets/fonts.bin");
/// The same faces at twice the size, for two pixels per unit (gzipped:
/// unpacked only on such a screen).
static SHARP: &[u8] = include_bytes!("../../assets/fonts@2x.bin.gz");

/// The parsed atlas, once read: never freed (the sharp faces replace it
/// with a copy that has them, see [`load_sharp`]). Drawing takes no lock.
static FACES: AtomicPtr<Fonts> = AtomicPtr::new(core::ptr::null_mut());

/// The atlas, to measure and draw with (and for [`justkit::Kit`]).
pub fn all() -> &'static Fonts {
    let p = FACES.load(Ordering::Acquire);
    if !p.is_null() {
        // SAFETY: set only from a leaked box, never freed.
        return unsafe { &*p };
    }
    let fresh = Box::into_raw(Box::new(Fonts::parse(ATLAS).expect("bad font atlas")));
    match FACES.compare_exchange(core::ptr::null_mut(), fresh, Ordering::AcqRel, Ordering::Acquire) {
        // SAFETY: just leaked.
        Ok(_) => unsafe { &*fresh },
        Err(other) => {
            // Another processor parsed it first: drop this copy.
            // SAFETY: `fresh` is ours, never shared.
            drop(unsafe { Box::from_raw(fresh) });
            // SAFETY: as above.
            unsafe { &*other }
        }
    }
}

fn with<T>(f: impl FnOnce(&Fonts) -> T) -> T {
    f(all())
}

/// Unpacks the sharp faces (once): from now on text on canvases with two
/// pixels per unit uses them.
pub fn load_sharp() {
    if all().has_sharp() {
        return;
    }
    let Some(atlas) = justzip::gunzip(SHARP).and_then(|raw| Fonts::parse(Box::leak(raw.into_boxed_slice()))) else {
        crate::warn!("gui", "bad sharp font atlas");
        return;
    };
    let mut fonts = Fonts::parse(ATLAS).expect("bad font atlas");
    fonts.set_sharp(atlas);
    // The old atlas stays (something may be drawing with it).
    FACES.store(Box::into_raw(Box::new(fonts)), Ordering::Release);
}

/// Runs `f` with the parsed atlas (for many measurements at once).
pub fn fonts<T>(f: impl FnOnce(&Fonts) -> T) -> T {
    with(f)
}

/// Width of `s` in pixels.
pub fn width(font: Font, s: &str) -> i32 {
    with(|f| f.width(font, s))
}

/// Line height and ascent (distance from the top of a line to its baseline).
pub fn metrics(font: Font) -> (i32, i32) {
    with(|f| f.metrics(font))
}

/// Draws `s` with its top-left corner at (`x`, `y`). Returns the width.
pub fn draw(c: &mut Canvas, font: Font, x: i32, y: i32, s: &str, color: u32) -> i32 {
    with(|f| f.draw(c, font, x, y, s, color))
}

/// Draws `s` centred horizontally on `cx`.
pub fn draw_centered(c: &mut Canvas, font: Font, cx: i32, y: i32, s: &str, color: u32) {
    with(|f| f.draw_centered(c, font, cx, y, s, color))
}

/// Draws `s` so that it ends at `right`.
pub fn draw_right(c: &mut Canvas, font: Font, right: i32, y: i32, s: &str, color: u32) {
    with(|f| {
        let w = f.width(font, s);
        f.draw(c, font, right - w, y, s, color);
    })
}

/// `s` shortened with "…" to fit `max` pixels.
pub fn fit(font: Font, s: &str, max: i32) -> String {
    with(|f| f.fit(font, s, max))
}

/// `s` broken into lines of at most `max` pixels.
pub fn wrap(font: Font, s: &str, max: i32) -> Vec<String> {
    with(|f| f.wrap(font, s, max))
}

/// Width of one character.
pub fn advance(font: Font, c: char) -> i32 {
    with(|f| f.advance(font, c))
}

/// Draws one glyph of the terminal font in a cell; false if the font lacks it.
pub fn draw_cell_glyph(c: &mut Canvas, x: i32, y: i32, ch: char, color: u32) -> bool {
    with(|f| f.draw_cell_glyph(c, x, y, ch, color))
}

/// Where the caret before the byte `at` of `s` is, from its left edge.
pub fn caret(font: Font, s: &str, at: usize) -> i32 {
    with(|f| f.caret(font, s, at))
}

/// The byte of `s` whose caret is nearest to `x`.
pub fn nearest(font: Font, s: &str, x: i32) -> usize {
    with(|f| f.nearest(font, s, x))
}
