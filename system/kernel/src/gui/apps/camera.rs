//! Fotocamera: what the camera sees, and "Scatta" to keep a photo in
//! Immagini/Rullino. It asks the first time whether it may use the camera,
//! as the other apps do. Pictures come from [`crate::dev::camera`]; with no
//! camera it says so.

use crate::dev::camera;
use crate::fs;
use crate::gui::gfx::{Canvas, Rect};
use crate::gui::text::{self, Font};
use crate::gui::ui;
use crate::gui::wm::{Action, App};
use crate::sandbox::{self, Answer};
use alloc::format;
use alloc::string::String;

const DIR: &str = "sys:/home/Immagini/Rullino";
const ID: &str = "just.camera";
const NAME: &str = "Fotocamera";
const SHUTTER: i32 = 72;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hot {
    Shoot,
    Switch,
    Allow,
    Deny,
}

pub struct Camera {
    /// Which camera of the list.
    which: usize,
    picture: Option<Canvas>,
    number: u64,
    hot: Option<Hot>,
    note: String,
    /// White for a moment after a photo.
    flash: Option<ui::Anim>,
}

impl Camera {
    pub fn new() -> Camera {
        Camera { which: 0, picture: None, number: 0, hot: None, note: String::new(), flash: None }
    }

    fn allowed() -> Option<bool> {
        match sandbox::state(ID, "camera") {
            Some(Answer::Allow) => Some(true),
            Some(Answer::Deny) => Some(false),
            _ => None,
        }
    }

    fn shutter(area: Rect) -> Rect {
        Rect::new(area.x + (area.w - SHUTTER) / 2, area.bottom() - SHUTTER - 18, SHUTTER, SHUTTER)
    }

    fn switch_rect(area: Rect) -> Rect {
        let s = Self::shutter(area);
        Rect::new(s.right() + 40, s.y + (SHUTTER - 44) / 2, 44, 44)
    }

    fn ask_buttons(area: Rect) -> (Rect, Rect) {
        let y = area.y + area.h / 2 + 40;
        let cx = area.x + area.w / 2;
        (Rect::new(cx - 154, y, 144, 38), Rect::new(cx + 10, y, 144, 38))
    }

    fn hit(&self, area: Rect, x: i32, y: i32) -> Option<Hot> {
        if Self::allowed().is_none() {
            let (a, d) = Self::ask_buttons(area);
            return if a.contains(x, y) {
                Some(Hot::Allow)
            } else if d.contains(x, y) {
                Some(Hot::Deny)
            } else {
                None
            };
        }
        if self.picture.is_some() && Self::shutter(area).contains(x, y) {
            return Some(Hot::Shoot);
        }
        if camera::list().len() > 1 && Self::switch_rect(area).contains(x, y) {
            return Some(Hot::Switch);
        }
        None
    }

    fn shoot(&mut self) {
        let Some(p) = &self.picture else { return };
        let d = crate::time::from_epoch(crate::time::now());
        let name = format!("Foto {}-{:02}-{:02} alle {:02}.{:02}.{:02}.jpg", d.year, d.month, d.day, d.hour, d.min, d.sec);
        let saved = fs::abs(DIR).and_then(|dir| {
            let parent = dir.parent();
            if !fs::exists(&parent) {
                fs::make_dir(&parent)?;
            }
            if !fs::exists(&dir) {
                fs::make_dir(&dir)?;
            }
            fs::write_file(
                &dir.join(&name),
                &justimage::encode_jpeg(&p.px, p.pixel_width() as usize, p.pixel_height() as usize, p.pixel_width() as usize, 92),
            )
        });
        self.note = match saved {
            Ok(()) => String::from("Salvata in Immagini › Rullino"),
            Err(e) => format!("Non salvata: {e}"),
        };
        self.flash = Some(ui::Anim::new(300));
    }
}

impl App for Camera {
    fn title(&self) -> String {
        String::from(NAME)
    }

    fn icon(&self) -> &str {
        "camera"
    }

    fn kind(&self) -> &'static str {
        "camera"
    }

    fn size(&self) -> (i32, i32) {
        (820, 600)
    }

    fn resizable(&self) -> bool {
        true
    }

    fn draw(&mut self, c: &mut Canvas, area: Rect, _blur: &Canvas, _focused: bool) {
        let kit = ui::kit();
        let (cx, cy) = (area.x + area.w / 2, area.y + area.h / 2);
        match Self::allowed() {
            None => {
                kit.icon_mid(c, "camera", 40, cx, cy - 70, ui::text());
                text::draw_centered(c, Font::Heading, cx, cy - 30, "Usare la fotocamera?", ui::text());
                text::draw_centered(c, Font::Body, cx, cy + 2, "Fotocamera la usa solo mentre la finestra è aperta.", ui::text_dim());
                let (a, d) = Self::ask_buttons(area);
                ui::button(c, a, "Consenti", true, self.hot == Some(Hot::Allow));
                ui::button(c, d, "Non consentire", false, self.hot == Some(Hot::Deny));
                return;
            }
            Some(false) => {
                kit.icon_mid(c, "camera-off", 40, cx, cy - 40, ui::text_dim());
                text::draw_centered(c, Font::Strong, cx, cy, "La fotocamera non è consentita", ui::text());
                text::draw_centered(c, Font::Small, cx, cy + 26, "Puoi cambiarlo in Impostazioni › Privacy › Fotocamera.", ui::text_dim());
                return;
            }
            Some(true) => {}
        }
        let stage = Rect::new(area.x + 12, area.y + 8, area.w - 24, area.h - SHUTTER - 50);
        c.fill_round(stage, 16, 0xFF0B_0B0E);
        match &self.picture {
            Some(p) => {
                // As big as fits, keeping the shape.
                let (pw, ph) = (p.pixel_width().max(1), p.pixel_height().max(1));
                let (mut w, mut h) = (stage.w, stage.w * ph / pw);
                if h > stage.h {
                    h = stage.h;
                    w = stage.h * pw / ph;
                }
                let r = Rect::new(stage.x + (stage.w - w) / 2, stage.y + (stage.h - h) / 2, w, h);
                c.draw_scaled(p, r, 255);
                if let Some(f) = &self.flash {
                    c.fill(r, (((255 - f.t() * 255 / 1000) as u32) << 24) | 0x00FF_FFFF);
                }
            }
            None => {
                kit.icon_mid(c, "camera-off", 40, cx, stage.y + stage.h / 2 - 40, 0xFF8E_8E93);
                let msg = if camera::list().is_empty() { "Nessuna fotocamera trovata" } else { "La fotocamera si sta avviando…" };
                text::draw_centered(c, Font::Strong, cx, stage.y + stage.h / 2, msg, 0xFFFF_FFFF);
                if camera::list().is_empty() {
                    let why = "Collega una webcam USB: si accende da sola.";
                    text::draw_centered(c, Font::Small, cx, stage.y + stage.h / 2 + 26, why, 0xFF8E_8E93);
                }
            }
        }
        // The shutter: a white ring and disc, grey without a picture.
        let s = Self::shutter(area);
        let on = self.picture.is_some();
        let col = if on { ui::text() } else { ui::text_faint() };
        c.stroke_round(s, SHUTTER / 2, 4, col);
        let inner = s.grow(if self.hot == Some(Hot::Shoot) { -10 } else { -8 });
        c.fill_round(inner, inner.w / 2, col);
        if camera::list().len() > 1 {
            ui::icon_button(c, Self::switch_rect(area), "switch-camera", self.hot == Some(Hot::Switch));
        }
        let left = if self.note.is_empty() { camera::list().get(self.which).map(|c| c.name.clone()).unwrap_or_default() } else { self.note.clone() };
        text::draw(c, Font::Small, area.x + 20, s.y + SHUTTER / 2 - 8, &left, ui::text_dim());
    }

    fn press(&mut self, x: i32, y: i32, _double: bool, area: Rect) -> Action {
        match self.hit(area, area.x + x, area.y + y) {
            Some(Hot::Shoot) => self.shoot(),
            Some(Hot::Switch) => {
                self.which = (self.which + 1) % camera::list().len().max(1);
                self.picture = None;
                self.number = 0;
            }
            Some(Hot::Allow) => sandbox::set(ID, NAME, "camera", Some(Answer::Allow)),
            Some(Hot::Deny) => sandbox::set(ID, NAME, "camera", Some(Answer::Deny)),
            None => return Action::None,
        }
        Action::Redraw
    }

    fn hover(&mut self, at: Option<(i32, i32)>, area: Rect) -> bool {
        let h = at.and_then(|(x, y)| self.hit(area, area.x + x, area.y + y));
        let changed = h != self.hot;
        self.hot = h;
        changed
    }

    fn tick(&mut self) -> bool {
        if Self::allowed() != Some(true) {
            return false;
        }
        let Some(cam) = camera::list().get(self.which).cloned() else {
            let had = self.picture.take().is_some();
            return had;
        };
        match camera::latest(cam.id, self.number) {
            Some((w, h, px, n)) => {
                self.picture = Some(Canvas::from_pixels(w as i32, h as i32, px));
                self.number = n;
                true
            }
            None => false,
        }
    }

    fn animating(&self) -> bool {
        self.flash.as_ref().is_some_and(|f| !f.done())
    }

    fn frame(&mut self) -> bool {
        if self.flash.as_ref().is_some_and(|f| f.done()) {
            self.flash = None;
        }
        true
    }
}
