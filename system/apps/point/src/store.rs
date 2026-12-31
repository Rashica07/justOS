//! What Point keeps in `~/.justbrowse`: bookmarks, history, settings, the
//! data of sites, and extensions (data, never code: the ad blocker is the
//! first). Nothing here may stop the browser: a missing or damaged file
//! reads as an empty one.

use crate::net::{hash, host};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use justjson::Value;
use justrt::fs;

const MAX_HISTORY: usize = 500;

#[derive(Clone, PartialEq)]
pub struct Place {
    pub url: String,
    pub title: String,
}

#[derive(Default)]
pub struct Extension {
    pub name: String,
    pub about: String,
    pub on: bool,
    /// Blocked, with what is under them.
    hosts: Vec<String>,
    /// Blocked wherever they are in an address.
    parts: Vec<String>,
    /// Selectors of what is not shown.
    hide: Vec<String>,
    css: String,
    /// The start of an address and what takes its place.
    redirects: Vec<(String, String)>,
}

pub struct Store {
    pub home: String,
    pub downloads: String,
    pub bookmarks: Vec<Place>,
    /// The newest first.
    pub history: Vec<Place>,
    pub javascript: bool,
    /// How large pages are, in percent.
    pub zoom: i32,
    /// The bar at the side: places, tabs, bookmarks.
    pub side: bool,
    pub extensions: Vec<Extension>,
    history_changed: bool,
}

const AD_HOSTS: &[&str] = &["2mdn.net", "adform.net", "adnxs.com", "adroll.com", "ads-twitter.com", "adsafeprotected.com", "adservice.google.com", "adsrvr.org", "advertising.com", "amazon-adsystem.com", "bat.bing.com", "bidswitch.net", "bluekai.com", "casalemedia.com", "chartbeat.com", "clarity.ms", "cloudflareinsights.com", "criteo.com", "criteo.net", "demdex.net", "doubleclick.net", "everesttech.net", "facebook.net", "google-analytics.com", "googleadservices.com", "googlesyndication.com", "googletagmanager.com", "googletagservices.com", "hotjar.com", "krxd.net", "mc.yandex.ru", "media.net", "moatads.com", "newrelic.com", "openx.net", "outbrain.com", "pubmatic.com", "quantserve.com", "rlcdn.com", "rubiconproject.com", "scorecardresearch.com", "segment.io", "sharethrough.com", "smartadserver.com", "taboola.com", "teads.tv", "tiqcdn.com", "yieldmo.com", "zedo.com"];
const AD_PARTS: &[&str] = &["/adserver/", "/banners/ads", "-ad-banner", "/pixel.gif?", "/adsbygoogle", "/prebid"];
const AD_HIDE: &[&str] = &[".ads", ".advert", ".advertisement", ".ad-banner", ".ad-container", ".ad-slot", ".adsbygoogle", ".sponsored-content", "#ads", ".taboola", ".outbrain", ".cookie-banner", ".cookie-consent", "#cookie-banner", "#onetrust-banner-sdk", "#onetrust-consent-sdk", "#CybotCookiebotDialog", ".newsletter-popup"];

fn read_json(file: &str) -> Value {
    fs::read_to_string(file).ok().and_then(|t| justjson::parse(&t)).unwrap_or(Value::Null)
}

fn places(file: &str) -> Vec<Place> {
    let v = read_json(file);
    if v.is_null() {
        // Something is there and cannot be read: the next save replaces it.
        if let Ok(old) = fs::read(file).map(|o| (!o.is_empty()).then_some(o)) {
            let _ = old.map(|o| fs::write(&format!("{file}.bak"), &o));
        }
    }
    v.as_array().iter().filter(|e| !e.get("url").str().is_empty()).map(|e| Place { url: e.get("url").str().to_string(), title: e.get("title").str().to_string() }).collect()
}

fn save_places(file: &str, all: &[Place]) {
    let v = Value::Arr(all.iter().map(|p| Value::object(Vec::from([("url", Value::string(&p.url)), ("title", Value::string(&p.title))]))).collect());
    let _ = fs::write(file, v.to_string().as_bytes());
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().iter().filter_map(|s| s.as_str().map(String::from)).collect()
}

impl Extension {
    fn block(&mut self, rule: &str) {
        match rule.strip_prefix("||") {
            Some(h) => self.hosts.push(h.replace('^', "").to_ascii_lowercase()),
            None if !rule.is_empty() => self.parts.push(rule.to_string()),
            None => {}
        }
    }

    /// A filter list: `||host^`, plain pieces of addresses, `##selector`.
    fn from_list(name: &str, text: &str) -> Extension {
        let mut e = Extension { name: name.to_string(), about: String::from("Lista di filtri"), on: true, ..Extension::default() };
        for rule in text.lines().map(str::trim) {
            if let Some(s) = rule.strip_prefix("##") {
                e.hide.push(s.to_string());
            } else if !rule.starts_with(['!', '[']) && !rule.starts_with("@@") && !rule.contains(['$', '*', '#']) {
                // Exceptions, options and wildcards are left out, so that
                // nothing is blocked by a rule read only in part.
                e.block(rule);
            }
        }
        e
    }

    fn from_json(name: &str, v: &Value) -> Extension {
        let mut e = Extension { name: name.to_string(), about: v.get("about").str().to_string(), on: true, ..Extension::default() };
        strings(v.get("block")).iter().for_each(|r| e.block(r));
        e.hide = strings(v.get("hide"));
        e.css = v.get("css").str().to_string();
        e.redirects = v.get("redirect").as_array().iter().filter_map(|r| Some((r.at(0).as_str()?.to_string(), r.at(1).as_str()?.to_string()))).collect();
        e
    }
}

impl Store {
    pub fn open() -> Store {
        let user = justrt::process::env("HOME").unwrap_or_default();
        let user = if user.starts_with('/') { format!("sys:{user}") } else { user };
        let home = format!("{user}/.justbrowse");
        for d in ["", "/local", "/extensions"] {
            let _ = fs::make_dir(&format!("{home}{d}"));
        }
        let settings = read_json(&format!("{home}/settings.json"));
        let owned = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
        let mut extensions = Vec::from([Extension {
            name: String::from("Ad blocker"),
            about: String::from("Ferma pubblicità, tracciamento e avvisi dei cookie"),
            on: true,
            hosts: owned(AD_HOSTS),
            parts: owned(AD_PARTS),
            hide: owned(AD_HIDE),
            ..Extension::default()
        }]);
        for f in fs::list_dir(&format!("{home}/extensions")).unwrap_or_default() {
            let file = format!("{home}/extensions/{}", f.name);
            if let Some(name) = f.name.strip_suffix(".txt") {
                extensions.extend(fs::read_to_string(&file).ok().map(|t| Extension::from_list(name, &t)));
            } else if let Some(name) = f.name.strip_suffix(".json") {
                let v = read_json(&file);
                if !v.is_null() {
                    extensions.push(Extension::from_json(name, &v));
                }
            }
        }
        for name in strings(&read_json(&format!("{home}/disabled.json"))) {
            extensions.iter_mut().filter(|e| e.name == name).for_each(|e| e.on = false);
        }
        Store {
            downloads: format!("{user}/Scaricati"),
            bookmarks: places(&format!("{home}/bookmarks.json")),
            history: places(&format!("{home}/history.json")),
            javascript: settings.get("javascript").as_bool().unwrap_or(true),
            side: settings.get("side").as_bool().unwrap_or(true),
            zoom: settings.get("zoom").as_f64().map_or(100, |z| z as i32).clamp(50, 300),
            extensions,
            history_changed: false,
            home,
        }
    }

    pub fn save_settings(&self) {
        let mut v = match read_json(&format!("{}/settings.json", self.home)) {
            Value::Obj(all) => all,
            _ => Vec::new(),
        };
        v.retain(|(k, _)| k != "javascript" && k != "zoom" && k != "side");
        v.push((String::from("javascript"), Value::Bool(self.javascript)));
        v.push((String::from("side"), Value::Bool(self.side)));
        v.push((String::from("zoom"), Value::Num(f64::from(self.zoom))));
        let _ = fs::write(&format!("{}/settings.json", self.home), Value::Obj(v).to_string().as_bytes());
        let off = Value::Arr(self.extensions.iter().filter(|e| !e.on).map(|e| Value::string(&e.name)).collect());
        let _ = fs::write(&format!("{}/disabled.json", self.home), off.to_string().as_bytes());
    }

    pub fn visited(&mut self, url: &str, title: &str) {
        self.history.retain(|p| p.url != url);
        self.history.insert(0, Place { url: url.to_string(), title: title.to_string() });
        self.history.truncate(MAX_HISTORY);
        self.history_changed = true;
    }

    /// Writes the history, if it changed: not at every page.
    pub fn save(&mut self) {
        if core::mem::take(&mut self.history_changed) {
            save_places(&format!("{}/history.json", self.home), &self.history);
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.history_changed = true;
        self.save();
    }

    pub fn marked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    pub fn toggle_bookmark(&mut self, url: &str, title: &str) {
        if self.marked(url) {
            self.bookmarks.retain(|b| b.url != url);
        } else {
            self.bookmarks.push(Place { url: url.to_string(), title: if title.is_empty() { url } else { title }.to_string() });
        }
        save_places(&format!("{}/bookmarks.json", self.home), &self.bookmarks);
    }

    /// The tabs that were open, for the next time.
    pub fn save_tabs(&self, tabs: &[Place]) {
        save_places(&format!("{}/tabs.json", self.home), tabs);
    }

    pub fn tabs(&self) -> Vec<Place> {
        places(&format!("{}/tabs.json", self.home))
    }

    fn site_file(&self, origin: &str) -> String {
        format!("{}/local/{:016x}.json", self.home, hash(origin))
    }

    /// What the scripts of a site kept (`localStorage`), as JSON.
    pub fn site(&self, origin: &str) -> String {
        fs::read_to_string(&self.site_file(origin)).ok().filter(|t| justjson::parse(t).is_some()).unwrap_or_else(|| String::from("{}"))
    }

    pub fn save_site(&self, origin: &str, data: &str) {
        let _ = fs::write(&self.site_file(origin), data.as_bytes());
    }

    pub fn forget_sites(&self) {
        let dir = format!("{}/local", self.home);
        for e in fs::list_dir(&dir).unwrap_or_default() {
            let _ = fs::remove(&format!("{dir}/{}", e.name));
        }
    }

    /// Whether an extension stops an address the page at `page` asks for.
    pub fn blocked(&self, url: &str, page: &str) -> bool {
        let h = host(url).to_ascii_lowercase();
        if h.is_empty() || h == host(page) {
            return false;
        }
        self.extensions.iter().filter(|e| e.on).any(|e| {
            let mut at = h.as_str();
            loop {
                if e.hosts.iter().any(|x| x == at) {
                    return true;
                }
                let Some((_, rest)) = at.split_once('.') else { break };
                at = rest;
            }
            e.parts.iter().any(|p| url.contains(p.as_str()))
        })
    }

    pub fn redirected(&self, url: &str) -> String {
        let hit = self.extensions.iter().filter(|e| e.on).flat_map(|e| &e.redirects).find(|(from, _)| url.starts_with(from.as_str()));
        hit.map_or_else(|| String::from(url), |(from, to)| format!("{to}{}", &url[from.len()..]))
    }

    /// The CSS of the extensions.
    pub fn css(&self) -> String {
        let mut out = String::new();
        for e in self.extensions.iter().filter(|e| e.on) {
            // One rule each: a selector nobody understands spoils only its own.
            e.hide.iter().for_each(|s| out.push_str(&format!("{s}{{display:none!important}}\n")));
            out.push_str(&e.css);
        }
        out
    }
}
