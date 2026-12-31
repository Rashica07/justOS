//! Pages inside a page (`iframe`): each is a tab of its own, with its own
//! scripts, painted where the page around it has it.

use crate::net::{self, Done, Net};
use crate::store::Store;
use crate::tab::{quote, Act, How, Tab};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::sync::atomic::{AtomicU32, Ordering};
use justgfx::{Canvas, Rect};
use justjson::Value;
use justpage::player::{Film, State};
use justui::now_ms;

/// The most of them in one page, and how deep they may lie.
const MOST: usize = 24;
const DEEPEST: u32 = 3;

/// Their numbers, apart from those of the tabs.
static NEXT: AtomicU32 = AtomicU32::new(1 << 20);

/// The page around one.
#[derive(Clone)]
pub struct Above {
    pub origin: String,
    pub url: String,
    pub name: String,
    pub deep: u32,
    /// Written by the page around it, whose site it shares.
    pub shared: bool,
    pub quiet: bool,
}

pub struct Frame {
    pub tab: RefCell<Tab>,
    /// How large it is on the page, and the pixels per unit.
    size: Cell<(i32, i32, i32)>,
    picture: RefCell<Option<Rc<Canvas>>>,
    full: Cell<bool>,
    /// Its page was said to have loaded.
    said: Cell<bool>,
    /// Its address, until it is seen: it is fetched only then.
    later: RefCell<Option<String>>,
}

impl Frame {
    /// Its tab goes to the back.
    pub fn rest_back(&self) {
        self.picture.take();
        self.tab.borrow_mut().rest_back();
    }
}

impl Film for Frame {
    fn state(&self) -> State {
        State { bare: true, ..State::default() }
    }

    fn size(&self) -> Option<(f32, f32)> {
        Some((300.0, 150.0))
    }

    fn show(&self, w: i32, h: i32, scale: i32) -> Option<Rc<Canvas>> {
        self.size.set((w, h, scale));
        self.picture.borrow().as_ref().filter(|c| c.w == w && c.h == h && c.scale() == scale).cloned()
    }
}

/// Whether a page lets itself be shown inside one of `site`.
pub fn allowed(options: &str, policy: &str, own: &str, site: &str) -> bool {
    if let Some(list) = policy.split([';', ',']).find_map(|d| d.trim().strip_prefix("frame-ancestors")) {
        let host = site.split("://").nth(1).unwrap_or("").split(':').next().unwrap_or("");
        return list.split_ascii_whitespace().any(|s| match s {
            "*" => true,
            "'self'" => own == site,
            "'none'" => false,
            s if s.ends_with(':') => site.starts_with(s),
            s => {
                let s = s.split("://").last().unwrap_or("").split([':', '/']).next().unwrap_or("");
                s == host || s.strip_prefix('*').is_some_and(|end| host.ends_with(end))
            }
        });
    }
    match options.trim().to_ascii_lowercase().as_str() {
        "deny" => false,
        "sameorigin" => own == site,
        _ => true,
    }
}

impl Tab {
    pub fn drop_frames(&mut self, net: &mut Net) {
        for f in core::mem::take(&mut self.frames).into_values() {
            let mut t = f.tab.borrow_mut();
            t.drop_frames(net);
            net.drop_tab(t.id);
        }
        self.frames_dirty.clear();
        self.active = None;
        self.under = None;
        self.asks_in = None;
    }

    /// Does what the scripts told a frame to.
    pub fn frame(&mut self, c: &Value, net: &mut Net, store: &Store) {
        let id = c.get("id").as_i64().unwrap_or(0) as u32;
        if c.get("do").str() == "drop" {
            if let Some(f) = self.frames.remove(&id) {
                let mut t = f.tab.borrow_mut();
                t.drop_frames(net);
                net.drop_tab(t.id);
            }
            self.shelf.films.remove(&id);
            self.active = self.active.filter(|a| *a != id);
            self.under = self.under.filter(|a| *a != id);
            return;
        }
        let deep = self.above.as_ref().map_or(1, |a| a.deep + 1);
        let url = c.get("url").str();
        if deep > DEEPEST || (self.frames.len() >= MOST && !self.frames.contains_key(&id)) || (!url.is_empty() && store.blocked(url, &self.url)) {
            self.call(&format!("__page.frameLoaded({id})"));
            return;
        }
        let f = self.frames.entry(id).or_insert_with(|| {
            Rc::new(Frame {
                tab: RefCell::new(Tab::new(NEXT.fetch_add(1, Ordering::Relaxed))),
                size: Cell::default(),
                picture: RefCell::default(),
                full: Cell::new(false),
                said: Cell::new(false),
                later: RefCell::default(),
            })
        });
        self.shelf.films.insert(id, f.clone());
        f.said.set(false);
        let mut t = f.tab.borrow_mut();
        t.above = Some(Above {
            origin: self.origin.clone(),
            url: self.url.clone(),
            name: String::from(c.get("name").str()),
            deep,
            shared: url.is_empty(),
            quiet: c.get("quiet").as_bool() == Some(true),
        });
        if url.is_empty() {
            let base = self.url.clone();
            t.put(c.get("html").str(), &base, net, store);
        } else if c.get("lazy").as_bool() == Some(true) && f.size.get().0 == 0 {
            f.later.replace(Some(String::from(url)));
        } else {
            t.go(url, How::Instead, net, store);
        }
        drop(t);
        // Its place is there, whatever is in it: how large it is will be known.
        self.repaint();
    }

    /// Goes on with everything in the tab for a little while. True when
    /// there is more to do right away.
    pub fn step(&mut self, front: bool, net: &mut Net, store: &Store) -> bool {
        self.play_films(net, front);
        self.stir(front);
        self.listen(net);
        let mut more = self.work(front, net, store);
        self.save_now_and_then(store);
        for m in core::mem::take(&mut self.letters) {
            // Those to the pages inside; what is for above waits there.
            match m.get("to").as_i64().and_then(|to| self.frames.get(&(to as u32))).cloned() {
                Some(f) => f.tab.borrow_mut().hear("parent", &m, &self.origin),
                None if self.above.is_some() => self.sent.push(m),
                None => {}
            }
        }
        let all: Vec<_> = self.frames.iter().map(|(k, f)| (*k, f.clone())).collect();
        for (id, f) in all {
            let mut t = f.tab.borrow_mut();
            let (w, h, scale) = f.size.get();
            t.size = Some((w.max(1), h.max(1)));
            if w > 0 {
                if let Some(u) = f.later.take() {
                    t.go(&u, How::Instead, net, store);
                }
            }
            if !self.full && t.full && f.full.get() {
                // The page around it left full screen.
                t.call("__page.leaveFull()");
                t.hurry();
            }
            more |= t.step(front, net, store);
            if t.full != f.full.get() {
                f.full.set(t.full);
                self.call(&format!("__page.frameFull({id},{})", t.full));
                self.hurry();
            }
            if t.live() && !f.said.replace(true) {
                self.call(&format!("__page.frameLoaded({id})"));
                self.hurry();
            }
            for m in core::mem::take(&mut t.sent) {
                let from = t.origin.clone();
                if m.get("to").str() == "top" && self.above.is_some() {
                    self.sent.push(m);
                } else {
                    self.hear(&format!("{id}"), &m, &from);
                }
            }
            for a in core::mem::take(&mut t.acts) {
                match a {
                    Act::Choose => {
                        self.asks_in = Some(id);
                        self.acts.push(a);
                    }
                    Act::Top(u) if self.above.is_none() => self.go(&u, How::Visit, net, store),
                    a => self.acts.push(a),
                }
            }
            if !t.glide() {
                t.rest();
            } else {
                more = true;
            }
            if w > 0 && front {
                if !f.picture.borrow().as_ref().is_some_and(|c| c.w == w && c.h == h && c.scale() == scale) {
                    t.repaint();
                }
                let caret = self.active == Some(id) && t.caret;
                let c = if t.dirty() {
                    f.picture.take();
                    t.draw(w, h, scale, caret, net, store)
                } else if t.films_dirty() {
                    f.picture.take();
                    t.draw_films().map(|(_, c)| c)
                } else {
                    None
                };
                if let Some(c) = c {
                    f.picture.replace(Some(c));
                    self.frames_dirty.insert(id);
                } else if f.picture.borrow().is_none() {
                    f.picture.replace(t.shown_canvas());
                }
            }
        }
        more
    }

    /// Hands a letter to the scripts, if it is for this site.
    fn hear(&mut self, from: &str, m: &Value, origin: &str) {
        let at = m.get("at").str();
        if at != "*" && at != self.origin {
            return;
        }
        let from = if from == "parent" { "'parent'" } else { from };
        let port = m.get("port").as_str().map_or(String::from("null"), quote);
        self.call(&format!("__page.mail({from},{},{},{port})", quote(m.get("data").str()), quote(origin)));
        self.hurry();
    }

    /// Something of the page is to be painted again, and nothing else is.
    pub fn films_dirty(&self) -> bool {
        self.films.dirty() || self.has_stirred() || !self.frames_dirty.is_empty() || self.mark_dirty
    }

    /// When the tab, or something in it, has something to do.
    pub fn sleeps(&self) -> u64 {
        let own = self.wakes().min(self.stirs).min(self.films.wakes()).min(self.wires.wakes());
        let own = if self.aim != self.scroll.1 { own.min(now_ms() + 10) } else { own };
        let inner = self.frames.values().filter_map(|f| f.tab.try_borrow().ok().map(|t| if t.dirty() && f.size.get().0 > 0 { now_ms() } else { t.sleeps() })).min();
        own.min(inner.unwrap_or(u64::MAX))
    }

    /// Gives what was fetched to the page that asked. Back when it is not
    /// one of this tab.
    pub fn deliver(&mut self, d: Done, net: &mut Net, store: &Store) -> Option<Done> {
        if d.tab == self.id {
            self.got(d, net, store);
            return None;
        }
        let mut d = d;
        for f in self.frames.values() {
            d = f.tab.borrow_mut().deliver(d, net, store)?;
        }
        Some(d)
    }

    /// The frame at a point, and where in it.
    pub fn frame_at(&self, x: i32, y: i32) -> Option<(u32, Rc<Frame>, i32, i32)> {
        if self.frames.is_empty() || self.reader.is_some() {
            return None;
        }
        let (n, _) = self.node_at(x, y)?;
        let id = self.page.dom.node(n).key;
        let f = self.frames.get(&id)?;
        let r: Rect = self.page.film_rect(&self.hits, id)?;
        let mut t = f.tab.borrow_mut();
        t.fresh_hits(r.w, r.h);
        drop(t);
        Some((id, f.clone(), x - r.x, y - r.y))
    }

    /// The frame with the keyboard.
    pub fn active_frame(&self) -> Option<Rc<Frame>> {
        self.frames.get(&self.active?).cloned()
    }

    /// Something is being typed in, here or in a frame.
    pub fn editing(&self) -> bool {
        self.edit.is_some() || self.writing_here() || self.active_frame().is_some_and(|f| f.tab.borrow().editing())
    }

    /// The caret comes or goes.
    pub fn blink(&mut self, on: bool) {
        self.caret = on;
        if self.edit.is_some() {
            self.repaint();
        } else if self.mark_at.is_some() && self.writing_here() {
            self.mark_dirty = true;
        }
        if let Some(f) = self.active_frame() {
            f.tab.borrow_mut().blink(on);
        }
    }

    pub fn link_at(&self, x: i32, y: i32) -> Option<String> {
        if let Some((_, f, x, y)) = self.frame_at(x, y) {
            return f.tab.borrow().link_at(x, y);
        }
        self.link(self.node_at(x, y)?.0)
    }

    pub fn picture_at(&self, x: i32, y: i32) -> Option<String> {
        if let Some((_, f, x, y)) = self.frame_at(x, y) {
            return f.tab.borrow().picture_at(x, y);
        }
        self.picture(self.node_at(x, y)?.0)
    }

    /// The choices of the `select` at a point, and where it is.
    #[allow(clippy::type_complexity)]
    pub fn choices_at(&mut self, x: i32, y: i32) -> Option<(u32, Vec<(String, String)>, usize, Rect)> {
        self.asks_in = None;
        if let Some((id, f, ix, iy)) = self.frame_at(x, y) {
            let (key, all, now, r) = f.tab.borrow_mut().choices_at(ix, iy)?;
            self.asks_in = Some(id);
            return Some((key, all, now, r.offset(x - ix, y - iy)));
        }
        let (key, all, now) = self.choices(self.node_at(x, y)?.0)?;
        let r = self.hits.iter().rev().find(|h| h.rect.contains(x, y)).map_or(Rect::new(x, y, 0, 0), |h| h.rect);
        Some((key, all, now, r))
    }

    /// Whether a page fetched for a frame may be shown in it.
    pub fn may_show(&self, got: &net::Got) -> bool {
        self.above.as_ref().is_none_or(|a| allowed(got.header("x-frame-options"), &got.header("content-security-policy").to_ascii_lowercase(), net::origin(&got.url), &a.origin))
    }
}
