//! The controls of a film or a sound, over it.

use crate::Page;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use justgfx::{Canvas, Font, Fonts, Rect};

/// How a film goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub time: f64,
    /// 0 when it is not known.
    pub length: f64,
    pub playing: bool,
    pub muted: bool,
    /// Its controls are not shown.
    pub bare: bool,
}

/// What shows itself in the place of a `video` or an `audio`.
pub trait Film {
    fn state(&self) -> State;
    fn size(&self) -> Option<(f32, f32)>;
    /// The picture of this moment, `w` by `h`; at `scale` pixels per unit.
    fn show(&self, w: i32, h: i32, scale: i32) -> Option<Rc<Canvas>>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Play,
    /// To this part of it, 0 to 1.
    Seek(f32),
    Mute,
    Full,
    /// None of them.
    Rest,
}

const HIGH: i32 = 40;

struct Places {
    bar: Rect,
    play: Rect,
    line: Rect,
    mute: Rect,
    full: Option<Rect>,
    /// Where the time is written, when there is room.
    time: Option<i32>,
}

fn places(r: Rect, sound: bool) -> Places {
    let bar = Rect::new(r.x, (r.bottom() - HIGH).max(r.y), r.w, r.h.min(HIGH));
    let play = Rect::new(bar.x + 4, bar.y, 36, bar.h);
    let mut right = bar.right() - 4;
    let full = (!sound && r.w > 160).then(|| {
        right -= 36;
        Rect::new(right, bar.y, 36, bar.h)
    });
    right -= 36;
    let mute = Rect::new(right, bar.y, 36, bar.h);
    let time = (r.w > 280).then(|| {
        right -= 88;
        right
    });
    let from = play.right() + 6;
    Places { bar, play, line: Rect::new(from, bar.y, (right - 8 - from).max(0), bar.h), mute, full, time }
}

/// What of the controls in `r` is at a point.
pub fn part_at(r: Rect, sound: bool, x: i32, y: i32) -> Part {
    let p = places(r, sound);
    if !p.bar.contains(x, y) {
        return Part::Rest;
    }
    if p.play.contains(x, y) {
        Part::Play
    } else if p.mute.contains(x, y) {
        Part::Mute
    } else if p.full.is_some_and(|f| f.contains(x, y)) {
        Part::Full
    } else if p.line.w > 0 && p.line.grow(6).contains(x, y) {
        Part::Seek(((x - p.line.x) as f32 / p.line.w as f32).clamp(0.0, 1.0))
    } else {
        Part::Rest
    }
}

fn clock(t: f64) -> String {
    let t = t.clamp(0.0, 359_999.0) as u32;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

pub(crate) fn draw(c: &mut Canvas, fonts: &'static Fonts, r: Rect, sound: bool, s: State) {
    let p = places(r, sound);
    let ink = if sound { 0xFF20_2124 } else { 0xFFFF_FFFF };
    if sound {
        c.fill_round(r, r.h.min(HIGH) / 2, 0xFFF1_F3F4);
    } else {
        for i in 0..p.bar.h {
            c.fill(Rect::new(p.bar.x, p.bar.y + i, p.bar.w, 1), (0x30 + 0x90 * i as u32 / HIGH as u32) << 24);
        }
        if !s.playing {
            let (cx, cy, k) = (r.x + r.w / 2, r.y + r.h / 2, (r.w.min(r.h) / 6).clamp(8, 32));
            c.fill_circle(cx, cy, k, 0x9000_0000);
            c.triangle([(cx - k / 3, cy - k / 2), (cx - k / 3, cy + k / 2), (cx + k / 2, cy)], ink);
        }
    }
    let mid = p.bar.y + p.bar.h / 2;
    let x = p.play.x + 13;
    if s.playing {
        c.fill(Rect::new(x, mid - 7, 4, 14), ink);
        c.fill(Rect::new(x + 8, mid - 7, 4, 14), ink);
    } else {
        c.triangle([(x, mid - 7), (x, mid + 7), (x + 12, mid)], ink);
    }
    if p.line.w > 0 {
        let done = if s.length > 0.0 { ((s.time / s.length).clamp(0.0, 1.0) * p.line.w as f64) as i32 } else { 0 };
        c.fill_round(Rect::new(p.line.x, mid - 2, p.line.w, 4), 2, ink & 0x00FF_FFFF | 0x4000_0000);
        c.fill_round(Rect::new(p.line.x, mid - 2, done, 4), 2, ink);
        c.fill_circle(p.line.x + done, mid, 6, ink);
    }
    if let Some(at) = p.time {
        let all = if s.length > 0.0 { format!("{} / {}", clock(s.time), clock(s.length)) } else { clock(s.time) };
        fonts.draw(c, Font::Small, at, mid - fonts.metrics(Font::Small).0 / 2, &all, ink);
    }
    let x = p.mute.x + 9;
    c.fill(Rect::new(x, mid - 3, 4, 6), ink);
    c.triangle([(x + 2, mid), (x + 9, mid - 7), (x + 9, mid + 7)], ink);
    if s.muted {
        for i in 0..7 {
            c.fill(Rect::new(x + 12 + i, mid - 3 + i, 2, 1), ink);
            c.fill(Rect::new(x + 12 + i, mid + 3 - i, 2, 1), ink);
        }
    } else {
        c.fill(Rect::new(x + 12, mid - 3, 2, 6), ink);
        c.fill(Rect::new(x + 16, mid - 5, 2, 10), ink);
    }
    if let Some(f) = p.full {
        let (x, y) = (f.x + 11, mid - 7);
        for (a, b) in [(0, 0), (9, 0), (0, 9), (9, 9)] {
            c.fill(Rect::new(x + a, y + if b == 0 { 0 } else { 12 }, 5, 2), ink);
            c.fill(Rect::new(x + if a == 0 { 0 } else { 12 }, y + b, 2, 5), ink);
        }
    }
}

impl Page {
    /// The pieces of the canvas a film is seen in, from what was painted.
    pub fn film_rect(&self, hits: &[crate::Hit], key: u32) -> Option<Rect> {
        hits.iter().find(|h| self.dom.node(h.node).key == key).map(|h| h.rect)
    }
}
