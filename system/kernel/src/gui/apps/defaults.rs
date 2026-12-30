//! Which app opens which kind of file: Windows's "Apri con" (a file opened
//! once with another app) and "App predefinite" (the app chosen for a
//! kind, from the Impostazioni). Only the kinds with a real choice are
//! here: pictures (Anteprima or Paint) and web pages (Point, Firefox when
//! the system has it, or the text editor).

use alloc::string::String;
use alloc::vec::Vec;

/// A kind of file with a choice: its key in the settings, its name, its
/// extensions and the apps that open it (the first is justOS's own
/// choice; "point" and "firefox" stand for programs, not built-in apps).
pub struct Kind {
    pub key: &'static str,
    pub name: &'static str,
    pub exts: &'static [&'static str],
    pub apps: &'static [(&'static str, &'static str)],
}

pub const KINDS: [Kind; 2] = [
    Kind {
        key: "images",
        name: "Immagini",
        exts: &["png", "jpg", "jpeg", "gif", "qoi"],
        apps: &[("viewer", "Anteprima"), ("paint", "Paint")],
    },
    Kind { key: "web", name: "Pagine web", exts: &["html", "htm", "xhtml"], apps: &[("point", "Point"), ("firefox", "Firefox"), ("textedit", "Editor di testo")] },
];

fn ext(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// The kind of `path`, if it has a choice.
pub fn kind_of(path: &str) -> Option<&'static Kind> {
    let e = ext(path);
    KINDS.iter().find(|k| k.exts.contains(&e.as_str()))
}

/// The app chosen for `kind`: one of its own, or the first.
pub fn chosen(kind: &Kind) -> &'static str {
    let s = super::super::settings::get();
    let want = s.open_with.iter().find(|(k, _)| k == kind.key).map(|(_, v)| v.as_str());
    kind.apps.iter().find(|(id, _)| Some(*id) == want).map_or(kind.apps[0].0, |(id, _)| id)
}

/// Chooses `app` for `kind` (justOS's own choice is not written down).
pub fn choose(kind: &Kind, app: &str) {
    super::super::settings::update(|s| {
        s.open_with.retain(|(k, _)| k != kind.key);
        if app != kind.apps[0].0 {
            s.open_with.push((String::from(kind.key), String::from(app)));
        }
    });
}

/// The built-in app chosen for the file at `path`, when it is not
/// justOS's own choice (that one [`super::for_file`] knows already).
pub fn other_app(path: &str) -> Option<&'static str> {
    let k = kind_of(path)?;
    let id = chosen(k);
    (id != k.apps[0].0).then_some(id)
}

/// "Apri con …" for a file: the built-in apps that can open it, other
/// than the one that opens it now, with the menu's words.
pub fn open_with(path: &str) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    let now = kind_of(path).map(chosen);
    if let Some(k) = kind_of(path) {
        for (id, _) in k.apps {
            if Some(*id) != now && !matches!(*id, "firefox" | "point") {
                out.push((*id, label(id)));
            }
        }
    }
    // Any file can be read as text, as Windows's Blocco note.
    if now != Some("textedit") && !matches!(ext(path).as_str(), "txt" | "md") {
        out.push(("textedit", label("textedit")));
    }
    out
}

/// The menu's words for an app.
fn label(id: &str) -> &'static str {
    match id {
        "viewer" => "Apri con Anteprima",
        "paint" => "Apri con Paint",
        _ => "Apri con Editor di testo",
    }
}
