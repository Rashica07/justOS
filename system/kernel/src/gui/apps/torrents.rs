//! Torrent: files taken from many people at once ([`crate::torrent`] does
//! the work, this is its window).
//!
//! One field on top: a magnet link or the address of a torrent file starts
//! a download, other words search the Internet Archive's torrents (free
//! books, films, music, programs). Under it the downloads, or what the
//! search found.
//!
//! - Invio in the field: download or search. Esc: back to the downloads.
//! - A click on the round button stops a download or goes on with it, the
//!   folder shows its files, the basket takes it off the list (the files
//!   stay).
//!
//! A link that comes from another program waits in the field: a download
//! starts only when the user says so.

use crate::dev::input::{Key, KeyEvent};
use crate::gui::gfx::{Canvas, Rect};
use crate::gui::text::Font;
use crate::gui::ui::{self, LineEdit};
use crate::gui::wm::{self, Action, App};
use crate::sync::Mutex;
use crate::torrent::{self, Row, State};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use justtorrent::search::{self, Found};

const HEADER: i32 = 68;
const ROW: i32 = 74;
const HINT: &str = "Incolla un link magnet, o cerca film, musica e libri liberi";

/// A link from another program, for the window.
static GIVEN: Mutex<Option<String>> = Mutex::new(None);

/// Whether `what` is something to download, not words to look for.
pub fn is_link(what: &str) -> bool {
    let w = what.trim().to_ascii_lowercase();
    let path = w.split(['?', '#']).next().unwrap_or("");
    w.starts_with("magnet:") || ((w.starts_with("http://") || w.starts_with("https://")) && path.ends_with(".torrent"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hot {
    Field,
    Go,
    Back,
    Toggle(usize),
    Folder(usize),
    Remove(usize),
    Take(usize),
}

enum Answer {
    Found(Vec<Found>),
    Added,
    Error(String),
}

pub struct Torrents {
    field: LineEdit,
    rows: Vec<Row>,
    /// What the search found, when it is shown.
    found: Option<Vec<Found>>,
    /// What a thread is doing, and what it says at the end.
    busy: Option<&'static str>,
    answer: Arc<Mutex<Option<Answer>>>,
    note: String,
    scroll: i32,
    hot: Option<Hot>,
    last: Rect,
    seen: u64,
}

impl Torrents {
    pub fn new() -> Torrents {
        Torrents {
            field: LineEdit::new("", 4000),
            rows: torrent::rows(),
            found: None,
            busy: None,
            answer: Arc::new(Mutex::new(None)),
            note: String::new(),
            scroll: 0,
            hot: None,
            last: Rect::new(0, 0, 820, 560),
            seen: 0,
        }
    }

    /// The window with `link` in its field, to say yes to.
    pub fn with(link: &str) -> Torrents {
        *GIVEN.lock() = Some(String::from(link));
        Torrents::new()
    }

    fn work(&mut self, what: &'static str, f: impl FnOnce() -> Answer + Send + 'static) {
        if self.busy.is_some() {
            return;
        }
        self.note.clear();
        let to = self.answer.clone();
        if crate::task::spawn("torrent-ui", move || *to.lock() = Some(f())).is_some() {
            self.busy = Some(what);
        }
    }

    fn add(&mut self, what: String) {
        self.work("Aggiungo…", move || match torrent::add(&what) {
            Ok(_) => Answer::Added,
            Err(e) => Answer::Error(e),
        });
    }

    fn go(&mut self) {
        let what = String::from(self.field.text.trim());
        if what.is_empty() {
            return;
        }
        if is_link(&what) || what.contains("://") || what.starts_with("sys:/") {
            self.add(what);
            return;
        }
        self.work("Cerco…", move || match crate::net::http::get(&search::url(&what)) {
            Ok(r) if r.ok() => search::parse(&r.body).map_or_else(|| Answer::Error(String::from("La ricerca non risponde.")), Answer::Found),
            Ok(r) => Answer::Error(format!("La ricerca risponde con l'errore {}.", r.status)),
            Err(e) => Answer::Error(format!("La ricerca non risponde: {e}")),
        });
    }

    fn go_rect(area: Rect) -> Rect {
        Rect::new(area.right() - 16 - 120, area.y + 16, 120, 40)
    }

    fn back_rect(area: Rect) -> Rect {
        Rect::new(area.x + 16, area.y + 18, 36, 36)
    }

    fn field_rect(&self, area: Rect) -> Rect {
        let x = if self.found.is_some() { area.x + 62 } else { area.x + 16 };
        Rect::new(x, area.y + 16, Self::go_rect(area).x - 10 - x, 40)
    }

    fn list_rect(area: Rect) -> Rect {
        Rect::new(area.x + 12, area.y + HEADER, area.w - 24, area.h - HEADER - 40)
    }

    fn len(&self) -> usize {
        self.found.as_ref().map_or(self.rows.len(), Vec::len)
    }

    fn row_rect(&self, area: Rect, i: usize) -> Rect {
        let l = Self::list_rect(area);
        Rect::new(l.x, l.y + i as i32 * ROW - self.scroll, l.w, ROW - 6)
    }

    /// A row's buttons, from the right.
    fn btn(r: Rect, n: i32) -> Rect {
        Rect::new(r.right() - 14 - 36 - n * 42, r.y + (r.h - 36) / 2, 36, 36)
    }

    fn take_btn(r: Rect) -> Rect {
        Rect::new(r.right() - 14 - 104, r.y + (r.h - 36) / 2, 104, 36)
    }

    fn hot_at(&self, area: Rect, x: i32, y: i32) -> Option<Hot> {
        if Self::go_rect(area).contains(x, y) {
            return Some(Hot::Go);
        }
        if self.found.is_some() && Self::back_rect(area).contains(x, y) {
            return Some(Hot::Back);
        }
        if self.field_rect(area).contains(x, y) {
            return Some(Hot::Field);
        }
        let l = Self::list_rect(area);
        if !l.contains(x, y) {
            return None;
        }
        let i = ((y - l.y + self.scroll) / ROW) as usize;
        if i >= self.len() {
            return None;
        }
        let r = self.row_rect(area, i);
        if self.found.is_some() {
            return Self::take_btn(r).contains(x, y).then_some(Hot::Take(i));
        }
        [Hot::Remove(i), Hot::Folder(i), Hot::Toggle(i)].into_iter().enumerate().find(|(n, _)| Self::btn(r, *n as i32).contains(x, y)).map(|(_, h)| h)
    }

    fn says(r: &Row) -> (String, u32) {
        let speed = |n: u64| format!("{}/s", torrent::size(n));
        let of = format!("{} {} {}", torrent::size(r.done), justlang::of(), torrent::size(r.total));
        match r.state {
            State::Off => (format!("In pausa · {of}"), ui::text_dim()),
            State::Looking => (format!("Cerco chi ce l'ha… · {} connessi", r.peers), ui::text_dim()),
            State::Checking => (format!("Controllo i file · {of}"), ui::text_dim()),
            State::Down => {
                let left = match (r.total - r.done.min(r.total)).checked_div(r.down) {
                    Some(s) if s < 60 => format!(" · {s} s"),
                    Some(s) if s < 5400 => format!(" · {} min", s / 60),
                    Some(s) if s < 360_000 => format!(" · {} ore", s / 3600),
                    _ => String::new(),
                };
                (format!("{of} · {} · {} connessi{left}", speed(r.down), r.peers), ui::text_dim())
            }
            State::Sharing => (format!("Finito · {} · condivido a {}", torrent::size(r.total), speed(r.up)), ui::GREEN),
            State::Done => (format!("Finito · {}", torrent::size(r.total)), ui::GREEN),
            State::Failed => (r.error.clone(), ui::RED),
        }
    }

    fn draw_rows(&self, c: &mut Canvas, area: Rect) {
        let k = ui::kit();
        let l = Self::list_rect(area);
        for (i, t) in self.rows.iter().enumerate() {
            let r = self.row_rect(area, i);
            if r.bottom() < l.y || r.y > l.bottom() {
                continue;
            }
            c.fill_round(r, 16, ui::cell());
            let w = r.w - 32 - 3 * 42 - 14;
            k.text_fit(c, Font::Strong, r.x + 16, r.y + 18, w, &t.name, ui::text());
            let part = t.done.min(t.total) * 1000 / t.total.max(1);
            ui::cell_bar(c, Rect::new(r.x + 16, r.y + 31, w, 6), part as u32, t.state == State::Down);
            let (says, col) = Self::says(t);
            k.text_fit(c, Font::Small, r.x + 16, r.y + 52, w, &says, col);
            let on = !matches!(t.state, State::Off | State::Failed | State::Done);
            if t.state != State::Done {
                ui::icon_button(c, Self::btn(r, 2), if on { "pause" } else { "play" }, self.hot == Some(Hot::Toggle(i)));
            }
            ui::icon_button(c, Self::btn(r, 1), "folder", self.hot == Some(Hot::Folder(i)));
            ui::icon_button(c, Self::btn(r, 0), "trash-2", self.hot == Some(Hot::Remove(i)));
        }
        if self.rows.is_empty() {
            let r = Rect::new(l.x + 30, l.y + 70, l.w - 60, 160);
            k.empty(c, r, ui::symbol("magnet"), "Nessun download", Some("Incolla un link magnet o apri un file .torrent: i file finiscono in Scaricati."));
        }
    }

    fn draw_found(&self, c: &mut Canvas, area: Rect, found: &[Found]) {
        let k = ui::kit();
        let l = Self::list_rect(area);
        for (i, f) in found.iter().enumerate() {
            let r = self.row_rect(area, i);
            if r.bottom() < l.y || r.y > l.bottom() {
                continue;
            }
            c.fill_round(r, 16, ui::cell());
            let (kind, icon) = match f.kind.as_str() {
                "movies" => ("Video", "film"),
                "audio" | "etree" => ("Musica", "music"),
                "texts" => ("Libro", "book-open"),
                "software" => ("Programma", "package"),
                "image" => ("Immagini", "image"),
                _ => ("File", "file"),
            };
            k.icon_mid(c, icon, 20, r.x + 28, r.y + r.h / 2, ui::text_dim());
            let w = r.w - 54 - 134;
            k.text_fit(c, Font::Strong, r.x + 54, r.y + 24, w, &f.title, ui::text());
            let sub = format!("{} · {}", justlang::tr(kind), torrent::size(f.size));
            k.text_fit(c, Font::Small, r.x + 54, r.y + 46, w, &sub, ui::text_dim());
            ui::button(c, Self::take_btn(r), "Scarica", false, self.hot == Some(Hot::Take(i)));
        }
        if found.is_empty() {
            let r = Rect::new(l.x + 30, l.y + 70, l.w - 60, 160);
            k.empty(c, r, ui::symbol("search-x"), "Nessun risultato", Some("La ricerca guarda nell'Internet Archive, una biblioteca di opere libere."));
        }
    }
}

impl App for Torrents {
    fn title(&self) -> String {
        String::from("Torrent")
    }

    fn icon(&self) -> &str {
        "torrents"
    }

    fn kind(&self) -> &'static str {
        "torrents"
    }

    fn size(&self) -> (i32, i32) {
        (820, 560)
    }

    fn resizable(&self) -> bool {
        true
    }

    fn menus(&self) -> Vec<wm::Menu> {
        alloc::vec![wm::Menu::new(
            "Torrent",
            alloc::vec![wm::item("Apri Scaricati", "folder", wm::ctrl(Key::Char('o'))), wm::item("Torna ai download", "arrow-left", wm::key(Key::Escape))]
        )]
    }

    fn draw(&mut self, c: &mut Canvas, area: Rect, _blur: &Canvas, focused: bool) {
        self.last = area;
        let l = Self::list_rect(area);
        self.scroll = self.scroll.clamp(0, (self.len() as i32 * ROW - l.h).max(0));
        if self.found.is_some() {
            ui::icon_button(c, Self::back_rect(area), "arrow-left", self.hot == Some(Hot::Back));
        }
        self.field.draw(c, self.field_rect(area), HINT, focused);
        let go = if is_link(&self.field.text) { "Scarica" } else { "Cerca" };
        ui::button(c, Self::go_rect(area), go, true, self.hot == Some(Hot::Go));
        let saved = c.clip();
        c.set_clip(saved.intersect(&l));
        match &self.found {
            Some(f) => self.draw_found(c, area, f),
            None => self.draw_rows(c, area),
        }
        c.set_clip(saved);
        let y = area.bottom() - 20;
        let k = ui::kit();
        let (says, col) = match self.busy {
            Some(b) => (b, ui::text_dim()),
            None if !self.note.is_empty() => (self.note.as_str(), ui::RED),
            None if self.found.is_some() => ("Dall'Internet Archive: materiale libero, per nome.", ui::text_faint()),
            None => ("Scarica solo ciò che hai il diritto di avere.", ui::text_faint()),
        };
        k.text_fit(c, Font::Small, area.x + 22, y, area.w - 44, says, col);
    }

    fn press(&mut self, x: i32, y: i32, double: bool, area: Rect) -> Action {
        let (ax, ay) = (area.x + x, area.y + y);
        match self.hot_at(area, ax, ay) {
            Some(Hot::Field) => {
                let r = self.field_rect(area);
                self.field.press(r, ax, double);
            }
            Some(Hot::Go) => self.go(),
            Some(Hot::Back) => {
                self.found = None;
                self.scroll = 0;
            }
            Some(Hot::Take(i)) => {
                if let Some(t) = self.found.as_ref().and_then(|f| f.get(i)).map(|f| f.torrent.clone()) {
                    self.add(t);
                }
            }
            Some(Hot::Toggle(i)) => {
                if let Some(r) = self.rows.get(i) {
                    match r.state {
                        State::Done => {}
                        State::Off | State::Failed => torrent::resume(&r.hash),
                        _ => torrent::pause(&r.hash),
                    }
                }
                self.rows = torrent::rows();
            }
            Some(Hot::Folder(i)) => {
                let path = self.rows.get(i).map(|r| r.path.clone()).filter(|p| crate::fs::abs(p).is_ok_and(|p| crate::fs::is_dir(&p)));
                return Action::OpenFile(path.unwrap_or_else(|| String::from("sys:/home/Scaricati")));
            }
            Some(Hot::Remove(i)) => {
                if let Some(r) = self.rows.get(i) {
                    torrent::remove(&r.hash, false);
                }
                self.rows = torrent::rows();
            }
            None => return Action::None,
        }
        Action::Redraw
    }

    fn hover(&mut self, at: Option<(i32, i32)>, area: Rect) -> bool {
        let h = at.and_then(|(x, y)| self.hot_at(area, area.x + x, area.y + y));
        let changed = h != self.hot;
        self.hot = h;
        changed
    }

    fn key(&mut self, ev: KeyEvent) -> Action {
        match ev.key {
            Key::Enter => self.go(),
            Key::Escape => {
                self.found = None;
                self.scroll = 0;
            }
            Key::Char('o') if ev.ctrl => return Action::OpenFile(String::from("sys:/home/Scaricati")),
            _ if !self.field.key(&ev) => return Action::None,
            _ => {}
        }
        Action::Redraw
    }

    fn scroll(&mut self, lines: i32) -> bool {
        self.scroll += lines * 48;
        true
    }

    fn drop_files(&mut self, paths: &[String], _x: i32, _y: i32, _area: Rect) -> Option<Action> {
        let t = paths.iter().find(|p| p.to_ascii_lowercase().ends_with(".torrent"))?;
        self.add(t.clone());
        Some(Action::Redraw)
    }

    fn tick(&mut self) -> bool {
        let mut changed = false;
        if let Some(link) = GIVEN.lock().take() {
            self.field.set(&link);
            self.found = None;
            changed = true;
        }
        if let Some(a) = self.answer.lock().take() {
            self.busy = None;
            changed = true;
            match a {
                Answer::Found(f) => self.found = Some(f),
                Answer::Added => {
                    self.found = None;
                    self.field.set("");
                }
                Answer::Error(e) => self.note = e,
            }
            self.scroll = 0;
        }
        let now = crate::time::uptime_ms() / 1000;
        if now != self.seen {
            self.seen = now;
            let rows = torrent::rows();
            let still = |r: &Row| matches!(r.state, State::Off | State::Done | State::Failed);
            if rows.len() != self.rows.len() || rows.iter().zip(&self.rows).any(|(a, b)| a.state != b.state || !still(a)) {
                self.rows = rows;
                changed = true;
            }
        }
        changed
    }
}
