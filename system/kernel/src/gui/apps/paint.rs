//! Paint: drawing on a picture, as Windows' Paint. Pencil, brush,
//! highlighter, eraser, fill, line, rectangle, ellipse and the eyedropper,
//! twelve colours, three sizes, undo and redo; pictures are saved as QOI in
//! Immagini (Foto and Anteprima open them).
//!
//! The snipping tool (Just+Maiusc+S) opens its snips here too, with the
//! tools that mark a picture up: pen, highlighter, eraser (which brings
//! the snip back) and crop... the snip is saved already, "Salva" writes
//! the marks into it.

use super::picker::{Picked, Picker};
use crate::dev::input::{Key, KeyEvent};
use crate::fs;
use crate::gui::gfx::{blend, Canvas, Rect};
use crate::gui::qoi;
use crate::gui::text::{self, Font};
use crate::gui::ui;
use crate::gui::wm::{self, Action, App};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const BAR_H: i32 = 52;
const BTN: i32 = 36;
const PAD: i32 = 12;
const SWATCH: i32 = 22;
/// How many steps "Annulla" goes back.
const UNDO_MAX: usize = 12;
const PICTURES: &str = "sys:/home/Immagini";
const IMAGE_FILES: &[&str] = &["qoi", "png", "jpg", "jpeg", "bmp", "gif"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Pencil,
    Brush,
    Marker,
    Eraser,
    Fill,
    Line,
    Rect,
    Ellipse,
    Pick,
}

const TOOLS: [(Tool, &str, &str); 9] = [
    (Tool::Pencil, "pencil", "Matita"),
    (Tool::Brush, "brush", "Pennello"),
    (Tool::Marker, "highlighter", "Evidenziatore"),
    (Tool::Eraser, "eraser", "Gomma"),
    (Tool::Fill, "paint-bucket", "Riempimento"),
    (Tool::Line, "slash", "Linea"),
    (Tool::Rect, "square", "Rettangolo"),
    (Tool::Ellipse, "circle", "Ellisse"),
    (Tool::Pick, "pipette", "Contagocce"),
];
/// The tools of a snip.
const SNIP_TOOLS: [Tool; 4] = [Tool::Pencil, Tool::Marker, Tool::Eraser, Tool::Rect];

const COLORS: [u32; 12] = [
    0xFF1D_1D1F, 0xFFFF_FFFF, 0xFF8E_8E93, 0xFFFF_3B30, 0xFFFF_5A1F, 0xFFFF_CC00, 0xFF34_C759, 0xFF00_C7BE, 0xFF0A_84FF, 0xFF5E_5CE6,
    0xFFBF_5AF2, 0xFFA2_845E,
];
/// Brush sizes in pixels: small, medium, large.
const SIZES: [i32; 3] = [2, 6, 14];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hot {
    Tool(usize),
    Size(usize),
    Color(usize),
    Undo,
    Redo,
    Save,
}

pub struct Paint {
    img: Canvas,
    /// The snip as it was taken (the eraser brings it back), for a snip.
    base: Option<Canvas>,
    undo: Vec<Canvas>,
    redo: Vec<Canvas>,
    tool: Tool,
    color: u32,
    size: usize,
    path: Option<String>,
    dirty: bool,
    /// The picture before the stroke or shape being drawn.
    before: Option<Canvas>,
    /// The last point of the stroke, or where the shape started, in pixels
    /// of the picture.
    from: Option<(i32, i32)>,
    hot: Option<Hot>,
    picker: Option<Picker>,
    area: Rect,
    /// A few words at the bottom ("Salvato in Immagini").
    note: String,
}

impl Paint {
    /// A white picture of `w` x `h` pixels.
    pub fn new() -> Paint {
        Paint::with(Canvas::new(960, 600, 0xFFFF_FFFF), None, None)
    }

    /// The picture at `path` (a QOI, PNG, JPEG or GIF), opened from File.
    pub fn open(path: &str) -> Paint {
        match load(path) {
            Some(img) => Paint::with(img, None, Some(String::from(path))),
            None => {
                let mut p = Paint::new();
                p.note = String::from("Impossibile aprire l'immagine");
                p
            }
        }
    }

    /// A snip, saved at `path` already.
    pub fn snip(shot: &Canvas, path: Option<String>) -> Paint {
        let img = flat(shot);
        let mut p = Paint::with(dup(&img), Some(img), path);
        p.tool = Tool::Pencil;
        p.color = COLORS[3];
        p.size = 1;
        p
    }

    fn with(img: Canvas, base: Option<Canvas>, path: Option<String>) -> Paint {
        Paint {
            img,
            base,
            undo: Vec::new(),
            redo: Vec::new(),
            tool: Tool::Brush,
            color: COLORS[0],
            size: 1,
            path,
            dirty: false,
            before: None,
            from: None,
            hot: None,
            picker: None,
            area: Rect::new(0, 0, 0, 0),
            note: String::new(),
        }
    }

    fn tools(&self) -> Vec<(Tool, &'static str, &'static str)> {
        if self.base.is_some() {
            TOOLS.iter().copied().filter(|t| SNIP_TOOLS.contains(&t.0)).collect()
        } else {
            TOOLS.to_vec()
        }
    }

    fn colors(&self) -> &'static [u32] {
        if self.base.is_some() {
            &COLORS[..10]
        } else {
            &COLORS
        }
    }

    // ------------------------------------------------------------------
    // Where things are

    fn tool_rect(area: Rect, i: usize) -> Rect {
        Rect::new(area.x + PAD + i as i32 * (BTN + 4), area.y + (BAR_H - BTN) / 2, BTN, BTN)
    }

    fn size_rect(&self, area: Rect, i: usize) -> Rect {
        let x = Self::tool_rect(area, self.tools().len()).x + 12;
        Rect::new(x + i as i32 * 30, area.y + (BAR_H - 30) / 2, 30, 30)
    }

    fn color_rect(&self, area: Rect, i: usize) -> Rect {
        let x = self.size_rect(area, SIZES.len()).x + 14;
        Rect::new(x + i as i32 * (SWATCH + 6), area.y + (BAR_H - SWATCH) / 2, SWATCH, SWATCH)
    }

    fn save_rect(area: Rect) -> Rect {
        let w = ui::kit().width(Font::Strong, "Salva") + 36;
        Rect::new(area.right() - PAD - w, area.y + (BAR_H - BTN) / 2, w, BTN)
    }

    fn redo_rect(area: Rect) -> Rect {
        let s = Self::save_rect(area);
        Rect::new(s.x - 10 - BTN, s.y, BTN, BTN)
    }

    fn undo_rect(area: Rect) -> Rect {
        let r = Self::redo_rect(area);
        Rect::new(r.x - 4 - BTN, r.y, BTN, BTN)
    }

    /// Where the picture can go.
    fn stage(area: Rect) -> Rect {
        Rect::new(area.x + PAD, area.y + BAR_H + 4, area.w - 2 * PAD, area.h - BAR_H - 4 - 30)
    }

    /// Where the picture is drawn: as big as it is, smaller if it does
    /// not fit, in the middle.
    fn view(&self, area: Rect) -> Rect {
        let st = Self::stage(area).grow(-8);
        let (iw, ih) = (self.img.pixel_width().max(1), self.img.pixel_height().max(1));
        let (mut w, mut h) = (iw, ih);
        if w > st.w || h > st.h {
            // Fit, keeping the shape.
            if iw as i64 * st.h as i64 > ih as i64 * st.w as i64 {
                w = st.w;
                h = (ih as i64 * st.w as i64 / iw as i64) as i32;
            } else {
                h = st.h;
                w = (iw as i64 * st.h as i64 / ih as i64) as i32;
            }
        }
        Rect::new(st.x + (st.w - w) / 2, st.y + (st.h - h) / 2, w.max(1), h.max(1))
    }

    /// A point of the window as a pixel of the picture.
    fn to_img(&self, x: i32, y: i32) -> (i32, i32) {
        let v = self.view(self.area);
        let px = ((x - v.x) as i64 * self.img.pixel_width() as i64 / v.w as i64) as i32;
        let py = ((y - v.y) as i64 * self.img.pixel_height() as i64 / v.h as i64) as i32;
        (px, py)
    }

    fn hit(&self, area: Rect, x: i32, y: i32) -> Option<Hot> {
        let n = self.tools().len();
        if let Some(i) = (0..n).find(|&i| Self::tool_rect(area, i).contains(x, y)) {
            return Some(Hot::Tool(i));
        }
        if let Some(i) = (0..SIZES.len()).find(|&i| self.size_rect(area, i).contains(x, y)) {
            return Some(Hot::Size(i));
        }
        if let Some(i) = (0..self.colors().len()).find(|&i| self.color_rect(area, i).grow(3).contains(x, y)) {
            return Some(Hot::Color(i));
        }
        if Self::undo_rect(area).contains(x, y) {
            return Some(Hot::Undo);
        }
        if Self::redo_rect(area).contains(x, y) {
            return Some(Hot::Redo);
        }
        if Self::save_rect(area).contains(x, y) {
            return Some(Hot::Save);
        }
        None
    }

    // ------------------------------------------------------------------
    // Drawing on the picture

    fn remember(&mut self) {
        self.undo.push(dup(&self.img));
        if self.undo.len() > UNDO_MAX {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn do_undo(&mut self) {
        if let Some(old) = self.undo.pop() {
            self.redo.push(core::mem::replace(&mut self.img, old));
            self.dirty = true;
        }
    }

    fn do_redo(&mut self) {
        if let Some(new) = self.redo.pop() {
            self.undo.push(core::mem::replace(&mut self.img, new));
            self.dirty = true;
        }
    }

    fn radius(&self) -> i32 {
        let s = SIZES[self.size];
        match self.tool {
            Tool::Pencil => (s / 2).max(1),
            Tool::Marker => s * 2 + 4,
            Tool::Eraser => s + 4,
            _ => s,
        }
    }

    /// One piece of a stroke, from `a` to `b`.
    fn stroke(&mut self, a: (i32, i32), b: (i32, i32)) {
        let r = self.radius();
        match self.tool {
            Tool::Marker => {
                let color = self.color;
                let before = self.before.take();
                if let Some(bf) = &before {
                    segment(&mut self.img, a, b, r, |x, y, cov, img| {
                        let under = bf.pixel(x, y);
                        let now = img.pixel(x, y);
                        let c = blend(under, color, 110 * cov / 255);
                        // The darker of the two: a stroke over itself does
                        // not get darker.
                        if luma(c) < luma(now) {
                            img.set_pixel(x, y, c);
                        }
                    });
                }
                self.before = before;
            }
            Tool::Eraser => {
                let base = self.base.take();
                segment(&mut self.img, a, b, r, |x, y, cov, img| {
                    let back = base.as_ref().map_or(0xFFFF_FFFF, |b| b.pixel(x, y));
                    let c = blend(img.pixel(x, y), back, cov);
                    img.set_pixel(x, y, c);
                });
                self.base = base;
            }
            _ => {
                let color = self.color;
                segment(&mut self.img, a, b, r, |x, y, cov, img| {
                    let c = blend(img.pixel(x, y), color, cov);
                    img.set_pixel(x, y, c);
                });
            }
        }
    }

    /// The shape from `a` to `b` on the picture as it was before it.
    fn shape(&mut self, a: (i32, i32), b: (i32, i32)) {
        let Some(before) = &self.before else { return };
        self.img = dup(before);
        let r = (SIZES[self.size] / 2).max(1);
        let color = self.color;
        let line = |img: &mut Canvas, p: (i32, i32), q: (i32, i32)| {
            segment(img, p, q, r, |x, y, cov, img| {
                let c = blend(img.pixel(x, y), color, cov);
                img.set_pixel(x, y, c);
            });
        };
        match self.tool {
            Tool::Line => line(&mut self.img, a, b),
            Tool::Rect => {
                let (x0, y0, x1, y1) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
                line(&mut self.img, (x0, y0), (x1, y0));
                line(&mut self.img, (x1, y0), (x1, y1));
                line(&mut self.img, (x1, y1), (x0, y1));
                line(&mut self.img, (x0, y1), (x0, y0));
            }
            Tool::Ellipse => {
                // Round a unit circle in 72 steps (Minsky's: it closes),
                // stretched to the box.
                let (cx, cy) = ((a.0 + b.0) as i64, (a.1 + b.1) as i64);
                let (rx, ry) = ((b.0 - a.0).abs() as i64, (b.1 - a.1).abs() as i64);
                const ONE: i64 = 1 << 16;
                const STEP: i64 = 5719; // 2π / 72, in 1/65536
                let (mut u, mut v) = (ONE, 0i64);
                let at = |u: i64, v: i64| (((cx * ONE + rx * u) / (2 * ONE)) as i32, ((cy * ONE + ry * v) / (2 * ONE)) as i32);
                let mut prev = at(u, v);
                for _ in 0..73 {
                    u -= STEP * v / ONE;
                    v += STEP * u / ONE;
                    let next = at(u, v);
                    line(&mut self.img, prev, next);
                    prev = next;
                }
            }
            _ => {}
        }
    }

    /// Fills the area of one colour around (`x`, `y`) with the colour.
    fn fill(&mut self, x: i32, y: i32) {
        let (w, h) = (self.img.pixel_width(), self.img.pixel_height());
        if x < 0 || y < 0 || x >= w || y >= h {
            return;
        }
        let target = self.img.pixel(x, y);
        let color = self.color;
        if target == color {
            return;
        }
        // Colours this close count as the same (the soft edges of strokes).
        let same = |c: u32| close(c, target);
        let mut seen = alloc::vec![false; (w * h) as usize];
        let mut stack = alloc::vec![(x, y)];
        while let Some((sx, sy)) = stack.pop() {
            // The run of the row through (sx, sy).
            let mut l = sx;
            while l > 0 && !seen[(sy * w + l - 1) as usize] && same(self.img.pixel(l - 1, sy)) {
                l -= 1;
            }
            let mut r = sx;
            while r + 1 < w && !seen[(sy * w + r + 1) as usize] && same(self.img.pixel(r + 1, sy)) {
                r += 1;
            }
            for xx in l..=r {
                let i = (sy * w + xx) as usize;
                if seen[i] {
                    continue;
                }
                seen[i] = true;
                self.img.set_pixel(xx, sy, color);
                for ny in [sy - 1, sy + 1] {
                    if ny >= 0 && ny < h && !seen[(ny * w + xx) as usize] && same(self.img.pixel(xx, ny)) {
                        stack.push((xx, ny));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Files

    fn default_name(&self) -> String {
        let d = crate::time::from_epoch(crate::time::now());
        format!("Disegno {}-{:02}-{:02} alle {:02}.{:02}.png", d.year, d.month, d.day, d.hour, d.min)
    }

    fn save(&mut self) -> Action {
        match self.path.clone() {
            Some(p) if encoder(&p).is_some() => self.save_to(&p),
            _ => {
                let name = self.default_name();
                ensure_dir(PICTURES);
                self.picker = Some(Picker::save(PICTURES, &name));
                Action::Redraw
            }
        }
    }

    fn save_to(&mut self, path: &str) -> Action {
        let (path, encode) = match encoder(path) {
            Some(e) => (String::from(path), e),
            None => (format!("{path}.png"), png as Encoder),
        };
        match fs::abs(&path).and_then(|p| fs::write_file(&p, &encode(&self.img))) {
            Ok(()) => {
                self.path = Some(path.clone());
                self.dirty = false;
                let name = path.rsplit('/').next().unwrap_or(&path);
                self.note = format!("Salvato: {name}");
            }
            Err(e) => self.note = format!("Non salvato: {e}"),
        }
        Action::Redraw
    }

    fn new_picture(&mut self) {
        self.remember();
        self.img = Canvas::new(960, 600, 0xFFFF_FFFF);
        self.base = None;
        self.path = None;
        self.dirty = false;
        self.note.clear();
    }

    fn picked(&mut self, p: Picked) -> Action {
        match p {
            Picked::Nothing => {}
            Picked::Cancel => self.picker = None,
            Picked::Open(path) => {
                self.picker = None;
                match load(&path) {
                    Some(img) => {
                        self.remember();
                        self.img = img;
                        self.base = None;
                        self.path = Some(path);
                        self.dirty = false;
                        self.note.clear();
                    }
                    None => self.note = String::from("Impossibile aprire l'immagine"),
                }
            }
            Picked::Save(path) => {
                self.picker = None;
                return self.save_to(&path);
            }
        }
        Action::Redraw
    }

    fn do_command(&mut self, menu: usize, item: usize) -> Action {
        match (menu, item) {
            (0, 0) => self.new_picture(),
            (0, 1) => {
                ensure_dir(PICTURES);
                self.picker = Some(Picker::open(PICTURES, IMAGE_FILES));
            }
            (0, 3) => return self.save(),
            (0, 4) => {
                ensure_dir(PICTURES);
                let name = self.path.as_deref().and_then(|p| p.rsplit('/').next()).map(String::from).unwrap_or_else(|| self.default_name());
                self.picker = Some(Picker::save(PICTURES, &name));
            }
            (1, 0) => self.do_undo(),
            (1, 1) => self.do_redo(),
            (1, 3) => {
                // "Cancella tutto": white, or the snip as it was taken.
                self.remember();
                self.img = self.base.as_ref().map(dup).unwrap_or_else(|| Canvas::new(self.img.pixel_width(), self.img.pixel_height(), 0xFFFF_FFFF));
                self.dirty = true;
            }
            _ => return Action::None,
        }
        Action::Redraw
    }
}

/// `shot` with one pixel per unit (a snip of a screen with two).
fn flat(shot: &Canvas) -> Canvas {
    let (w, h) = (shot.pixel_width(), shot.pixel_height());
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            px.push(shot.pixel(x, y) | 0xFF00_0000);
        }
    }
    Canvas::from_pixels(w, h, px)
}

type Encoder = fn(&Canvas) -> Vec<u8>;

fn png(img: &Canvas) -> Vec<u8> {
    justimage::encode_png(img, false)
}

fn jpeg(img: &Canvas) -> Vec<u8> {
    let (w, h) = (img.pixel_width() as usize, img.pixel_height() as usize);
    justimage::encode_jpeg(&img.px, w, h, w, 92)
}

/// What writes a file with the extension of `path`, if one it can write.
fn encoder(path: &str) -> Option<Encoder> {
    match path.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" => Some(png),
        "jpg" | "jpeg" => Some(jpeg),
        "qoi" => Some(qoi::encode),
        _ => None,
    }
}

fn load(path: &str) -> Option<Canvas> {
    let data = fs::abs(path).and_then(|p| fs::read_file(&p)).ok()?;
    let img = qoi::decode(&data).or_else(|| justimage::decode(&data))?;
    // A transparent picture on white, as Paint shows it.
    let (w, h) = (img.pixel_width(), img.pixel_height());
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let p = img.pixel(x, y);
            px.push(blend(0xFFFF_FFFF, p, p >> 24) | 0xFF00_0000);
        }
    }
    Some(Canvas::from_pixels(w, h, px))
}

fn ensure_dir(dir: &str) {
    if let Ok(p) = fs::abs(dir) {
        if !fs::exists(&p) {
            let _ = fs::make_dir(&p);
        }
    }
}

fn luma(c: u32) -> u32 {
    (((c >> 16) & 0xFF) * 3 + ((c >> 8) & 0xFF) * 6 + (c & 0xFF)) / 10
}

/// Are two colours near enough for a fill to go over both?
fn close(a: u32, b: u32) -> bool {
    let d = |s: u32| (((a >> s) & 0xFF) as i32 - ((b >> s) & 0xFF) as i32).abs();
    d(16) + d(8) + d(0) <= 48
}

/// Calls `put(x, y, coverage, img)` for each pixel of the picture within
/// `r` pixels of the segment from `a` to `b` (coverage 0..=255, soft at
/// the edge).
fn segment(img: &mut Canvas, a: (i32, i32), b: (i32, i32), r: i32, mut put: impl FnMut(i32, i32, u32, &mut Canvas)) {
    let (w, h) = (img.pixel_width(), img.pixel_height());
    let x0 = (a.0.min(b.0) - r - 1).max(0);
    let x1 = (a.0.max(b.0) + r + 1).min(w - 1);
    let y0 = (a.1.min(b.1) - r - 1).max(0);
    let y1 = (a.1.max(b.1) + r + 1).min(h - 1);
    // In 1/16 of a pixel.
    let (dx, dy) = ((b.0 - a.0) as i64 * 16, (b.1 - a.1) as i64 * 16);
    let len2 = dx * dx + dy * dy;
    let edge = r as i64 * 16 + 8;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (px, py) = ((x - a.0) as i64 * 16, (y - a.1) as i64 * 16);
            let (qx, qy) = if len2 > 0 {
                let t = (px * dx + py * dy).clamp(0, len2);
                (px - dx * t / len2, py - dy * t / len2)
            } else {
                (px, py)
            };
            let d = isqrt64(qx * qx + qy * qy);
            let cov = (edge - d).clamp(0, 16);
            if cov > 0 {
                put(x, y, (cov * 255 / 16) as u32, img);
            }
        }
    }
}

fn isqrt64(n: i64) -> i64 {
    if n <= 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// A copy of `c`.
fn dup(c: &Canvas) -> Canvas {
    let (w, h) = (c.pixel_width(), c.pixel_height());
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            px.push(c.pixel(x, y));
        }
    }
    Canvas::from_pixels(w, h, px)
}

impl App for Paint {
    fn title(&self) -> String {
        let mark = if self.dirty { " — modificato" } else { "" };
        // A snip's file name is long (date and time): the title says only
        // what it is, so it leaves room for the menus.
        if self.base.is_some() {
            return format!("Ritaglio{mark}");
        }
        let name = self.path.as_deref().and_then(|p| p.rsplit('/').next()).unwrap_or("Senza titolo");
        format!("Paint · {name}{mark}")
    }

    fn icon(&self) -> &str {
        if self.base.is_some() {
            "snipping"
        } else {
            "paint"
        }
    }

    fn kind(&self) -> &'static str {
        "paint"
    }

    fn size(&self) -> (i32, i32) {
        let (w, h) = (self.img.pixel_width(), self.img.pixel_height());
        ((w + 2 * PAD + 16).clamp(860, 1280), (h + BAR_H + 50).clamp(520, 820))
    }

    fn resizable(&self) -> bool {
        true
    }

    fn menus(&self) -> Vec<wm::Menu> {
        use crate::dev::input::Key as K;
        alloc::vec![
            wm::Menu::new(
                "File",
                alloc::vec![
                    wm::command("Nuovo", "file-plus"),
                    wm::command("Apri…", "folder-open"),
                    wm::line(),
                    wm::item("Salva", "save", wm::ctrl(K::Char('s'))),
                    wm::command("Salva con nome…", "save-all"),
                ]
            ),
            wm::Menu::new(
                "Modifica",
                alloc::vec![
                    wm::item("Annulla", "undo-2", wm::ctrl(K::Char('z'))),
                    wm::item("Ripeti", "redo-2", wm::ctrl(K::Char('y'))),
                    wm::line(),
                    wm::command("Cancella tutto", "trash-2"),
                ]
            ),
        ]
    }

    fn command(&mut self, menu: usize, item: usize) -> Action {
        self.do_command(menu, item)
    }

    fn draw(&mut self, c: &mut Canvas, area: Rect, _blur: &Canvas, _focused: bool) {
        self.area = area;
        let kit = ui::kit();
        // The tools.
        for (i, (t, icon, _)) in self.tools().iter().enumerate() {
            let r = Self::tool_rect(area, i);
            let on = *t == self.tool;
            if on {
                c.fill_round(r, 10, ui::accent());
            } else if self.hot == Some(Hot::Tool(i)) {
                c.fill_round(r, 10, ui::hover());
            }
            kit.icon_mid(c, icon, 18, r.x + r.w / 2, r.y + r.h / 2, if on { ui::ink() } else { ui::text() });
        }
        // The sizes: dots of the size.
        for i in 0..SIZES.len() {
            let r = self.size_rect(area, i);
            if i == self.size {
                c.fill_round(r, 8, ui::sel());
            } else if self.hot == Some(Hot::Size(i)) {
                c.fill_round(r, 8, ui::hover());
            }
            c.fill_circle(r.x + r.w / 2, r.y + r.h / 2, [2, 4, 7][i], ui::text());
        }
        // The colours.
        for (i, &col) in self.colors().iter().enumerate() {
            let r = self.color_rect(area, i);
            if col == self.color {
                c.stroke_round(r.grow(3), (SWATCH + 6) / 2, 2, ui::text());
            }
            c.fill_round(r, SWATCH / 2, col);
            c.stroke_round(r, SWATCH / 2, 1, ui::line());
        }
        ui::icon_button(c, Self::undo_rect(area), "undo-2", self.hot == Some(Hot::Undo) && !self.undo.is_empty());
        ui::icon_button(c, Self::redo_rect(area), "redo-2", self.hot == Some(Hot::Redo) && !self.redo.is_empty());
        ui::button(c, Self::save_rect(area), "Salva", true, self.hot == Some(Hot::Save));
        // The picture, on a grey stage.
        let st = Self::stage(area);
        c.fill_round(st, 12, if ui::is_light() { 0xFFDD_DDE2 } else { 0xFF2A_2A30 });
        let v = self.view(area);
        c.shadow(v, 2, 10, 60);
        if v.w * c.scale() < self.img.pixel_width() {
            // Shrunk to fit: filtered, or thin lines and letters lose
            // whole columns of pixels.
            c.draw_resampled(&self.img, v.x * 256, v.y * 256, v.w * 256, v.h * 256, 255);
        } else {
            // As big or bigger: sharp pixels, for drawing.
            c.draw_scaled(&self.img, v, 255);
        }
        // The foot: the size, and what happened last.
        let foot = format!("{} × {} pixel", self.img.pixel_width(), self.img.pixel_height());
        let fy = st.bottom() + 15;
        kit.text_mid(c, Font::Small, area.x + PAD, fy, &foot, ui::text_dim());
        if !self.note.is_empty() {
            text::draw_right(c, Font::Small, area.right() - PAD, fy - 8, &self.note, ui::text_dim());
        }
        if let Some(p) = &mut self.picker {
            p.draw(c, area);
        }
    }

    fn press(&mut self, x: i32, y: i32, double: bool, area: Rect) -> Action {
        let (ax, ay) = (area.x + x, area.y + y);
        if let Some(p) = &mut self.picker {
            let got = p.press(ax, ay, double, area);
            return self.picked(got);
        }
        self.note.clear();
        match self.hit(area, ax, ay) {
            Some(Hot::Tool(i)) => {
                if let Some(t) = self.tools().get(i) {
                    self.tool = t.0;
                }
                return Action::Redraw;
            }
            Some(Hot::Size(i)) => {
                self.size = i;
                return Action::Redraw;
            }
            Some(Hot::Color(i)) => {
                self.color = self.colors()[i];
                if self.tool == Tool::Eraser || self.tool == Tool::Pick {
                    self.tool = Tool::Brush;
                    if self.base.is_some() {
                        self.tool = Tool::Pencil;
                    }
                }
                return Action::Redraw;
            }
            Some(Hot::Undo) => {
                self.do_undo();
                return Action::Redraw;
            }
            Some(Hot::Redo) => {
                self.do_redo();
                return Action::Redraw;
            }
            Some(Hot::Save) => return self.save(),
            None => {}
        }
        let v = self.view(area);
        if !v.contains(ax, ay) {
            return Action::None;
        }
        let p = self.to_img(ax, ay);
        match self.tool {
            Tool::Pick => {
                self.color = self.img.pixel(p.0, p.1) | 0xFF00_0000;
                self.tool = if self.base.is_some() { Tool::Pencil } else { Tool::Brush };
            }
            Tool::Fill => {
                self.remember();
                self.fill(p.0, p.1);
                self.dirty = true;
            }
            Tool::Line | Tool::Rect | Tool::Ellipse => {
                self.remember();
                self.before = Some(dup(&self.img));
                self.from = Some(p);
            }
            _ => {
                self.remember();
                self.before = Some(dup(&self.img));
                self.from = Some(p);
                self.stroke(p, p);
                self.dirty = true;
            }
        }
        Action::Redraw
    }

    fn drag(&mut self, x: i32, y: i32, area: Rect) -> bool {
        if self.picker.is_some() {
            return false;
        }
        let Some(from) = self.from else { return false };
        let p = self.to_img(area.x + x, area.y + y);
        match self.tool {
            Tool::Line | Tool::Rect | Tool::Ellipse => self.shape(from, p),
            _ => {
                self.stroke(from, p);
                self.from = Some(p);
            }
        }
        self.dirty = true;
        true
    }

    fn release(&mut self, _area: Rect) -> Action {
        self.from = None;
        self.before = None;
        Action::Redraw
    }

    fn hover(&mut self, at: Option<(i32, i32)>, area: Rect) -> bool {
        if let Some(p) = &mut self.picker {
            return p.hover(at.map(|(x, y)| (area.x + x, area.y + y)), area);
        }
        let h = at.and_then(|(x, y)| self.hit(area, area.x + x, area.y + y));
        let changed = h != self.hot;
        self.hot = h;
        changed
    }

    fn scroll(&mut self, lines: i32) -> bool {
        self.picker.as_mut().is_some_and(|p| p.scroll(lines))
    }

    fn key(&mut self, ev: KeyEvent) -> Action {
        if let Some(p) = &mut self.picker {
            let got = p.key(ev);
            return self.picked(got);
        }
        if ev.ctrl {
            match ev.key {
                Key::Char('z' | 'Z') if ev.shift => self.do_redo(),
                Key::Char('z' | 'Z') => self.do_undo(),
                Key::Char('y' | 'Y') => self.do_redo(),
                Key::Char('s' | 'S') => return self.save(),
                Key::Char('n' | 'N') => self.new_picture(),
                Key::Char('o' | 'O') => return self.do_command(0, 1),
                _ => return Action::None,
            }
            return Action::Redraw;
        }
        // The tools by their first letter, as in Paint.
        let t = match ev.key {
            Key::Char('p' | 'P') => Tool::Pencil,
            Key::Char('b' | 'B') => Tool::Brush,
            Key::Char('e' | 'E') => Tool::Eraser,
            Key::Char('h' | 'H') => Tool::Marker,
            _ => return Action::None,
        };
        if self.tools().iter().any(|x| x.0 == t) {
            self.tool = t;
        }
        Action::Redraw
    }
}
