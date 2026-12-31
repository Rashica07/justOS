//! Letters that are not in the system's atlas, in atlases of their own that
//! are read the first time a text needs them.

use crate::Fonts;
use alloc::boxed::Box;
use core::sync::atomic::{AtomicPtr, AtomicU8, Ordering};

/// Latin letters with any accent, Greek, Cyrillic and common signs.
pub static WORLD: Extra = Extra::new();

/// Chinese, Japanese, Korean, Hebrew, and the syllables of Thai, Hindi and
/// Bengali that the catalogs write as private code points
/// (tools/assets/gen_asia.py).
pub static ASIA: Extra = Extra::new();

/// One such atlas: the faces of the system's, in the same order.
pub struct Extra {
    atlas: AtomicPtr<Fonts>,
    /// Whether a text needed the atlas before it was there: [`NOT_YET`],
    /// [`WANTED`], [`TAKEN`].
    state: AtomicU8,
    /// See [`Extra::on_need`].
    loader: AtomicPtr<()>,
}

const NOT_YET: u8 = 0;
const WANTED: u8 = 1;
const TAKEN: u8 = 2;

impl Extra {
    pub const fn new() -> Extra {
        Extra { atlas: AtomicPtr::new(core::ptr::null_mut()), state: AtomicU8::new(NOT_YET), loader: AtomicPtr::new(core::ptr::null_mut()) }
    }

    /// `load` reads the atlas and installs it, the first time a text needs
    /// it: for programs, which can read files while they draw. (The kernel
    /// asks [`wanted`](Extra::wanted) after a frame instead.)
    pub fn on_need(&self, load: fn()) {
        self.loader.store(load as *mut (), Ordering::Release);
    }

    pub fn install(&self, f: Fonts) {
        // Never freed: text may be drawing with it.
        self.atlas.store(Box::into_raw(Box::new(f)), Ordering::Release);
    }

    /// The atlas, if it is there; else it is [`wanted`](Extra::wanted).
    pub(crate) fn get(&self) -> Option<&'static Fonts> {
        let p = self.atlas.load(Ordering::Acquire);
        if !p.is_null() {
            // SAFETY: set only from a leaked box, never freed.
            return Some(unsafe { &*p });
        }
        if self.state.compare_exchange(NOT_YET, WANTED, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            let f = self.loader.load(Ordering::Acquire);
            if !f.is_null() {
                // SAFETY: only `on_need` stores here, a `fn()`.
                unsafe { core::mem::transmute::<*mut (), fn()>(f)() };
                // SAFETY: as above.
                return unsafe { self.atlas.load(Ordering::Acquire).as_ref() };
            }
        }
        None
    }

    /// Did a text need the atlas while it was not there? True once: who
    /// asks reads it, installs it and draws again.
    pub fn wanted(&self) -> bool {
        self.state.compare_exchange(WANTED, TAKEN, Ordering::AcqRel, Ordering::Relaxed).is_ok()
    }
}

impl Default for Extra {
    fn default() -> Extra {
        Extra::new()
    }
}

/// May `c` be in [`WORLD`]'s atlas? (WORLD in tools/assets/gen_fonts.py.)
#[inline]
pub(crate) fn world(c: char) -> bool {
    matches!(c, '\u{A1}'..='\u{52F}' | '\u{1E00}'..='\u{1EFF}' | '\u{2010}'..='\u{27BF}')
}

/// May `c` be in [`ASIA`]'s atlas?
#[inline]
pub(crate) fn asia(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{5FF}' | '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7A3}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}' | '\u{100000}'..='\u{10FFFD}')
}

/// The atlas that has the letters the system's lacks, for `c`.
pub(crate) fn of(c: char) -> Option<&'static Extra> {
    if world(c) {
        Some(&WORLD)
    } else if asia(c) {
        Some(&ASIA)
    } else {
        None
    }
}

/// An accent written after its letter, as macOS writes them in file names:
/// it is drawn over (or under) that letter.
#[inline]
pub(crate) fn accent(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}')
}
