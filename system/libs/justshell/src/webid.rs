//! What websites take this computer for: the system the browsers name in
//! their requests, chosen in Impostazioni › App predefinite.

use alloc::format;
use alloc::string::String;

/// The choices, in the order the settings show them. Windows is the first
/// one's: download pages then offer programs that Wine may run.
pub const NAMES: [(&str, &str); 4] = [("windows", "Windows"), ("mac", "Mac"), ("linux", "Linux"), ("android", "Android")];

/// The search engines: key, name and address, up to the words.
pub const SEARCH: [(&str, &str, &str); 5] = [
    ("duckduckgo", "DuckDuckGo", "https://html.duckduckgo.com/html/?q="),
    ("google", "Google", "https://www.google.com/search?q="),
    ("bing", "Bing", "https://www.bing.com/search?q="),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?q="),
    ("brave", "Brave", "https://search.brave.com/search?q="),
];

/// Where the settings leave the key of the one chosen, for Point to read.
pub const SEARCH_FILE: &str = "sys:/system/gui/search";

/// Where a key is in [`SEARCH`] (an unknown one: the first).
pub fn engine(key: &str) -> usize {
    SEARCH.iter().position(|s| s.0 == key.trim()).unwrap_or(0)
}

/// Where a name is in [`NAMES`] (an unknown one: Windows).
pub fn index(key: &str) -> usize {
    NAMES.iter().position(|(k, _)| *k == key).unwrap_or(0)
}

/// The system between the parentheses, as Chromium writes it.
fn system(key: &str) -> &'static str {
    ["Windows NT 10.0; Win64; x64", "Macintosh; Intel Mac OS X 10_15_7", "X11; Linux x86_64", "Linux; Android 10; K"][index(key)]
}

/// Point's `User-Agent`: the system chosen, the names of the browsers it works
/// like, as every browser after the first lists them (without them Google and
/// many others send a page for very old ones), and its own.
pub fn point(key: &str) -> String {
    let mobile = if key == "android" { "Mobile " } else { "" };
    format!("Mozilla/5.0 ({}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 {mobile}Safari/537.36 Point/0.4", system(key))
}

/// The preferences this module writes for Firefox.
const PREFS: [&str; 4] =
    ["general.useragent.override", "general.platform.override", "general.oscpu.override", "general.appversion.override"];

/// Firefox's preferences file `old` with the system chosen in it; `version`
/// is Firefox's own ("153"), which sites check.
pub fn firefox(old: &str, key: &str, version: &str) -> String {
    let v = format!("rv:{version}.0) Gecko/20100101 Firefox/{version}.0");
    let (agent, platform, os, app) = match index(key) {
        1 => (format!("Macintosh; Intel Mac OS X 10.15; {v}"), "MacIntel", "Intel Mac OS X 10.15", "Macintosh"),
        2 => (format!("X11; Linux x86_64; {v}"), "Linux x86_64", "Linux x86_64", "X11"),
        3 => (
            format!("Android 14; Mobile; rv:{version}.0) Gecko/{version}.0 Firefox/{version}.0"),
            "Linux aarch64",
            "Linux aarch64",
            "Android 14",
        ),
        _ => (format!("Windows NT 10.0; Win64; x64; {v}"), "Win32", "Windows NT 10.0; Win64; x64", "Windows"),
    };
    let ours = |l: &str| PREFS.iter().any(|p| l.trim_start().starts_with(&format!("pref(\"{p}\"")));
    let mut out = String::new();
    for l in old.lines().filter(|l| !ours(l)) {
        out.push_str(l);
        out.push('\n');
    }
    let values = [format!("Mozilla/5.0 ({agent}"), String::from(platform), String::from(os), format!("5.0 ({app})")];
    for (p, v) in PREFS.iter().zip(values) {
        out.push_str(&format!("pref(\"{p}\", \"{v}\");\n"));
    }
    out
}

/// The major version in Firefox's `application.ini` ("Version=153.9.0").
pub fn firefox_version(ini: &str) -> Option<&str> {
    let v = ini.lines().find_map(|l| l.strip_prefix("Version="))?.split('.').next()?;
    (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())).then_some(v)
}

/// The file Debian's `/usr/bin/chromium` reads before it starts Chromium
/// (`/etc/chromium.d`): one argument more, with the version dpkg knows.
pub fn chromium(key: &str) -> String {
    let mobile = if key == "android" { "Mobile " } else { "" };
    format!(
        "# justOS: what websites take this computer for (Impostazioni).\n\
         v=$(sed -n '/^Package: chromium$/,/^$/s/^Version: \\([0-9]*\\).*/\\1/p' /var/lib/dpkg/status)\n\
         [ -z \"$v\" ] || set -- \"--user-agent=Mozilla/5.0 ({}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/$v.0.0.0 {mobile}Safari/537.36\" \"$@\"\n",
        system(key)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firefox_file() {
        let old = "// a\npref(\"general.useragent.override\", \"x\");\npref(\"browser.download.folderList\", 2);\n";
        let win = firefox(old, "windows", "153");
        assert!(win.starts_with("// a\npref(\"browser.download.folderList\", 2);\n"));
        assert!(win.contains("\"Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:153.0) Gecko/20100101 Firefox/153.0\""));
        // Changing one's mind leaves one value each, and the rest alone.
        let there = firefox(&win, "android", "153");
        assert_eq!(there.matches("general.useragent.override").count(), 1);
        assert!(there.contains("(Android 14; Mobile; rv:153.0) Gecko/153.0 Firefox/153.0"));
        assert_eq!(firefox(&there, "windows", "153"), win);
        // The file justOS ships already says Windows.
        let shipped = include_str!("../../../../rootfs/etc/firefox-esr/justos.js");
        for l in firefox("", "windows", "153").lines() {
            assert!(shipped.contains(l), "{l}");
        }
    }

    #[test]
    fn versions_and_names() {
        assert_eq!(firefox_version("[App]\nName=Firefox\nVersion=153.9.0\n"), Some("153"));
        assert_eq!(firefox_version("Version=\n"), None);
        assert_eq!(index("mac"), 1);
        assert_eq!(index("?"), 0);
        assert_eq!(point("linux"), "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Point/0.4");
        assert!(point("android").contains(" Mobile Safari/537.36 Point/"));
        assert!(chromium("mac").contains("Mac OS X 10_15_7) AppleWebKit"));
    }
}
