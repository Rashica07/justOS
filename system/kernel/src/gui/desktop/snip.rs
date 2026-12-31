//! Strumento di cattura (Just+Maiusc+S), as Windows has it: the screen
//! stops, darkens, and a bar at the top chooses an area to drag, a window
//! to click or the whole screen, or a delay of 3, 5 or 10 seconds first.
//! The snip is saved in Immagini/Ritagli and opens in Paint, to mark up.

use super::{Desktop, Looper};
use crate::gui::apps::paint::Paint;
use crate::gui::gfx::{Canvas, Rect};
use crate::gui::shots::{self, Says};
use crate::gui::text::{self, Font};
use crate::gui::ui;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const BAR_H: i32 = 52;
const BTN: i32 = 44;
const DELAY_W: i32 = 42;
const DELAYS: [u64; 3] = [3, 5, 10];
const DIM: u32 = 0x8C00_0000;
const FOLDER: &str = "sys:/home/Immagini/Ritagli";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Area,
    Window,
    Full,
}

const MODES: [(Mode, &str); 3] = [(Mode::Area, "scan"), (Mode::Window, "app-window"), (Mode::Full, "monitor")];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hot {
    Mode(usize),
    Delay(usize),
    Close,
}

pub(super) struct Snip {
    frozen: Canvas,
    mode: Mode,
    /// Where the drag started, and where it is.
    start: Option<(i32, i32)>,
    at: (i32, i32),
    /// The windows shown, front first.
    windows: Vec<Rect>,
    hot: Option<Hot>,
    screen: Rect,
}

impl Snip {
    fn bar(&self) -> Rect {
        let w = MODES.len() as i32 * BTN + 14 + 26 + DELAYS.len() as i32 * DELAY_W + 14 + BTN + 16;
        Rect::new(self.screen.x + (self.screen.w - w) / 2, self.screen.y + 22, w, BAR_H)
    }

    fn mode_rect(&self, i: usize) -> Rect {
        let b = self.bar();
        Rect::new(b.x + 8 + i as i32 * BTN, b.y + (BAR_H - BTN) / 2, BTN, BTN)
    }

    fn delay_rect(&self, i: usize) -> Rect {
        let x = self.mode_rect(MODES.len()).x + 14 + 26;
        Rect::new(x + i as i32 * DELAY_W, self.bar().y + (BAR_H - 34) / 2, DELAY_W - 4, 34)
    }

    fn close_rect(&self) -> Rect {
        let b = self.bar();
        Rect::new(b.right() - 8 - BTN, b.y + (BAR_H - BTN) / 2, BTN, BTN)
    }

    fn hit(&self, x: i32, y: i32) -> Option<Hot> {
        if !self.bar().contains(x, y) {
            return None;
        }
        if let Some(i) = (0..MODES.len()).find(|&i| self.mode_rect(i).contains(x, y)) {
            return Some(Hot::Mode(i));
        }
        if let Some(i) = (0..DELAYS.len()).find(|&i| self.delay_rect(i).contains(x, y)) {
            return Some(Hot::Delay(i));
        }
        self.close_rect().contains(x, y).then_some(Hot::Close)
    }

    /// The area chosen so far (dragged, or the window under the pointer).
    fn chosen(&self) -> Option<Rect> {
        match self.mode {
            Mode::Area => {
                let (sx, sy) = self.start?;
                let (x, y) = self.at;
                let r = Rect::new(sx.min(x), sy.min(y), (sx - x).abs(), (sy - y).abs());
                Some(r.intersect(&self.screen))
            }
            Mode::Window => self.windows.iter().find(|w| w.contains(self.at.0, self.at.1)).copied(),
            Mode::Full => Some(self.screen),
        }
    }

    /// What changes on the screen when the choice changes: the area and
    /// its size under it.
    fn zone(r: Option<Rect>) -> Rect {
        r.map_or(Rect::EMPTY, |r| Rect::new(r.x - 4, r.y - 4, r.w.max(120) + 8, r.h + 40))
    }

    pub(super) fn draw(&self, c: &mut Canvas, r: Rect) {
        c.blit(&self.frozen, r.x, r.y, r);
        let sel = self.chosen().filter(|s| !s.is_empty() && self.mode != Mode::Full);
        // Dark around the area chosen.
        match sel {
            Some(s) => {
                let sc = self.screen;
                for d in [
                    Rect::new(sc.x, sc.y, sc.w, s.y - sc.y),
                    Rect::new(sc.x, s.bottom(), sc.w, sc.bottom() - s.bottom()),
                    Rect::new(sc.x, s.y, s.x - sc.x, s.h),
                    Rect::new(s.right(), s.y, sc.right() - s.right(), s.h),
                ] {
                    let d = d.intersect(&r);
                    if !d.is_empty() {
                        c.fill(d, DIM);
                    }
                }
                c.stroke_round(s.grow(1), 2, 2, 0xFFFF_FFFF);
                if self.mode == Mode::Area {
                    let label = format!("{} × {}", s.w, s.h);
                    let w = text::width(Font::Small, &label) + 16;
                    let lr = Rect::new(s.x, (s.bottom() + 8).min(self.screen.bottom() - 30), w, 24);
                    c.fill_round(lr, 12, 0xE620_2026);
                    text::draw_centered(c, Font::Small, lr.x + w / 2, lr.y + 5, &label, 0xFFFF_FFFF);
                }
            }
            None => c.fill(r, DIM),
        }
        // The bar.
        let b = self.bar();
        if !r.overlaps(&b.grow(20)) {
            return;
        }
        c.shadow(b, BAR_H / 2, 18, 90);
        c.fill_round(b, BAR_H / 2, 0xF21C_1C22);
        c.stroke_round(b, BAR_H / 2, 1, 0x26FF_FFFF);
        let kit = ui::kit();
        for (i, (m, icon)) in MODES.iter().enumerate() {
            let rr = self.mode_rect(i);
            if *m == self.mode {
                c.fill_round(rr.grow(-3), 12, 0x33FF_FFFF);
            } else if self.hot == Some(Hot::Mode(i)) {
                c.fill_round(rr.grow(-3), 12, 0x1AFF_FFFF);
            }
            kit.icon_mid(c, icon, 20, rr.x + rr.w / 2, rr.y + rr.h / 2, 0xFFFF_FFFF);
        }
        let tx = self.mode_rect(MODES.len()).x + 14;
        c.fill(Rect::new(tx - 8, b.y + 14, 1, BAR_H - 28), 0x33FF_FFFF);
        kit.icon_mid(c, "timer", 18, tx + 10, b.y + BAR_H / 2, 0xB3FF_FFFF);
        for (i, d) in DELAYS.iter().enumerate() {
            let rr = self.delay_rect(i);
            if self.hot == Some(Hot::Delay(i)) {
                c.fill_round(rr, 10, 0x1AFF_FFFF);
            }
            text::draw_centered(c, Font::Strong, rr.x + rr.w / 2, rr.y + 8, &format!("{d} s"), 0xFFFF_FFFF);
        }
        let cr = self.close_rect();
        c.fill(Rect::new(cr.x - 8, b.y + 14, 1, BAR_H - 28), 0x33FF_FFFF);
        if self.hot == Some(Hot::Close) {
            c.fill_round(cr.grow(-3), 12, 0x1AFF_FFFF);
        }
        kit.icon_mid(c, "x", 20, cr.x + cr.w / 2, cr.y + cr.h / 2, 0xFFFF_FFFF);
        // What to do, under it.
        let hint = match self.mode {
            Mode::Area => "Trascina per scegliere un'area · Esc per uscire",
            Mode::Window => "Fai clic su una finestra · Esc per uscire",
            Mode::Full => "Fai clic per catturare lo schermo · Esc per uscire",
        };
        let hw = text::width(Font::Body, hint) + 28;
        let hr = Rect::new(b.x + (b.w - hw) / 2, b.bottom() + 12, hw, 30);
        c.fill_round(hr, 15, 0xCC1C_1C22);
        text::draw_centered(c, Font::Body, hr.x + hw / 2, hr.y + 7, hint, 0xFFFF_FFFF);
    }
}

impl Desktop {
    /// Stops the screen and shows the snipping bar.
    pub(super) fn start_snip(&mut self, l: &mut Looper) {
        self.close_popup(l);
        self.close_cheat(l);
        self.snip_at = None;
        let screen = self.screen();
        let mut frozen = Canvas::new_at(self.w, self.h, 0xFF00_0000, crate::gui::scale());
        self.paint_desktop(&mut frozen, screen);
        let space = self.space;
        let windows = self.windows.iter().rev().filter(|w| w.shown(space) && !w.app.floating()).map(|w| w.rect).collect();
        self.snip = Some(Snip { frozen, mode: Mode::Area, start: None, at: self.mouse, windows, hot: None, screen: self.main_mon() });
        l.damage(screen);
    }

    pub(super) fn end_snip(&mut self, l: &mut Looper) {
        if self.snip.take().is_some() {
            l.damage(self.screen());
        }
    }

    /// Ten times a second: a delayed snip whose time has come.
    pub(super) fn snip_tick(&mut self, l: &mut Looper) {
        if self.snip_at.is_some_and(|at| crate::time::uptime_ms() >= at) {
            self.start_snip(l);
        }
    }

    pub(super) fn snip_press(&mut self, l: &mut Looper, x: i32, y: i32) {
        let Some(s) = &mut self.snip else { return };
        match s.hit(x, y) {
            Some(Hot::Mode(i)) => {
                s.mode = MODES[i].0;
                s.start = None;
                l.damage(self.screen());
                return;
            }
            Some(Hot::Delay(i)) => {
                // Away now, back (on the screen as it is then) later.
                self.snip = None;
                self.snip_at = Some(crate::time::uptime_ms() + DELAYS[i] * 1000);
                l.damage(self.screen());
                // No notification: it would be in the picture.
                return;
            }
            Some(Hot::Close) => return self.end_snip(l),
            None => {}
        }
        s.at = (x, y);
        match s.mode {
            Mode::Area => s.start = Some((x, y)),
            Mode::Window | Mode::Full => {
                if let Some(r) = s.chosen() {
                    self.take_snip(l, r);
                }
            }
        }
    }

    pub(super) fn snip_move(&mut self, l: &mut Looper, x: i32, y: i32) {
        let Some(s) = &mut self.snip else { return };
        let old = Snip::zone(s.chosen());
        let hot = s.hit(x, y);
        let bar = s.bar();
        s.at = (x, y);
        let new = Snip::zone(s.chosen());
        if old != new {
            l.damage(old.union(&new));
        }
        if hot != s.hot {
            s.hot = hot;
            l.damage(bar.grow(4));
        }
    }

    pub(super) fn snip_release(&mut self, l: &mut Looper) {
        let Some(s) = &self.snip else { return };
        if s.mode != Mode::Area || s.start.is_none() {
            return;
        }
        match s.chosen() {
            Some(r) if r.w >= 4 && r.h >= 4 => self.take_snip(l, r),
            _ => {
                if let Some(s) = &mut self.snip {
                    s.start = None;
                }
                l.damage(self.screen());
            }
        }
    }

    /// Saves area `r` of the stopped screen and opens it in Paint.
    fn take_snip(&mut self, l: &mut Looper, r: Rect) {
        let Some(s) = self.snip.take() else { return };
        l.damage(self.screen());
        let shot = s.frozen.crop(r);
        let d = crate::time::from_epoch(crate::time::now());
        let name = format!("Ritaglio {}-{:02}-{:02} alle {:02}.{:02}.{:02}.png", d.year, d.month, d.day, d.hour, d.min, d.sec);
        let app = Paint::snip(&shot, Some(format!("{FOLDER}/{name}")));
        self.open(l, Box::new(app), false);
        let says = Says {
            saved: "Ritaglio salvato",
            failed: "Ritaglio non salvato",
            body: String::from("In Immagini › Ritagli"),
            icon: "snipping",
        };
        shots::save(shot, FOLDER, name, says);
    }
}
