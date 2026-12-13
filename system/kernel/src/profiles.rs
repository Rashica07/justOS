//! The profiles chosen in the setup (Base, School Kit, JustOS Dev
//! Kit): their manifests on disk and the installation of their programs in
//! the background.
//!
//! What to install and in which order is `justsetup`'s (tested on the
//! host); here are only the disk, the store and the task that works the
//! queue. The queue is kept in `sys:/system/setup-queue` after every
//! program, so that a computer turned off halfway goes on at the next
//! start. Each program is a job of the store: the dynamic bar shows it as
//! any download from the Negozio, named "Profili · … (i di n)".

use crate::fs;
use crate::net;
use crate::store;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use justsetup::manifest::{self, Package, Profile};
use justsetup::plan::{self, Progress, Queue};

const DIR: &str = "sys:/system/profiles";
const QUEUE: &str = "sys:/system/setup-queue";

/// The queue's task is running.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// The profiles on disk, in their order; the manifests that are wrong are
/// left out (and said in the log).
pub fn load() -> Vec<Profile> {
    let Ok(dir) = fs::abs(DIR) else { return Vec::new() };
    let mut files: Vec<(String, String)> = Vec::new();
    for (e, _) in fs::list_dir(&dir).unwrap_or_default() {
        if !e.name.ends_with(".profile") {
            continue;
        }
        if let Ok(bytes) = fs::read_file(&dir.join(&e.name)) {
            files.push((e.name.clone(), String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    let (profiles, errors) = manifest::load_all(files.iter().map(|(n, t)| (n.as_str(), t.as_str())));
    for (file, e) in errors {
        crate::warn!("profiles", "{file}: {e}");
    }
    profiles
}

/// Whether `p` is on the computer already.
pub fn installed(p: &Package) -> bool {
    match p {
        Package::Store(id) => store::installed(id).is_some(),
        Package::Deb(name) => store::deb_installed(name),
    }
}

fn read_queue() -> Option<Queue> {
    let bytes = fs::abs(QUEUE).and_then(|p| fs::read_file(&p)).ok()?;
    Some(Queue::parse(&String::from_utf8_lossy(&bytes)))
}

fn save_queue(q: &Queue) {
    if let Ok(p) = fs::abs(QUEUE) {
        if let Err(e) = fs::write_file(&p, q.to_text().as_bytes()) {
            crate::warn!("profiles", "cannot save the queue: {e}");
        }
    }
}

/// How the installation of the profiles is going, if there is one.
pub fn progress() -> Option<Progress> {
    read_queue().filter(|q| !q.is_empty()).map(|q| q.progress())
}

/// The setup is over: the programs of `chosen` that are not there yet go
/// into the queue (after any left from before) and the queue starts.
pub fn install(profiles: &[Profile], chosen: &[String]) {
    let todo = plan::plan(profiles, chosen, installed);
    let mut q = read_queue().unwrap_or_else(|| Queue::new(Vec::new()));
    q.extend(todo);
    save_queue(&q);
    resume();
}

/// Chooses one more profile after the setup (the shell's `profiles add`,
/// the Settings): kept with the settings, its programs queued. How many
/// programs it adds.
pub fn add(id: &str) -> Result<usize, String> {
    let profiles = load();
    if !profiles.iter().any(|p| p.id == id) {
        return Err(format!("non c'è un profilo «{id}»"));
    }
    let mut chosen = crate::gui::settings::get().profiles;
    if !chosen.iter().any(|c| c == id) {
        chosen.push(String::from(id));
    }
    let ids: Vec<&str> = chosen.iter().map(String::as_str).collect();
    let chosen = plan::chosen(&profiles, &ids);
    let features = plan::features(&profiles, &chosen).to_text();
    let before = read_queue().map_or(0, |q| q.entries().len());
    let kept = chosen.clone();
    crate::gui::settings::update(|s| {
        s.profiles = kept;
        s.features = features;
    });
    install(&profiles, &chosen);
    Ok(read_queue().map_or(0, |q| q.entries().len()) - before)
}

/// The programs given up on, with why.
pub fn failures() -> Vec<(Package, String)> {
    read_queue().map(|q| q.failures()).unwrap_or_default()
}

/// Starts the queue's task if something is left to do (at every start).
pub fn resume() {
    let Some(q) = read_queue() else { return };
    if q.progress().over() || RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    if crate::task::spawn("profiles", work).is_none() {
        RUNNING.store(false, Ordering::Release);
    }
}

/// Tries a failed program again (from the Impostazioni).
pub fn retry_failed() {
    let Some(mut q) = read_queue() else { return };
    for (p, _) in q.failures() {
        q.retry(&p);
    }
    save_queue(&q);
    resume();
}

/// The queue's task: one program at a time, waiting for the network when
/// there is none; a program that fails is tried again later, up to
/// `plan::MAX_TRIES` times.
fn work() {
    loop {
        let Some(mut q) = read_queue() else { break };
        if !net::online() {
            crate::task::sleep_ms(5_000);
            continue;
        }
        let Some(p) = q.take_next() else { break };
        // Kept as running: a start in between finds it waiting again.
        save_queue(&q);
        let pr = q.progress();
        let label = format!("Profili · {} ({} di {})", display_name(&p), pr.done + pr.failed + 1, pr.total);
        let r = if installed(&p) {
            Ok(())
        } else {
            match &p {
                Package::Store(id) => match store::catalog().into_iter().find(|a| a.id == *id) {
                    Some(app) => store::install_queued(&app, label),
                    None => Err(format!("«{id}» non è nel catalogo del Negozio")),
                },
                Package::Deb(name) => store::install_deb_queued(name, label),
            }
        };
        if let Err(e) = &r {
            crate::warn!("profiles", "{}: {e}", p.to_text());
            // A pause before the next try, for a network that comes and goes.
            crate::task::sleep_ms(2_000);
        }
        q.finish(&p, r);
        save_queue(&q);
    }
    RUNNING.store(false, Ordering::Release);
}

/// The name the bar shows: the catalog's, or the package's.
fn display_name(p: &Package) -> String {
    match p {
        Package::Store(id) => store::catalog().into_iter().find(|a| a.id == *id).map(|a| a.name).unwrap_or_else(|| id.clone()),
        Package::Deb(name) => name.clone(),
    }
}
