//! The wheel over dragged files: with files carried, a tap (not a hold) of
//! Shift, Ctrl or Alt opens it around the pointer, and letting go of the
//! files on a slice converts them, changes them or does something with them.
//! Another of the three keys turns it into that key's wheel; the same one,
//! or Esc, closes it; the middle and outside it are "never mind". The files
//! themselves are never changed (but for the bin): what is made goes beside
//! them, under a free name.
//!
//! What suits which files, and the conversions, are in `justconv` (with the
//! credit for the idea); here are the picture, the pointer and the thread
//! that reads and writes the files.

use super::{carry_rect, Carry, Desktop, Looper};
use crate::dev::input::{self, Key, Modifier};
use crate::fs::{self, Path};
use crate::gui::apps::clock::dial;
use crate::gui::gfx::{Canvas, Rect};
use crate::gui::text::{self, Font};
use crate::gui::{self, dnd, res, thumbs, ui};
use crate::sync::Mutex;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use justconv::{Op, Unpacked, Wheel};
use justlang::tr;

/// The rim and the hole, and where the labels are.
const OUTER: i32 = 156;
const INNER: i32 = 58;
const MIDDLE: i32 = 108;
/// Before the pointer has moved this far no slice is chosen: a wheel pushed
/// in from the screen's edge may open with one under it.
const STILL: i32 = 12;

/// A file read or an archive unpacked, at most; and what stays free.
const MAX_BYTES: u64 = 512 << 20;
const RESERVE: u64 = 64 << 20;

const HINT: &str = "Tocca Maiusc per convertire, Ctrl per gli strumenti, Alt per le azioni";

pub(super) struct Open {
    wheel: Wheel,
    ops: Vec<Op>,
    /// The centre, and where the pointer was.
    at: (i32, i32),
    from: (i32, i32),
    moved: bool,
    hot: Option<usize>,
}

impl Open {
    fn rect(&self) -> Rect {
        Rect::new(self.at.0 - OUTER, self.at.1 - OUTER, OUTER * 2, OUTER * 2)
    }

    pub(super) fn area(&self) -> Rect {
        ui::with_shadow(self.rect())
    }

    /// The operation under the pointer.
    fn chosen(&self) -> Option<Op> {
        self.hot.map(|i| self.ops[i])
    }

    pub(super) fn draw(&self, c: &mut Canvas, carry: &Carry) {
        let (cx, cy) = self.at;
        let r = self.rect();
        ui::drop_shadow(c, r, OUTER, 16, 90);
        ui::panel(c, r, OUTER);
        let n = self.ops.len() as u32;
        if let Some(i) = self.hot {
            let len = 1000 / n;
            c.arc_span(cx, cy, OUTER - 5, OUTER - INNER - 5, (i as u32 * 1000 / n + 1000 - len / 2) % 1000, len, ui::ACCENT);
        }
        c.stroke_round(Rect::new(cx - INNER, cy - INNER, INNER * 2, INNER * 2), INNER, 1, ui::line());
        let (sh, _) = text::metrics(Font::Small);
        for (i, op) in self.ops.iter().enumerate() {
            let (dx, dy) = dial((i as i32 * 120 / n as i32 + 1) / 2);
            let (x, y) = (cx + dx * MIDDLE / 1000, cy + dy * MIDDLE / 1000);
            let color = if self.hot == Some(i) { ui::INK } else { ui::text() };
            let lines = text::wrap(Font::Small, &tr(op.label()), 76);
            let top = y - lines.len() as i32 * sh / 2;
            for (k, line) in lines.iter().enumerate() {
                text::draw_centered(c, Font::Small, x, top + k as i32 * sh, line, color);
            }
        }
        res::draw_icon_faded(c, carry.icon, 44, cx - 22, cy - 38, 235);
        let below = if n == 0 { "Niente per questi file" } else { self.wheel.title() };
        for (k, line) in text::wrap(Font::Small, &tr(below), INNER * 2 - 16).iter().enumerate() {
            text::draw_centered(c, Font::Small, cx, cy + 10 + k as i32 * sh, line, ui::text_dim());
        }
    }
}

impl Desktop {
    /// Where the line that tells of the wheels is, while files are carried.
    pub(super) fn wheel_hint(&self) -> Rect {
        let w = text::width(Font::Small, &tr(HINT)) + 28;
        Rect::new((self.w - w) / 2, self.bar_rest().y - 58, w, 28)
    }

    pub(super) fn draw_wheel_hint(&self, c: &mut Canvas) {
        let r = self.wheel_hint();
        ui::drop_shadow(c, r, 14, 8, 50);
        ui::panel(c, r, 14);
        let (sh, _) = text::metrics(Font::Small);
        text::draw_centered(c, Font::Small, r.x + r.w / 2, r.y + (r.h - sh) / 2, &tr(HINT), ui::text_dim());
    }

    /// A key while files are carried; true if it was for the wheel (or for
    /// letting go of the files).
    pub(super) fn carry_key(&mut self, l: &mut Looper, key: Key) -> bool {
        let Some(carry) = &mut self.carry else { return false };
        let (x, y) = self.mouse;
        let wheel = match key {
            Key::Tap(Modifier::Shift) => Wheel::Convert,
            Key::Tap(Modifier::Ctrl) => Wheel::Tools,
            Key::Tap(Modifier::Alt) => Wheel::Actions,
            Key::Escape if carry.wheel.is_none() => {
                let over = carry.over.take();
                self.leave_window(l, over);
                if let Some(carry) = self.carry.take() {
                    self.drag = None;
                    self.carry_end(l, &carry);
                }
                return true;
            }
            Key::Escape => {
                self.close_wheel(l);
                return true;
            }
            _ => return false,
        };
        let old = carry.wheel.take();
        if let Some(o) = &old {
            l.damage_over(o.area());
            if o.wheel == wheel {
                self.close_wheel(l);
                return true;
            }
        }
        let files: Vec<(String, bool)> =
            carry.paths.iter().filter_map(|p| fs::abs(p).ok()).map(|p| (String::from(p.name()), fs::is_dir(&p))).collect();
        let files: Vec<(&str, bool)> = files.iter().map(|f| (f.0.as_str(), f.1)).collect();
        let ops = justconv::ops(wheel, &files);
        // The centre stays where it was when one wheel turns into another.
        let at = old.map_or_else(
            || {
                let keep = |v: i32, max: i32| v.clamp(OUTER + 4, (max - OUTER - 4).max(OUTER + 4));
                (keep(x, self.w), keep(y, self.h))
            },
            |o| o.at,
        );
        // What was under the files hears that they went.
        let over = carry.over.take();
        carry.dock = None;
        let open = Open { wheel, ops, at, from: (x, y), moved: false, hot: None };
        l.damage_over(open.area());
        l.damage_over(carry_rect(x, y));
        carry.wheel = Some(open);
        l.damage_over(ui::with_shadow(self.wheel_hint()));
        self.leave_window(l, over);
        self.carry_hover(l, -1, -1);
        true
    }

    fn close_wheel(&mut self, l: &mut Looper) {
        let (x, y) = self.mouse;
        if let Some(o) = self.carry.as_mut().and_then(|c| c.wheel.take()) {
            l.damage_over(o.area());
        }
        l.damage_over(ui::with_shadow(self.wheel_hint()));
        self.carry_move(l, (x, y), x, y);
    }

    /// The window `id` has no files over it any more.
    fn leave_window(&mut self, l: &mut Looper, id: Option<u32>) {
        let Some(paths) = self.carry.as_ref().map(|c| c.paths.clone()) else { return };
        if let Some(win) = id.and_then(|id| self.window_mut(id)) {
            let body = win.body();
            if win.app.drop_over(None, &paths, body) {
                l.damage(win.bounds());
            }
        }
    }

    /// The pointer moved with a wheel open.
    pub(super) fn wheel_move(&mut self, l: &mut Looper, x: i32, y: i32) {
        let Some(o) = self.carry.as_mut().and_then(|c| c.wheel.as_mut()) else { return };
        o.moved |= (x - o.from.0).abs() + (y - o.from.1).abs() > STILL;
        let hot = justconv::slice_at(x - o.at.0, y - o.at.1, o.ops.len(), INNER, OUTER).filter(|_| o.moved);
        if hot != o.hot {
            o.hot = hot;
            l.damage_over(o.area());
        }
    }

    /// The files were let go with a wheel open.
    pub(super) fn wheel_drop(&mut self, l: &mut Looper, carry: Carry) {
        self.carry_end(l, &carry);
        let Some(op) = carry.wheel.as_ref().and_then(Open::chosen) else { return };
        let paths = carry.paths;
        match op {
            Op::CopyPath => {
                let plain: Vec<String> = paths.iter().map(|p| fs::abs(p).map_or_else(|_| p.clone(), |p| format!("{p}"))).collect();
                gui::set_clipboard(&plain.join("\n"));
                self.notify(l, tr("Percorso copiato").into(), plain.join(", "), String::from("files"));
            }
            _ => start(op, paths),
        }
    }
}

/// Something was written: the windows look again.
static DONE: AtomicBool = AtomicBool::new(false);

pub(super) fn take_done() -> bool {
    DONE.load(Ordering::Relaxed) && DONE.swap(false, Ordering::AcqRel)
}

/// Does `op` in a thread, one after the other, and says how it went.
fn start(op: Op, paths: Vec<String>) {
    /// The one at work: two would choose the same free name, and share the
    /// memory each thinks it has.
    static WORK: Mutex<()> = Mutex::new(());
    // The decoders keep tables on the stack.
    let ran = crate::task::spawn_big("wheel", 256 << 10, move || {
        let one = WORK.lock();
        let r = run(op, &paths);
        drop(one);
        // What was made is the title: a passing notification shows no more.
        match r {
            Ok(said) => gui::notify(&said, op.label(), "files"),
            Err(e) => gui::notify(&e, op.label(), "files"),
        }
        DONE.store(true, Ordering::Release);
        input::wake_gui_soon();
    });
    if ran.is_none() {
        gui::notify("Non c'è abbastanza memoria.", op.label(), "files");
    }
}

/// Makes what `op` makes of the files; says what, or why not. What was made
/// before a failure stays.
pub(crate) fn run(op: Op, paths: &[String]) -> Result<String, String> {
    let files: Vec<Path> = paths.iter().filter_map(|p| fs::abs(p).ok()).collect();
    let first = files.first().ok_or("il file non c'è più")?;
    let made = match op {
        Op::Bin => {
            let n = dnd::to_bin(paths)?;
            // Apps: the window that asks says the rest.
            if n == 0 {
                return Ok(String::from("Conferma nella finestra che si è aperta."));
            }
            return Ok(if n == 1 { format!("{} è nel cestino.", first.name()) } else { format!("{n} elementi sono nel cestino.") });
        }
        Op::Duplicate => {
            for (f, p) in files.iter().zip(paths) {
                dnd::transfer(core::slice::from_ref(p), &f.parent(), true)?;
            }
            return Ok(if files.len() == 1 {
                format!("{} ha una copia accanto.", first.name())
            } else {
                format!("{} copie accanto agli originali.", files.len())
            });
        }
        Op::Zip => {
            let (mut found, mut size) = (Vec::new(), 0);
            for f in &files {
                gather(f, String::from(f.name()), &mut found, &mut size, 0)?;
            }
            let entries: Vec<_> = found
                .iter()
                .map(|(name, data)| justzip::NewEntry { name, data, mode: if name.ends_with('/') { 0o755 } else { 0o644 } })
                .collect();
            save(first, "", "zip", &justzip::zip(&entries))?
        }
        Op::Pdf => {
            let mut pages = Vec::new();
            for f in &files {
                pages.push(justconv::Page::new(&picture(f)?));
            }
            save(first, "", "pdf", &justconv::pdf(&pages))?
        }
        _ => {
            let mut made = String::new();
            for f in &files {
                made = one(op, f).map_err(|e| format!("{}: {}", f.name(), tr(&e)))?;
            }
            made
        }
    };
    Ok(if op.joins() || files.len() == 1 { format!("Fatto: {made}") } else { format!("Fatti {} file.", files.len()) })
}

/// One file made of one file; the name of what was made.
fn one(op: Op, f: &Path) -> Result<String, String> {
    let is = justconv::ext(f.name());
    match op {
        Op::Wav | Op::Loud => {
            let data = whole(f)?;
            let mut d = justaudio::Decoder::open(&data[..]).map_err(|_| "l'audio non si legge")?;
            let rate = d.info().rate;
            // The sound itself, then the file made of it.
            let room = room();
            if d.info().frames * 8 > room {
                return Err("è troppo lungo per la memoria libera".into());
            }
            let mut sound = Vec::new();
            while d.next(&mut sound) {
                if sound.len() as u64 * 8 > room {
                    return Err("è troppo lungo per la memoria libera".into());
                }
            }
            if sound.is_empty() {
                return Err("l'audio non si legge".into());
            }
            if op == Op::Loud && !justconv::loud(&mut sound) {
                return Err("il volume è già al massimo".into());
            }
            save(f, if op == Op::Loud { "volume" } else { "" }, "wav", &justconv::wav(rate, &sound))
        }
        Op::Txt => {
            let text = justzip::pdf_text(&whole(f)?).filter(|t| !t.trim().is_empty()).ok_or("non c'è testo da leggere")?;
            save(f, "", "txt", text.as_bytes())
        }
        Op::Csv | Op::Tsv => {
            let data = whole(f)?;
            let text = String::from_utf8_lossy(&data);
            let tabs = op == Op::Tsv;
            save(f, "", if tabs { "tsv" } else { "csv" }, justconv::table(&text, is == "tsv", tabs).as_bytes())
        }
        Op::Extract => extract(f),
        Op::Compress => {
            let size = fs::stat(f).map_err(|e| format!("{e}"))?.size;
            let data = justconv::picture(&picture(f)?, op).unwrap_or_default();
            if data.len() as u64 >= size {
                return Err("è già compatta così".into());
            }
            save(f, "compressa", "jpg", &data)
        }
        Op::Png | Op::Jpg | Op::Bmp | Op::Qoi | Op::Ico => {
            let ext = match op {
                Op::Png => "png",
                Op::Jpg => "jpg",
                Op::Bmp => "bmp",
                Op::Qoi => "qoi",
                _ => "ico",
            };
            save(f, "", ext, &justconv::picture(&picture(f)?, op).unwrap_or_default())
        }
        _ => {
            let word = match op {
                Op::Left | Op::Right => "ruotata",
                Op::Mirror => "specchiata",
                Op::Square => "quadrata",
                Op::Grey => "bianco e nero",
                _ => "dimezzata",
            };
            let img = justconv::edited(picture(f)?, op);
            // A JPEG stays one, anything else becomes a PNG.
            let (ext, to) = if matches!(is.as_str(), "jpg" | "jpeg") { ("jpg", Op::Jpg) } else { ("png", Op::Png) };
            save(f, word, ext, &justconv::picture(&img, to).unwrap_or_default())
        }
    }
}

/// Bytes that may be used now.
fn room() -> u64 {
    crate::mem::frame::stats().0.saturating_sub(RESERVE).min(MAX_BYTES)
}

fn picture(f: &Path) -> Result<Canvas, String> {
    let size = fs::stat(f).map_err(|e| format!("{e}"))?.size;
    if size > thumbs::MAX_FILE {
        return Err("la foto è troppo grande".into());
    }
    thumbs::read(f, size).and_then(|d| thumbs::decode(&d)).ok_or_else(|| "la foto non si legge, o è troppo grande".into())
}

/// A whole file, a piece at a time (the file system is let go in between).
fn whole(f: &Path) -> Result<Vec<u8>, String> {
    let size = fs::stat(f).map_err(|e| format!("{e}"))?.size;
    if size > room() / 2 {
        return Err("è troppo grande per la memoria libera".into());
    }
    let mut data = alloc::vec![0u8; size as usize];
    let mut at = 0;
    while at < data.len() {
        let end = (at + (256 << 10)).min(data.len());
        match fs::read_at(f, at as u64, &mut data[at..end]).map_err(|e| format!("{e}"))? {
            0 => break,
            n => at += n,
        }
    }
    data.truncate(at);
    Ok(data)
}

/// The files of `f` (a folder with everything in it, without its links) for
/// an archive, named from `name`.
fn gather(f: &Path, name: String, out: &mut Vec<(String, Vec<u8>)>, size: &mut u64, deep: u32) -> Result<(), String> {
    if !fs::is_dir(f) {
        let data = whole(f)?;
        *size += data.len() as u64;
        // As much again for the archive.
        if *size > MAX_BYTES || data.len() as u64 > room() / 2 {
            return Err("è troppo grande per la memoria libera".into());
        }
        out.push((name, data));
        return Ok(());
    }
    if deep > 32 {
        return Err("ci sono troppe cartelle una dentro l'altra".into());
    }
    out.push((format!("{name}/"), Vec::new()));
    for (e, st) in fs::list_dir(f).map_err(|e| format!("{e}"))? {
        if matches!(st.kind, justfs::Kind::Dir | justfs::Kind::File) {
            gather(&f.join(&e.name), format!("{name}/{}", e.name), out, size, deep + 1)?;
        }
    }
    Ok(())
}

/// Writes `data` beside `f`, with its name (and `word` after it) and
/// another extension; the name it got.
fn save(f: &Path, word: &str, ext: &str, data: &[u8]) -> Result<String, String> {
    let dir = f.parent();
    let name = f.name();
    let stem = if fs::is_dir(f) { name } else { stem(name) };
    let name = if word.is_empty() { format!("{stem}.{ext}") } else { format!("{stem} {}.{ext}", tr(word)) };
    let name = dnd::free_name(&dir, &name);
    write(&dir.join(&name), data)?;
    Ok(name)
}

/// Nothing is left of a file that could not be written whole.
fn write(to: &Path, data: &[u8]) -> Result<(), String> {
    fs::write_file(to, data).map_err(|e| {
        let _ = fs::remove(to);
        format!("{e}")
    })
}

fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s,
        _ => name,
    }
}

/// Unpacks an archive into a new folder beside it; the folder's name.
fn extract(f: &Path) -> Result<String, String> {
    let data = whole(f)?;
    let bad = "non è un archivio che si legge, o è troppo grande";
    let dir = f.parent();
    let base = stem(f.name());
    let files = match justconv::unpack(&data, (room() / 2) as usize).ok_or(bad)? {
        Unpacked::One(inner) => {
            let name = dnd::free_name(&dir, base);
            write(&dir.join(&name), &inner)?;
            return Ok(name);
        }
        Unpacked::Files(files) => files,
    };
    drop(data);
    let name = dnd::free_name(&dir, base.strip_suffix(".tar").unwrap_or(base));
    let to = dir.join(&name);
    fs::make_dir(&to).map_err(|e| format!("{e}"))?;
    for (name, data) in files {
        let mut at = to.clone();
        for part in name.split('/') {
            at = at.join(part);
        }
        match data {
            None => fs::make_dir(&at).map_err(|e| format!("{e}"))?,
            Some(d) => {
                let up = at.parent();
                if !fs::exists(&up) {
                    fs::make_dir(&up).map_err(|e| format!("{e}"))?;
                }
                fs::write_file(&at, &d).map_err(|e| format!("{e}"))?;
            }
        }
    }
    Ok(name)
}
