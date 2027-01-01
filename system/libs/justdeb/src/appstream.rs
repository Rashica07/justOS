//! The archive's shop window: AppStream's `dep11/Components-amd64.yml`, in
//! which Debian describes every program with a window of its own: name,
//! summary and description in many languages, who makes it, its icon and
//! its pictures (by address).
//!
//! Only the YAML Debian's generator writes is read (block maps and lists,
//! plain, quoted and folded scalars), a document at a time, and only the
//! fields the store shows. [`compact`] keeps one line per program.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// A program of the archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub package: String,
    /// Its `.desktop` file.
    pub desktop: String,
    pub name: String,
    pub summary: String,
    /// Plain text, a line per paragraph.
    pub description: String,
    pub developer: String,
    pub license: String,
    /// freedesktop.org's categories, apart by spaces.
    pub categories: String,
    /// Words to find it by, lower-case, apart by commas.
    pub keywords: String,
    /// Its address.
    pub icon: String,
    /// Apart by spaces.
    pub screenshots: String,
}

const FIELD: char = '\u{1f}';
const LINE: char = '\u{1e}';
/// As much of a description as the store shows.
const DESCRIPTION_MAX: usize = 1600;
const SCREENSHOTS_MAX: usize = 5;

/// The names Debian gives a language of justOS, best first.
fn names_of(lang: &str) -> &[&str] {
    match lang {
        "zh" => &["zh-Hans-CN", "zh-Hans", "zh"],
        "zh-tw" => &["zh-Hant-TW", "zh-Hant", "zh-Hant-HK"],
        "sr" => &["sr-Cyrl", "sr"],
        "pt" => &["pt", "pt-BR"],
        _ => &[],
    }
}

/// How well a translation fits: 0 best, `None` not at all.
fn rank(key: &str, lang: &str) -> Option<usize> {
    let names = names_of(lang);
    if let Some(i) = names.iter().position(|n| *n == key) {
        return Some(i);
    }
    if names.is_empty() && key == lang {
        return Some(0);
    }
    (key == "C").then_some(9)
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

/// `key: rest`, the key maybe quoted.
fn key_of(l: &str) -> Option<(&str, &str)> {
    let (k, v) = l.trim_start().split_once(':')?;
    if !(v.is_empty() || v.starts_with(' ')) {
        return None;
    }
    Some((k.trim_matches(['\'', '"']), v.trim()))
}

/// A scalar: what follows its key, and the lines that go on with it.
fn scalar(first: &str, more: &[&str]) -> String {
    let mut s = String::new();
    if !matches!(first, ">-" | ">" | "|" | "|-" | ">+" | "|+") {
        s.push_str(first);
    }
    for l in more {
        let l = l.trim();
        // In double quotes a backslash at the end joins two lines.
        if first.starts_with('"') && s.ends_with('\\') && !s.ends_with("\\\\") {
            s.pop();
        } else if !s.is_empty() && !l.is_empty() {
            s.push(' ');
        }
        s.push_str(l);
    }
    if first.starts_with('\'') {
        return s[1..].strip_suffix('\'').unwrap_or(&s[1..]).replace("''", "'");
    }
    if first.starts_with('"') {
        return unescape(s.strip_prefix('"').unwrap_or(&s).strip_suffix('"').unwrap_or(&s));
    }
    s
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let digits = match it.next() {
            Some('x') => 2,
            Some('u') => 4,
            Some('U') => 8,
            Some('n' | 't' | 'r' | 'N' | 'L' | 'P' | '_') => {
                out.push(' ');
                continue;
            }
            Some(c) => {
                out.push(c);
                continue;
            }
            None => break,
        };
        let hex: String = it.by_ref().take(digits).collect();
        out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
    }
    out
}

/// The lines after `i` that are deeper than `at`, or empty.
fn deeper<'a, 'b>(lines: &'b [&'a str], i: usize, at: usize) -> &'b [&'a str] {
    let n = lines[i + 1..].iter().take_while(|l| l.trim().is_empty() || indent(l) > at).count();
    &lines[i + 1..i + 1 + n]
}

/// The text in `lang`, else in English, of a map of languages whose keys
/// are `at` columns in.
fn localized(lines: &[&str], at: usize, lang: &str) -> String {
    let mut best: Option<(usize, usize)> = None;
    for (i, l) in lines.iter().enumerate().filter(|(_, l)| indent(l) == at && !l.trim().is_empty()) {
        let Some((k, _)) = key_of(l) else { continue };
        if let Some(r) = rank(k, lang).filter(|r| best.is_none_or(|b| *r < b.0)) {
            best = Some((r, i));
        }
    }
    let Some((_, i)) = best else { return String::new() };
    scalar(key_of(lines[i]).map_or("", |k| k.1), deeper(lines, i, at))
}

/// A description's markup as plain text.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    let mut space = false;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            let Some(end) = rest.find('>') else { break };
            match &rest[1..end] {
                "p" | "ul" | "ol" if !out.is_empty() && !out.ends_with('\n') => out.push('\n'),
                "li" => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str("• ");
                }
                _ => {}
            }
            space = space && !out.ends_with(['\n', ' ']);
            rest = &rest[end + 1..];
            continue;
        }
        if c.is_whitespace() {
            space = !out.is_empty() && !out.ends_with(['\n', ' ']);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if out.len() > DESCRIPTION_MAX {
            out.push('…');
            break;
        }
        if core::mem::take(&mut space) && !out.ends_with(['\n', ' ']) {
            out.push(' ');
        }
        let entity = (c == '&').then(|| rest[1..].split_once(';')).flatten().and_then(|(name, after)| {
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let n = name.strip_prefix('#')?;
                    char::from_u32(match n.strip_prefix('x') {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => n.parse().ok()?,
                    })?
                }
            };
            Some((c, after))
        });
        match entity {
            Some((c, after)) => {
                out.push(c);
                rest = after;
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out.trim_end().to_string()
}

/// The pictures of a list (`url`, `width`), each with its width.
fn pictures<'a>(lines: &[&'a str]) -> Vec<(&'a str, u32)> {
    let mut v: Vec<(&str, u32)> = Vec::new();
    for l in lines {
        match key_of(l.trim_start().trim_start_matches("- ")) {
            Some(("url", u)) => v.push((u, 0)),
            Some(("width", w)) => {
                if let Some(p) = v.last_mut() {
                    p.1 = w.parse().unwrap_or(0);
                }
            }
            _ => {}
        }
    }
    v
}

/// An address in full: most are under the archive's own (`MediaBaseUrl`).
fn address(base: &str, url: &str) -> String {
    if url.contains("://") {
        String::from(url)
    } else {
        alloc::format!("{base}/{url}")
    }
}

fn program(doc: &str, base: &str, lang: &str, folder: &dyn Fn(&str) -> Option<String>) -> Option<App> {
    if !doc.lines().any(|l| l == "Type: desktop-application") {
        return None;
    }
    let lines: Vec<&str> = doc.lines().collect();
    let mut app = App::default();
    let mut id = String::new();
    let mut small = "";
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        let n = lines[i + 1..].iter().take_while(|l| l.is_empty() || l.starts_with([' ', '-'])).count();
        let inside = &lines[i + 1..i + 1 + n];
        i += 1 + n;
        let Some((key, value)) = key_of(l) else { continue };
        match key {
            "Merge" => return None,
            "ID" => id = scalar(value, &[]),
            "Package" => app.package = scalar(value, &[]),
            "ProjectLicense" => app.license = scalar(value, inside),
            "Name" => app.name = localized(inside, 2, lang),
            "Summary" => app.summary = localized(inside, 2, lang),
            "Description" => app.description = plain(&localized(inside, 2, lang)),
            "DeveloperName" => app.developer = localized(inside, 2, lang),
            "Developer" => {
                if let Some(k) = inside.iter().position(|l| *l == "  name:") {
                    app.developer = localized(deeper(inside, k, 2), 4, lang);
                }
            }
            "Categories" => {
                let all: Vec<&str> = inside.iter().filter_map(|l| l.strip_prefix("- ")).collect();
                app.categories = all.join(" ");
            }
            "Keywords" => {
                let mut wanted = false;
                for l in inside {
                    if let Some(w) = l.trim_start().strip_prefix("- ") {
                        if wanted && app.keywords.len() < 300 {
                            app.keywords.push_str(&scalar(w, &[]).to_lowercase());
                            app.keywords.push(',');
                        }
                    } else {
                        wanted = key_of(l).is_some_and(|(k, _)| rank(k, lang).is_some());
                    }
                }
            }
            "Launchable" => {
                app.desktop = inside
                    .iter()
                    .position(|l| *l == "  desktop-id:")
                    .and_then(|k| inside.get(k + 1))
                    .and_then(|l| l.trim_start().strip_prefix("- "))
                    .map(|v| scalar(v, &[]))
                    .unwrap_or_default();
            }
            "Icon" => {
                if let Some(k) = inside.iter().position(|l| *l == "  remote:") {
                    let all = inside[k + 1..].iter().take_while(|l| indent(l) > 2 || l.trim_start().starts_with("- ")).copied().collect::<Vec<_>>();
                    let all = pictures(&all);
                    if let Some(p) = all.iter().filter(|p| p.1 <= 128).max_by_key(|p| p.1).or(all.first()) {
                        app.icon = address(base, p.0);
                    }
                }
                small = inside.iter().find_map(|l| l.trim_start().strip_prefix("- name: ")).unwrap_or("");
            }
            "Screenshots" => {
                let mut shots = Vec::new();
                for (k, _) in inside.iter().enumerate().filter(|(_, l)| l.starts_with("- ")) {
                    let n = inside[k + 1..].iter().take_while(|l| !l.starts_with("- ")).count();
                    let one = &inside[k..k + 1 + n];
                    let Some(at) = one.iter().position(|l| l.trim_start_matches("- ").trim() == "thumbnails:") else { continue };
                    let mut thumbs = pictures(&one[at + 1..]);
                    // justOS does not read JPEG XL.
                    thumbs.retain(|p| !p.0.ends_with(".jxl"));
                    // The source's own size comes last; the store shows
                    // them some 700 pixels wide.
                    if let Some(p) = thumbs.iter().filter(|p| p.1 >= 600).min_by_key(|p| p.1).or(thumbs.first()) {
                        shots.push(address(base, p.0));
                    }
                }
                shots.truncate(SCREENSHOTS_MAX);
                app.screenshots = shots.join(" ");
            }
            _ => {}
        }
    }
    // Only small ones, which the index does not give the address of: they
    // are 64 pixels wide, in the program's folder.
    if app.icon.is_empty() && !small.is_empty() {
        if let Some(f) = folder(&id) {
            app.icon = alloc::format!("{base}/{f}/icons/64x64/{}", scalar(small, &[]));
        }
    }
    (!app.package.is_empty() && !app.desktop.is_empty() && !app.name.is_empty()).then_some(app)
}

/// The programs with a window of a `Components` file, in `lang` (a code of
/// justOS's languages) where they speak it: a line each, for [`read`].
/// `folder` says where a program's pictures are, by its ID (the archive's
/// `CID-Index`).
pub fn compact(yaml: &str, lang: &str, folder: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut base = "";
    for doc in yaml.split("\n---\n") {
        if let Some(b) = doc.lines().take(12).find_map(|l| l.strip_prefix("MediaBaseUrl: ")) {
            base = b.trim().trim_end_matches('/');
            continue;
        }
        let Some(a) = program(doc, base, lang, folder) else { continue };
        let fields = [&a.package, &a.desktop, &a.name, &a.summary, &a.description, &a.developer, &a.license, &a.categories, &a.keywords, &a.icon, &a.screenshots];
        for (n, f) in fields.into_iter().enumerate() {
            if n > 0 {
                out.push(FIELD);
            }
            out.extend(f.chars().map(|c| if c == '\n' { LINE } else { c }).filter(|c| *c != FIELD));
        }
        out.push('\n');
    }
    out
}

/// What [`compact`] wrote.
pub fn read(text: &str) -> Vec<App> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split(FIELD).map(|f| f.replace(LINE, "\n"));
            Some(App {
                package: f.next()?,
                desktop: f.next()?,
                name: f.next()?,
                summary: f.next()?,
                description: f.next()?,
                developer: f.next()?,
                license: f.next()?,
                categories: f.next()?,
                keywords: f.next()?,
                icon: f.next()?,
                screenshots: f.next()?,
            })
        })
        .collect()
}
