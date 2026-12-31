//! The films and the sounds of a page: the players behind its `video` and
//! `audio` elements, what the scripts tell them and what they answer.

use crate::net::{Done, Net, Want};
use crate::tab::Tab;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use justgfx::{Canvas, Rect};
use justjson::Value;
use justmedia::play::{Event, Player, Speaker, PIECE};
use justpage::player::{self, Film, Part, State};
use justpage::{Hit, NodeId, Page};
use justrt::sound::Sound;
use justui::now_ms;

/// The most films a page may have open.
const MOST: usize = 24;
/// How often the scripts learn the time, in milliseconds.
const TICK: u64 = 250;
/// How long the controls stay after the pointer moved.
const STAY: u64 = 2500;

struct Out(Sound);

impl Speaker for Out {
    fn write(&self, frames: &[[i16; 2]]) -> usize {
        if frames.is_empty() { 0 } else { self.0.write(frames) }
    }

    fn heard(&self) -> u64 {
        self.0.heard()
    }

    fn play(&self, on: bool) {
        self.0.play(on);
    }

    fn volume(&self, v: u32) {
        self.0.volume(v);
    }

    fn rate(&self, rate: u32) {
        self.0.rate(rate);
    }

    fn flush(&self) {
        self.0.flush();
    }
}

fn open(rate: u32) -> Option<Box<dyn Speaker>> {
    Sound::open(rate).ok().map(|s| Box::new(Out(s)) as Box<dyn Speaker>)
}

/// A player as the page shows it.
struct Screen {
    player: RefCell<Player>,
    /// The picture as it was last shown; emptied when there is another.
    shown: RefCell<Option<Rc<Canvas>>>,
    fresh: Cell<bool>,
    muted: Cell<bool>,
    /// When the pointer last moved over it.
    pointed: Cell<u64>,
}

impl Screen {
    fn bare(&self, now: u64) -> bool {
        self.player.borrow().playing() && now > self.pointed.get() + STAY
    }
}

impl Film for Screen {
    fn state(&self) -> State {
        let p = self.player.borrow();
        State {
            time: p.time(),
            length: if p.length.is_finite() { p.length } else { 0.0 },
            playing: p.playing(),
            muted: self.muted.get(),
            bare: p.size().0 > 0 && p.playing() && now_ms() > self.pointed.get() + STAY,
        }
    }

    fn size(&self) -> Option<(f32, f32)> {
        let (w, h) = self.player.borrow().size();
        (w > 0 && h > 0).then_some((w as f32, h as f32))
    }

    fn show(&self, w: i32, h: i32, scale: i32) -> Option<Rc<Canvas>> {
        let mut shown = self.shown.borrow_mut();
        let good = |c: &Rc<Canvas>| c.w == w && c.h == h && c.scale() == scale;
        if !self.fresh.get() {
            if let Some(c) = shown.as_ref().filter(|c| good(c)) {
                return Some(c.clone());
            }
        }
        if w as i64 * h as i64 * scale as i64 * scale as i64 > 16_000_000 {
            return None;
        }
        let p = self.player.borrow();
        let picture = p.picture()?;
        let mut c = shown.take().filter(good).and_then(|c| Rc::try_unwrap(c).ok()).unwrap_or_else(|| Canvas::new_at(w, h, 0xFF00_0000, scale));
        picture.paint(c.pixel_width() as usize, c.pixel_height() as usize, &mut c.px);
        let c = Rc::new(c);
        *shown = Some(c.clone());
        self.fresh.set(false);
        Some(c)
    }
}

struct Entry {
    screen: Rc<Screen>,
    url: String,
    ticked: u64,
    /// Its controls were not shown when it was last painted.
    bare: bool,
    /// It is painted again.
    dirty: bool,
}

#[derive(Default)]
pub struct Films {
    all: BTreeMap<u32, Entry>,
}

fn list(all: &[(f64, f64)]) -> String {
    let mut s = String::from("[");
    for (i, (a, b)) in all.iter().enumerate() {
        s.push_str(&format!("{}[{a:.3},{b:.3}]", if i > 0 { "," } else { "" }));
    }
    s.push(']');
    s
}

impl Films {
    pub fn clear(&mut self) {
        self.all.clear();
    }

    pub fn wakes(&self) -> u64 {
        let now = now_ms();
        self.all.values().filter_map(|e| e.screen.player.borrow().wakes()).min().map_or(u64::MAX, |w| now + w)
    }

    /// Some of them are to be painted again, and nothing else of the page.
    pub fn dirty(&self) -> bool {
        self.all.values().any(|e| e.dirty)
    }

    /// Where those are, once painted.
    pub fn take_dirty(&mut self, page: &Page, hits: &[Hit]) -> Vec<Rect> {
        self.all.iter_mut().filter_map(|(k, e)| if core::mem::take(&mut e.dirty) { page.film_rect(hits, *k) } else { None }).collect()
    }

    fn entry(&mut self, id: u32, player: Player, url: &str) -> Option<Rc<dyn Film>> {
        if self.all.len() >= MOST && !self.all.contains_key(&id) {
            return None;
        }
        let screen = Rc::new(Screen { player: RefCell::new(player), shown: RefCell::default(), fresh: Cell::new(true), muted: Cell::new(false), pointed: Cell::new(0) });
        self.all.insert(id, Entry { screen: screen.clone(), url: String::from(url), ticked: 0, bare: false, dirty: false });
        Some(screen)
    }
}

impl Tab {
    /// Does what the scripts told a film to.
    pub fn film(&mut self, c: &Value) {
        let id = c.get("id").as_i64().unwrap_or(0) as u32;
        let num = |n: &str| c.get(n).as_f64().unwrap_or(0.0);
        let what = c.get("do").str();
        let mut raw = c.get("raw").as_i64().map(|n| self.body(n));
        let new = match what {
            "open" => Some(match raw.take() {
                Some(d) => (Player::whole(open, Rc::new(d)), ""),
                None => (Player::remote(open), c.get("url").str()),
            }),
            "source" => Some((Player::parts(open), "")),
            "close" => {
                self.films.all.remove(&id);
                self.shelf.films.remove(&id);
                return;
            }
            _ => None,
        };
        if let Some((player, url)) = new {
            match self.films.entry(id, player, url) {
                Some(s) => {
                    self.shelf.films.insert(id, s);
                }
                None => self.film_says(id, "{e:'failed'}"),
            }
            return;
        }
        let Some(e) = self.films.all.get_mut(&id) else { return };
        let part = num("part") as usize;
        let mut p = e.screen.player.borrow_mut();
        let mut good = true;
        match what {
            "play" => p.play(),
            "pause" => p.pause(),
            "seek" => p.seek(num("t")),
            "volume" => {
                p.volume(num("v") as f32);
                e.screen.muted.set(c.get("muted").as_bool() == Some(true));
            }
            "speed" => p.speed(num("v") as f32),
            "length" => p.length = if num("v") < 0.0 { f64::INFINITY } else { num("v") },
            "part" => {
                p.add_part();
            }
            "append" => good = p.append(part, raw.unwrap_or_default(), num("offset")),
            "cut" => p.cut(part, num("a"), num("b")),
            "abort" => p.abort(part),
            "end" => p.finished = true,
            "more" => p.finished = false,
            _ => {}
        }
        e.dirty |= matches!(what, "play" | "pause" | "seek" | "volume");
        e.screen.pointed.set(now_ms());
        let said = (matches!(what, "append" | "cut") && c.get("still").is_null())
            .then(|| format!("{{e:'part',part:{part},have:{},bad:{}}}", list(&p.buffered(part)), !good));
        drop(p);
        if let Some(s) = said {
            self.film_says(id, &s);
        }
    }

    fn film_says(&mut self, id: u32, what: &str) {
        self.call(&format!("__page.film({id},{what})"));
        self.hurry();
    }

    /// Goes on with the films for a little while.
    pub fn play_films(&mut self, net: &mut Net, front: bool) {
        let mut said: Vec<(u32, String)> = Vec::new();
        let mut asks = Vec::new();
        let start = now_ms();
        for (id, e) in &mut self.films.all {
            let mut p = e.screen.player.borrow_mut();
            let at = now_ms();
            for x in p.step(at, &mut || now_ms() > start + 14) {
                let what = match x {
                    Event::Picture => {
                        e.screen.fresh.set(true);
                        e.dirty |= front;
                        continue;
                    }
                    Event::Known { length, width, height } => {
                        let l = if length.is_finite() { format!("{length}") } else { String::from("Infinity") };
                        said.push((*id, format!("{{e:'known',length:{l},w:{width},h:{height}}}")));
                        continue;
                    }
                    Event::Ready => "ready",
                    Event::Playing => "playing",
                    Event::Waiting => "waiting",
                    Event::Sought => "sought",
                    Event::Ended => "ended",
                    Event::Failed(_) => "failed",
                };
                e.dirty = true;
                e.ticked = at;
                said.push((*id, format!("{{e:'{what}',t:{:.3},have:{}}}", p.time(), list(&p.buffered(0)))));
            }
            if p.playing() && at >= e.ticked + TICK {
                e.ticked = at;
                e.dirty |= front && (p.size().0 == 0 || !e.bare);
                said.push((*id, format!("{{e:'tick',t:{:.3},have:{}}}", p.time(), list(&p.buffered(0)))));
            }
            asks.extend(p.wants().into_iter().map(|n| (*id, n, e.url.clone())));
            drop(p);
            let bare = e.screen.bare(at);
            e.dirty |= front && bare != e.bare;
            e.bare = bare;
        }
        for (id, n, url) in asks {
            let range = format!("bytes={}-{}", n * PIECE, (n + 1) * PIECE - 1);
            self.ask_with(Want::Film(id, n), &url, Vec::from([(String::from("Range"), range)]), net);
        }
        for (id, s) in said {
            self.film_says(id, &s);
        }
    }

    pub fn film_came(&mut self, id: u32, piece: u64, d: Done) {
        let Some(e) = self.films.all.get_mut(&id).filter(|e| e.url == d.url) else { return };
        let mut p = e.screen.player.borrow_mut();
        match d.got {
            Ok(g) if g.status == 206 => {
                let size = g.header("content-range").rsplit('/').next().and_then(|n| n.trim().parse().ok());
                p.arrived(piece, Some(g.body), size);
            }
            Ok(g) if g.status == 200 => p.whole_file(g.body),
            _ => p.arrived(piece, None, None),
        }
    }

    /// The pointer moved over an element.
    pub fn film_pointed(&mut self, n: NodeId) {
        if let Some(e) = self.films.all.get_mut(&self.page.dom.node(n).key) {
            e.screen.pointed.set(now_ms());
            if e.bare {
                e.dirty = true;
            }
        }
    }

    /// Uses the controls of a film, if they are at this point.
    pub fn film_press(&mut self, n: NodeId, x: i32, y: i32) -> bool {
        let d = &self.page.dom;
        let sound = d.tag(n) == "audio";
        if !(sound || d.tag(n) == "video") || !d.has(n, "controls") {
            return false;
        }
        let key = d.node(n).key;
        let Some(r) = self.page.film_rect(&self.hits, key) else { return false };
        let (what, v) = match player::part_at(r, sound, x, y) {
            Part::Play | Part::Rest => ("play", 0.0),
            Part::Seek(v) => ("seek", v),
            Part::Mute => ("mute", 0.0),
            Part::Full => ("full", 0.0),
        };
        self.call(&format!("__page.filmDo({key},'{what}',{v})"));
        true
    }
}
