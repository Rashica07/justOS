//! The torrents: what [`justtorrent`] decides, done with the network and
//! the disk. One thread for each running torrent moves its bytes, one looks
//! for peers and one for each web server that has the files too.
//!
//! The files go to `sys:/home/Scaricati`, in their place from the first
//! piece. What is needed to go on after a restart is in
//! `sys:/home/.torrent`, three files each: `<hash>.txt` (the magnet link,
//! the folder, on or off, bytes given), `<hash>.info` (the torrent's
//! description) and `<hash>.bits` (the pieces written). Pieces written
//! before a restart are read again and checked.
//!
//! Connections only go out: nobody can reach us from outside, as behind any
//! home router.

use crate::fs;
use crate::net::{http, tcp, Ip};
use crate::sync::Mutex;
use crate::{net, println, task, time};
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use justtorrent::core::{Core, Event};
use justtorrent::find::{self, Tell};
use justtorrent::meta::{self, Meta, Source};
use justtorrent::{hex, Addr, Hash};

const DOWNLOADS: &str = "sys:/home/Scaricati";
const KEPT: &str = "sys:/home/.torrent";
/// Connections of one torrent.
const CONNS: usize = 40;
/// Those still being opened.
const OPENING: usize = 12;
/// Told to trackers; nobody can connect to it (see above).
const PORT: u16 = 6881;
/// Free disk space never used.
const SPARE: u64 = 128 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Off, chosen by the user.
    Off,
    /// A magnet link: its description is being looked for.
    Looking,
    /// Reading again what was there.
    Checking,
    Down,
    /// Whole; still given to who asks, until as much was given as taken.
    Sharing,
    Done,
    /// It stopped: [`Torrent::error`] says why.
    Failed,
}

/// How a torrent is doing.
#[derive(Clone)]
pub struct Row {
    pub hash: Hash,
    pub name: String,
    pub state: State,
    pub done: u64,
    /// 0: not known yet.
    pub total: u64,
    /// Bytes a second.
    pub down: u64,
    pub up: u64,
    pub given: u64,
    pub peers: usize,
    pub seeds: usize,
    pub error: String,
    /// The file or folder on the disk.
    pub path: String,
}

struct Torrent {
    source: Mutex<Source>,
    row: Mutex<Row>,
    /// The first part of its files' paths: another than the torrent's name
    /// when that was taken.
    root: Mutex<String>,
    /// Counts starts and stops: a thread that finds another number ends.
    turn: AtomicU64,
    /// Its main thread is running.
    busy: AtomicBool,
}

static ALL: Mutex<Vec<Arc<Torrent>>> = Mutex::new(Vec::new());

/// What the helper threads bring to a torrent's main one.
#[derive(Default)]
struct Mail {
    peers: Mutex<Vec<Addr>>,
    events: Mutex<Vec<Event>>,
    /// The download just ended: the trackers are to be told.
    ended: AtomicBool,
}

fn file(hash: &Hash, ext: &str) -> Option<fs::Path> {
    fs::abs(&format!("{KEPT}/{}.{ext}", hex(hash))).ok()
}

/// All of them, as they are now.
pub fn rows() -> Vec<Row> {
    ALL.lock().iter().map(|t| t.row.lock().clone()).collect()
}

fn by_hash(hash: &Hash) -> Option<Arc<Torrent>> {
    ALL.lock().iter().find(|t| t.row.lock().hash == *hash).cloned()
}

/// Brings back the torrents of before, once, and goes on with them.
pub fn start() {
    if !crate::store::has("torrents") || !ALL.lock().is_empty() {
        return;
    }
    task::spawn("torrent", || {
        if !net::wait_configured(120_000) && fs::abs(KEPT).map_or(true, |d| !fs::is_dir(&d)) {
            return;
        }
        let Ok(dir) = fs::abs(KEPT) else { return };
        for (e, _) in fs::list_dir(&dir).unwrap_or_default() {
            let Some(text) = e.name.ends_with(".txt").then(|| fs::read_file(&dir.join(&e.name)).ok()).flatten() else { continue };
            let text = String::from_utf8_lossy(&text);
            let mut lines = text.lines();
            let Some(source) = lines.next().and_then(meta::magnet) else { continue };
            let root = lines.next().unwrap_or(&source.name).to_string();
            let state = lines.next().unwrap_or("off");
            let given = lines.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            // The folder is one name: nothing written there leads elsewhere.
            if root.contains(['/', ':']) || root.is_empty() || root == ".." {
                continue;
            }
            let t = insert(source, root, given);
            if state == "done" {
                let mut r = t.row.lock();
                r.state = State::Done;
                (r.done, r.total) = info_of(&r.hash).map_or((1, 1), |m| (m.total, m.total));
            } else if state == "on" {
                run(&t);
            }
        }
    });
}

fn info_of(hash: &Hash) -> Option<Meta> {
    let raw = fs::read_file(&file(hash, "info")?).ok()?;
    Meta::from_info(&raw).filter(|m| m.hash == *hash)
}

fn insert(source: Source, root: String, given: u64) -> Arc<Torrent> {
    let mut all = ALL.lock();
    if let Some(t) = all.iter().find(|t| t.row.lock().hash == source.hash) {
        return t.clone();
    }
    let row = Row {
        hash: source.hash,
        name: source.name.clone(),
        state: State::Off,
        done: 0,
        total: 0,
        down: 0,
        up: 0,
        given,
        peers: 0,
        seeds: 0,
        error: String::new(),
        path: format!("{DOWNLOADS}/{root}"),
    };
    let t = Arc::new(Torrent { source: Mutex::new(source), row: Mutex::new(row), root: Mutex::new(root), turn: AtomicU64::new(0), busy: AtomicBool::new(false) });
    all.push(t.clone());
    t
}

/// Writes what a restart needs.
fn save(t: &Torrent, state: &str) {
    let row = t.row.lock().clone();
    let text = format!("{}\n{}\n{state}\n{}\n", t.source.lock().magnet(), *t.root.lock(), row.given);
    if let Some(p) = file(&row.hash, "txt") {
        let _ = fs::write_file(&p, text.as_bytes());
    }
}

/// A name in the downloads that nothing has yet.
fn free_name(name: &str) -> String {
    let taken = |n: &str| fs::abs(&format!("{DOWNLOADS}/{n}")).is_ok_and(|p| fs::exists(&p));
    if !taken(name) {
        return name.to_string();
    }
    let (stem, ext) = name.rsplit_once('.').filter(|(s, e)| !s.is_empty() && e.len() < 6).map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    (2..1000).map(|i| format!("{stem} ({i}){ext}")).find(|n| !taken(n)).unwrap_or_else(|| name.to_string())
}

/// Adds a torrent and starts it: a magnet link, the address of a torrent
/// file or the path of one. Its name; the error is for the user.
pub fn add(what: &str) -> Result<String, String> {
    const BAD: &str = "Non è un file torrent valido.";
    let what = what.trim();
    let web = what.starts_with("http://") || what.starts_with("https://");
    let (source, info) = if what.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("magnet:")) {
        (meta::magnet(what).ok_or("Il link magnet non è valido.")?, None)
    } else {
        let data = if web {
            let r = http::fetch(&http::Request::get(what), &mut |n, _| n < 32 << 20).map_err(|e| format!("Non si scarica: {e}"))?;
            if !r.ok() {
                return Err(format!("Il server risponde con l'errore {}.", r.status));
            }
            r.body
        } else {
            let p = fs::abs(what).map_err(|e| e.to_string())?;
            fs::read_file(&p).map_err(|e| e.to_string())?
        };
        let (_, s, raw) = meta::parse(&data).ok_or(BAD)?;
        (s, Some(raw))
    };
    if let Some(t) = by_hash(&source.hash) {
        // There already: its new trackers count, and it goes on.
        {
            let mut old = t.source.lock();
            for tr in source.trackers {
                if !old.trackers.contains(&tr) {
                    old.trackers.push(tr);
                }
            }
        }
        if t.row.lock().state != State::Done {
            run(&t);
        }
        return Ok(t.row.lock().name.clone());
    }
    let dir = fs::abs(KEPT).map_err(|e| e.to_string())?;
    if !fs::exists(&dir) {
        fs::make_dir(&dir).map_err(|e| e.to_string())?;
    }
    if let Some(raw) = &info {
        let p = file(&source.hash, "info").ok_or(BAD)?;
        fs::write_file(&p, raw).map_err(|e| e.to_string())?;
    }
    let name = source.name.clone();
    // A magnet link's name can change with the description: its folder is
    // chosen then.
    let root = if info.is_some() { free_name(&name) } else { name.clone() };
    let t = insert(source, root, 0);
    run(&t);
    Ok(name)
}

/// Starts or goes on.
pub fn resume(hash: &Hash) {
    if let Some(t) = by_hash(hash) {
        run(&t);
    }
}

/// Stops it, until [`resume`].
pub fn pause(hash: &Hash) {
    if let Some(t) = by_hash(hash) {
        t.turn.fetch_add(1, Ordering::SeqCst);
        let whole = {
            let mut r = t.row.lock();
            let whole = matches!(r.state, State::Sharing | State::Done);
            r.state = if whole { State::Done } else { State::Off };
            (r.down, r.up, r.peers, r.seeds) = (0, 0, 0, 0);
            whole
        };
        save(&t, if whole { "done" } else { "off" });
    }
}

/// The app is uninstalled: everything stops. The list stays on disk.
pub fn quit() {
    for r in rows() {
        pause(&r.hash);
    }
    ALL.lock().clear();
}

/// Takes it off the list; with `files`, what it downloaded goes to the
/// trash too.
pub fn remove(hash: &Hash, files: bool) {
    let Some(t) = by_hash(hash) else { return };
    t.turn.fetch_add(1, Ordering::SeqCst);
    ALL.lock().retain(|x| !Arc::ptr_eq(x, &t));
    let hash = *hash;
    task::spawn("torrent-off", move || {
        // Its thread may be writing still.
        for _ in 0..200 {
            if !t.busy.load(Ordering::SeqCst) {
                break;
            }
            task::sleep_ms(50);
        }
        for ext in ["txt", "info", "bits"] {
            if let Some(p) = file(&hash, ext).filter(|p| fs::exists(p)) {
                let _ = fs::remove(&p);
            }
        }
        let path = t.row.lock().path.clone();
        // Only what this torrent made: without a description it made none.
        if files && t.row.lock().total > 0 {
            if let Ok(p) = fs::abs(&path).and_then(|p| fs::abs("sys:/home/Cestino").map(|c| (p, c))) {
                if fs::exists(&p.0) {
                    if !fs::exists(&p.1) {
                        let _ = fs::make_dir(&p.1);
                    }
                    let name = p.0.name().to_string();
                    let to = (1..1000).map(|i| p.1.join(&if i == 1 { name.clone() } else { format!("{name} ({i})") })).find(|q| !fs::exists(q));
                    if let Some(to) = to {
                        let _ = fs::rename(&p.0, &to);
                    }
                }
            }
        }
    });
}

fn run(t: &Arc<Torrent>) {
    let turn = t.turn.fetch_add(1, Ordering::SeqCst) + 1;
    {
        let mut r = t.row.lock();
        r.state = State::Looking;
        r.error.clear();
    }
    save(t, "on");
    let me = t.clone();
    let spawned = task::spawn("torrent-run", move || {
        // The one before is ending.
        while me.busy.swap(true, Ordering::SeqCst) {
            if me.turn.load(Ordering::SeqCst) != turn {
                return;
            }
            task::sleep_ms(50);
        }
        let end = go(&me, turn);
        me.busy.store(false, Ordering::SeqCst);
        if me.turn.load(Ordering::SeqCst) != turn {
            return;
        }
        // Its helpers end too.
        me.turn.fetch_add(1, Ordering::SeqCst);
        let mut r = me.row.lock();
        (r.down, r.up, r.peers, r.seeds) = (0, 0, 0, 0);
        match end {
            Ok(()) => {
                r.state = State::Done;
                drop(r);
                save(&me, "done");
            }
            Err(e) => {
                crate::warn!("torrent", "{}: {e}", r.name);
                r.state = State::Failed;
                r.error = e;
                drop(r);
                save(&me, "off");
            }
        }
    });
    if spawned.is_none() {
        let mut r = t.row.lock();
        r.state = State::Failed;
        r.error = String::from("Memoria insufficiente.");
    }
}

/// The path on the disk of one of its files.
fn place(root: &str, m: &Meta, i: usize) -> Result<fs::Path, String> {
    let rest = m.files[i].path.get(m.name.len()..).unwrap_or("");
    fs::abs(&format!("{DOWNLOADS}/{root}{rest}")).map_err(|e| e.to_string())
}

fn read(root: &str, m: &Meta, at: u64, out: &mut [u8]) -> Result<(), String> {
    let mut done = 0;
    for (i, from, n) in m.spans(at, out.len() as u64) {
        let part = &mut out[done..done + n as usize];
        done += n as usize;
        if m.files[i].pad {
            part.fill(0);
            continue;
        }
        let p = place(root, m, i)?;
        let mut got = 0;
        while got < part.len() {
            match fs::read_at(&p, from + got as u64, &mut part[got..]) {
                Ok(0) => return Err(String::from("Un file scaricato è più corto di prima.")),
                Ok(k) => got += k,
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    Ok(())
}

fn write(root: &str, m: &Meta, at: u64, data: &[u8]) -> Result<(), String> {
    let mut done = 0;
    for (i, from, n) in m.spans(at, data.len() as u64) {
        if !m.files[i].pad {
            fs::write_at(&place(root, m, i)?, from, &data[done..done + n as usize]).map_err(|e| format!("Non si scrive sul disco: {e}"))?;
        }
        done += n as usize;
    }
    Ok(())
}

/// Makes the folders and the files, empty, where they are not yet.
fn lay_out(root: &str, m: &Meta) -> Result<(), String> {
    let down = fs::abs(DOWNLOADS).map_err(|e| e.to_string())?;
    if !fs::exists(&down) {
        fs::make_dir(&down).map_err(|e| e.to_string())?;
    }
    for i in (0..m.files.len()).filter(|&i| !m.files[i].pad) {
        let p = place(root, m, i)?;
        if fs::exists(&p) {
            continue;
        }
        let mut dirs = Vec::new();
        let mut d = p.parent();
        while !fs::exists(&d) {
            dirs.push(d.clone());
            d = d.parent();
        }
        for d in dirs.iter().rev() {
            fs::make_dir(d).map_err(|e| e.to_string())?;
        }
        fs::write_file(&p, &[]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The description is known: the files' places, and what is there already.
fn describe(t: &Torrent, core: &Mutex<Core>, raw: Vec<u8>, turn: u64, fresh: bool) -> Result<(), String> {
    let m = Meta::from_info(&raw).ok_or("Questo torrent non si può leggere.")?;
    if fresh {
        let p = file(&m.hash, "info").ok_or("?")?;
        fs::write_file(&p, &raw).map_err(|e| e.to_string())?;
        let root = free_name(&m.name);
        {
            let mut r = t.row.lock();
            r.name = m.name.clone();
            r.path = format!("{DOWNLOADS}/{root}");
        }
        t.source.lock().name = m.name.clone();
        *t.root.lock() = root;
        save(t, "on");
    }
    t.row.lock().total = m.total;
    let n = m.pieces.len();
    let mut here = alloc::vec![false; n];
    let mut had = 0;
    if let Some(bits) = file(&m.hash, "bits").and_then(|p| fs::read_file(&p).ok()).filter(|b| b.len() == n.div_ceil(8)) {
        t.row.lock().state = State::Checking;
        let root = t.root.lock().clone();
        let mut buf = alloc::vec![0u8; m.piece_len as usize];
        for i in (0..n).filter(|&i| bits[i / 8] & (0x80 >> (i % 8)) != 0) {
            if t.turn.load(Ordering::SeqCst) != turn {
                return Ok(());
            }
            let len = m.len_of(i as u32) as usize;
            if read(&root, &m, i as u64 * m.piece_len as u64, &mut buf[..len]).is_ok() && justtorrent::sha1(&buf[..len]) == m.pieces[i] {
                here[i] = true;
                had += len as u64;
                t.row.lock().done = had;
            }
        }
    }
    if let Some((_, free)) = fs::volume("sys").map(|v| v.space()) {
        if m.total - had + SPARE > free {
            return Err(format!("Servono {} liberi sul disco, ce ne sono {}.", size(m.total - had), size(free.saturating_sub(SPARE))));
        }
    }
    let root = t.root.lock().clone();
    lay_out(&root, &m)?;
    {
        let mut r = t.row.lock();
        r.state = State::Down;
        r.done = had;
    }
    core.lock().describe(m, raw, &here);
    Ok(())
}

/// "1,4 GB"
pub fn size(n: u64) -> String {
    match n {
        0..=999_999 => format!("{} KB", n / 1000),
        1_000_000..=999_999_999 => format!("{},{} MB", n / 1_000_000, n / 100_000 % 10),
        _ => format!("{},{} GB", n / 1_000_000_000, n / 100_000_000 % 10),
    }
}

struct Link {
    conn: tcp::Conn,
    /// Being opened since then.
    opening: Option<u64>,
}

/// The work of a torrent: Ok when it is whole and was given enough.
fn go(t: &Arc<Torrent>, turn: u64) -> Result<(), String> {
    let on = |t: &Torrent| t.turn.load(Ordering::SeqCst) == turn;
    let (hash, given) = {
        let r = t.row.lock();
        (r.hash, r.given)
    };
    let mut id = *b"-JO0200-000000000000";
    crate::rand::fill(&mut id[8..]);
    let core = Arc::new(Mutex::new(Core::new(hash, id)));
    let mail = Arc::new(Mail::default());
    mail.peers.lock().extend(t.source.lock().peers.iter().copied());
    if let Some(raw) = file(&hash, "info").and_then(|p| fs::read_file(&p).ok()).filter(|r| justtorrent::sha1(r) == hash) {
        describe(t, &core, raw, turn, false)?;
    }
    if !on(t) {
        return Ok(());
    }
    {
        let (t, core, mail) = (t.clone(), core.clone(), mail.clone());
        task::spawn("torrent-find", move || look(&t, turn, &core, &mail, id));
    }
    for web in t.source.lock().web.iter().take(2).cloned() {
        let (t, core, mail) = (t.clone(), core.clone(), mail.clone());
        task::spawn("torrent-web", move || from_web(&t, turn, &core, &mail, &web));
    }
    let mut links: BTreeMap<u64, Link> = BTreeMap::new();
    let mut known: VecDeque<Addr> = VecDeque::new();
    let mut tried: BTreeSet<Addr> = BTreeSet::new();
    let mut forget = time::uptime_ms();
    let mut next = 0u64;
    let mut buf = alloc::vec![0u8; 64 * 1024];
    let (mut saved, mut shown) = (time::uptime_ms(), 0);
    let mut dirty = false;
    // Bytes of the last look, to tell the speed.
    let mut before = (0u64, 0u64);
    let mut announced = core.lock().complete();
    let mut result = Ok(());
    'work: while on(t) {
        let now = time::uptime_ms();
        let mut moved = false;
        for p in core::mem::take(&mut *mail.peers.lock()) {
            if known.len() < 2000 && tried.insert(p) {
                known.push_back(p);
            }
        }
        // Peers that were busy may not be now.
        if now - forget > 300_000 {
            forget = now;
            tried.clear();
        }
        let whole = core.lock().complete();
        while !whole && links.len() < CONNS && links.values().filter(|l| l.opening.is_some()).count() < OPENING {
            let Some((ip, port)) = known.pop_front() else { break };
            let Ok(conn) = tcp::open(Ip(ip), port, 0) else { break };
            links.insert(next, Link { conn, opening: Some(now) });
            next += 1;
        }
        let mut events = core::mem::take(&mut *mail.events.lock());
        let mut gone = Vec::new();
        for (who, l) in links.iter_mut() {
            if let Some(since) = l.opening {
                match tcp::status(l.conn) {
                    None if now - since < 8000 => {}
                    Some(Ok(())) => {
                        l.opening = None;
                        core.lock().join(*who, now);
                        moved = true;
                    }
                    _ => gone.push(*who),
                }
                continue;
            }
            for _ in 0..4 {
                match tcp::try_recv(l.conn, &mut buf) {
                    Ok(tcp::Read::Data(n)) => {
                        moved = true;
                        events.extend(core.lock().input(*who, &buf[..n], now));
                        if n < buf.len() {
                            break;
                        }
                    }
                    Ok(tcp::Read::Empty) => break,
                    _ => {
                        gone.push(*who);
                        break;
                    }
                }
            }
        }
        events.extend(core.lock().tick(now));
        // What peers want of us.
        for _ in 0..16 {
            let Some((who, piece, begin, len)) = core.lock().wanted() else { break };
            let mut data = alloc::vec![0u8; len as usize];
            let got = {
                let c = core.lock();
                let Some(m) = c.meta() else { break };
                read(&t.root.lock(), m, piece as u64 * m.piece_len as u64 + begin as u64, &mut data)
            };
            match got {
                Ok(()) => core.lock().give(who, piece, begin, &data, now),
                // Moved or deleted after it was whole: nothing to give.
                Err(_) if whole => break 'work,
                Err(e) => {
                    result = Err(e);
                    break 'work;
                }
            }
        }
        for e in events {
            match e {
                Event::Info(raw) => {
                    if let Err(e) = describe(t, &core, raw, turn, true) {
                        result = Err(e);
                        break 'work;
                    }
                }
                Event::Piece(i, data) => {
                    let m = core.lock().meta().cloned();
                    let Some(m) = m else { continue };
                    let written = write(&t.root.lock(), &m, i as u64 * m.piece_len as u64, &data);
                    if let Err(e) = written {
                        core.lock().lost(i);
                        result = Err(e);
                        break 'work;
                    }
                    t.row.lock().done += data.len() as u64;
                    dirty = true;
                }
                Event::Peers(p) => mail.peers.lock().extend(p),
                Event::Drop(who) => gone.push(who),
            }
        }
        for who in gone {
            if let Some(l) = links.remove(&who) {
                tcp::close(l.conn);
                core.lock().leave(who);
            }
        }
        for (who, l) in links.iter().filter(|(_, l)| l.opening.is_none()) {
            let mut c = core.lock();
            if let Some(out) = c.out(*who).filter(|o| !o.is_empty()) {
                if let Ok(n) = tcp::try_send(l.conn, out) {
                    out.drain(..n);
                    moved |= n > 0;
                }
            }
        }
        let (total_down, total_up, complete) = {
            let c = core.lock();
            (c.down, c.up, c.complete())
        };
        if now - shown >= 1000 {
            let (peers, seeds) = core.lock().peers();
            let mut r = t.row.lock();
            let ms = (now - shown).max(1);
            let speed = |a: u64, b: u64, old: u64| (old * 2 + (a - b) * 1000 / ms) / 3;
            r.down = if shown == 0 { 0 } else { speed(total_down, before.0, r.down) };
            r.up = if shown == 0 { 0 } else { speed(total_up, before.1, r.up) };
            r.given = given + total_up;
            (r.peers, r.seeds) = (peers, seeds);
            before = (total_down, total_up);
            shown = now;
        }
        if dirty && (complete || now - saved > 10_000) {
            saved = now;
            dirty = false;
            keep(&hash, &core.lock());
        }
        if complete {
            let mut r = t.row.lock();
            r.state = State::Sharing;
            if !announced {
                announced = true;
                mail.ended.store(true, Ordering::SeqCst);
                let name = r.name.clone();
                drop(r);
                crate::info!("torrent", "{name}: whole");
                save(t, "done");
                crate::gui::notify(&name, "Il download è finito: è in Scaricati.", "folder-downloads");
            } else if r.given >= r.total || links.is_empty() {
                // Given back as much as was taken, or to nobody: enough.
                break;
            }
        }
        if !moved {
            let news = || !mail.peers.lock().is_empty() || !mail.events.lock().is_empty() || links.values().any(|l| l.opening.is_none() && tcp::ready(l.conn).0);
            net::EVENTS.wait_for_timeout(if links.is_empty() { 1000 } else { 250 }, || (news() || !on(t)).then_some(()));
        }
    }
    for l in links.values() {
        tcp::close(l.conn);
    }
    if core.lock().meta().is_some() {
        keep(&hash, &core.lock());
    }
    result
}

/// Writes down the pieces there.
fn keep(hash: &Hash, core: &Core) {
    if let Some(p) = file(hash, "bits") {
        let _ = fs::write_file(&p, &core.bits());
    }
}

/// Looks for peers, again and again.
fn look(t: &Arc<Torrent>, turn: u64, core: &Arc<Mutex<Core>>, mail: &Arc<Mail>, id: Hash) {
    let on = || t.turn.load(Ordering::SeqCst) == turn;
    let mut event = 2;
    let wait = Arc::new(AtomicU64::new(0));
    while on() {
        if !net::wait_configured(5000) {
            continue;
        }
        let tell = {
            let c = core.lock();
            // Not known yet: something, or trackers think we are done.
            let left = if c.meta().is_some() { c.left() } else { 1 << 20 };
            Tell { hash: t.row.lock().hash, id, port: PORT, down: c.down, up: c.up, left, event }
        };
        event = 0;
        wait.store(1800, Ordering::SeqCst);
        let trackers = t.source.lock().trackers.clone();
        for tr in trackers.into_iter().take(20) {
            let (mail, wait) = (mail.clone(), wait.clone());
            task::spawn("torrent-ask", move || {
                if let Ok(told) = ask(&tr, &tell) {
                    wait.fetch_min(told.wait as u64, Ordering::SeqCst);
                    mail.peers.lock().extend(told.peers);
                    net::EVENTS.notify_all();
                }
            });
        }
        let private = core.lock().meta().is_some_and(|m| m.private);
        if !private && tell.left > 0 {
            dht(&tell, mail, &on);
        }
        // Sooner when few were found.
        let from = time::uptime_ms();
        while on() && !mail.ended.load(Ordering::SeqCst) {
            let few = core.lock().peers().0 < 5;
            let after = if few { 120 } else { wait.load(Ordering::SeqCst) };
            if (time::uptime_ms() - from) / 1000 >= after {
                break;
            }
            task::sleep_ms(500);
        }
        if mail.ended.swap(false, Ordering::SeqCst) {
            event = 1;
        } else if core.lock().complete() {
            // Who wants it finds us in no list: only those already here.
            return;
        }
    }
}

/// Asks one tracker.
fn ask(tracker: &str, tell: &Tell) -> Result<find::Told, String> {
    if tracker.starts_with("http") {
        let r = http::get(&find::http_url(tracker, tell))?;
        return find::http_reply(&r.body);
    }
    let (host, to) = find::udp_host(tracker).ok_or("?")?;
    let ip = net::resolve(host)?;
    let port = net::udp_bind(0)?;
    let tx = crate::rand::u64() as u32;
    let answer = |ms: u64| {
        let until = time::uptime_ms() + ms;
        while time::uptime_ms() < until {
            while let Some((from, _, d)) = net::udp_try_recv(port) {
                if from == ip {
                    return Some(d);
                }
            }
            task::sleep_ms(20);
        }
        None
    };
    let mut told = Err(String::from("the tracker does not answer"));
    for ms in [3000, 6000] {
        if net::send_udp(ip, port, to, &find::udp_hello(tx)).is_err() {
            break;
        }
        let Some(conn) = answer(ms).and_then(|d| find::udp_welcome(&d, tx)) else { continue };
        if net::send_udp(ip, port, to, &find::udp_ask(conn, tx, tx, tell)).is_err() {
            break;
        }
        if let Some(r) = answer(ms).and_then(|d| find::udp_reply(&d, tx)) {
            told = Ok(r);
            break;
        }
    }
    net::udp_close(port);
    told
}

/// A search in the DHT; what it finds goes to `mail` as it comes.
fn dht(tell: &Tell, mail: &Mail, on: &dyn Fn() -> bool) {
    let doors: Vec<Addr> = find::DOORS.iter().filter_map(|(h, p)| net::resolve(h).ok().map(|ip| (ip.0, *p))).collect();
    let Ok(port) = net::udp_bind(0) else { return };
    let mut look = find::Lookup::new(tell.hash, &doors);
    let mut sent = 0;
    while on() {
        let next = look.next(12);
        if next.is_empty() {
            break;
        }
        for (ip, to) in next {
            sent += 1;
            let _ = net::send_udp(Ip(ip), port, to, &find::dht_ask(&tell.id, &tell.hash, sent));
        }
        let until = time::uptime_ms() + 1200;
        while time::uptime_ms() < until {
            while let Some((_, _, d)) = net::udp_try_recv(port) {
                look.answer(&d);
            }
            task::sleep_ms(20);
        }
        if !look.peers.is_empty() {
            mail.peers.lock().append(&mut look.peers);
            net::EVENTS.notify_all();
        }
    }
    net::udp_close(port);
}

/// Takes pieces from a web server that has the files (BEP 19).
fn from_web(t: &Arc<Torrent>, turn: u64, core: &Arc<Mutex<Core>>, mail: &Arc<Mail>, web: &str) {
    let on = || t.turn.load(Ordering::SeqCst) == turn;
    let mut failed = 0;
    while on() && failed < 5 {
        let claim = {
            let mut c = core.lock();
            if c.complete() {
                return;
            }
            c.web(4 << 20).and_then(|(a, b)| c.meta().cloned().map(|m| (a, b, m)))
        };
        let Some((first, row, m)) = claim else {
            task::sleep_ms(2000);
            continue;
        };
        let at = first as u64 * m.piece_len as u64;
        let len = (m.total - at).min(row as u64 * m.piece_len as u64);
        let data = web_range(web, &m, at, len, &on);
        if let Err(e) = &data {
            failed += 1;
            crate::warn!("torrent", "{}: {e}", http::Url::parse(web).map_or(String::new(), |u| u.host));
        } else {
            failed = 0;
        }
        let data = data.ok();
        for i in 0..row {
            let from = i as usize * m.piece_len as usize;
            let piece = data.as_ref().map(|d| d[from..(from + m.piece_len as usize).min(d.len())].to_vec());
            let mut events = Vec::new();
            core.lock().from_web(first + i, piece, &mut events);
            mail.events.lock().append(&mut events);
        }
        net::EVENTS.notify_all();
        // Faster than the disk: it waits for it.
        while on() && mail.events.lock().len() > 64 {
            task::sleep_ms(50);
        }
        if data.is_none() {
            task::sleep_ms(3000 * failed);
        }
    }
}

fn web_range(web: &str, m: &Meta, at: u64, len: u64, on: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(len as usize);
    for (i, from, n) in m.spans(at, len) {
        let f = &m.files[i];
        if f.pad {
            out.resize(out.len() + n as usize, 0);
            continue;
        }
        let url = if m.folder || web.ends_with('/') {
            let path: Vec<String> = f.path.split('/').map(|p| meta::escape(p.as_bytes())).collect();
            format!("{}/{}", web.trim_end_matches('/'), path.join("/"))
        } else {
            web.to_string()
        };
        let range = format!("bytes={from}-{}", from + n - 1);
        let headers = [("Range", range.as_str())];
        let req = http::Request { method: "GET", url: &url, headers: &headers, body: None };
        // A server that ignores the range sends the whole file: not more
        // than was asked.
        let r = http::fetch(&req, &mut |got, _| on() && got <= n)?;
        if r.body.len() as u64 != n || !(r.status == 206 || (r.status == 200 && n == f.len)) {
            return Err(format!("the web server answers {}", r.status));
        }
        out.extend_from_slice(&r.body);
    }
    Ok(out)
}

/// The `torrent` command.
pub fn command(args: &[&str]) {
    if !crate::store::has("torrents") {
        println!("Torrent is not installed: get it from the Negozio, or with `install torrents`");
        return;
    }
    let rows = rows();
    let pick = |n: Option<&&str>| n.and_then(|n| n.parse::<usize>().ok()).and_then(|n| rows.get(n.wrapping_sub(1)));
    match args {
        [] | ["list"] => {
            for (i, r) in rows.iter().enumerate() {
                let state = match r.state {
                    State::Off => "off",
                    State::Looking => "looking for it",
                    State::Checking => "checking",
                    State::Down => "downloading",
                    State::Sharing => "whole, sharing",
                    State::Done => "whole",
                    State::Failed => "failed",
                };
                let pct = if r.total == 0 { 0 } else { r.done * 100 / r.total };
                println!("{:>2}  {} — {state} {pct}% of {} · {} KB/s down, {} up · {} peers {}", i + 1, r.name, size(r.total), r.down / 1000, r.up / 1000, r.peers, r.error);
            }
            if rows.is_empty() {
                println!("no torrents: torrent add <magnet link, address or file>");
            }
        }
        ["add", what @ ..] if !what.is_empty() => match add(&what.join(" ")) {
            Ok(name) => println!("{name}: started, into {DOWNLOADS}"),
            Err(e) => println!("{e}"),
        },
        ["off", n] if pick(Some(n)).is_some() => pick(Some(n)).into_iter().for_each(|r| pause(&r.hash)),
        ["on", n] if pick(Some(n)).is_some() => pick(Some(n)).into_iter().for_each(|r| resume(&r.hash)),
        ["remove", n] if pick(Some(n)).is_some() => pick(Some(n)).into_iter().for_each(|r| remove(&r.hash, false)),
        _ => println!("torrent [list] | add <magnet link, address or file> | off <n> | on <n> | remove <n>"),
    }
}



