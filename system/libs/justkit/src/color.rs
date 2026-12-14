//! The palette of just UI (`src/styles` of github.com/justapps-it/justUi),
//! as `0xAARRGGBB`: the dark glass of justOS, white text, white pills and
//! translucent white surfaces. just UI is dark; the light theme turns
//! it over: dark text, black pills, translucent black surfaces on light
//! glass. The constants below are the dark theme's; the functions
//! ([`text`], [`fg`]...) follow the theme in use where [`themed`] says it
//! applies (inside windows: the dock and the bar stay dark).

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static LIGHT: AtomicBool = AtomicBool::new(false);
static THEMED: AtomicBool = AtomicBool::new(false);
static ACCENT: AtomicU32 = AtomicU32::new(0);

/// The accent chosen (`0xRRGGBB`), or 0 for none: then just UI's own,
/// white pills in the dark theme and black ones in the light.
pub fn set_accent(rgb: u32) {
    ACCENT.store(rgb & 0x00FF_FFFF, Ordering::Relaxed);
}

/// The accent chosen, opaque, if there is one.
#[inline]
pub fn accent_chosen() -> Option<u32> {
    match ACCENT.load(Ordering::Relaxed) {
        0 => None,
        c => Some(0xFF00_0000 | c),
    }
}

/// The colour of what is chosen or done: primary buttons, switches that
/// are on, the row selected. [`text`] without an accent.
#[inline]
pub fn accent() -> u32 {
    accent_chosen().unwrap_or_else(text)
}

/// What is drawn on [`accent`].
#[inline]
pub fn on_accent() -> u32 {
    match accent_chosen() {
        Some(c) => on(c),
        None => ink(),
    }
}

/// The theme chosen: light (true) or dark.
pub fn set_light(on: bool) {
    LIGHT.store(on, Ordering::Relaxed);
}

/// Is the light theme chosen (whether or not it applies here)?
pub fn light_chosen() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// Whether what is drawn now follows the theme (true inside windows) or
/// stays dark; returns what it was, to put back.
pub fn themed(on: bool) -> bool {
    THEMED.swap(on, Ordering::Relaxed)
}

/// Is what is drawn now light?
#[inline]
pub fn light() -> bool {
    LIGHT.load(Ordering::Relaxed) && THEMED.load(Ordering::Relaxed)
}

/// The foreground at `pct` percent: white on dark, black on light (a
/// little weaker: black weighs more on white).
#[inline]
pub fn fg(pct: u32) -> u32 {
    if light() {
        black(pct * 3 / 4)
    } else {
        white(pct)
    }
}

/// [`fg`] in thousandths.
#[inline]
pub fn fg_pm(pm: u32) -> u32 {
    if light() {
        black((pm * 3 / 4 + 5) / 10)
    } else {
        white_permille(pm)
    }
}

/// Text: white, or near black.
#[inline]
pub fn text() -> u32 {
    if light() {
        rgb(0x1D1D1F)
    } else {
        TEXT
    }
}

/// What is drawn on a [`text`]-coloured pill.
#[inline]
pub fn ink() -> u32 {
    if light() {
        TEXT
    } else {
        INK
    }
}

/// Grey text (#888 / #6e6e73).
#[inline]
pub fn muted() -> u32 {
    if light() {
        rgb(0x6E6E73)
    } else {
        MUTED
    }
}

/// Faint marks (#666 / #a1a1a6).
#[inline]
pub fn faint() -> u32 {
    if light() {
        rgb(0xA1A1A6)
    } else {
        FAINT
    }
}

/// Text of rows (#ccc / #3a3a3c).
#[inline]
pub fn dim() -> u32 {
    if light() {
        rgb(0x3A3A3C)
    } else {
        DIM
    }
}

/// Secondary button text (#eee / #1d1d1f).
#[inline]
pub fn soft() -> u32 {
    if light() {
        rgb(0x2C2C2E)
    } else {
        SOFT
    }
}

/// The track of a switch that is off.
#[inline]
pub fn knob() -> u32 {
    if light() {
        rgb(0xD1D1D6)
    } else {
        KNOB
    }
}

/// Text fields: black 45 %, or white on light glass.
#[inline]
pub fn field() -> u32 {
    if light() {
        rgba(255, 255, 255, 190)
    } else {
        FIELD
    }
}

/// The active pill of a ButtonGroup.
#[inline]
pub fn selected() -> u32 {
    if let Some(c) = accent_chosen() {
        return alpha(c, if light() { 22 } else { 38 });
    }
    if light() {
        black(10)
    } else {
        SELECTED
    }
}

/// A colour from its channels.
pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    (a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// An opaque colour from `0xRRGGBB`.
pub const fn rgb(c: u32) -> u32 {
    c | 0xFF00_0000
}

/// White at `pct` percent.
pub const fn white(pct: u32) -> u32 {
    alpha(0xFFFF_FFFF, pct)
}

/// Black at `pct` percent.
pub const fn black(pct: u32) -> u32 {
    alpha(0, pct)
}

/// White at an opacity in thousandths (the half percents of just UI:
/// 3.5 % is `white_permille(35)`).
pub const fn white_permille(pm: u32) -> u32 {
    let a = (pm * 255 + 500) / 1000;
    (if a > 255 { 255 } else { a }) << 24 | 0x00FF_FFFF
}

/// `c` with its opacity set to `pct` percent.
pub const fn alpha(c: u32, pct: u32) -> u32 {
    let a = (pct * 255 + 50) / 100;
    (if a > 255 { 255 } else { a }) << 24 | (c & 0x00FF_FFFF)
}

/// `c` with its opacity multiplied by `pct` percent (a disabled control
/// fades to 40 %).
pub const fn fade(c: u32, pct: u32) -> u32 {
    let a = (c >> 24) * pct / 100;
    a << 24 | (c & 0x00FF_FFFF)
}

/// Between `a` (`t` = 0) and `b` (`t` = 255), opacity included.
pub fn mix(a: u32, b: u32, t: u32) -> u32 {
    let t = t.min(255);
    let ch = |shift: u32| {
        let (x, y) = ((a >> shift) & 0xFF, (b >> shift) & 0xFF);
        ((x * (255 - t) + y * t + 127) / 255) << shift
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// Window body, the glass the compositor blurs: rgba(16, 18, 26, .68).
pub const GLASS: u32 = rgba(16, 18, 26, 173);
pub const GLASS_INACTIVE: u32 = rgba(16, 18, 26, 199);
/// Opaque stand-in for the glass where nothing blurs behind it.
pub const WINDOW: u32 = rgba(24, 26, 34, 255);
/// The content panel on the glass: MainContent, rgba(12, 14, 20, .68).
pub const CONTENT: u32 = rgba(12, 14, 20, 173);
/// Border of glass panels: white at 12 %.
pub const CONTENT_BORDER: u32 = white(12);
/// Highlight along the top edge of glass panels: white at 18 %.
pub const HIGHLIGHT: u32 = white(18);
/// The sidebar of a split view: rgba(16, 18, 26, .68).
pub const SIDEBAR: u32 = rgba(16, 18, 26, 173);
/// GlassPanel, tooltips, menus and toasts: `--glass-bg`, rgba(16, 18, 26, .85).
pub const POPUP: u32 = rgba(16, 18, 26, 217);
/// SidePanel: rgba(24, 24, 28, .74) docked, rgba(14, 16, 22, .94) as a sheet.
pub const DRAWER: u32 = rgba(24, 24, 28, 189);
pub const SHEET: u32 = rgba(14, 16, 22, 240);
/// The backdrop behind dialogs and sheets.
pub const SCRIM: u32 = black(45);
/// Text.
pub const TEXT: u32 = 0xFFFF_FFFF;
/// Text on white pills.
pub const INK: u32 = 0xFF00_0000;
/// `--brand-purple`.
pub const BRAND: u32 = rgb(0x8652FF);
/// StatusPill when active, the "success" Notice and Tag.
pub const SUCCESS: u32 = rgb(0x4ADE80);
/// Gold tags and middle scores of the HealthBar.
pub const WARNING: u32 = rgb(0xFCD34D);
/// Errors, low scores, the icon of the Alert.
pub const DANGER: u32 = rgb(0xF87171);
/// Danger button and Alert: red 12–14 % fill, 30 % border, #fca5a5 text.
pub const DANGER_FILL: u32 = rgba(239, 68, 68, 36);
pub const DANGER_BORDER: u32 = rgba(239, 68, 68, 77);
pub const DANGER_TEXT: u32 = rgb(0xFCA5A5);
/// Grey of inactive group items, section titles and captions (#888).
pub const MUTED: u32 = rgb(0x888888);
/// Chevrons and other faint marks (#666).
pub const FAINT: u32 = rgb(0x666666);
/// Secondary button text (#eee) and the text of rows (#ccc).
pub const SOFT: u32 = rgb(0xEEEEEE);
pub const DIM: u32 = rgb(0xCCCCCC);
/// Icons of list rows (#bbb).
pub const ROW_ICON: u32 = rgb(0xBBBBBB);
/// Text fields: black 45 %.
pub const FIELD: u32 = black(45);
/// The active pill of a ButtonGroup: white 16 %.
pub const SELECTED: u32 = white(16);
/// The track of a toggle that is off, the active piece of the TabBar and
/// the toast's button (#4a4a53).
pub const KNOB: u32 = rgb(0x4A4A53);
/// The TabBar's pieces at rest and under the pointer.
pub const PIECE: u32 = rgb(0x26262C);
pub const PIECE_HOVER: u32 = rgb(0x303037);
/// The TabBar and the toast: `--ju-bar`.
pub const BAR: u32 = rgba(22, 22, 27, 220);
/// The ring round a status dot (the window behind it).
pub const DOT_RING: u32 = rgb(0x0D0E15);

/// The colours of a Notice, Alert or Tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tone {
    pub text: u32,
    pub fill: u32,
    pub border: u32,
    pub icon: u32,
}

/// "success", "warning", "danger", "info" or anything else (neutral).
pub fn tone(name: &str) -> Tone {
    match name {
        "success" => Tone { text: SUCCESS, fill: alpha(SUCCESS, 10), border: alpha(SUCCESS, 25), icon: SUCCESS },
        "warning" => Tone { text: WARNING, fill: rgba(251, 191, 36, 20), border: rgba(251, 191, 36, 46), icon: WARNING },
        "danger" => Tone { text: DANGER_TEXT, fill: rgba(239, 68, 68, 31), border: DANGER_BORDER, icon: DANGER },
        "info" => Tone { text: text(), fill: fg(8), border: fg(15), icon: text() },
        _ => Tone { text: dim(), fill: fg(6), border: fg(10), icon: dim() },
    }
}

/// The colour of a score in percent (HealthBar): red, gold, green.
pub fn score(percent: u32) -> u32 {
    match percent {
        0..=39 => DANGER,
        40..=69 => WARNING,
        _ => SUCCESS,
    }
}

/// What is drawn on a highlight of colour `c`: black on light colours
/// (white, the default), white on dark ones.
pub fn on(c: u32) -> u32 {
    let ch = |s: u32| (c >> s) & 0xFF;
    // Perceived lightness, 0..=255 (Rec. 601 weights).
    let l = (ch(16) * 299 + ch(8) * 587 + ch(0) * 114) / 1000;
    if l >= 150 {
        INK
    } else {
        TEXT
    }
}
