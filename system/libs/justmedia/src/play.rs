//! What plays a film or a sound: the pieces of the file it needs, what is
//! decoded and when, the picture for each moment. It does nothing by
//! itself: whoever has it gives it bytes, and calls [`Player::step`] as
//! often as [`Player::wakes`] says.
//!
//! The sound leads and the pictures follow it: a slow computer shows fewer
//! of them.

use crate::h264::{self, Picture};
use crate::mp4::{self, Codec, Movie};
use crate::{aac, Error};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

/// The bytes of a file asked for at a time.
pub const PIECE: u64 = 512 << 10;
/// The most memory the file may take.
const HELD: usize = 40 << 20;
/// Pieces on their way together.
const COMING: usize = 3;
/// How far ahead the file is fetched, and how far while it does not play,
/// in microseconds.
const AHEAD: i64 = 20_000_000;
const AHEAD_STILL: i64 = 2_000_000;
/// The largest box of an MP4 file read whole.
const BOX: u64 = 48 << 20;

/// Where the sound goes: a stream of stereo frames, stopped at first.
pub trait Speaker {
    /// How many frames it took.
    fn write(&self, frames: &[[i16; 2]]) -> usize;
    fn heard(&self) -> u64;
    fn play(&self, on: bool);
    /// 0 to 65536.
    fn volume(&self, v: u32);
    fn rate(&self, rate: u32);
    fn flush(&self);
}

/// Opens a [`Speaker`] for so many frames per second.
pub type Open = fn(u32) -> Option<Box<dyn Speaker>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// Its length in seconds (infinite when it is not known) and its size.
    Known { length: f64, width: usize, height: usize },
    /// The first picture or sound is here.
    Ready,
    /// It goes on, after waiting or a jump.
    Playing,
    /// What comes next is not here yet.
    Waiting,
    /// It is where [`Player::seek`] sent it.
    Sought,
    /// There is another picture to show.
    Picture,
    Ended,
    Failed(Error),
}

/// What of a file is here.
#[derive(Default)]
struct Store {
    size: Option<u64>,
    got: BTreeMap<u64, Rc<Vec<u8>>>,
    held: usize,
}

impl Store {
    fn put(&mut self, at: u64, d: Rc<Vec<u8>>) {
        if !d.is_empty() {
            self.held += d.len();
            if let Some(old) = self.got.insert(at, d) {
                self.held -= old.len();
            }
        }
    }

    /// The first byte from `at` that is not here, up to `to`.
    fn lacks(&self, mut at: u64, to: u64) -> Option<u64> {
        let to = self.size.map_or(to, |s| s.min(to));
        while at < to {
            match self.got.range(..=at).next_back().map(|(a, d)| a + d.len() as u64).filter(|end| *end > at) {
                Some(end) => at = end,
                None => return Some(at),
            }
        }
        None
    }

    /// Reads what there is from `at`; how much.
    fn read(&self, mut at: u64, buf: &mut [u8]) -> usize {
        let mut n = 0;
        while n < buf.len() {
            let Some((from, d)) = self.got.range(..=at).next_back() else { break };
            let Some(d) = d.get((at - from) as usize..).filter(|d| !d.is_empty()) else { break };
            let k = d.len().min(buf.len() - n);
            buf[n..n + k].copy_from_slice(&d[..k]);
            n += k;
            at += k as u64;
        }
        n
    }

    fn take(&self, at: u64, n: usize) -> Option<Vec<u8>> {
        if self.lacks(at, at + n as u64).is_some() {
            return None;
        }
        let mut d = vec![0; n];
        (self.read(at, &mut d) == n).then_some(d)
    }

    fn drop_piece(&mut self, at: u64) {
        if let Some(d) = self.got.remove(&at) {
            self.held -= d.len();
        }
    }
}

/// One of the things a stream is made of: a picture, a bit of sound.
#[derive(Clone, Copy)]
struct Shot {
    at: u64,
    size: u32,
    /// When it is shown, less when it is decoded.
    later: i32,
    /// When it is decoded, in microseconds.
    time: i64,
    key: bool,
    /// Which of [`Stream::kinds`].
    kind: u8,
}

impl Shot {
    fn shown(&self) -> i64 {
        self.time + self.later as i64
    }
}

struct Kind {
    codec: Codec,
    config: Vec<u8>,
    rate: u32,
    size: (usize, usize),
}

/// The pictures of a file, or its sound.
#[derive(Default)]
struct Stream {
    id: u32,
    kinds: Vec<Kind>,
    shots: Vec<Shot>,
    /// How long one lasts, about.
    step: i64,
}

impl Stream {
    fn after(&self, time: i64) -> usize {
        self.shots.partition_point(|s| s.time < time)
    }

    /// Where to start to show what is at `t`: the last that stands alone.
    fn key(&self, t: i64) -> usize {
        // What is decoded after `t` is shown after it too.
        let end = self.shots.partition_point(|s| s.time <= t);
        let k = self.shots[..end].iter().rposition(|s| s.key && s.shown() <= t + self.step);
        k.or_else(|| self.shots.iter().position(|s| s.key)).unwrap_or(0)
    }

    /// Puts in some more, in the place of what was there at the same time.
    fn merge(&mut self, new: Vec<Shot>) {
        let (Some(first), Some(last)) = (new.first(), new.last()) else { return };
        if new.len() > 1 {
            self.step = (last.time - first.time) / (new.len() as i64 - 1);
        }
        let (a, b) = (self.after(first.time), self.shots.partition_point(|s| s.time <= last.time + self.step / 2));
        self.shots.splice(a..b.max(a), new);
    }

    /// The times it has whole, at most `gap` apart.
    fn spans(&self) -> Vec<(i64, i64)> {
        let mut all: Vec<(i64, i64)> = Vec::new();
        for s in &self.shots {
            let (from, to) = (s.time, s.time + self.step.max(1));
            match all.last_mut() {
                Some(l) if from <= l.1 + 150_000 => l.1 = l.1.max(to),
                _ => all.push((from, to)),
            }
        }
        all
    }
}

/// A file, or one of the two of a page that puts them together itself.
struct Part {
    store: Rc<RefCell<Store>>,
    /// Asked for as it is needed.
    remote: bool,
    movie: Option<Movie>,
    /// Up to where its boxes were read.
    scan: u64,
    /// All that there is was read.
    done: bool,
    video: Option<Stream>,
    audio: Option<Stream>,
    /// Added to its times.
    offset: i64,
    asked: BTreeSet<u64>,
    end: u64,
}

/// Whether `d` begins as an MP4 file does.
fn is_mp4(d: &[u8]) -> bool {
    matches!(d.get(4..8), Some(b"ftyp" | b"styp" | b"moov" | b"moof" | b"sidx" | b"mdat" | b"free" | b"skip" | b"wide"))
}

impl Part {
    fn new(remote: bool) -> Part {
        Part {
            store: Rc::default(),
            remote,
            movie: None,
            scan: 0,
            done: false,
            video: None,
            audio: None,
            offset: 0,
            asked: BTreeSet::new(),
            end: 0,
        }
    }

    /// Reads the boxes that are here. `until`: the time wanted, of a film in
    /// fragments. Gives the byte it stopped at for want of it.
    fn read(&mut self, until: i64) -> crate::Result<Option<u64>> {
        loop {
            let size = self.store.borrow().size;
            if self.done || size.is_some_and(|s| self.scan >= s) {
                self.done = true;
                return Ok(None);
            }
            if self.remote {
                let to = [&self.video, &self.audio].into_iter().flatten().filter_map(|s| s.shots.last()).map(|s| s.time).min();
                if to.is_some_and(|t| t > until) {
                    return Ok(None);
                }
            }
            let mut head = [0u8; 16];
            let n = self.store.borrow().read(self.scan, &mut head);
            let Some((kind, from, len)) = mp4::head(&head[..n]) else {
                return Ok(Some(self.scan + n as u64));
            };
            let len = if len == 0 { size.unwrap_or(u64::MAX).saturating_sub(self.scan) } else { len };
            let end = self.scan.saturating_add(len);
            if matches!(&kind, b"moov" | b"moof") {
                if len > BOX {
                    return Err(Error::Damaged);
                }
                if let Some(lack) = self.store.borrow().lacks(self.scan, end) {
                    return Ok(Some(lack));
                }
                let d = self.store.borrow().take(self.scan + from as u64, len as usize - from).ok_or(Error::Damaged)?;
                if kind == *b"moov" {
                    self.movie = Some(Movie::read(&d)?);
                } else if let Some(m) = &mut self.movie {
                    m.piece(&d, self.scan);
                }
                self.sort(kind == *b"moov");
                // Of a file that is not in fragments the rest is known.
                if self.remote && kind == *b"moov" && [&self.video, &self.audio].into_iter().flatten().any(|s| !s.shots.is_empty()) {
                    self.done = true;
                }
            } else if !self.remote && kind == *b"mdat" {
                // Bytes given are whole up to `end`.
                if self.end < end {
                    return Ok(Some(self.end));
                }
            }
            self.scan = end;
        }
    }

    /// Takes the samples the movie has, in microseconds.
    fn sort(&mut self, begins: bool) {
        let Some(m) = &mut self.movie else { return };
        for k in &mut m.tracks {
            let known = matches!((k.sound, k.codec), (false, Codec::H264) | (true, Codec::Aac));
            let s = if k.sound { &mut self.audio } else { &mut self.video };
            if !known || s.as_ref().is_some_and(|s| s.id != k.id && !begins) {
                k.samples = Vec::new();
                continue;
            }
            let s = s.get_or_insert_with(|| Stream { id: k.id, ..Stream::default() });
            if begins {
                s.id = k.id;
                if s.kinds.last().is_none_or(|l| l.config != k.config) && s.kinds.len() < 255 {
                    s.kinds.push(Kind { codec: k.codec, config: k.config.clone(), rate: k.rate, size: (k.width, k.height) });
                }
            }
            let kind = (s.kinds.len() - 1) as u8;
            let scale = k.scale.max(1) as i128;
            let us = |t: i64| (t as i128 * 1_000_000 / scale) as i64;
            let (start, offset) = (k.start, self.offset);
            let new: Vec<Shot> = core::mem::take(&mut k.samples)
                .into_iter()
                .map(|x| {
                    let time = us(x.time - start);
                    Shot { at: x.at, size: x.size, later: (us(x.time - start + x.later as i64) - time) as i32, time: time + offset, key: x.key, kind }
                })
                .collect();
            s.merge(new);
        }
    }
}

/// A sound file on its own, as [`justaudio`] reads it.
struct Bytes {
    store: Rc<RefCell<Store>>,
    /// The first byte that was wanted and not here, and the last place read.
    at: Rc<RefCell<(Option<u64>, u64)>>,
}

impl justaudio::Source for Bytes {
    fn size(&self) -> u64 {
        self.store.borrow().size.unwrap_or(0)
    }

    fn read_at(&mut self, at: u64, buf: &mut [u8]) -> usize {
        let s = self.store.borrow();
        let mut a = self.at.borrow_mut();
        a.1 = at;
        let n = s.read(at, buf);
        if n < buf.len() && a.0.is_none() {
            a.0 = s.lacks(at + n as u64, at + buf.len() as u64);
        }
        n
    }
}

struct Song {
    decoder: justaudio::Decoder<Bytes>,
    at: Rc<RefCell<(Option<u64>, u64)>>,
    /// To jump there first (a frame).
    jump: Option<u64>,
}

/// The sound being heard.
struct Voice {
    out: Box<dyn Speaker>,
    rate: u32,
    /// Frames given to it, and those it did not take yet.
    sent: u64,
    left: Vec<[i16; 2]>,
    /// All the sound there is was decoded.
    over: bool,
    /// The time, in the film, of the frame `from` of `sent`.
    base: (i64, u64),
}

impl Voice {
    fn queued(&self) -> u64 {
        self.sent.saturating_sub(self.out.heard())
    }

    fn at(&self) -> i64 {
        let frames = self.out.heard().min(self.sent) as i64 - self.base.1 as i64;
        self.base.0 + frames.max(0) * 1_000_000 / self.rate as i64
    }
}

pub struct Player {
    parts: Vec<Part>,
    song: Option<Song>,
    open: Open,
    voice: Option<Voice>,
    /// The sound cannot be heard here.
    mute: bool,
    ears: Option<(aac::Decoder, u8)>,
    eyes: Option<(h264::Decoder, u8)>,
    /// The next to decode are those from this time on.
    next: i64,
    heard: i64,
    /// Decoded, by when they are shown.
    ready: BTreeMap<i64, Rc<Picture>>,
    shown: Option<Rc<Picture>>,
    /// Without sound to follow: a place, and when it was there.
    clock: (i64, u64),
    /// It is to play, and it does: not while it waits for the file.
    play: bool,
    runs: bool,
    /// Pictures and sound before this are only on the way to it.
    from: i64,
    seeking: bool,
    known: bool,
    was_ready: bool,
    ended: bool,
    failed: bool,
    /// Whoever puts the parts together says there are no more.
    pub finished: bool,
    pub length: f64,
    volume: u32,
    speed: f32,
    now: u64,
}

impl Player {
    /// Of a file fetched with [`Player::wants`].
    pub fn remote(open: Open) -> Player {
        let mut p = Player::parts(open);
        p.finished = true;
        p.parts.push(Part::new(true));
        p
    }

    /// Of a file that is all here.
    pub fn whole(open: Open, d: Rc<Vec<u8>>) -> Player {
        let mut p = Player::remote(open);
        p.whole_file(d);
        p
    }

    /// Of parts a page adds and fills itself.
    pub fn parts(open: Open) -> Player {
        Player {
            parts: Vec::new(),
            song: None,
            open,
            voice: None,
            mute: false,
            ears: None,
            eyes: None,
            next: i64::MIN,
            heard: i64::MIN,
            ready: BTreeMap::new(),
            shown: None,
            clock: (0, 0),
            play: false,
            runs: false,
            from: 0,
            seeking: false,
            known: false,
            was_ready: false,
            ended: false,
            failed: false,
            finished: false,
            length: f64::INFINITY,
            volume: 65536,
            speed: 1.0,
            now: 0,
        }
    }

    // ------------------------------------------------------------ the bytes

    /// The pieces to fetch now, by their number ([`PIECE`] bytes each).
    pub fn wants(&mut self) -> Vec<u64> {
        let mut out = Vec::new();
        if self.failed || !self.parts.first().is_some_and(|p| p.remote) {
            return out;
        }
        let ahead = if self.play || self.seeking { AHEAD } else { AHEAD_STILL };
        let at = self.at();
        let mut need = BTreeSet::new();
        let song = self.song.as_ref().map(|s| (*s.at.borrow(), s.decoder.info().seconds()));
        let p = &mut self.parts[0];
        let lack = if song.is_none() { p.read(at + ahead).unwrap_or(None) } else { None };
        let s = p.store.borrow();
        if song.is_none() && (p.movie.is_none() || lack.is_some() && !p.done) {
            need.insert(lack.unwrap_or(0) / PIECE);
        }
        if let Some(((lack, read), seconds)) = song {
            let a_second = s.size.unwrap_or(0) / seconds.max(1);
            let to = read + (a_second * (ahead / 1_000_000) as u64).clamp(PIECE, PIECE * 8);
            if let Some(l) = lack.or(s.lacks(read, to)) {
                need.insert(l / PIECE);
            }
        }
        for (x, from) in [(&p.video, self.next), (&p.audio, self.heard)] {
            let Some(x) = x else { continue };
            for c in &x.shots[x.after(from)..] {
                if c.time > at + ahead || need.len() > COMING * 3 {
                    break;
                }
                need.extend(c.at / PIECE..=(c.at + c.size as u64).saturating_sub(1) / PIECE);
            }
        }
        let last = s.size.map_or(u64::MAX, |n| n.saturating_sub(1) / PIECE);
        for &n in &need {
            if n <= last && !p.asked.contains(&n) && !s.got.contains_key(&(n * PIECE)) && p.asked.len() < COMING {
                p.asked.insert(n);
                out.push(n);
            }
        }
        // Too much: what is farthest from here goes.
        let far: Vec<u64> = if s.held > HELD {
            let near = need.first().copied().unwrap_or(0);
            let mut all: Vec<u64> = s.got.keys().map(|k| k / PIECE).filter(|k| !need.contains(k)).collect();
            all.sort_by_key(|k| core::cmp::Reverse(if *k < near { (near - k) * 2 } else { k - near }));
            all.truncate(((s.held - HELD) as u64 / PIECE + 1) as usize);
            all
        } else {
            Vec::new()
        };
        drop(s);
        for k in far {
            p.store.borrow_mut().drop_piece(k * PIECE);
        }
        out
    }

    /// A piece came, of a file `size` long; `None` when it could not be had.
    pub fn arrived(&mut self, piece: u64, d: Option<Rc<Vec<u8>>>, size: Option<u64>) {
        let Some(p) = self.parts.first_mut() else { return };
        p.asked.remove(&piece);
        let mut s = p.store.borrow_mut();
        if size.is_some() {
            s.size = size;
        }
        match d {
            Some(d) => s.put(piece * PIECE, d),
            None => self.failed |= s.got.is_empty(),
        }
    }

    /// The whole file came instead.
    pub fn whole_file(&mut self, d: Rc<Vec<u8>>) {
        let Some(p) = self.parts.first_mut() else { return };
        p.asked.clear();
        let mut s = p.store.borrow_mut();
        s.got.clear();
        s.held = 0;
        s.size = Some(d.len() as u64);
        s.put(0, d);
    }

    pub fn add_part(&mut self) -> usize {
        self.parts.push(Part::new(false));
        self.parts.len() - 1
    }

    /// More bytes of a part; `offset` is added to its times. False when
    /// they make no sense.
    pub fn append(&mut self, part: usize, d: Vec<u8>, offset: f64) -> bool {
        let Some(p) = self.parts.get_mut(part) else { return false };
        p.offset = (offset * 1e6) as i64;
        let len = d.len() as u64;
        p.store.borrow_mut().put(p.end, Rc::new(d));
        p.end += len;
        let good = p.read(i64::MAX).is_ok();
        self.ended = false;
        good
    }

    /// What was begun of a part and is not whole is forgotten.
    pub fn abort(&mut self, part: usize) {
        if let Some(p) = self.parts.get_mut(part) {
            p.scan = p.end;
        }
    }

    /// Takes away what is between two times, in seconds.
    pub fn cut(&mut self, part: usize, from: f64, to: f64) {
        let Some(p) = self.parts.get_mut(part) else { return };
        let us = |t: f64| (t * 1e6).clamp(-9e18, 9e18) as i64;
        for s in [&mut p.video, &mut p.audio].into_iter().flatten() {
            let (a, mut b) = (s.after(us(from)), s.after(us(to)));
            // What needs what goes, goes too.
            while s.shots.get(b).is_some_and(|x| !x.key) {
                b += 1;
            }
            s.shots.drain(a..b.max(a));
        }
        // The bytes nothing is in any more.
        let mut used: Vec<(u64, u64)> = [&p.video, &p.audio].into_iter().flatten().flat_map(|s| &s.shots).map(|s| (s.at, s.at + s.size as u64)).collect();
        used.sort_unstable();
        let mut s = p.store.borrow_mut();
        let gone: Vec<u64> = s
            .got
            .iter()
            .filter(|(at, d)| {
                let end = *at + d.len() as u64;
                let i = used.partition_point(|u| u.1 <= **at);
                end <= p.scan && used.get(i).is_none_or(|u| u.0 >= end)
            })
            .map(|(at, _)| *at)
            .collect();
        for at in gone {
            s.drop_piece(at);
        }
    }

    /// The times that can be played, in seconds: of a part, or of the file.
    pub fn buffered(&self, part: usize) -> Vec<(f64, f64)> {
        let Some(p) = self.parts.get(part) else { return Vec::new() };
        let sec = |t: i64| t as f64 / 1e6;
        if !p.remote {
            let mut all = [&p.video, &p.audio].into_iter().flatten().map(Stream::spans);
            let Some(mut a) = all.next() else { return Vec::new() };
            if let Some(b) = all.next() {
                a = both(&a, &b);
            }
            return a.into_iter().map(|(a, b)| (sec(a.max(0)), sec(b))).collect();
        }
        let s = p.store.borrow();
        if s.size.is_some_and(|n| s.lacks(0, n).is_none()) && self.known {
            return vec![(0.0, self.length)];
        }
        let Some(x) = p.video.as_ref().or(p.audio.as_ref()) else { return Vec::new() };
        let i = x.after(self.at()).min(x.shots.len().saturating_sub(1));
        let Some(here) = x.shots.get(i) else { return Vec::new() };
        let end = s.lacks(here.at, u64::MAX).unwrap_or(u64::MAX);
        let k = i + x.shots[i..].partition_point(|c| c.at + c.size as u64 <= end);
        if k == i { Vec::new() } else { vec![(sec(here.time.max(0)), sec(x.shots[k - 1].time + x.step).min(self.length))] }
    }

    // --------------------------------------------------------- the controls

    pub fn playing(&self) -> bool {
        self.play
    }

    pub fn play(&mut self) {
        if self.ended {
            self.seek(0.0);
        }
        self.play = true;
    }

    pub fn pause(&mut self) {
        self.stop();
        self.play = false;
    }

    /// 0 to 1.
    pub fn volume(&mut self, v: f32) {
        self.volume = (v.clamp(0.0, 1.0) * 65536.0) as u32;
        if let Some(o) = &self.voice {
            o.out.volume(self.volume);
        }
    }

    pub fn speed(&mut self, v: f32) {
        self.clock = (self.at(), self.now);
        self.speed = v.clamp(0.1, 8.0);
        if let Some(o) = &self.voice {
            o.out.rate((o.rate as f32 * self.speed) as u32);
        }
    }

    pub fn seek(&mut self, to: f64) {
        let most = if self.length.is_finite() { self.length } else { 1e9 };
        let to = (to.clamp(0.0, most.max(0.0)) * 1e6) as i64;
        self.stop();
        self.from = to;
        self.clock = (to, self.now);
        self.seeking = true;
        self.ended = false;
        if let Some(v) = &mut self.voice {
            v.out.flush();
            v.left.clear();
            // What was thrown away counts as heard or not, as the system
            // likes: it starts from here.
            v.sent = v.out.heard();
            v.base = (to, v.sent);
            v.over = false;
        }
        if let Some(s) = &mut self.song {
            s.jump = Some((to as u64).saturating_mul(s.decoder.info().rate as u64) / 1_000_000);
        }
        if let Some((e, _)) = &mut self.ears {
            e.restart();
        }
        if let Some((e, _)) = &mut self.eyes {
            e.restart();
        }
        self.drop_ready();
        self.aim(to);
    }

    /// The next to decode are those needed at `to`.
    fn aim(&mut self, to: i64) {
        self.next = self.stream(false).map_or(i64::MIN, |s| s.shots.get(s.key(to)).map_or(to, |x| x.time));
        self.heard = self.stream(true).map_or(i64::MIN, |s| {
            let i = s.after(to).saturating_sub(2);
            s.shots.get(i).filter(|x| x.time > to - 1_000_000).map_or(to, |x| x.time)
        });
    }

    fn drop_ready(&mut self) {
        for (_, p) in core::mem::take(&mut self.ready) {
            if let Some((e, _)) = &mut self.eyes {
                e.done(p);
            }
        }
    }

    fn stop(&mut self) {
        if core::mem::take(&mut self.runs) {
            self.clock = (self.place(), self.now);
            if let Some(v) = &self.voice {
                v.out.play(false);
            }
        }
    }

    fn start(&mut self) {
        self.clock.1 = self.now;
        self.runs = true;
        if let Some(v) = &self.voice {
            v.out.play(true);
        }
    }

    // --------------------------------------------------------------- the time

    fn place(&self) -> i64 {
        match &self.voice {
            Some(v) if !(v.over && v.left.is_empty() && v.queued() == 0) => v.at(),
            _ if self.runs => self.clock.0 + ((self.now - self.clock.1) as f32 * 1000.0 * self.speed) as i64,
            _ => self.clock.0,
        }
    }

    fn at(&self) -> i64 {
        if self.seeking { self.from } else { self.place().max(0) }
    }

    /// Where it is, in seconds.
    pub fn time(&self) -> f64 {
        let t = self.at() as f64 / 1e6;
        if self.ended && self.length.is_finite() { self.length } else { t.min(self.length) }
    }

    pub fn picture(&self) -> Option<&Rc<Picture>> {
        self.shown.as_ref()
    }

    /// Its size as it is to be shown.
    pub fn size(&self) -> (usize, usize) {
        self.stream(false).and_then(|s| s.kinds.last()).map_or((0, 0), |k| k.size)
    }

    /// Milliseconds until there is something to do; `None` until something
    /// happens to it.
    pub fn wakes(&self) -> Option<u64> {
        if self.failed || !self.play && !self.seeking && self.was_ready {
            return None;
        }
        if !self.runs {
            // Something is being decoded, or on its way.
            return Some(if self.behind() { 1 } else { 40 });
        }
        let at = self.place();
        let picture = self.ready.range(at + 1..).next().map(|(t, _)| ((t - at) as f32 / 1000.0 / self.speed) as u64 + 1);
        let more = self.stream(false).is_some_and(|s| s.shots.get(s.after(self.next)).is_some_and(|x| x.time < at + 60_000));
        Some(if more { 1 } else { picture.unwrap_or(200).min(200) })
    }

    fn behind(&self) -> bool {
        let here = |x: Option<&Stream>, from, video| {
            x.and_then(|s| s.shots.get(s.after(from))).is_some_and(|c| {
                let p = self.parts.iter().find(|p| if video { p.video.is_some() } else { p.audio.is_some() });
                p.is_some_and(|p| p.store.borrow().lacks(c.at, c.at + c.size as u64).is_none())
            })
        };
        here(self.stream(false), self.next, true) && self.ready.len() < 3
    }

    fn stream(&self, sound: bool) -> Option<&Stream> {
        self.parts.iter().find_map(|p| if sound { p.audio.as_ref() } else { p.video.as_ref() }).filter(|s| !s.kinds.is_empty())
    }

    // --------------------------------------------------------------- the work

    /// Goes on. `now` in milliseconds; `busy` tells when it is enough.
    pub fn step(&mut self, now: u64, busy: &mut dyn FnMut() -> bool) -> Vec<Event> {
        let mut out = Vec::new();
        self.now = now.max(self.now);
        // Where the sound is, for when there is no more of it.
        if self.runs && self.voice.as_ref().is_some_and(|v| v.queued() > 0) {
            self.clock = (self.place(), self.now);
        }
        if self.failed {
            return out;
        }
        if let Err(e) = self.learn(&mut out) {
            self.failed = true;
            self.stop();
            out.push(Event::Failed(e));
            return out;
        }
        if !self.known {
            return out;
        }
        self.sound();
        self.pictures(busy);
        let at = self.at();
        let (sound, sound_over) = match &self.voice {
            Some(v) => (v.over || v.queued() > v.rate as u64 / 5, v.over && v.left.is_empty() && v.queued() == 0),
            None => (self.song.is_none() && (self.mute || self.stream(true).is_none()), true),
        };
        let more = self.stream(false).is_some_and(|s| s.after(self.next) < s.shots.len());
        let last = self.last();
        let video = self.stream(false).is_none() || self.ready.range(..=at + 1000).next().is_some() && !self.seeking || {
            // One at this time, all those before it decoded.
            let next = self.stream(false).and_then(|s| s.shots.get(s.after(self.next))).map_or(i64::MAX, |x| x.time);
            (next > at && (more || self.finished)) && (!self.ready.is_empty() || self.shown.is_some())
        };
        if self.seeking && video && (sound || self.voice.is_none()) {
            self.seeking = false;
            out.push(Event::Sought);
        }
        if !self.was_ready && video && sound {
            self.was_ready = true;
            out.push(Event::Ready);
        }
        if self.play && !self.runs && video && sound && !self.seeking && !self.ended {
            self.start();
            out.push(Event::Playing);
        } else if self.runs {
            let dry = self.voice.as_ref().is_some_and(|v| !v.over && v.left.is_empty() && v.queued() == 0);
            let blank = !more && !self.finished && at > last;
            let stuck = more && at > self.next + 400_000 && !self.behind() && self.ready.range(at..).next().is_none() && self.lacks_next();
            if dry || blank || stuck {
                self.stop();
                out.push(Event::Waiting);
            }
        }
        if self.show(at) {
            out.push(Event::Picture);
        }
        if self.runs && sound_over && self.finished && !more && (at >= last || self.length.is_finite() && at as f64 >= self.length * 1e6) {
            self.stop();
            self.play = false;
            self.ended = true;
            out.push(Event::Ended);
        }
        out
    }

    fn lacks_next(&self) -> bool {
        self.parts.iter().find(|p| p.video.is_some()).is_some_and(|p| {
            let s = p.video.as_ref().and_then(|s| s.shots.get(s.after(self.next)));
            s.is_some_and(|c| p.store.borrow().lacks(c.at, c.at + c.size as u64).is_some())
        })
    }

    /// When the last thing there is ends.
    fn last(&self) -> i64 {
        let ends = [self.stream(false), self.stream(true)].into_iter().flatten().filter_map(|s| s.shots.last().map(|x| x.time + s.step));
        ends.max().unwrap_or(0)
    }

    /// Reads what the file is.
    fn learn(&mut self, out: &mut Vec<Event>) -> crate::Result<()> {
        let at = self.at();
        if self.parts.first().is_some_and(|p| p.remote) && self.song.is_none() {
            let p = &mut self.parts[0];
            let mut head = [0u8; 16];
            let n = p.store.borrow().read(0, &mut head);
            if n < 16 {
                return Ok(());
            }
            if is_mp4(&head) {
                p.read(at + AHEAD)?;
            } else if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
                return Err(Error::Unsupported);
            } else {
                let at = Rc::new(RefCell::new((None, 0)));
                match justaudio::Decoder::open(Bytes { store: p.store.clone(), at: at.clone() }) {
                    _ if at.borrow().0.is_some() => {
                        // Not enough of it yet: from the start once it is.
                        let lack = at.borrow().0.unwrap_or(0) / PIECE;
                        p.scan = lack * PIECE;
                        return Ok(());
                    }
                    Ok(decoder) => self.song = Some(Song { decoder, at, jump: None }),
                    Err(_) => return Err(Error::Unsupported),
                }
            }
        }
        if self.known {
            if self.length.is_infinite() && self.parts.first().is_some_and(|p| p.remote && p.done && p.movie.is_some()) {
                self.length = self.last() as f64 / 1e6;
                let (width, height) = self.size();
                out.push(Event::Known { length: self.length, width, height });
            }
            return Ok(());
        }
        if let Some(s) = &self.song {
            let i = s.decoder.info();
            self.length = if i.frames > 0 { i.frames as f64 / i.rate as f64 } else { f64::INFINITY };
        } else {
            if self.parts.iter().any(|p| p.movie.is_none()) || self.parts.is_empty() {
                return Ok(());
            }
            if self.stream(false).is_none() && self.stream(true).is_none() {
                return Err(Error::Unsupported);
            }
            if self.parts[0].remote {
                let l = self.parts[0].movie.as_ref().map_or(0.0, |m| m.length);
                self.length = if l > 0.0 { l } else if self.parts[0].done { self.last() as f64 / 1e6 } else { f64::INFINITY };
            }
        }
        self.known = true;
        if self.from > 0 {
            self.aim(self.from);
        }
        let (width, height) = self.size();
        out.push(Event::Known { length: self.length, width, height });
        Ok(())
    }

    /// Decodes the sound that comes next.
    fn sound(&mut self) {
        if self.mute {
            return;
        }
        let part = self.parts.iter().position(|p| p.audio.is_some());
        if self.voice.is_none() {
            let rate = match (&self.song, self.stream(true).and_then(|s| s.shots.get(s.after(self.heard)).and_then(|x| s.kinds.get(x.kind as usize)))) {
                (Some(s), _) => s.decoder.info().rate,
                (None, Some(k)) => aac::Decoder::new(&k.config).map_or(k.rate, |d| d.rate),
                _ => return,
            };
            match (self.open)(rate.max(1000)) {
                Some(out) => {
                    out.volume(self.volume);
                    out.rate((rate as f32 * self.speed) as u32);
                    self.voice = Some(Voice { out, rate, sent: 0, left: Vec::new(), over: false, base: (self.at(), 0) });
                    if self.runs {
                        self.runs = false;
                    }
                }
                None => {
                    self.mute = true;
                    if self.song.is_some() {
                        self.failed = true;
                    }
                    return;
                }
            }
        }
        let Some(v) = &mut self.voice else { return };
        // The end came, and then there was more.
        v.over &= self.finished;
        loop {
            let n = v.out.write(&v.left);
            v.sent += n as u64;
            v.left.drain(..n);
            let full = (v.rate as f32 * self.speed.max(1.0)) as u64 * 3 / 2;
            if !v.left.is_empty() || v.over || v.queued() > full.min(v.rate as u64 * 19 / 10) {
                return;
            }
            if let Some(s) = &mut self.song {
                if let Some(to) = s.jump {
                    s.at.borrow_mut().0 = None;
                    s.decoder.seek(to);
                    if s.at.borrow().0.is_some() {
                        return;
                    }
                    s.jump = None;
                }
                let (lack, read) = *s.at.borrow();
                let store = &self.parts[0].store;
                if let Some(l) = lack {
                    if store.borrow().lacks(l, l + 1).is_some() {
                        return;
                    }
                    // Bytes were wanted before they came: again from here.
                    s.jump = Some((v.at() as u64).saturating_mul(v.rate as u64) / 1_000_000 + v.queued());
                    continue;
                }
                if store.borrow().lacks(read, read + (192 << 10)).is_some() {
                    return;
                }
                v.over = !s.decoder.next(&mut v.left);
                continue;
            }
            let Some(p) = part.map(|p| &self.parts[p]) else { return };
            let Some(s) = &p.audio else { return };
            let Some(x) = s.shots.get(s.after(self.heard)).copied() else {
                v.over = self.finished && p.done | !p.remote;
                return;
            };
            // A hole in what the page gave.
            if self.heard != i64::MIN && x.time > self.heard + 1_000_000 && !self.finished {
                return;
            }
            let Some(d) = p.store.borrow().take(x.at, x.size as usize) else { return };
            self.heard = x.time + 1;
            if self.ears.as_ref().is_none_or(|e| e.1 != x.kind) {
                self.ears = s.kinds.get(x.kind as usize).and_then(|k| aac::Decoder::new(&k.config).ok()).map(|d| (d, x.kind));
            }
            let Some((ears, _)) = &mut self.ears else {
                self.mute = true;
                self.voice = None;
                return;
            };
            let before = v.left.len();
            if ears.next(&d, &mut v.left).is_err() {
                v.left.resize(before + 1024, [0; 2]);
            }
            // What is before the place it was sent to is not heard.
            let early = (self.from - x.time) * v.rate as i64 / 1_000_000;
            if early > 0 {
                v.left.drain(before..(before + early as usize).min(v.left.len()));
            }
        }
    }

    /// Decodes the pictures that come next.
    fn pictures(&mut self, busy: &mut dyn FnMut() -> bool) {
        let at = self.at();
        let Some(part) = self.parts.iter().position(|p| p.video.is_some()) else { return };
        loop {
            let p = &self.parts[part];
            let Some(s) = &p.video else { return };
            let mut i = s.after(self.next);
            let Some(mut x) = s.shots.get(i).copied() else { return };
            // Enough: what is shown now, and some for later.
            let soon = if self.play { 80_000 } else { 0 };
            if x.time > at + soon && self.ready.len() >= 2 || self.ready.len() >= 12 {
                return;
            }
            let late = at - x.time;
            if late > 300_000 && !self.seeking {
                // Too late for these: from the next that stands alone.
                let to = s.after(at + 200_000);
                if let Some(k) = s.shots[i..to.max(i)].iter().rposition(|s| s.key).filter(|k| *k > 0) {
                    i += k;
                    x = s.shots[i];
                }
            }
            if self.next != i64::MIN && x.time > self.next + 1_000_000 && !x.key && !self.finished {
                return;
            }
            let Some(d) = p.store.borrow().take(x.at, x.size as usize) else { return };
            self.next = x.time + 1;
            if self.eyes.as_ref().is_none_or(|e| e.1 != x.kind) {
                let k = s.kinds.get(x.kind as usize).filter(|k| k.codec == Codec::H264);
                self.eyes = k.and_then(|k| h264::Decoder::new(&k.config).ok()).map(|d| (d, x.kind));
            }
            let Some((eyes, _)) = &mut self.eyes else {
                self.failed = true;
                return;
            };
            // Behind the sound, or on the way to somewhere: those that no
            // other needs are left out.
            let skip = (late > 60_000 && x.shown() < at - 20_000 || x.shown() < self.from) && eyes.alone(&d);
            if !skip {
                if let Ok(Some(pic)) = eyes.next(&d) {
                    if let Some(old) = self.ready.insert(x.shown(), pic) {
                        eyes.done(old);
                    }
                    // On the way: only the last counts.
                    if self.seeking {
                        while self.ready.len() > 1 && self.ready.keys().nth(1).is_some_and(|t| *t <= at) {
                            if let Some((_, p)) = self.ready.pop_first() {
                                eyes.done(p);
                            }
                        }
                    }
                }
            }
            if busy() {
                return;
            }
        }
    }

    /// Takes the picture for this moment; true when it is another.
    fn show(&mut self, at: i64) -> bool {
        if self.seeking {
            return false;
        }
        let first = self.shown.is_none();
        let mut new = None;
        while let Some(e) = self.ready.first_entry() {
            if *e.key() > at + 2000 && !(first && new.is_none()) {
                break;
            }
            if let Some(old) = new.replace(e.remove()) {
                if let Some((e, _)) = &mut self.eyes {
                    e.done(old);
                }
            }
        }
        let Some(new) = new else { return false };
        if let (Some(old), Some((e, _))) = (self.shown.replace(new), &mut self.eyes) {
            e.done(old);
        }
        true
    }
}

/// What is in both.
fn both(a: &[(i64, i64)], b: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for x in a {
        for y in b {
            let (from, to) = (x.0.max(y.0), x.1.min(y.1));
            if from < to {
                out.push((from, to));
            }
        }
    }
    out
}
