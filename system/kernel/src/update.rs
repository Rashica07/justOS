//! System updates: what is new, and getting it.
//!
//! The signed index of [`crate::appupdate`] may offer a newer justOS as a
//! system image: it downloads (checked against the index), goes into the
//! slot that is not running ([`crate::sysupdate`]) and starts at the next
//! restart. With automatic updates that happens by itself, else Info
//! sistema offers it. A newer release on GitHub that the index does not
//! offer is announced, and installs only when the owner asks for it: what
//! vouches for it is the HTTPS connection to the project's releases and
//! the SHA-256 sums published there, not the index's signature.
//!
//! A release has two files for this: the system slot, and the files of the
//! System volume that go with it (apps, icons, fonts), put aside in
//! [`ASIDE`] and moved into place by [`settle`] when that version starts.
//!
//! Checked once the network is up, with the daily check of the index, and
//! on request from Info sistema.

use crate::appupdate::SystemOffer;
use crate::fs;
use crate::net::http;
use crate::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use justtls::sha2::Sha256;

/// Where justOS is released.
pub const REPO: &str = "justapps-it/justOS";

/// A local `.slot` update image detected on a mounted USB or removable volume.
#[derive(Clone)]
pub struct LocalOffer {
    pub volume: String,
    pub path: String,
    pub version: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub signed: bool,
}

/// Upper bound on a local `.slot` file read into memory.
const MAX_SLOT_BYTES: u64 = 64 * 1024 * 1024;

/// The list of a release's files for updating: "<sha256> <bytes> <name>".
const LIST: &str = "justos-update.txt";
/// Where the files of a version to come wait, in a folder with its name.
const ASIDE: &str = "sys:/system/update";
/// The most a file of an update may take.
const MOST: u64 = 512 << 20;

#[derive(Clone, PartialEq, Eq)]
pub enum State {
    NotChecked,
    Checking,
    UpToDate,
    /// A newer version that installs from here, as "0.7.0".
    Available(String),
    /// A newer release on GitHub, which the index does not offer.
    Released(String),
    Downloading { version: String, done: u64, total: u64 },
    Installing { version: String, done: u64, total: u64 },
    /// In the other slot: starts at the next restart.
    Staged(String),
    Failed(String),
}

impl State {
    fn busy(&self) -> bool {
        matches!(self, State::Checking | State::Downloading { .. } | State::Installing { .. })
    }
}

static STATE: IrqLock<State> = IrqLock::new(State::NotChecked);
static OFFER: IrqLock<Option<SystemOffer>> = IrqLock::new(None);
static LOCAL_OFFER: IrqLock<Option<LocalOffer>> = IrqLock::new(None);

pub fn state() -> State {
    let s = STATE.lock().clone();
    match s {
        // A change of slot asked for elsewhere (the shell, a rollback).
        State::NotChecked | State::UpToDate | State::Available(_) | State::Released(_) | State::Failed(_) => match crate::sysupdate::slots().next {
            Some(v) => State::Staged(v),
            None => s,
        },
        State::Staged(_) if crate::sysupdate::slots().next.is_none() => State::NotChecked,
        s => s,
    }
}

fn set(s: State) {
    *STATE.lock() = s;
}

/// "v0.7.0" or "0.7" as numbers, for comparing.
fn parse(v: &str) -> [u32; 3] {
    let mut out = [0; 3];
    for (i, part) in v.trim().trim_start_matches(['v', 'V']).split(['.', '-']).take(3).enumerate() {
        out[i] = part.parse().unwrap_or(0);
    }
    out
}

/// Whether `tag` is a newer version than `current`.
pub fn newer(tag: &str, current: &str) -> bool {
    parse(tag) > parse(current)
}

fn notify(title: &str, text: &str) {
    crate::gui::notify(title, text, "update");
}

fn sig_path_for(path_str: &str) -> Option<String> {
    let dot_sig = format!("{path_str}.sig");
    if fs::abs(&dot_sig).and_then(|p| fs::read_file(&p)).is_ok() {
        return Some(dot_sig);
    }
    if let Some((vol, _)) = path_str.split_once(":/") {
        let short_sig = format!("{vol}:/justos.sig");
        if fs::abs(&short_sig).and_then(|p| fs::read_file(&p)).is_ok() {
            return Some(short_sig);
        }
    }
    None
}

/// Probes a candidate `.slot` file on `vol_name` and returns a `LocalOffer`
/// if it is valid and either newer than `VERSION` or a different build than
/// the currently running slot.
fn probe_slot_file(vol_name: &str, path_str: &str) -> Option<LocalOffer> {
    let path = fs::abs(path_str).ok()?;
    let mut head = [0u8; 512];
    if fs::read_at(&path, 0, &mut head).ok()? < 512 {
        return None;
    }
    let info = crate::sysupdate::parse_slot_header(&head)?;
    if info.total_bytes < 1024 || info.total_bytes > MAX_SLOT_BYTES {
        return None;
    }
    let is_newer = newer(&info.version, crate::VERSION);
    let is_different = crate::sysupdate::running_sha256().is_some_and(|s| s != info.sha256);
    if !is_newer && !is_different {
        return None;
    }
    let signed = sig_path_for(path_str).is_some();
    Some(LocalOffer {
        volume: String::from(vol_name),
        path: String::from(path_str),
        version: info.version,
        size: info.total_bytes,
        sha256: info.sha256,
        signed,
    })
}

/// Scans a mounted removable/external volume for a `.slot` update image
/// (`justos.slot`, `justos.upd` on 8.3 FAT16 update sticks,
/// `system/install/justos.slot` on full-flash media, or `justos-*.slot`).
pub fn scan_volume(vol_name: &str) -> Option<LocalOffer> {
    if matches!(vol_name, "sys" | "boot" | "ram") {
        return None;
    }
    for fixed in [
        format!("{vol_name}:/justos.slot"),
        format!("{vol_name}:/justos.upd"),
        format!("{vol_name}:/system/install/justos.slot"),
    ] {
        if let Some(offer) = probe_slot_file(vol_name, &fixed) {
            return Some(offer);
        }
    }
    let root = fs::abs(&format!("{vol_name}:/")).ok()?;
    let entries = fs::list_dir(&root).ok()?;
    for (entry, _) in entries {
        if entry.name.starts_with("justos-") && entry.name.ends_with(".slot") {
            let candidate = format!("{vol_name}:/{}", entry.name);
            if let Some(offer) = probe_slot_file(vol_name, &candidate) {
                return Some(offer);
            }
        }
    }
    None
}

/// Scans all mounted non-system volumes for a local `.slot` update.
pub fn scan_all_volumes() -> Option<LocalOffer> {
    for v in fs::volumes() {
        if let Some(offer) = scan_volume(&v.name) {
            return Some(offer);
        }
    }
    None
}

/// Called in the background when a new volume is mounted (e.g. a USB stick).
pub fn on_volume_mounted(vol_name: &str) {
    if let Some(offer) = scan_volume(vol_name) {
        crate::info!("update", "found local update {} on {} ({})", offer.version, offer.path, crate::util::Size(offer.size));
        offered_local(offer, true);
    }
}

/// Offers a local `.slot` update found on a mounted volume.
pub fn offered_local(o: LocalOffer, announce: bool) {
    let v = o.version.clone();
    let vol = o.volume.clone();
    match state() {
        State::Staged(x) | State::Downloading { version: x, .. } | State::Installing { version: x, .. } if x == v => return,
        s if s.busy() && s != State::Checking => return,
        _ => {}
    }
    let signed = o.signed;
    *OFFER.lock() = None;
    *LOCAL_OFFER.lock() = Some(o);
    set(State::Available(v.clone()));
    let tag = if signed { "" } else { " (non firmato)" };
    if !crate::sysupdate::supported() {
        if announce {
            notify("Aggiornamento USB trovato", &format!("justOS {v}{tag} su {vol}: — questo computer non è partito da uno slot."));
        }
        return;
    }
    if announce {
        notify("Aggiornamento USB trovato", &format!("justOS {v}{tag} su {vol}: è pronto da installare in Info sistema."));
    }
}

/// Asks mounted USB volumes, the index (and GitHub) in this thread; `announce` shows a
/// notification for what is new.
pub fn check_now(announce: bool) -> State {
    {
        let mut s = STATE.lock();
        if s.busy() {
            return s.clone();
        }
        *s = State::Checking;
    }
    if let Some(local) = scan_all_volumes() {
        set(State::NotChecked);
        offered_local(local, announce);
        return state();
    }
    let indexed = crate::appupdate::system_offer();
    if let Ok(Some(o)) = indexed {
        set(State::NotChecked);
        offered(o, announce);
        return state();
    }
    let result = match crate::store::github_release(REPO) {
        Ok((tag, _)) if newer(&tag, crate::VERSION) => State::Released(String::from(tag.trim_start_matches(['v', 'V']))),
        Ok(_) => State::UpToDate,
        // The signed index answered and offers nothing newer: GitHub only
        // adds releases published without it, and a repo with none answers 404.
        Err(_) if indexed.is_ok() => State::UpToDate,
        Err(e) => State::Failed(indexed.err().unwrap_or(e)),
    };
    if let (true, State::Released(v)) = (announce, &result) {
        notify("Aggiornamento disponibile", &format!("È uscito justOS {v}: si installa da Info sistema."));
    }
    set(result);
    state()
}

/// [`check_now`] in a thread of its own.
pub fn check(announce: bool) {
    if state().busy() {
        return;
    }
    if crate::task::spawn("update", move || {
        check_now(announce);
    })
    .is_none()
    {
        set(State::Failed(String::from("no thread")));
    }
}

/// The index offers a newer justOS: with automatic updates it installs, else
/// it waits for the user (announced if `announce`).
pub fn offered(o: SystemOffer, announce: bool) {
    let v = o.version.clone();
    match state() {
        State::Staged(x) | State::Downloading { version: x, .. } | State::Installing { version: x, .. } if x == v => return,
        s if s.busy() && s != State::Checking => return,
        _ => {}
    }
    *LOCAL_OFFER.lock() = None;
    *OFFER.lock() = Some(o);
    set(State::Available(v.clone()));
    if !crate::sysupdate::supported() {
        if announce {
            notify("Aggiornamento disponibile", &format!("È uscito justOS {v}: questo computer non è partito da un disco con gli slot, va installato a mano."));
        }
        return;
    }
    // On trial, this system may still go back: the daily check installs it.
    if crate::appupdate::auto() && !crate::sysupdate::on_trial() {
        let _ = install();
    } else if announce {
        notify("Aggiornamento disponibile", &format!("justOS {v} è pronto da installare: trovalo in Info sistema."));
    }
}

/// Reads a local `.slot` update image with progress and verifies its SHA-256
/// (and optional `.sig` file).
fn fetch_local(o: &LocalOffer) -> Result<Vec<u8>, String> {
    if o.size < 1024 || o.size > MAX_SLOT_BYTES {
        return Err(String::from("l'immagine di aggiornamento ha una dimensione non valida"));
    }
    let path = fs::abs(&o.path).map_err(|e| format!("{}: {e}", o.path))?;
    let total = o.size as usize;
    let mut buf = vec![0u8; total];
    let mut done = 0usize;
    while done < total {
        let chunk = (total - done).min(64 * 1024);
        let n = fs::read_at(&path, done as u64, &mut buf[done..done + chunk]).map_err(|e| format!("{}: {e}", o.path))?;
        if n == 0 {
            return Err(format!("{}: file troncato", o.path));
        }
        done += n;
        set(State::Downloading { version: o.version.clone(), done: done as u64, total: o.size });
    }
    if buf.len() < 512 || Sha256::digest(&buf[512..]) != o.sha256 {
        return Err(String::from("il file di aggiornamento è danneggiato"));
    }
    if o.signed {
        let sig_str = sig_path_for(&o.path).ok_or_else(|| format!("{}.sig: mancante", o.path))?;
        let sig_path = fs::abs(&sig_str).map_err(|e| format!("{sig_str}: {e}"))?;
        let sig = fs::read_file(&sig_path).map_err(|e| format!("{sig_str}: {e}"))?;
        if !crate::appupdate::signed(&buf, &sig) {
            return Err(String::from("la firma dell'aggiornamento non corrisponde"));
        }
    }
    Ok(buf)
}

/// Downloads the new justOS (from the index, a mounted USB volume, or GitHub)
/// and writes it into the other slot (in this thread). Returns its version.
pub fn install() -> Result<String, String> {
    if let State::Released(v) = state() {
        return install_release(&v);
    }
    let net_offer = OFFER.lock().clone();
    let local_offer = if net_offer.is_none() { LOCAL_OFFER.lock().clone() } else { None };
    let (v, total) = match (&net_offer, &local_offer) {
        (Some(o), _) => (o.version.clone(), o.size()),
        (None, Some(l)) => (l.version.clone(), l.size),
        (None, None) => return Err(String::from("nessun aggiornamento di sistema")),
    };
    {
        let mut s = STATE.lock();
        if matches!(*s, State::Downloading { .. } | State::Installing { .. }) {
            return Err(String::from("sto già aggiornando"));
        }
        *s = State::Downloading { version: v.clone(), done: 0, total };
    }
    let fetched = match (net_offer, local_offer) {
        (Some(o), _) => crate::appupdate::fetch_system(&o, &mut |done, got| {
            set(State::Downloading { version: v.clone(), done, total: got.unwrap_or(o.size()) });
            true
        }),
        (None, Some(l)) => fetch_local(&l),
        (None, None) => unreachable!(),
    };
    let result = fetched.and_then(|image| {
        set(State::Installing { version: v.clone(), done: 0, total: 1 });
        crate::sysupdate::install(&image, &mut |done, total| set(State::Installing { version: v.clone(), done, total }))
    });
    ended(&v, result)
}

/// Says how installing `v` went.
fn ended(v: &str, result: Result<String, String>) -> Result<String, String> {
    match result {
        Ok(version) => {
            set(State::Staged(version.clone()));
            notify(&format!("justOS {version} è pronto"), "Parte al prossimo riavvio: riavvia quando vuoi.");
            Ok(version)
        }
        Err(e) => {
            crate::warn!("update", "justOS {v}: {e}");
            set(State::Failed(e.clone()));
            notify("Aggiornamento di sistema non riuscito", &e);
            Err(e)
        }
    }
}

/// [`install`] for a release of GitHub's.
fn install_release(v: &str) -> Result<String, String> {
    {
        let mut s = STATE.lock();
        if s.busy() {
            return Err(String::from("sto già aggiornando"));
        }
        *s = State::Downloading { version: v.into(), done: 0, total: 0 };
    }
    let result = get_release(v);
    if result.is_err() {
        if let Ok(p) = fs::abs(&format!("{ASIDE}/{v}")) {
            let _ = fs::remove_all(&p);
        }
    }
    ended(v, result)
}

fn get_release(v: &str) -> Result<String, String> {
    if !crate::sysupdate::supported() {
        return Err(String::from("questo computer non è partito da un disco con le due copie del sistema"));
    }
    // The boot loader would refuse it: a release's slot is signed with
    // another key than the one this computer knows.
    if crate::efi::secure_boot() == Some(true) {
        return Err(String::from("con l'avvio sicuro attivo questa versione si installa da una chiavetta"));
    }
    let names = [format!("justos-{v}.slot"), format!("justos-{v}-files.tar.gz")];
    let found = listed(v, &names)?;
    let total = found.iter().map(|f| f.1).sum();
    let image = get(v, &names[0], &found[0], 0, total)?;
    put_aside(v, &get(v, &names[1], &found[1], found[0].1, total)?)?;
    set(State::Installing { version: v.into(), done: 0, total: 1 });
    crate::sysupdate::install(&image, &mut |done, total| set(State::Installing { version: v.into(), done, total }))
}

/// Downloads this version's own files (apps, pictures, the store's list)
/// and leaves them ready for the next start: for a system whose slot was
/// installed by itself.
pub fn get_files() -> Result<(), String> {
    let v = crate::VERSION;
    let before = {
        let mut s = STATE.lock();
        if s.busy() {
            return Err(String::from("sto già aggiornando"));
        }
        core::mem::replace(&mut *s, State::Downloading { version: v.into(), done: 0, total: 0 })
    };
    let names = [format!("justos-{v}-files.tar.gz")];
    let result = listed(v, &names).and_then(|f| get(v, &names[0], &f[0], 0, f[0].1)).and_then(|packed| put_aside(v, &packed));
    set(before);
    result
}

/// The SHA-256 and the size of each of `names`, in release `v`'s list.
fn listed(v: &str, names: &[String]) -> Result<Vec<(String, u64)>, String> {
    let at = format!("https://github.com/{REPO}/releases/download/v{v}");
    let r = http::get(&format!("{at}/{LIST}"))?;
    if !r.ok() {
        return Err(format!("la release {v} non ha i file per aggiornare da qui"));
    }
    let list = String::from_utf8_lossy(&r.body).into_owned();
    let find = |name: &str| {
        let line = list.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).find(|l| l.len() == 3 && l[2] == name)?;
        let size = line[1].parse::<u64>().ok().filter(|s| *s <= MOST)?;
        Some((String::from(line[0]), size))
    };
    names.iter().map(|n| find(n)).collect::<Option<Vec<_>>>().ok_or_else(|| format!("la release {v} non ha i file per aggiornare da qui"))
}

/// Downloads `name` of release `v` and checks it; `before` of `total` bytes
/// are here already.
fn get(v: &str, name: &str, (sum, size): &(String, u64), before: u64, total: u64) -> Result<Vec<u8>, String> {
    let url = format!("https://github.com/{REPO}/releases/download/v{v}/{name}");
    let r = http::fetch(&http::Request::get(&url), &mut |done, _| {
        set(State::Downloading { version: v.into(), done: before + done, total });
        done <= *size
    })?;
    if !r.ok() {
        return Err(format!("{name}: il download non è riuscito ({})", r.status));
    }
    if r.body.len() as u64 != *size || justdeb::hex(&justtls::sha2::Sha256::digest(&r.body)) != *sum {
        return Err(format!("{name} non corrisponde alla somma della release"));
    }
    Ok(r.body)
}

/// Whether an update may write `name`: justOS's own files, not what the
/// owner keeps there.
fn ours(name: &str) -> bool {
    ["apps/", "store/", "system/"].iter().any(|d| name.starts_with(d)) && !name.split('/').any(|p| p.is_empty() || p == "." || p == "..")
}

/// Unpacks the files of version `v` into its folder of [`ASIDE`]; "ready"
/// comes last.
fn put_aside(v: &str, packed: &[u8]) -> Result<(), String> {
    let broken = || String::from("l'archivio dei file è danneggiato");
    let files = justzip::untar(&justzip::gunzip(packed).ok_or_else(broken)?).ok_or_else(broken)?;
    let dir = format!("{ASIDE}/{v}");
    let write = |name: &str, data: &[u8]| {
        fs::abs(&format!("{dir}/{name}")).and_then(|p| fs::write_file(&p, data)).map_err(|e| format!("non riesco a salvare {name}: {e}"))
    };
    if let Ok(p) = fs::abs(ASIDE) {
        let _ = fs::remove_all(&p);
    }
    crate::store::make_dirs(&dir);
    for f in &files {
        let name = f.name.trim_start_matches("./");
        if f.dir || f.link.is_some() || !ours(name) {
            continue;
        }
        if let Some((folder, _)) = name.rsplit_once('/') {
            crate::store::make_dirs(&format!("{dir}/files/{folder}"));
        }
        write(&format!("files/{name}"), &f.data)?;
    }
    write("ready", b"")
}

/// At start, before anything reads them: the files put aside for this
/// version go into place.
pub fn settle() {
    let Ok(all) = fs::abs(ASIDE) else { return };
    let dir = all.join(crate::VERSION);
    if !fs::exists(&dir.join("ready")) {
        return;
    }
    let mut moved = 0u32;
    let mut todo = alloc::vec![String::new()];
    while let Some(at) = todo.pop() {
        let Ok(from) = fs::abs(&format!("{ASIDE}/{}/files{at}", crate::VERSION)) else { continue };
        for (e, _) in fs::list_dir(&from).unwrap_or_default() {
            let name = format!("{at}/{}", e.name);
            if e.kind == justfs::Kind::Dir {
                todo.push(name);
                continue;
            }
            let Ok(to) = fs::abs(&format!("sys:{name}")) else { continue };
            if let Some((folder, _)) = name.rsplit_once('/') {
                crate::store::make_dirs(&format!("sys:{folder}"));
            }
            let _ = fs::remove(&to);
            match fs::rename(&from.join(&e.name), &to) {
                Ok(()) => moved += 1,
                Err(e) => crate::warn!("update", "{name}: {e}"),
            }
        }
    }
    let _ = fs::remove_all(&all);
    crate::info!("update", "{moved} files of justOS {} put in place", crate::VERSION);
}

/// [`install`] in a thread of its own (for Info sistema).
pub fn install_in_background() {
    crate::task::spawn("update-install", || {
        let _ = install();
    });
}

/// Waits (up to a minute) for the network, then checks once.
pub fn check_when_online() {
    crate::task::spawn("update-wait", || {
        for _ in 0..60 {
            if crate::net::online() {
                check(true);
                return;
            }
            crate::task::sleep_ms(1000);
        }
    });
}
