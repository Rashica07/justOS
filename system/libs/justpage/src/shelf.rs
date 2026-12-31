//! The pictures a page shows, kept at the sizes it shows them.

use crate::player::Film;
use crate::Pictures;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use justgfx::Canvas;

/// The most memory scaled copies may take, in pixels.
const COPIES: usize = 12 << 20;

enum Kept {
    Raster(Rc<Canvas>),
    /// Drawn again at every size.
    Vector(Vec<u8>, (f32, f32)),
    Nothing,
}

#[derive(Default)]
struct Copies {
    all: BTreeMap<(String, i32, i32), Rc<Canvas>>,
    pixels: usize,
}

#[derive(Default)]
pub struct Shelf {
    kept: BTreeMap<String, Kept>,
    copies: RefCell<Copies>,
    /// Asked for while laying out or painting, and not here.
    missing: RefCell<Vec<String>>,
    /// What plays in the page, by the key of its element.
    pub films: BTreeMap<u32, Rc<dyn Film>>,
}

impl Shelf {
    /// Puts a picture in, from the bytes of its file; nothing for one that
    /// could not be had. True when it can be shown.
    pub fn put(&mut self, name: &str, data: &[u8]) -> bool {
        let kept = if justimage::svg::sniff(data) {
            justimage::svg::size(data).map(|(w, h)| Kept::Vector(data.to_vec(), (w as f32, h as f32)))
        } else {
            justimage::decode(data).map(|c| Kept::Raster(Rc::new(c)))
        };
        let shown = kept.is_some();
        self.kept.insert(String::from(name), kept.unwrap_or(Kept::Nothing));
        shown
    }

    /// Puts in a picture that is drawn already: a canvas of the page.
    pub fn put_drawn(&mut self, name: &str, c: Canvas) {
        self.kept.insert(String::from(name), Kept::Raster(Rc::new(c)));
        let mut copies = self.copies.borrow_mut();
        copies.all.clear();
        copies.pixels = 0;
    }

    /// A picture as it is, or, where it is drawn again at every size, as
    /// large as asked.
    pub fn whole(&self, name: &str, w: i32, h: i32) -> Option<Rc<Canvas>> {
        match self.kept.get(name)? {
            Kept::Raster(c) => Some(c.clone()),
            Kept::Vector(..) => self.get(name, w, h),
            Kept::Nothing => None,
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.kept.contains_key(name)
    }

    /// The pictures asked for since the last time, `data:` ones included.
    pub fn wanted(&self) -> Vec<String> {
        core::mem::take(&mut self.missing.borrow_mut())
    }

    pub fn clear(&mut self) {
        *self = Shelf::default();
    }

    /// Asks for a picture that is not shown yet.
    pub fn want(&self, name: &str) {
        self.miss(name);
    }

    fn miss(&self, name: &str) {
        let mut m = self.missing.borrow_mut();
        if !name.is_empty() && !m.iter().any(|x| x == name) {
            m.push(String::from(name));
        }
    }
}

/// The film of a name, "film:" and its key.
fn film_key(name: &str) -> Option<u32> {
    name.strip_prefix("film:")?.parse().ok()
}

impl Pictures for Shelf {
    fn film(&self, key: u32) -> Option<&dyn Film> {
        self.films.get(&key).map(|f| &**f)
    }

    fn state(&self, name: &str) -> Option<bool> {
        self.kept.get(name).map(|k| !matches!(k, Kept::Nothing))
    }

    fn size(&self, name: &str) -> Option<(f32, f32)> {
        if let Some(k) = film_key(name) {
            return self.films.get(&k)?.size();
        }
        match self.kept.get(name) {
            Some(Kept::Raster(c)) => Some((c.w as f32, c.h as f32)),
            Some(Kept::Vector(_, s)) => Some(*s),
            Some(Kept::Nothing) => None,
            None => {
                if !name.starts_with("svg:") {
                    self.miss(name);
                }
                None
            }
        }
    }

    fn get(&self, name: &str, w: i32, h: i32) -> Option<Rc<Canvas>> {
        if w <= 0 || h <= 0 || name.starts_with("film:") {
            return None;
        }
        let whole = match self.kept.get(name) {
            Some(Kept::Raster(c)) if (c.w == w && c.h == h) || c.w < w || c.h < h || w * h > 6_000_000 => return Some(c.clone()),
            Some(Kept::Nothing) => return None,
            None if !name.starts_with("svg:") => {
                self.miss(name);
                return None;
            }
            k => k,
        };
        let key = (String::from(name), w, h);
        if let Some(c) = self.copies.borrow().all.get(&key) {
            return Some(c.clone());
        }
        let made = match whole {
            Some(Kept::Raster(c)) => c.scaled(w, h),
            Some(Kept::Vector(data, _)) => justimage::svg::decode_at(data, w.min(2000), h.min(2000))?,
            _ => justimage::svg::decode_at(&name.as_bytes()[4..], w.min(2000), h.min(2000))?,
        };
        let made = Rc::new(made);
        let mut copies = self.copies.borrow_mut();
        let size = (made.w * made.h) as usize;
        if copies.pixels + size > COPIES {
            copies.all.clear();
            copies.pixels = 0;
        }
        copies.pixels += size;
        copies.all.insert(key, made.clone());
        Some(made)
    }
}
