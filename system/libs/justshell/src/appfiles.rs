//! The apps as files: the little `.applink` files File shows in the folder
//! Applicazioni, one for each app, and which files of the home are an app's
//! own (its settings, saves and caches), to go away with it.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// The end of a link's name (never shown).
pub const EXT: &str = ".applink";

/// What a link says.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Link {
    /// What the app is started with ("app:notes", "spawn:sys:/…", "run:rg").
    pub key: String,
    pub name: String,
    pub icon: String,
    /// Part of justOS: it cannot be taken away.
    pub system: bool,
    /// Moved to the bin to be uninstalled when the bin is emptied; `data`:
    /// with its own files.
    pub remove: bool,
    pub data: bool,
}

impl Link {
    pub fn parse(text: &str) -> Option<Link> {
        let mut l = Link::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k {
                "key" => l.key = v.to_string(),
                "name" => l.name = v.to_string(),
                "icon" => l.icon = v.to_string(),
                "system" => l.system = v == "yes",
                "remove" => l.remove = v == "yes",
                "data" => l.data = v == "yes",
                _ => {}
            }
        }
        (!l.key.is_empty()).then_some(l)
    }

    pub fn text(&self) -> String {
        let one = |s: &str| s.replace(['\n', '\r'], " ");
        let mut t = format!("key={}\nname={}\nicon={}\n", one(&self.key), one(&self.name), one(&self.icon));
        for (k, on) in [("system", self.system), ("remove", self.remove), ("data", self.data)] {
            if on {
                t.push_str(k);
                t.push_str("=yes\n");
            }
        }
        t
    }

    /// The link's file name.
    pub fn file(&self) -> String {
        let name: String = self.name.chars().map(|c| if matches!(c, '/' | '\\' | ':') || c.is_control() { '-' } else { c }).collect();
        let name = name.trim().trim_start_matches('.');
        format!("{}{EXT}", if name.is_empty() { "App" } else { name })
    }
}

/// A link's name without its ending; None for any other file.
pub fn shown(file: &str) -> Option<&str> {
    file.strip_suffix(EXT).filter(|s| !s.is_empty())
}

/// Folders of the home where programs keep a folder or a file each, named
/// after themselves ("" is the home: there the name starts with a dot).
pub const PLACES: [&str; 5] = ["", ".config", ".cache", ".local/share", ".local/state"];

/// Names many programs share, or that are the system's: no app's own.
const SHARED: [&str; 40] = [
    "apps", "app", "applications", "autostart", "bin", "cache", "config", "data", "dbus-1", "dconf", "desktop-directories", "doc", "etc", "fontconfig",
    "fonts", "games", "glib-2.0", "gnupg", "gtk-2.0", "gtk-3.0", "gtk-4.0", "gvfs", "home", "icons", "lib", "local", "mesa_shader_cache", "mime", "pki",
    "profile", "pulse", "recently-used.xbel", "share", "ssh", "state", "store", "system", "themes", "trash", "wine",
];

/// Folders not named after their program: the program, the place (in
/// [`PLACES`]) and the name.
const ELSEWHERE: [(&str, &str, &str); 11] = [
    ("firefox", "", ".mozilla"),
    ("firefox", ".cache", "mozilla"),
    ("telegram-desktop", ".local/share", "TelegramDesktop"),
    ("audacity", "", ".audacity-data"),
    ("google-chrome-stable", ".config", "google-chrome"),
    ("google-chrome-stable", ".cache", "google-chrome"),
    ("code", ".config", "Code"),
    ("code", "", ".vscode"),
    ("steam", ".local/share", "Steam"),
    ("minetest", "", ".minetest"),
    ("transmission-gtk", ".config", "transmission"),
];

/// The names an app's files may have, from what it is called (its command,
/// its package, its `.desktop` file): in lower case, once each, without
/// those too short or shared to tell.
pub fn names(of: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for n in of {
        let n = n.trim().to_lowercase();
        let n = n.strip_suffix(".desktop").unwrap_or(&n);
        for n in [n, n.strip_suffix("-esr").unwrap_or(n)] {
            let odd = n.starts_with('.') || n.contains(['/', '\\', ':', ' ']);
            if n.chars().count() >= 3 && !odd && !SHARED.contains(&n) && !v.iter().any(|x| x == n) {
                v.push(n.to_string());
            }
        }
    }
    v
}

/// Is `entry`, found in `place` (one of [`PLACES`]), the own file of the app
/// called `names` ([`names`])? Only a whole name counts, or the end of one
/// such as "org.inkscape.Inkscape": a doubt leaves the file where it is.
pub fn own(names: &[String], place: &str, entry: &str) -> bool {
    if ELSEWHERE.iter().any(|(app, p, e)| *p == place && *e == entry && names.iter().any(|n| n == app)) {
        return true;
    }
    let low = entry.to_lowercase();
    let low = if place.is_empty() {
        match low.strip_prefix('.') {
            Some(l) => l,
            None => return false,
        }
    } else {
        low.as_str()
    };
    if SHARED.contains(&low) {
        return false;
    }
    let base = ["rc", ".conf", ".ini"].iter().find_map(|e| low.strip_suffix(e)).unwrap_or(low);
    let last = if low.matches('.').count() >= 2 { low.rsplit('.').next().unwrap_or(low) } else { low };
    names.iter().any(|n| n == low || n == last || n == base)
}

/// The command that uninstalls the Windows program called `name`, from the
/// text of one of Wine's registry files (`system.reg`, `user.reg`).
pub fn windows_uninstaller(reg: &str, name: &str) -> Option<String> {
    let want = name.trim().to_lowercase();
    if want.is_empty() {
        return None;
    }
    let value = |line: &str, k: &str| -> Option<String> {
        let v = line.strip_prefix('"')?.strip_prefix(k)?.strip_prefix("\"=")?;
        let v = v.strip_prefix("str(2):").unwrap_or(v).strip_prefix('"')?.strip_suffix('"')?;
        let mut out = String::new();
        let mut chars = v.chars();
        while let Some(c) = chars.next() {
            out.push(if c == '\\' { chars.next()? } else { c });
        }
        Some(out)
    };
    // The best so far: how well its name matches, and its command.
    let mut best: Option<(u8, String)> = None;
    let (mut inside, mut shown, mut command) = (false, None::<String>, None::<String>);
    for line in reg.lines().chain(core::iter::once("[")) {
        if line.starts_with('[') {
            if let (Some(s), Some(c)) = (shown.take(), command.take()) {
                let s = s.to_lowercase();
                let fit = if s == want {
                    2
                } else if s.strip_prefix(want.as_str()).is_some_and(|r| r.starts_with([' ', '-', '('])) {
                    1
                } else {
                    0
                };
                if fit > best.as_ref().map_or(0, |b| b.0) {
                    best = Some((fit, c));
                }
            }
            inside = line.to_ascii_lowercase().contains("\\\\currentversion\\\\uninstall\\\\");
            shown = None;
            command = None;
        } else if inside {
            if let Some(v) = value(line, "DisplayName") {
                shown = Some(v);
            } else if let Some(v) = value(line, "UninstallString") {
                command = Some(v);
            }
        }
    }
    // An .msi package's: "MsiExec.exe /I{…}" opens its changes, /X takes it away.
    best.map(|(_, c)| if c.to_ascii_lowercase().starts_with("msiexec") { c.replace("/I{", "/X{") } else { c })
}

/// The program a Windows shortcut (`.lnk`) leads to ("C:\…"), when the
/// shortcut says it as a path.
pub fn shortcut_target(lnk: &[u8]) -> Option<String> {
    let u32_at = |at: usize| lnk.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if u32_at(0)? != 0x4C {
        return None;
    }
    let flags = u32_at(20)?;
    let mut at = 0x4C;
    if flags & 1 != 0 {
        at += 2 + u16::from_le_bytes([*lnk.get(at)?, *lnk.get(at + 1)?]) as usize;
    }
    // LinkInfo, with a path on a local volume in it.
    if flags & 2 == 0 || u32_at(at + 8)? & 1 == 0 {
        return None;
    }
    let from = at.checked_add(u32_at(at + 16)?)?;
    let s = lnk.get(from..)?;
    let s = &s[..s.iter().position(|&b| b == 0)?];
    core::str::from_utf8(s).ok().filter(|s| s.as_bytes().get(1) == Some(&b':')).map(String::from)
}

/// The folder of its own that a Windows program lives in, from the path of
/// its file: the one it is in, when that is under Program Files or the
/// user's `AppData\Local\Programs` (never those folders themselves).
pub fn windows_folder(target: &str) -> Option<String> {
    let (dir, _) = target.rsplit_once('\\')?;
    let low = dir.to_ascii_lowercase();
    if low.split('\\').any(|c| c == "..") {
        return None;
    }
    let rest = ["c:\\program files\\", "c:\\program files (x86)\\"]
        .iter()
        .find_map(|p| low.strip_prefix(p))
        .or_else(|| low.strip_prefix("c:\\users\\").and_then(|r| r.split_once("\\appdata\\local\\programs\\")).map(|(_, r)| r))?;
    let first = rest.split('\\').next().unwrap_or("");
    // Not a folder many programs share.
    (!first.is_empty() && !["common files", "internet explorer", "windows media player", "windows nt"].contains(&first)).then(|| dir.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_reads_back() {
        let l = Link { key: "spawn:sys:/usr/bin/gimp".into(), name: "GIMP".into(), icon: "@sys:/a=b.png".into(), system: false, remove: true, data: true };
        assert_eq!(Link::parse(&l.text()), Some(l.clone()));
        assert_eq!(l.file(), "GIMP.applink");
        assert_eq!(shown("GIMP.applink"), Some("GIMP"));
        assert_eq!(shown("GIMP.app"), None);
        assert_eq!(Link { name: "../a/b".into(), ..l }.file(), "-a-b.applink");
        assert!(Link::parse("name=x\n").is_none());
    }

    #[test]
    fn only_the_apps_own_files() {
        let n = names(&["firefox-esr", "firefox-esr.desktop"]);
        assert_eq!(n, ["firefox-esr", "firefox"]);
        assert!(own(&n, "", ".mozilla"));
        assert!(own(&n, ".cache", "mozilla"));
        assert!(!own(&n, "", "mozilla"));
        assert!(!own(&n, "", "firefox"));
        let n = names(&["gimp", "GIMP"]);
        assert_eq!(n, ["gimp"]);
        assert!(own(&n, ".config", "GIMP"));
        assert!(own(&n, "", ".gimp"));
        assert!(!own(&n, ".config", "gimp-plugins"));
        assert!(!own(&n, "", "Gimp"));
        let n = names(&["inkscape"]);
        assert!(own(&n, ".local/share", "org.inkscape.Inkscape"));
        assert!(own(&names(&["vlc"]), ".config", "vlcrc"));
    }

    #[test]
    fn what_is_shared_stays() {
        assert!(names(&["wine", "fonts", "a", "", "../x", "Trash", "rc"]).is_empty());
        let n = names(&["store", "kate"]);
        for e in ["store", "fonts", "gtk-3.0"] {
            assert!(!own(&n, ".cache", e));
        }
        assert!(!own(&n, "", "."));
        assert!(!own(&[], ".config", "kate"));
    }

    const REG: &str = r#"[Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Foo_is1] 1700000000
"DisplayName"="Foo version 1.2"
"UninstallString"="\"C:\\Program Files\\Foo\\unins000.exe\""

[Software\\Wow6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{A-B}] 1
"DisplayName"="Bar"
"UninstallString"=str(2):"MsiExec.exe /I{A-B}"

[Software\\Other]
"DisplayName"="Baz"
"UninstallString"="x""#;

    #[test]
    fn windows_uninstallers() {
        assert_eq!(windows_uninstaller(REG, "Foo").as_deref(), Some("\"C:\\Program Files\\Foo\\unins000.exe\""));
        assert_eq!(windows_uninstaller(REG, "bar").as_deref(), Some("MsiExec.exe /X{A-B}"));
        assert_eq!(windows_uninstaller(REG, "Baz"), None);
        assert_eq!(windows_uninstaller(REG, "Fo"), None);
        assert_eq!(windows_uninstaller(REG, ""), None);
    }

    #[test]
    fn shortcuts() {
        let path = b"C:\\Program Files\\Foo\\foo.exe\0";
        let mut l = alloc::vec![0u8; 0x4C];
        l[0] = 0x4C;
        l[20] = 3;
        l.extend([4, 0, 1, 2, 3, 4]);
        l.extend((28 + path.len() as u32).to_le_bytes());
        for v in [28u32, 1, 28, 28, 0, 0] {
            l.extend(v.to_le_bytes());
        }
        l.extend(path);
        assert_eq!(shortcut_target(&l).as_deref(), Some("C:\\Program Files\\Foo\\foo.exe"));
        for n in 0..l.len() {
            let _ = shortcut_target(&l[..n]);
        }
        assert_eq!(windows_folder("C:\\Program Files\\Foo\\foo.exe").as_deref(), Some("C:\\Program Files\\Foo"));
        assert_eq!(windows_folder("C:\\Program Files\\foo.exe"), None);
        assert_eq!(windows_folder("C:\\windows\\notepad.exe"), None);
        assert_eq!(windows_folder("C:\\Program Files\\Common Files\\x\\a.exe"), None);
        assert_eq!(windows_folder("C:\\Program Files\\Foo\\..\\a.exe"), None);
        assert_eq!(windows_folder("C:\\users\\me\\AppData\\Local\\Programs\\Foo\\a.exe").as_deref(), Some("C:\\users\\me\\AppData\\Local\\Programs\\Foo"));
    }
}
