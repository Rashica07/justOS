//! Changing a photo: turned, mirrored, cropped, with other light and
//! colours. What is seen is a small copy; the changes are made on the whole
//! picture when it is saved, as a new file beside the photo (the photo
//! stays as it is), in a thread of its own.
//!
//! - The crop: its sides and corners are dragged, or the whole of it.
//! - L and R turn, M mirrors, 0 starts again; Su and Giù choose light,
//!   contrast, colour or warmth, Sinistra and Destra change it.
//! - Ctrl+S or Invio saves, Esc leaves.

use crate::dev::input::{Key, KeyEvent};
use crate::fs;
use crate::gui::dnd;
use crate::gui::gfx::{Canvas, Rect};
use crate::gui::text::{self, Font};
use crate::gui::thumbs;
use crate::gui::ui;
use crate::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use justimage::edit::{Edit, Grip, Shape};

/// How good the JPEG files are.
const QUALITY: u32 = 92;
/// How near a side of the crop is held, in units.
const NEAR: i32 = 14;

const TURNS: [&str; 3] = ["rotate-ccw", "rotate-cw", "flip-horizontal"];
const SHAPES: [&str; 4] = ["Libero", "1:1", "4:3", "16:9"];
const LOOKS: [&str; 4] = ["Luce", "Contrasto", "Colore", "Calore"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hot {
    Cancel,
    Save,
    Turn(usize),
    Shape(usize),
    Look(usize),
    Reset,
    Crop(Grip),
}

/// What comes of a click or a key.
#[derive(PartialEq, Eq)]
pub enum Did {
    Nothing,
    Changed,
    /// Leave, nothing saved.
    Leave,
}

/// The new file's path, or why there is none.
type Saved = Result<String, String>;

pub struct Editor {
    pub i: usize,
    path: String,
    edit: Edit,
    /// The photo, small enough to be drawn at once.
    small: Canvas,
    /// It as it is seen now, with the changes it shows and its size.
    seen: Option<(Edit, (i32, i32), Canvas)>,
    shape: usize,
    /// The light, contrast... the arrows change.
    row: usize,
    /// What is held, with the crop and the pointer when it was taken.
    held: Option<(Hot, Rect, (i32, i32))>,
    /// Being saved: the thread leaves here how it went.
    saving: Option<Arc<IrqLock<Option<Saved>>>>,
}

impl Editor {
    /// For photo `i`, decoded in `img`; `stage` is where it will be shown.
    pub fn new(i: usize, path: &str, img: &Canvas, stage: Rect) -> Editor {
        // Turned, its long side may lie along the stage's.
        let side = stage.w.max(stage.h);
        Editor {
            i,
            path: String::from(path),
            edit: Edit::new(img.w, img.h),
            small: super::fit(img, side, side),
            seen: None,
            shape: 0,
            row: 0,
            held: None,
            saving: None,
        }
    }

    // ---- Where things are ---------------------------------------------

    /// Where the photo is drawn, whole, before the crop.
    fn view(&self, stage: Rect) -> Rect {
        let (w, h) = self.edit.turned_size();
        let s = (stage.w as i64 * 1000 / w as i64).min(stage.h as i64 * 1000 / h as i64).min(1000);
        let (vw, vh) = (((w as i64 * s / 1000) as i32).max(1), ((h as i64 * s / 1000) as i32).max(1));
        Rect::new(stage.x + (stage.w - vw) / 2, stage.y + (stage.h - vh) / 2, vw, vh)
    }

    /// The crop on the screen.
    fn crop(&self, stage: Rect) -> Rect {
        let (v, (w, h), c) = (self.view(stage), self.edit.turned_size(), self.edit.crop());
        let x = |p: i32| v.x + (p as i64 * v.w as i64 / w as i64) as i32;
        let y = |p: i32| v.y + (p as i64 * v.h as i64 / h as i64) as i32;
        Rect::new(x(c.x), y(c.y), (x(c.right()) - x(c.x)).max(1), (y(c.bottom()) - y(c.y)).max(1))
    }

    fn save_rect(head: Rect) -> Rect {
        let w = ui::kit().width(Font::Strong, "Salva una copia") + 36;
        Rect::new(head.right() - w, head.y, w, 36)
    }

    fn cancel_rect(head: Rect) -> Rect {
        let w = ui::kit().width(Font::Strong, "Annulla") + 36;
        Rect::new(Self::save_rect(head).x - 8 - w, head.y, w, 36)
    }

    fn turn_rect(panel: Rect, k: usize) -> Rect {
        Rect::new(panel.x + 18 + k as i32 * 44, panel.y + 42, 36, 36)
    }

    /// The shapes are in two rows of two: row `k`.
    fn shapes_rect(panel: Rect, k: usize) -> Rect {
        Rect::new(panel.x + 14, panel.y + 118 + k as i32 * 37, panel.w - 28, 34)
    }

    fn shape_at(panel: Rect, x: i32, y: i32) -> Option<usize> {
        (0..SHAPES.len()).find(|&n| ui::segments(Self::shapes_rect(panel, n / 2), 2)[n % 2].contains(x, y))
    }

    fn look_rect(panel: Rect, k: usize) -> Rect {
        Rect::new(panel.x + 18, panel.y + 228 + k as i32 * 52, panel.w - 36, 20)
    }

    fn reset_rect(panel: Rect) -> Rect {
        Rect::new(panel.x + 18, panel.y + 422, panel.w - 36, 36)
    }

    pub fn hot_at(&self, head: Rect, stage: Rect, panel: Rect, x: i32, y: i32) -> Option<Hot> {
        if self.saving.is_some() {
            return None;
        }
        if Self::save_rect(head).contains(x, y) {
            return Some(Hot::Save);
        }
        if Self::cancel_rect(head).contains(x, y) {
            return Some(Hot::Cancel);
        }
        if panel.contains(x, y) {
            if let Some(k) = (0..TURNS.len()).find(|&k| Self::turn_rect(panel, k).contains(x, y)) {
                return Some(Hot::Turn(k));
            }
            if let Some(k) = Self::shape_at(panel, x, y) {
                return Some(Hot::Shape(k));
            }
            if let Some(k) = (0..LOOKS.len()).find(|&k| Self::look_rect(panel, k).grow(8).contains(x, y)) {
                return Some(Hot::Look(k));
            }
            return Self::reset_rect(panel).contains(x, y).then_some(Hot::Reset);
        }
        let c = self.crop(stage);
        if !c.grow(NEAR).contains(x, y) {
            return None;
        }
        // The nearer of two sides, if it is near enough.
        let side = |at: i32, a: i32, b: i32| {
            let (da, db) = ((at - a).abs(), (at - b).abs());
            if da.min(db) > NEAR.min((b - a) / 3 + 2) && at > a && at < b {
                0
            } else if da <= db {
                -1
            } else {
                1
            }
        };
        Some(Hot::Crop(Grip(side(x, c.x, c.right()), side(y, c.y, c.bottom()))))
    }

    // ---- Changing -----------------------------------------------------

    fn look(&mut self, k: usize) -> &mut i32 {
        let l = &mut self.edit.look;
        match k {
            0 => &mut l.light,
            1 => &mut l.contrast,
            2 => &mut l.colour,
            _ => &mut l.warmth,
        }
    }

    /// The shape chosen, lying or standing as the photo does.
    fn kept(&self) -> Shape {
        let (w, h) = self.edit.turned_size();
        match self.shape {
            0 => Shape::Free,
            1 => Shape::Ratio(1, 1),
            k => {
                let (a, b) = if k == 2 { (4, 3) } else { (16, 9) };
                if w >= h {
                    Shape::Ratio(a, b)
                } else {
                    Shape::Ratio(b, a)
                }
            }
        }
    }

    fn turn(&mut self, k: usize) {
        match k {
            0 => self.edit.turn(false),
            1 => self.edit.turn(true),
            _ => self.edit.mirror(),
        }
    }

    fn reset(&mut self) {
        let (w, h) = if self.edit.is_nothing() { return } else { self.edit.size() };
        self.edit = Edit::new(w, h);
        self.shape = 0;
    }

    /// The slider of `k` pulled to `x`: near the middle it is nothing.
    fn slide(&mut self, k: usize, panel: Rect, x: i32) {
        let v = ui::slider_value(Self::look_rect(panel, k), x) as i32 / 5 - 100;
        *self.look(k) = if v.abs() <= 4 { 0 } else { v };
    }

    pub fn press(&mut self, hot: Hot, panel: Rect, x: i32, y: i32) -> Did {
        match hot {
            Hot::Cancel => return Did::Leave,
            Hot::Save => return self.save(),
            Hot::Turn(k) => self.turn(k),
            Hot::Shape(k) => {
                self.shape = k;
                self.edit.shape(self.kept());
            }
            Hot::Look(k) => {
                self.row = k;
                self.slide(k, panel, x);
                self.held = Some((hot, self.edit.crop(), (x, y)));
            }
            Hot::Reset => self.reset(),
            Hot::Crop(_) => self.held = Some((hot, self.edit.crop(), (x, y))),
        }
        Did::Changed
    }

    pub fn drag(&mut self, stage: Rect, panel: Rect, x: i32, y: i32) -> bool {
        match self.held {
            Some((Hot::Look(k), ..)) => self.slide(k, panel, x),
            Some((Hot::Crop(grip), from, at)) => {
                let (v, (w, h)) = (self.view(stage), self.edit.turned_size());
                let (dx, dy) = ((x - at.0) as i64 * w as i64 / v.w as i64, (y - at.1) as i64 * h as i64 / v.h as i64);
                self.edit.drag(from, grip, dx as i32, dy as i32, self.kept());
            }
            _ => return false,
        }
        true
    }

    pub fn release(&mut self) {
        self.held = None;
    }

    pub fn key(&mut self, ev: KeyEvent) -> Did {
        if self.saving.is_some() {
            return Did::Nothing;
        }
        match ev.key {
            Key::Enter => return self.save(),
            Key::Char('s' | 'S') if ev.ctrl => return self.save(),
            _ if ev.ctrl => return Did::Nothing,
            Key::Escape => return Did::Leave,
            Key::Char('l' | 'L') => self.turn(0),
            Key::Char('r' | 'R') => self.turn(1),
            Key::Char('m' | 'M') => self.turn(2),
            Key::Char('0') => self.reset(),
            Key::Up => self.row = self.row.saturating_sub(1),
            Key::Down => self.row = (self.row + 1).min(LOOKS.len() - 1),
            Key::Left | Key::Right => {
                let d = if ev.key == Key::Left { -5 } else { 5 };
                let v = self.look(self.row);
                *v = (*v + d).clamp(-100, 100);
            }
            _ => return Did::Nothing,
        }
        Did::Changed
    }

    // ---- Saving -------------------------------------------------------

    fn save(&mut self) -> Did {
        if self.edit.is_nothing() {
            return Did::Leave;
        }
        let done = Arc::new(IrqLock::new(None));
        let (path, edit, to) = (self.path.clone(), self.edit, done.clone());
        let started = crate::task::spawn("photo-save", move || {
            let r = write(&path, &edit);
            *to.lock() = Some(r);
            crate::dev::input::wake_gui_soon();
        });
        if started.is_none() {
            *done.lock() = Some(Err(String::from("manca la memoria")));
        }
        self.saving = Some(done);
        Did::Changed
    }

    /// How the saving went, once it is over; the changes are still here if
    /// it failed.
    pub fn saved(&mut self) -> Option<Saved> {
        let r = self.saving.as_ref()?.lock().take()?;
        self.saving = None;
        Some(r)
    }

    // ---- Drawing ------------------------------------------------------

    pub fn draw(&mut self, c: &mut Canvas, head: Rect, stage: Rect, panel: Rect, name: &str, hot: Option<Hot>) {
        let k = ui::kit();
        let busy = self.saving.is_some();
        let cancel = Self::cancel_rect(head);
        k.text_fit(c, Font::Strong18, head.x, head.y + 10, cancel.x - 16 - head.x, name, ui::text());
        let crop = self.edit.crop();
        let sub = if busy { String::from("Salvataggio…") } else { format!("{} × {}", crop.w, crop.h) };
        k.text_fit(c, Font::Small, head.x, head.y + 30, cancel.x - 16 - head.x, &sub, ui::text_dim());
        ui::button(c, cancel, "Annulla", false, hot == Some(Hot::Cancel));
        ui::button(c, Self::save_rect(head), "Salva una copia", true, hot == Some(Hot::Save));

        // The photo, made again only when it changed (not for the crop).
        let v = self.view(stage);
        let now = self.edit.uncropped();
        if self.seen.as_ref().is_none_or(|(e, size, img)| *e != now || *size != (v.w, v.h) || img.scale() != c.scale()) {
            // Light and colours on as few pixels as are seen.
            let mut img = now.turned(self.small.crop(self.small.bounds())).scaled_at(v.w, v.h, c.scale());
            now.look.apply(&mut img);
            self.seen = Some((now, (v.w, v.h), img));
        }
        if let Some((_, _, img)) = &self.seen {
            c.blit(img, 0, 0, v);
        }
        // What is cut away, darker; the crop's frame, its corners thicker.
        let r = self.crop(stage);
        for out in [
            Rect::new(v.x, v.y, v.w, r.y - v.y),
            Rect::new(v.x, r.bottom(), v.w, v.bottom() - r.bottom()),
            Rect::new(v.x, r.y, r.x - v.x, r.h),
            Rect::new(r.right(), r.y, v.right() - r.right(), r.h),
        ] {
            if out.w > 0 && out.h > 0 {
                c.fill(out, 0xA000_0000);
            }
        }
        if matches!(self.held, Some((Hot::Crop(_), ..))) {
            for t in 1..3 {
                c.fill(Rect::new(r.x + r.w * t / 3, r.y, 1, r.h), 0x70FF_FFFF);
                c.fill(Rect::new(r.x, r.y + r.h * t / 3, r.w, 1), 0x70FF_FFFF);
            }
        }
        for line in [
            Rect::new(r.x, r.y, r.w, 1),
            Rect::new(r.x, r.bottom() - 1, r.w, 1),
            Rect::new(r.x, r.y, 1, r.h),
            Rect::new(r.right() - 1, r.y, 1, r.h),
        ] {
            c.fill(line, 0xC0FF_FFFF);
        }
        let arm = 18.min(r.w / 3).min(r.h / 3).max(3);
        for (x, y) in [(r.x, r.y), (r.right() - arm, r.y), (r.x, r.bottom() - 3), (r.right() - arm, r.bottom() - 3)] {
            c.fill(Rect::new(x, y, arm, 3), ui::WHITE);
        }
        for (x, y) in [(r.x, r.y), (r.right() - 3, r.y), (r.x, r.bottom() - arm), (r.right() - 3, r.bottom() - arm)] {
            c.fill(Rect::new(x, y, 3, arm), ui::WHITE);
        }

        ui::well_pane(c, panel, 18);
        k.text_mid(c, Font::Strong, panel.x + 18, panel.y + 24, "Ruota e specchia", ui::text());
        for (n, icon) in TURNS.iter().enumerate() {
            ui::icon_button(c, Self::turn_rect(panel, n), icon, hot == Some(Hot::Turn(n)));
        }
        k.text_mid(c, Font::Strong, panel.x + 18, panel.y + 102, "Ritaglia", ui::text());
        let over = match hot {
            Some(Hot::Shape(n)) => Some(n),
            _ => None,
        };
        for (row, labels) in SHAPES.chunks(2).enumerate() {
            // Out of a row's two, none of it.
            let here = |n: usize| if n / 2 == row { n % 2 } else { usize::MAX - 1 };
            ui::segmented_hover(c, Self::shapes_rect(panel, row), labels, here(self.shape), over.map(here));
        }
        for (n, label) in LOOKS.iter().enumerate() {
            let r = Self::look_rect(panel, n);
            if r.bottom() + 8 > panel.bottom() {
                break;
            }
            let v = *self.look(n);
            let on = self.row == n;
            k.text_mid(c, if on { Font::Strong } else { Font::Body }, r.x, r.y - 14, label, if on { ui::text() } else { ui::text_dim() });
            text::draw_right(c, Font::Small, r.right(), r.y - 22, &format!("{v:+}").replace("+0", "0"), ui::text_dim());
            ui::slider(c, r, ((v + 100) * 5) as u32);
        }
        let reset = Self::reset_rect(panel);
        if reset.bottom() <= panel.bottom() - 8 {
            ui::button(c, reset, "Ripristina", false, hot == Some(Hot::Reset));
        }
    }
}

/// Makes the changes on the whole picture and writes it beside the photo
/// (in Immagini for one of the system's): a JPEG stays one, anything else
/// becomes a PNG, which loses nothing.
fn write(path: &str, edit: &Edit) -> Saved {
    let from = fs::abs(path).map_err(|e| format!("{e}"))?;
    let size = fs::stat(&from).map_err(|e| format!("{e}"))?.size;
    let img = thumbs::read(&from, size).and_then(|d| thumbs::decode(&d)).ok_or("la foto non si legge")?;
    if (img.w, img.h) != edit.size() {
        return Err(String::from("la foto è cambiata nel frattempo"));
    }
    let img = edit.made(img);
    let name = from.name();
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let jpeg = matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg");
    let data = if jpeg {
        justimage::encode_jpeg(&img.px, img.w as usize, img.h as usize, img.w as usize, QUALITY)
    } else {
        justimage::encode_png(&img, img.px.iter().any(|p| p >> 24 != 0xFF))
    };
    let dir = if path.starts_with("sys:/home/") { from.parent() } else { fs::abs(super::MINE[0]).map_err(|e| format!("{e}"))? };
    if !fs::exists(&dir) {
        fs::make_dir(&dir).map_err(|e| format!("{e}"))?;
    }
    let name = dnd::free_name(&dir, &format!("{stem} {}.{}", justlang::tr("modificata"), if jpeg { ext } else { "png" }));
    let to = dir.join(&name);
    fs::write_file(&to, &data).map_err(|e| format!("{e}"))?;
    Ok(format!("{to}"))
}
