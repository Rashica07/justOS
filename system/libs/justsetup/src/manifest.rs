//! A profile's manifest: `key=value` lines, as the system's other files
//! (`sys:/system/settings`, an app's `.info`), `#` for a comment.
//!
//! ```text
//! id=student
//! name=School Kit
//! icon=graduation-cap
//! summary=Modalità Focus con timer, sessioni delle scrivanie...
//! order=1
//! feature=focus
//! store=xournalpp
//! deb=tesseract-ocr
//! ```
//!
//! `required=yes` marks the profile that is always on (Base). `feature=`
//! names what the profile turns on in the system ([`Feature`]); `store=` a
//! program of the store's catalog (by its id), `deb=` a Debian package
//! (by its name). Every key but `feature`, `store` and `deb` is given
//! once; a key not known is an error, so that a slip in a manifest shipped
//! with the system shows in the tests rather than as a profile that
//! silently installs less.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

/// Something a profile turns on in the system. The desktop asks
/// [`Features::has`] before it shows the piece.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Feature {
    /// How much each folder takes, drawn (Gestione disco, File).
    DiskUsage,
    /// Earlier versions of a file, kept by the file system, to bring back.
    FileRestore,
    /// Taking an app away with everything it brought, and saying how much
    /// room that gives back.
    CleanRemove,
    /// Focus and exam mode in the bar: notifications (JustOS Link's too)
    /// held back, a Pomodoro timer in the pill.
    Focus,
    /// A desktop kept as a session: its apps and documents, where they
    /// were, opened again in one go.
    Sessions,
    /// Drawing on a capture right after taking it.
    Annotate,
    /// The text in a capture, to copy.
    Ocr,
    /// A terminal that drops from the top of the screen with a key.
    DropTerminal,
    /// The UI inspector: a click on a piece of the interface shows its
    /// justScript source and style.
    Inspector,
    /// The Git state of a folder's files in File.
    FilesGit,
    /// SSH keys in the Settings: make, show, copy.
    SshKeys,
}

impl Feature {
    pub const ALL: [Feature; 11] = [
        Feature::DiskUsage,
        Feature::FileRestore,
        Feature::CleanRemove,
        Feature::Focus,
        Feature::Sessions,
        Feature::Annotate,
        Feature::Ocr,
        Feature::DropTerminal,
        Feature::Inspector,
        Feature::FilesGit,
        Feature::SshKeys,
    ];

    /// Its name in a manifest and in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Feature::DiskUsage => "disk-usage",
            Feature::FileRestore => "file-restore",
            Feature::CleanRemove => "clean-remove",
            Feature::Focus => "focus",
            Feature::Sessions => "sessions",
            Feature::Annotate => "annotate",
            Feature::Ocr => "ocr",
            Feature::DropTerminal => "drop-terminal",
            Feature::Inspector => "inspector",
            Feature::FilesGit => "files-git",
            Feature::SshKeys => "ssh-keys",
        }
    }

    pub fn from_key(k: &str) -> Option<Feature> {
        Feature::ALL.into_iter().find(|f| f.key() == k)
    }
}

/// A set of [`Feature`]s, one bit each.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Features(u32);

impl Features {
    pub const NONE: Features = Features(0);

    pub fn has(self, f: Feature) -> bool {
        self.0 & (1 << f as u8) != 0
    }

    pub fn add(&mut self, f: Feature) {
        self.0 |= 1 << f as u8;
    }

    pub fn union(self, o: Features) -> Features {
        Features(self.0 | o.0)
    }

    pub fn iter(self) -> impl Iterator<Item = Feature> {
        Feature::ALL.into_iter().filter(move |f| self.has(*f))
    }

    /// For the settings: the keys, with commas between them.
    pub fn to_text(self) -> String {
        let keys: Vec<&str> = self.iter().map(Feature::key).collect();
        keys.join(",")
    }

    /// Back from [`to_text`](Self::to_text); keys not known are left out
    /// (a feature of a newer system, read by an older one).
    pub fn parse(text: &str) -> Features {
        let mut f = Features::NONE;
        for k in text.split(',') {
            if let Some(x) = Feature::from_key(k.trim()) {
                f.add(x);
            }
        }
        f
    }
}

/// Something a profile installs.
#[derive(Clone, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Package {
    /// A program of the store's catalog, by its id (the store knows how:
    /// Debian's packages, a release on GitHub, an archive).
    Store(String),
    /// A Debian package, by its name, with what it needs.
    Deb(String),
}

impl Package {
    /// As in a manifest and in the queue's file: `store:<id>`, `deb:<name>`.
    pub fn to_text(&self) -> String {
        match self {
            Package::Store(id) => format!("store:{id}"),
            Package::Deb(name) => format!("deb:{name}"),
        }
    }

    pub fn parse(text: &str) -> Option<Package> {
        let (kind, name) = text.split_once(':')?;
        if !valid_name(name) {
            return None;
        }
        match kind {
            "store" => Some(Package::Store(name.to_string())),
            "deb" => Some(Package::Deb(name.to_string())),
            _ => None,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Package::Store(n) | Package::Deb(n) => n,
        }
    }
}

/// A catalog id or a Debian package name: lower-case letters, digits and
/// `+ - .`, starting with a letter or a digit (Debian's rule).
fn valid_name(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"+-.".contains(c))
}

/// A profile, as its manifest says.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Profile {
    /// Its name in the settings (`profiles=`): lower-case, no spaces.
    pub id: String,
    /// What the setup shows.
    pub name: String,
    /// A Lucide icon.
    pub icon: String,
    pub summary: String,
    /// Where it comes in the list (lowest first).
    pub order: u32,
    /// Always on: it cannot be left out (Base).
    pub required: bool,
    pub features: Features,
    pub packages: Vec<Package>,
}

/// Why a manifest could not be read: the line (from 1) and what is wrong.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Error {
    pub line: usize,
    pub what: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.what)
        } else {
            write!(f, "riga {}: {}", self.line, self.what)
        }
    }
}

fn err(line: usize, what: impl Into<String>) -> Error {
    Error { line, what: what.into() }
}

/// Reads a manifest.
pub fn parse(text: &str) -> Result<Profile, Error> {
    let mut id = None;
    let mut name = None;
    let mut icon = None;
    let mut summary = None;
    let mut order = None;
    let mut required = None;
    let mut features = Features::NONE;
    let mut packages: Vec<Package> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(err(n, "manca il segno ="));
        };
        let (k, v) = (k.trim(), v.trim());
        if v.is_empty() {
            return Err(err(n, format!("{k} senza valore")));
        }
        // A key given once: a second time is a slip.
        let once = |slot: &mut Option<String>| -> Result<(), Error> {
            if slot.is_some() {
                return Err(err(n, format!("{k} ripetuto")));
            }
            *slot = Some(v.to_string());
            Ok(())
        };
        match k {
            "id" => {
                if !v.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') {
                    return Err(err(n, "l'id va scritto in minuscolo, senza spazi"));
                }
                once(&mut id)?
            }
            "name" => once(&mut name)?,
            "icon" => once(&mut icon)?,
            "summary" => once(&mut summary)?,
            "order" => {
                if order.is_some() {
                    return Err(err(n, "order ripetuto"));
                }
                order = Some(v.parse::<u32>().map_err(|_| err(n, "order non è un numero"))?);
            }
            "required" => {
                if required.is_some() {
                    return Err(err(n, "required ripetuto"));
                }
                required = Some(match v {
                    "yes" => true,
                    "no" => false,
                    _ => return Err(err(n, "required vale yes o no")),
                });
            }
            "feature" => match Feature::from_key(v) {
                Some(f) => features.add(f),
                None => return Err(err(n, format!("funzione sconosciuta: {v}"))),
            },
            "store" | "deb" => {
                let Some(p) = Package::parse(&format!("{k}:{v}")) else {
                    return Err(err(n, format!("nome di pacchetto non valido: {v}")));
                };
                if !packages.contains(&p) {
                    packages.push(p);
                }
            }
            _ => return Err(err(n, format!("chiave sconosciuta: {k}"))),
        }
    }
    let need = |v: Option<String>, k: &str| v.ok_or_else(|| err(0, format!("manca {k}")));
    Ok(Profile {
        id: need(id, "id")?,
        name: need(name, "name")?,
        icon: need(icon, "icon")?,
        summary: need(summary, "summary")?,
        order: order.unwrap_or(u32::MAX),
        required: required.unwrap_or(false),
        features,
        packages,
    })
}

/// Reads several manifests (the files of `sys:/system/profiles`) into
/// the setup's list: in their order, each id once. A file that cannot be
/// read is reported with its name and left out; the list must still have
/// exactly one required profile, or there is none to fall back on.
pub fn load_all<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> (Vec<Profile>, Vec<(String, Error)>) {
    let mut list: Vec<Profile> = Vec::new();
    let mut bad = Vec::new();
    for (file, text) in files {
        match parse(text) {
            Ok(p) if list.iter().any(|q| q.id == p.id) => bad.push((file.to_string(), err(0, format!("id {} già usato", p.id)))),
            Ok(p) => list.push(p),
            Err(e) => bad.push((file.to_string(), e)),
        }
    }
    list.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
    if list.iter().filter(|p| p.required).count() != 1 {
        bad.push((String::new(), err(0, "serve un solo profilo con required=yes")));
    }
    (list, bad)
}
