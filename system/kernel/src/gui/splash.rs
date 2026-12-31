//! The boot splash: the justOS symbol and a progress bar on a dark
//! background with a warm glow. No text.
//!
//! The symbol is drawn here, not read from a file, so the splash and the
//! panic screen can show it before the file system is up.

use super::gfx::{Canvas, Rect};

pub const BG_TOP: u32 = 0xFF17_1615;
pub const BG_BOTTOM: u32 = 0xFF0D_0C0C;
/// The symbol's orange (#ff5a1f).
pub const ORANGE: u32 = 0xFFFF_5A1F;

/// The alpha of `color` applied to the symbol's orange.
fn orange_in(color: u32) -> u32 {
    let a = (color >> 24) * (ORANGE >> 24) / 255;
    (a << 24) | (ORANGE & 0xFF_FFFF)
}

/// The justOS symbol (the logo), `h` units square and centred on (`cx`,
/// `cy`): four shapes in a 2 x 2 grid, as on justos.dev and GitHub. Top
/// left a square with its outer corner fully rounded, top right a square,
/// bottom right a square with its outer corner fully rounded (all in
/// `color`), bottom left an orange disc. On a grid of 98: cells of 46, a
/// gap of 6, corners of 5, outer corners of 40.
pub fn draw_mark(c: &mut Canvas, cx: i32, cy: i32, h: i32, color: u32) {
    let size = h * c.scale();
    mark_at(c, cx * c.scale() - size / 2, cy * c.scale() - size / 2, size, color);
}

/// The symbol `size` pixels square with its top left corner at (`x0`,
/// `y0`) in pixels.
fn mark_at(c: &mut Canvas, x0: i32, y0: i32, size: i32, color: u32) {
    let orange = orange_in(color);
    let cellp = size * 46 / 98;
    let gap = size - 2 * cellp;
    let small = (size * 5 / 98).max(1);
    let big = size * 40 / 98;
    let (x1, y1) = (x0 + cellp + gap, y0 + cellp + gap);
    let cell = |x, y| Rect::new(x, y, cellp, cellp);
    fill_cell(c, cell(x0, y0), [big, small, small, small], color);
    fill_cell(c, cell(x1, y0), [small; 4], color);
    fill_cell(c, cell(x1, y1), [small, small, big, small], color);
    fill_cell(c, cell(x0, y1), [cellp / 2; 4], orange);
}

/// A square of the symbol, in pixels, with its own radius at each corner
/// (top left, top right, bottom right, bottom left). Unlike the canvas's
/// rounded rectangles a radius may be more than half the side (the
/// symbol's outer corners are), as long as two radii on one side fit.
/// Edges are smoothed with 4 x 4 samples a pixel.
fn fill_cell(c: &mut Canvas, r: Rect, rads: [i32; 4], color: u32) {
    // Positions in sixteenths of a pixel; a sample is outside when it is in
    // a corner's square and farther than the radius from that corner's
    // centre.
    let inside = |sx: i32, sy: i32| {
        let (left, top) = (sx - r.x * 16, sy - r.y * 16);
        let (right, bottom) = (r.w * 16 - left, r.h * 16 - top);
        for (i, &rad) in rads.iter().enumerate() {
            let rad = rad * 16;
            let (dx, dy) = match i {
                0 => (left, top),
                1 => (right, top),
                2 => (right, bottom),
                _ => (left, bottom),
            };
            if dx < rad && dy < rad {
                let (ex, ey) = (rad - dx, rad - dy);
                if ex * ex + ey * ey > rad * rad {
                    return false;
                }
            }
        }
        true
    };
    let a = color >> 24;
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            let mut n = 0;
            for j in 0..4 {
                for i in 0..4 {
                    n += inside(x * 16 + 2 + i * 4, y * 16 + 2 + j * 4) as u32;
                }
            }
            if n > 0 {
                c.blend_pixel(x, y, (a * n / 16) << 24 | (color & 0xFF_FFFF));
            }
        }
    }
}

/// Returns `(top_bg, bottom_bg, glow_color, glow_alpha)` for the active boot intro theme.
fn theme_colors(theme: u32) -> (u32, u32, u32, u32) {
    match theme {
        1 => (0xFF0E_1628, 0xFF07_0B14, 0xFF1D_4ED8, 125), // Midnight Blue
        2 => (0xFF05_0505, 0xFF00_0000, 0xFF00_0000, 0),   // Minimal Matte Black
        _ => (BG_TOP, BG_BOTTOM, 0xFF8A_3014, 120),        // Classic justOS Glow
    }
}

/// Attempts to load a user-supplied custom boot logo (`sys:/system/boot/logo.qoi`
/// or `sys:/system/boot/logo.png`) once `sys:` is mounted.
fn load_custom_logo() -> Option<Canvas> {
    if crate::fs::volume("sys").is_none() {
        return None;
    }
    for path in ["sys:/system/boot/logo.qoi", "sys:/system/boot/logo.png"] {
        if let Ok(p) = crate::fs::abs(path) {
            if let Ok(data) = crate::fs::read_file(&p) {
                if let Some(img) = super::qoi::decode(&data).or_else(|| justimage::decode(&data)) {
                    if img.w > 0 && img.h > 0 {
                        return Some(img);
                    }
                }
            }
        }
    }
    None
}

/// The splash with the bar at `percent`; the first call clears any leftover
/// firmware/OEM (BGRT) screen immediately and draws the selected justOS intro.
pub fn show(percent: u32) {
    // The settings are read at 85: until then the first picture stays, so
    // that the bar never gets a background other than the one around it.
    let theme = if percent >= 85 && crate::fs::volume("sys").is_some() { super::settings::get().boot_intro } else { 0 };
    let (top, bot, glow_col, glow_alpha) = theme_colors(theme);
    let custom = if theme == 3 && percent == 85 { load_custom_logo() } else { None };
    super::with_display(|d| {
        let (w, h) = (d.width(), d.height());
        let cx = w / 2;
        let logo_y = h / 2 - 40;
        let bar = Rect::new(cx - 110, h / 2 + 50, 220, 6);
        let first = d.scene.get(0, 0) & 0xFF_FFFF == 0;
        let all = first || percent == 0 || (theme != 0 && percent == 85);
        let behind = Rect::new(bar.x - 2, bar.y - 2, bar.w + 4, bar.h + 4);
        let c = &mut d.scene;
        // Everything the first time (wiping any vendor splash); later only the bar.
        c.reset_clip();
        if !all {
            c.set_clip(behind);
        }
        c.fill_round_grad(c.bounds(), 0, top, bot);
        if glow_alpha > 0 {
            c.glow(cx, h, w.min(h) * 4 / 5, glow_col, glow_alpha);
        }
        if all {
            if let Some(img) = &custom {
                let mw = img.w.min(w / 2);
                let mh = img.h.min(h / 3);
                c.blit(img, 0, 0, Rect::new(cx - mw / 2, logo_y - mh / 2, mw, mh));
            } else {
                draw_mark(c, cx, logo_y, 64, 0xFFF2_EFE6);
            }
        }
        c.reset_clip();
        // The bar: a faint track and a cream fill.
        c.fill_round(bar, 3, 0x30FF_FFFF);
        let filled = bar.w * percent.min(100) as i32 / 100;
        if filled > 0 {
            c.fill_round(Rect::new(bar.x, bar.y, filled.max(6), bar.h), 3, 0xFFF2_EFE6);
        }
        if all {
            d.present(d.scene.bounds());
        } else {
            d.present(behind);
        }
    });
}
