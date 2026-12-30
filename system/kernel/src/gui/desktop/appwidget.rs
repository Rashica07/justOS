//! Apps' own widgets. An app (installed, in its sandbox) describes its
//! widget in `widget.json` in its folder, `sys:/home/.apps/<app_id>`, and
//! writes it again whenever what it shows changes; the desktop draws it as
//! it draws its own widgets, in the gallery as soon as the file is there,
//! and a click on it opens the app. No code of the app runs in the desktop:
//! the file only says what to show (see `docs/widget.md`):
//!
//! ```json
//! { "title": "Meteo", "icon": "cloud-sun", "accent": "#FF9F0A",
//!   "value": "21°", "caption": "Roma, sereno", "progress": 0.4,
//!   "lines": [ { "text": "Domani", "detail": "18°" } ] }
//! ```
//!
//! justrt has `justrt::widget` to write it.
//!
//! The widgets the user makes in Impostazioni are the same file, in folders
//! of their own (`custom.1`, `custom.2`…), with two fields more, which only
//! count there: `live`, what the desktop itself keeps up to date
//! ([`LIVE`]), and `open`, what a click opens.

use crate::fs;
use crate::sync::Mutex;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use justjson::Value;

/// Where apps keep their files, one folder each.
const APPS_HOME: &str = "sys:/home/.apps";
const FILE: &str = "widget.json";
/// More than this is not a widget.
const MAX_BYTES: u64 = 16 * 1024;
const MAX_TEXT: usize = 80;
pub const MAX_LINES: usize = 6;

#[derive(Clone, PartialEq, Debug)]
pub struct AppWidget {
    pub app_id: String,
    pub title: String,
    pub icon: String,
    pub accent: u32,
    pub value: String,
    pub caption: String,
    /// 0.0 to 1.0, a bar under the value.
    pub progress: Option<f32>,
    /// (text, detail on the right).
    pub lines: Vec<(String, String)>,
    /// Of the user's own widgets only.
    pub own: Option<Own>,
}

/// What a widget made in Impostazioni has more.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Own {
    /// One of [`LIVE`]'s ids, and what it needs: the text, the date, the
    /// file.
    pub live: String,
    pub arg: String,
    /// An app's name, an address or a path, opened by a click.
    pub open: String,
}

/// What the user's own widgets can show: the id in the file, the name in
/// Impostazioni.
pub const LIVE: [(&str, &str); 8] = [
    ("text", "Testo"),
    ("clock", "Ora"),
    ("date", "Data"),
    ("countdown", "Conto alla rovescia"),
    ("file", "File di testo"),
    ("memory", "Memoria"),
    ("battery", "Batteria"),
    ("disk", "Spazio"),
];

/// The folders of the user's own widgets begin like this.
const OWN: &str = "custom.";
const MAX_OWN: u32 = 99;

pub fn is_own(app_id: &str) -> bool {
    app_id.starts_with(OWN)
}

/// A widget to put on the desktop, for its next tick.
static PLACE: Mutex<Option<String>> = Mutex::new(None);

pub fn take_place() -> Option<String> {
    PLACE.lock().take()
}

pub fn place(app_id: &str) {
    *PLACE.lock() = Some(app_id.to_string());
    crate::dev::input::wake_gui_soon();
}

/// A free id for a new one.
pub fn new_id() -> Option<String> {
    let used: Vec<String> = fs::abs(APPS_HOME).ok().and_then(|d| fs::list_dir(&d).ok()).unwrap_or_default().into_iter().map(|(e, _)| e.name).collect();
    (1..=MAX_OWN).map(|n| alloc::format!("{OWN}{n}")).find(|id| !used.contains(id))
}

/// Writes one of the user's own widgets.
pub fn save(w: &AppWidget) -> bool {
    let own = w.own.clone().unwrap_or_default();
    let accent = alloc::format!("#{:06X}", w.accent & 0xFF_FFFF);
    let v = Value::object(alloc::vec![
        ("title", Value::string(&w.title)),
        ("icon", Value::string(&w.icon)),
        ("accent", Value::string(&accent)),
        ("live", Value::string(&own.live)),
        ("arg", Value::string(&own.arg)),
        ("open", Value::string(&own.open)),
    ]);
    let done = || -> fs::Result<()> {
        let _ = fs::make_dir(&fs::abs(APPS_HOME)?);
        let _ = fs::make_dir(&fs::abs(&alloc::format!("{APPS_HOME}/{}", w.app_id))?);
        fs::write_file(&fs::abs(&alloc::format!("{APPS_HOME}/{}/{FILE}", w.app_id))?, alloc::format!("{v}").as_bytes())
    };
    let ok = done().is_ok();
    // Seen at once by who lists them; no time, so that the next look reads
    // the file (two saves in one second leave its time as it was).
    let mut found = FOUND.lock();
    found.retain(|(_, o)| o.app_id != w.app_id);
    if ok {
        found.push((0, w.clone()));
    }
    drop(found);
    ok
}

/// Deletes one of the user's own widgets.
pub fn delete(app_id: &str) {
    if !is_own(app_id) {
        return;
    }
    if let Ok(p) = fs::abs(&alloc::format!("{APPS_HOME}/{app_id}")) {
        let _ = fs::remove_all(&p);
    }
}

/// The days from `today` to `date` ("2027-06-30" or "30/6/2027").
fn days_to(date: &str, today: u64) -> Option<i64> {
    let n: Vec<u64> = date.trim().split(['-', '/', '.']).map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let [a, b, c] = n[..] else { return None };
    let (y, m, d) = if a > 31 { (a, b, c) } else { (c, b, a) };
    if !(2000..=2199).contains(&y) || !(1..=12).contains(&m) || d == 0 || d > crate::time::days_in_month(y, m) {
        return None;
    }
    Some((crate::time::to_epoch(y, m, d, 0, 0, 0) / 86_400) as i64 - (today / 86_400) as i64)
}

/// What is wrong with a widget's argument, if anything.
pub fn problem(live: &str, arg: &str) -> Option<&'static str> {
    match live {
        "text" if arg.trim().is_empty() => Some("Scrivi il testo da mostrare"),
        "countdown" if days_to(arg, 0).is_none() => Some("Scrivi una data, per esempio 30/6/2027"),
        "file" if fs::abs(arg.trim()).and_then(|p| fs::stat(&p)).is_err() => Some("Questo file non c'è"),
        _ => None,
    }
}

/// Fills in what a widget of the user's shows now.
fn fill(w: &mut AppWidget) {
    let Some(own) = w.own.clone() else { return };
    let tr = |s: &str| justlang::tr_string(s);
    let now = crate::time::now();
    let share = |used: u64, total: u64| (total > 0).then(|| (used as f32 / total as f32).clamp(0.0, 1.0));
    w.progress = None;
    w.lines.clear();
    (w.value, w.caption) = match own.live.as_str() {
        "clock" => {
            let t = crate::time::from_epoch(now);
            (alloc::format!("{:02}:{:02}", t.hour, t.min), String::new())
        }
        "date" => {
            let t = crate::time::from_epoch(now);
            (alloc::format!("{} {}", t.day, justlang::month((t.month as usize + 11) % 12)), justlang::weekday(t.weekday as usize % 7).to_string())
        }
        "countdown" => match days_to(&own.arg, now) {
            Some(0) => (tr("Oggi"), String::new()),
            Some(n) => {
                let what = match (n > 0, n.abs() == 1) {
                    (true, true) => "giorno che manca",
                    (true, false) => "giorni che mancano",
                    (false, true) => "giorno passato",
                    (false, false) => "giorni passati",
                };
                (n.abs().to_string(), tr(what))
            }
            None => (String::from("?"), String::new()),
        },
        "memory" => {
            let (used, _, total) = crate::mem::usage();
            w.progress = share(used as u64, total as u64);
            (alloc::format!("{}%", (used as u64 * 100).checked_div(total as u64).unwrap_or(0)), tr("di memoria in uso"))
        }
        "battery" => match crate::acpi::power::battery() {
            Some((pct, charging)) => {
                w.progress = share(pct as u64, 100);
                (alloc::format!("{pct}%"), tr(if charging { "In carica" } else { "Con la batteria" }))
            }
            None => (String::from("—"), tr("Alimentazione di rete")),
        },
        "disk" => match fs::volumes().iter().filter(|v| v.source != "memory").map(|v| v.space()).find(|s| s.0 > 0) {
            Some((total, free)) => {
                w.progress = share(total - free, total);
                (alloc::format!("{} GB", free / 1_000_000_000), tr("liberi"))
            }
            None => (String::from("—"), String::new()),
        },
        // The first line large, the second under it, the others in the list.
        "file" => {
            let mut buf = [0u8; 2048];
            let n = fs::abs(own.arg.trim()).and_then(|p| fs::read_at(&p, 0, &mut buf)).unwrap_or(0);
            let text = String::from_utf8_lossy(&buf[..n]).into_owned();
            let mut lines = text.lines().map(short).filter(|l| !l.is_empty());
            let first = (lines.next().unwrap_or_else(|| String::from("—")), lines.next().unwrap_or_default());
            w.lines = lines.take(MAX_LINES).map(|l| (l, String::new())).collect();
            first
        }
        _ => (own.arg.clone(), String::new()),
    };
}

/// The widgets found, with the time their file changed.
static FOUND: Mutex<Vec<(u64, AppWidget)>> = Mutex::new(Vec::new());

fn short(s: &str) -> String {
    let s = s.trim();
    match s.char_indices().nth(MAX_TEXT) {
        Some((i, _)) => String::from(&s[..i]),
        None => s.to_string(),
    }
}

/// "#RRGGBB" (or "RRGGBB") as an opaque colour.
fn colour(s: &str) -> Option<u32> {
    let h = s.trim().trim_start_matches('#');
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten().map(|c| 0xFF00_0000 | c)
}

/// The installed app that has this id: its name and the program to start.
pub fn app_of(app_id: &str) -> Option<crate::store::PackageInfo> {
    crate::store::installed_all().into_iter().find(|p| p.app_id == app_id)
}

pub fn parse(app_id: &str, text: &str) -> Option<AppWidget> {
    let v = justjson::parse(text)?;
    if !matches!(v, Value::Obj(_)) {
        return None;
    }
    let name = || app_of(app_id).map(|p| p.name).unwrap_or_else(|| app_id.rsplit('.').next().unwrap_or(app_id).to_string());
    let title = match v.get("title").as_str() {
        Some(t) if !t.trim().is_empty() => short(t),
        _ => short(&name()),
    };
    let icon = v.get("icon").as_str().filter(|i| justkit::symbols::icon(i).is_some()).unwrap_or("app-window").to_string();
    let lines = v
        .get("lines")
        .as_array()
        .iter()
        .take(MAX_LINES)
        .map(|l| match l.as_str() {
            Some(t) => (short(t), String::new()),
            None => (short(l.get("text").str()), short(l.get("detail").str())),
        })
        .filter(|(t, d)| !t.is_empty() || !d.is_empty())
        .collect();
    Some(AppWidget {
        app_id: app_id.to_string(),
        title,
        icon,
        accent: v.get("accent").as_str().and_then(colour).unwrap_or(0xFF0A_84FF),
        value: short(v.get("value").str()),
        caption: short(v.get("caption").str()),
        progress: v.get("progress").as_f64().map(|p| p.clamp(0.0, 1.0) as f32),
        lines,
        own: is_own(app_id).then(|| Own { live: short(v.get("live").str()), arg: v.get("arg").str().trim().to_string(), open: v.get("open").str().trim().to_string() }),
    })
}

/// Looks at the apps' folders again; true if a widget came, went or
/// changed.
pub fn refresh() -> bool {
    let mut now: Vec<(u64, AppWidget)> = Vec::new();
    let old = FOUND.lock().clone();
    if let Ok(dir) = fs::abs(APPS_HOME) {
        for (e, st) in fs::list_dir(&dir).unwrap_or_default() {
            if st.kind != justfs::Kind::Dir || justshell::widgets::Kind::app(&e.name).is_none() {
                continue;
            }
            let Ok(path) = fs::abs(&alloc::format!("{APPS_HOME}/{}/{FILE}", e.name)) else { continue };
            let Ok(st) = fs::stat(&path) else { continue };
            if st.size > MAX_BYTES {
                continue;
            }
            // Unchanged since the last look: kept as it was.
            if let Some(w) = old.iter().find(|(m, w)| *m == st.modified && w.app_id == e.name) {
                now.push(w.clone());
                continue;
            }
            let Ok(bytes) = fs::read_file(&path) else { continue };
            if let Some(w) = parse(&e.name, &String::from_utf8_lossy(&bytes)) {
                now.push((st.modified, w));
            }
        }
    }
    now.iter_mut().for_each(|(_, w)| fill(w));
    now.sort_by(|a, b| a.1.title.cmp(&b.1.title));
    let changed = now.iter().map(|(_, w)| w).ne(old.iter().map(|(_, w)| w));
    *FOUND.lock() = now;
    changed
}

/// Every app widget there is.
pub fn all() -> Vec<AppWidget> {
    FOUND.lock().iter().map(|(_, w)| w.clone()).collect()
}

pub fn get(app_id: &str) -> Option<AppWidget> {
    FOUND.lock().iter().find(|(_, w)| w.app_id == app_id).map(|(_, w)| w.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_from_a_date() {
        let today = crate::time::to_epoch(2026, 12, 30, 23, 0, 0);
        assert_eq!(days_to("2027-01-01", today), Some(2));
        assert_eq!(days_to("29/12/2026", today), Some(-1));
        assert_eq!(days_to("31/2/2027", today), None);
        assert_eq!(days_to("domani", today), None);
    }

    #[test]
    fn a_widget_of_the_users() {
        let w = parse("custom.1", r#"{"title":"Vacanze","live":"countdown","arg":"2027-08-01","open":"calendar"}"#).unwrap();
        assert_eq!(w.own.unwrap().arg, "2027-08-01");
        // An app cannot ask for it.
        assert!(parse("dev.x", r#"{"live":"file","arg":"/home/a"}"#).unwrap().own.is_none());
    }

    #[test]
    fn a_widget_from_its_file() {
        let w = parse(
            "dev.justos.meteo",
            r##"{"title":"Meteo","icon":"cloud-sun","accent":"#FF9F0A","value":"21°","caption":"Roma","progress":1.5,
                "lines":[{"text":"Domani","detail":"18°"},"Vento debole",{"text":""}]}"##,
        )
        .unwrap();
        assert_eq!(w.title, "Meteo");
        assert_eq!(w.accent, 0xFFFF_9F0A);
        assert_eq!(w.progress, Some(1.0));
        assert_eq!(w.lines.len(), 2);
        assert_eq!(w.lines[1].0, "Vento debole");
    }
}
