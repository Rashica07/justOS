//! The Negozio's catalogue: every program with a window in Debian's archive,
//! as Debian's own AppStream service describes them (name, description,
//! maker, icon, pictures), some two thousand. What is shown comes from
//! there, over HTTPS; installing one is `deb get`, which takes the package
//! from the signed archive, so nothing said here decides what runs.
//!
//! Kept on disk: the list, in the system's language (again every
//! [`FRESH`]), and the icons already seen. None ships with justOS.

use crate::fs;
use crate::net::http;
use crate::store::{self, CatalogApp, Platform};
use crate::sync::IrqLock;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use justdeb::appstream;

const DATA: &str = "https://appstream.debian.org/data/trixie/main";
const DIR: &str = "sys:/var/cache/justos-store";
const ICONS: &str = "sys:/var/cache/justos-store/icons";
/// How long a list is good for.
const FRESH: u64 = 3 * 24 * 3600;
/// The first line of the list: its format, when it came, its language.
const MAGIC: &str = "justos-appstream 1";

static APPS: IrqLock<Option<(String, Arc<Vec<CatalogApp>>)>> = IrqLock::new(None);

fn list_file() -> String {
    format!("{DIR}/programs")
}

/// The list on disk: when it came, its language, its text.
fn saved() -> Option<(u64, String, String)> {
    let b = fs::read_file(&fs::abs(&list_file()).ok()?).ok()?;
    let text = String::from_utf8(b).ok()?;
    let (head, body) = text.split_once('\n')?;
    let (when, lang) = head.strip_prefix(MAGIC)?.trim().split_once(' ')?;
    Some((when.parse().ok()?, String::from(lang), String::from(body)))
}

/// The archive's programs, as last fetched.
pub fn apps() -> Arc<Vec<CatalogApp>> {
    if let Some((_, a)) = APPS.lock().as_ref() {
        return a.clone();
    }
    let Some((_, lang, text)) = saved() else { return Arc::default() };
    let a = Arc::new(entries(&text));
    *APPS.lock() = Some((lang, a.clone()));
    a
}

/// Frees the list: it is on disk for the next time.
pub fn forget() {
    *APPS.lock() = None;
}

/// Fetches the list again when it is old or in another language.
pub fn refresh() -> Result<(), String> {
    let lang = justlang::current().code();
    let now = crate::time::unix_now();
    if saved().is_some_and(|(when, l, _)| l == lang && now >= when && now - when < FRESH) {
        return Ok(());
    }
    let get = |name: &str| -> Result<Vec<u8>, String> {
        let r = http::get(&format!("{DATA}/{name}"))?;
        if r.ok() {
            Ok(r.body)
        } else {
            Err(format!("il catalogo non è disponibile ({})", r.status))
        }
    };
    let broken = || String::from("il catalogo è danneggiato");
    let folders = get("CID-Index-amd64.json.gz").ok().and_then(|b| justzip::gunzip(&b)).and_then(|b| justjson::parse_bytes(&b)).unwrap_or(justjson::Value::Null);
    let yaml = justzip::unxz(&get("Components-amd64.yml.xz")?).ok_or_else(broken)?;
    let yaml = String::from_utf8(yaml).map_err(|_| broken())?;
    let text = appstream::compact(&yaml, lang, &|id| folders.get(id).as_str().map(String::from));
    drop(yaml);
    let list = Arc::new(entries(&text));
    if list.is_empty() {
        return Err(broken());
    }
    store::make_dirs(DIR);
    if let Ok(p) = fs::abs(&list_file()) {
        let _ = fs::write_file(&p, format!("{MAGIC} {now} {lang}\n{text}").as_bytes());
    }
    crate::println!("store: {} programs in Debian's catalogue", list.len());
    *APPS.lock() = Some((String::from(lang), list));
    Ok(())
}

/// The store's category for freedesktop.org's.
fn category(c: &str) -> &'static str {
    let has = |names: &[&str]| c.split(' ').any(|c| names.contains(&c));
    if has(&["Game"]) {
        "Giochi"
    } else if has(&["Development"]) {
        "Sviluppatori"
    } else if has(&["Office"]) {
        "Ufficio"
    } else if has(&["Education", "Science"]) {
        "Istruzione"
    } else if has(&["Graphics"]) {
        "Creatività"
    } else if has(&["AudioVideo", "Audio", "Video"]) {
        "Multimedia"
    } else if has(&["Network"]) {
        "Internet"
    } else {
        "Strumenti"
    }
}

fn entries(text: &str) -> Vec<CatalogApp> {
    let mut v: Vec<CatalogApp> = appstream::read(text)
        .into_iter()
        // The panels of other desktops' settings.
        .filter(|a| !a.categories.split(' ').any(|c| matches!(c, "Settings" | "Screensaver")))
        .map(|a| CatalogApp {
            id: a.desktop.trim_end_matches(".desktop").replace(['/', ':', ' '], "-"),
            color: store::color_for(&a.name),
            name: a.name,
            category: category(&a.categories).to_string(),
            platform: Platform::Linux,
            developer: a.developer,
            about: a.summary,
            details: a.description,
            license: a.license,
            tags: a.keywords.split(',').filter(|k| !k.is_empty()).map(String::from).collect(),
            command: a.package.clone(),
            deb: a.package,
            desktop: a.desktop,
            icon: a.icon,
            screenshots: a.screenshots.split_whitespace().map(String::from).collect(),
            ..Default::default()
        })
        .collect();
    // Those with an icon first.
    v.sort_by_cached_key(|a| (a.icon.is_empty(), a.name.to_lowercase()));
    v
}

/// The store's own choice first, each told as Debian tells it, then the
/// rest of the archive.
pub fn with_archive(mut chosen: Vec<CatalogApp>) -> Vec<CatalogApp> {
    let all = apps();
    let mut taken: Vec<&str> = Vec::new();
    for c in &mut chosen {
        let same = |a: &&CatalogApp| {
            if c.tarball.is_empty() {
                !c.deb.is_empty() && a.desktop == c.desktop
            } else {
                a.deb == c.id
            }
        };
        let Some(a) = all.iter().find(same) else { continue };
        taken.push(&a.id);
        c.icon = a.icon.clone();
        c.screenshots = a.screenshots.clone();
        c.about = a.about.clone();
        for (to, from) in [(&mut c.details, &a.details), (&mut c.developer, &a.developer), (&mut c.license, &a.license)] {
            if !from.is_empty() {
                *to = from.clone();
            }
        }
    }
    let rest: Vec<CatalogApp> = all.iter().filter(|a| !taken.contains(&a.id.as_str()) && !chosen.iter().any(|c| c.id == a.id)).cloned().collect();
    chosen.extend(rest);
    chosen
}

// ----------------------------------------------------------------------------
// Icons

/// An icon that is on its way, on disk, or not to be had (until the next
/// start).
#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Coming,
    Here,
    Failed,
}

struct Icons {
    known: BTreeMap<String, Icon>,
    /// (program, address): the last asked for is what is on the screen.
    wanted: Vec<(String, String)>,
    workers: usize,
}

static STATE: IrqLock<Icons> = IrqLock::new(Icons { known: BTreeMap::new(), wanted: Vec::new(), workers: 0 });
/// How many icons are fetched at once.
const WORKERS: usize = 3;

fn icon_file(id: &str) -> String {
    format!("{ICONS}/{id}.png")
}

/// The fetched icon of the program `id`, if it was ever fetched.
pub fn icon_here(id: &str) -> Option<String> {
    let file = icon_file(id);
    fs::abs(&file).is_ok_and(|p| fs::exists(&p)).then(|| format!("@{file}"))
}

/// The icon of the program `id`, fetched from `url` the first time it is
/// asked for.
pub fn icon(id: &str, url: &str) -> Option<String> {
    if let Some(s) = STATE.lock().known.get(id) {
        return (*s == Icon::Here).then(|| format!("@{}", icon_file(id)));
    }
    if let Some(i) = icon_here(id) {
        STATE.lock().known.insert(String::from(id), Icon::Here);
        return Some(i);
    }
    let start = {
        let mut s = STATE.lock();
        s.known.insert(String::from(id), Icon::Coming);
        s.wanted.push((String::from(id), String::from(url)));
        let start = s.workers < WORKERS;
        s.workers += start as usize;
        start
    };
    if start && crate::task::spawn("store-icons", fetch_icons).is_none() {
        STATE.lock().workers -= 1;
    }
    None
}

fn fetch_icons() {
    store::make_dirs(ICONS);
    loop {
        let (id, url) = {
            let mut s = STATE.lock();
            let Some(next) = s.wanted.pop() else {
                s.workers -= 1;
                return;
            };
            next
        };
        let got = if save_icon(&id, &url) { Icon::Here } else { Icon::Failed };
        STATE.lock().known.insert(id, got);
    }
}

/// The bytes of a picture of the catalogue, or of any other.
///
/// Debian writes the newer ones in JPEG XL, which justOS does not read; the
/// release's own folder still has them as PNG, in a directory with another
/// checksum for a name: the one its listing gives.
pub fn picture(url: &str) -> Option<Vec<u8>> {
    let get = |url: &str| http::get(url).ok().filter(|r| r.ok()).map(|r| r.body);
    let Some(name) = url.strip_suffix(".jxl") else { return get(url) };
    let (folder, rest) = name.split_once("/media/").and_then(|(_, path)| {
        let sum = path.split('/').find(|p| is_sum(p))?;
        let at = name.find(sum)?;
        Some((&name[..at], &name[at + sum.len()..]))
    })?;
    let listing = get(folder)?;
    let listing = String::from_utf8_lossy(&listing);
    let sum = listing.split("href=\"").skip(1).filter_map(|l| l.split('/').next()).find(|p| is_sum(p))?;
    get(&format!("{folder}{sum}{rest}.png"))
}

/// Whether a folder is named by a checksum.
fn is_sum(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Fetches an icon to its file. It gets its name once it is all there.
fn save_icon(id: &str, url: &str) -> bool {
    let Some(b) = picture(url) else { return false };
    if justimage::decode(&b).is_none() {
        return false;
    }
    let file = icon_file(id);
    let (Ok(part), Ok(whole)) = (fs::abs(&format!("{file}.part")), fs::abs(&file)) else { return false };
    fs::write_file(&part, &b).is_ok() && fs::rename(&part, &whole).is_ok()
}

/// The bytes of a program's icon, now: for one being installed.
pub fn icon_bytes(id: &str, url: &str) -> Option<Vec<u8>> {
    if icon_here(id).is_none() {
        store::make_dirs(ICONS);
        if url.is_empty() || !save_icon(id, url) {
            return None;
        }
    }
    fs::read_file(&fs::abs(&icon_file(id)).ok()?).ok()
}

/// Whether an icon is still on its way.
pub fn icons_loading() -> bool {
    STATE.lock().workers > 0
}
