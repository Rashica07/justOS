//! Cookies (RFC 6265), kept in memory: which ones a reply sets, and which
//! ones go with a request.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

const MAX_SIZE: usize = 4096;
const MAX_PER_DOMAIN: usize = 60;
const MAX_ALL: usize = 1000;

struct Cookie {
    name: String,
    value: String,
    domain: String,
    /// Sent to `domain` alone, not to the hosts under it.
    host_only: bool,
    path: String,
    secure: bool,
    /// Seconds since 1970; `None` lasts as long as the program.
    expires: Option<i64>,
    /// Kept from the page's scripts.
    http_only: bool,
}

#[derive(Default)]
pub struct Jar {
    cookies: Vec<Cookie>,
}

/// (https, host, path without the query) of an address.
fn parts(url: &str) -> Option<(bool, String, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let https = scheme.eq_ignore_ascii_case("https");
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].rsplit('@').next()?;
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    let path = rest[end..].split(['?', '#']).next().unwrap_or("");
    Some((https, host.to_ascii_lowercase(), if path.is_empty() { "/" } else { path }))
}

fn is_address(host: &str) -> bool {
    host.contains(':') || host.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

/// Whether `host` is `domain` or under it.
fn under(host: &str, domain: &str) -> bool {
    host == domain || (!is_address(host) && host.strip_suffix(domain).is_some_and(|h| h.ends_with('.')))
}

/// Whether anyone can register names under `domain`: a cookie for it would
/// reach unrelated sites. A guess, without the list of public suffixes: a
/// single label, or a short one before a country's ("co.uk", "com.au").
fn is_public(domain: &str) -> bool {
    match domain.rsplit_once('.') {
        None => true,
        Some((second, country)) => country.len() == 2 && !second.contains('.') && matches!(second, "co" | "com" | "net" | "org" | "gov" | "edu" | "ac" | "or" | "ne" | "go" | "gob" | "nom"),
    }
}

fn path_matches(path: &str, of: &str) -> bool {
    path.strip_prefix(of).is_some_and(|rest| rest.is_empty() || of.ends_with('/') || rest.starts_with('/'))
}

/// "Wed, 21 Oct 2026 07:28:00 GMT", also with dashes and a two-digit year,
/// in seconds since 1970.
fn date(text: &str) -> Option<i64> {
    let mut fields = text.split([' ', '-', ',']).filter(|f| !f.is_empty()).filter(|f| !f.eq_ignore_ascii_case("GMT"));
    let mut day = None;
    // The name of the day may be there or not.
    for f in fields.by_ref().take(2) {
        if let Ok(n) = f.parse::<i64>() {
            day = Some(n);
            break;
        }
    }
    let day = day.filter(|d| (1..=31).contains(d))?;
    let name = fields.next()?.get(..3)?.to_ascii_lowercase();
    let month = "janfebmaraprmayjunjulaugsepoctnovdec".find(&name).filter(|i| i % 3 == 0)? as i64 / 3 + 1;
    let year = match fields.next()?.parse::<i64>().ok()? {
        y @ 0..=69 => y + 2000,
        y @ 70..=99 => y + 1900,
        y @ 1600..=9999 => y,
        _ => return None,
    };
    let mut seconds = 0;
    let mut count = 0;
    for f in fields.next()?.split(':') {
        seconds = seconds * 60 + f.parse::<i64>().ok().filter(|n| (0..=60).contains(n))?;
        count += 1;
    }
    if count != 3 {
        return None;
    }
    // Days from 1970, counting years from March.
    let y = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + of_year - 719_468;
    Some(days * 86_400 + seconds)
}

impl Jar {
    pub const fn new() -> Jar {
        Jar { cookies: Vec::new() }
    }

    /// Keeps what a `Set-Cookie` header of the reply from `url` sets, at
    /// `now` (seconds since 1970).
    pub fn set(&mut self, url: &str, header: &str, now: i64) {
        let Some((https, host, at)) = parts(url) else { return };
        let mut fields = header.split(';');
        let Some((name, value)) = fields.next().and_then(|f| f.split_once('=')) else { return };
        let (name, value) = (name.trim(), value.trim());
        let bad = |s: &str| s.chars().any(char::is_control);
        if name.is_empty() || header.len() > MAX_SIZE || bad(name) || bad(value) {
            return;
        }
        let folder = at.rfind('/').filter(|&i| i > 0).map_or("/", |i| &at[..i]);
        let mut c = Cookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: host.clone(),
            host_only: true,
            path: folder.to_string(),
            secure: false,
            expires: None,
            http_only: false,
        };
        let mut age = None;
        for f in fields {
            let (key, value) = f.split_once('=').unwrap_or((f, ""));
            let (key, value) = (key.trim(), value.trim());
            if key.eq_ignore_ascii_case("domain") {
                let domain = value.trim_start_matches('.').to_ascii_lowercase();
                if domain.is_empty() || domain == host {
                    c.host_only = domain.is_empty() || is_public(&domain) || is_address(&domain);
                } else if under(&host, &domain) && !is_public(&domain) {
                    c.domain = domain;
                    c.host_only = false;
                } else {
                    return;
                }
            } else if key.eq_ignore_ascii_case("path") {
                if value.starts_with('/') {
                    c.path = value.to_string();
                }
            } else if key.eq_ignore_ascii_case("secure") {
                c.secure = true;
            } else if key.eq_ignore_ascii_case("httponly") {
                c.http_only = true;
            } else if key.eq_ignore_ascii_case("max-age") {
                age = value.parse::<i64>().ok();
            } else if key.eq_ignore_ascii_case("expires") {
                c.expires = date(value);
            }
        }
        if let Some(age) = age {
            c.expires = Some(if age <= 0 { 0 } else { now.saturating_add(age) });
        }
        if (c.secure && !https)
            || (name.starts_with("__Secure-") && !c.secure)
            || (name.starts_with("__Host-") && !(c.secure && c.host_only && c.path == "/"))
        {
            return;
        }
        let same = |o: &Cookie| o.name == c.name && o.domain == c.domain && o.path == c.path && o.host_only == c.host_only;
        // A plain page must not replace what a secure one set.
        if !https && self.cookies.iter().any(|o| same(o) && o.secure) {
            return;
        }
        self.cookies.retain(|o| !same(o) && o.expires.is_none_or(|e| e > now));
        if c.expires.is_some_and(|e| e <= now) {
            return;
        }
        // The oldest goes when there are too many.
        if self.cookies.iter().filter(|o| o.domain == c.domain).count() >= MAX_PER_DOMAIN {
            if let Some(i) = self.cookies.iter().position(|o| o.domain == c.domain) {
                self.cookies.remove(i);
            }
        } else if self.cookies.len() >= MAX_ALL {
            self.cookies.remove(0);
        }
        self.cookies.push(c);
    }

    /// The `Cookie` header of a request to `url`.
    pub fn get(&self, url: &str, now: i64) -> Option<String> {
        let list: Vec<String> = self.found(url, now)?.iter().map(|c| alloc::format!("{}={}", c.name, c.value)).collect();
        (!list.is_empty()).then(|| list.join("; "))
    }

    /// The names and values the scripts of the page at `url` may see.
    pub fn seen(&self, url: &str, now: i64) -> Vec<(&str, &str)> {
        self.found(url, now).unwrap_or_default().iter().filter(|c| !c.http_only).map(|c| (c.name.as_str(), c.value.as_str())).collect()
    }

    /// Keeps what a page's script sets: never one the server keeps from it.
    pub fn set_seen(&mut self, url: &str, line: &str, now: i64) {
        let name = line.split(['=', ';']).next().unwrap_or("").trim();
        if !self.found(url, now).unwrap_or_default().iter().any(|c| c.http_only && c.name == name) {
            self.set(url, line, now);
        }
    }

    /// Those that outlive the program, a line each, for [`Jar::load`].
    pub fn save(&self, now: i64) -> String {
        let mut out = String::new();
        for c in &self.cookies {
            let Some(e) = c.expires.filter(|e| *e > now) else { continue };
            let bit = |b: bool| if b { '1' } else { '0' };
            out.push_str(&alloc::format!("{e}\t{}{}{}\t{}\t{}\t{}\t{}\n", bit(c.host_only), bit(c.secure), bit(c.http_only), c.domain, c.path, c.name, c.value));
        }
        out
    }

    /// Puts back what [`Jar::save`] wrote.
    pub fn load(&mut self, text: &str, now: i64) {
        for line in text.lines() {
            let f: Vec<&str> = line.splitn(6, '\t').collect();
            let [e, bits, domain, path, name, value] = f[..] else { continue };
            let (Ok(e), [h, s, o]) = (e.parse::<i64>(), bits.as_bytes()) else { continue };
            if e > now && self.cookies.len() < MAX_ALL {
                self.cookies.push(Cookie {
                    name: name.to_string(),
                    value: value.to_string(),
                    domain: domain.to_string(),
                    host_only: *h == b'1',
                    path: path.to_string(),
                    secure: *s == b'1',
                    expires: Some(e),
                    http_only: *o == b'1',
                });
            }
        }
    }

    pub fn clear(&mut self) {
        self.cookies.clear();
    }

    /// Those that go with a request, the most specific path first.
    fn found(&self, url: &str, now: i64) -> Option<Vec<&Cookie>> {
        let (https, host, path) = parts(url)?;
        let mut found: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|c| {
                let here = if c.host_only { host == c.domain } else { under(&host, &c.domain) };
                here && path_matches(path, &c.path) && (https || !c.secure) && c.expires.is_none_or(|e| e > now)
            })
            .collect();
        // The most specific path first; the sort keeps the order of the rest.
        found.sort_by_key(|c| core::cmp::Reverse(c.path.len()));
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_646_400;

    fn jar(url: &str, headers: &[&str]) -> Jar {
        let mut j = Jar::new();
        for h in headers {
            j.set(url, h, NOW);
        }
        j
    }

    #[test]
    fn kept_on_disk_and_hidden_from_scripts() {
        let mut j = Jar::new();
        j.set("https://a.test/", "id=1; Max-Age=100; HttpOnly; Secure", 0);
        j.set("https://a.test/", "theme=dark; Max-Age=100", 0);
        j.set("https://a.test/", "now=1", 0);
        assert_eq!(j.seen("https://a.test/x", 1), [("theme", "dark"), ("now", "1")]);
        j.set_seen("https://a.test/", "id=2", 1);
        let mut k = Jar::new();
        k.load(&j.save(1), 1);
        assert_eq!(k.get("https://a.test/", 2).as_deref(), Some("id=1; theme=dark"));
        assert_eq!(k.get("https://a.test/", 200), None);
        assert_eq!(k.seen("https://a.test/", 2), [("theme", "dark")]);
    }

    #[test]
    fn dates() {
        assert_eq!(date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(date("Wed, 21 Oct 2015 07:28:00 GMT"), Some(1_445_412_480));
        assert_eq!(date("Wed, 21-Oct-15 07:28:00 GMT"), Some(1_445_412_480));
        assert_eq!(date("Thu, 29 Feb 2024 23:59:59 GMT"), Some(1_709_251_199));
        assert_eq!(date("soon"), None);
        assert_eq!(date(""), None);
    }

    #[test]
    fn a_login_stays_on_its_site() {
        let j = jar("https://www.example.com/login", &["sid=abc; Path=/; HttpOnly; Secure", "all=1; Domain=.example.com; Path=/"]);
        assert_eq!(j.get("https://www.example.com/a?b=c", NOW).as_deref(), Some("sid=abc; all=1"));
        assert_eq!(j.get("https://mail.example.com/", NOW).as_deref(), Some("all=1"));
        assert_eq!(j.get("http://www.example.com/", NOW).as_deref(), Some("all=1"));
        assert_eq!(j.get("https://badexample.com/", NOW), None);
        assert_eq!(j.get("https://example.com.evil.org/", NOW), None);
        assert_eq!(j.get("https://www.example.com:8443/", NOW).as_deref(), Some("sid=abc; all=1"));
    }

    #[test]
    fn others_domains_are_refused() {
        let j = jar("https://shop.example.co.uk/", &["a=1; Domain=co.uk", "b=1; Domain=uk", "c=1; Domain=other.com", "d=1; Domain=example.co.uk"]);
        assert_eq!(j.get("https://www.example.co.uk/", NOW).as_deref(), Some("d=1"));
        assert_eq!(j.get("https://bank.co.uk/", NOW), None);
        let j = jar("http://10.0.2.2:8000/", &["a=1; Domain=0.2.2", "b=1"]);
        assert_eq!(j.get("http://10.0.2.2/", NOW).as_deref(), Some("b=1"));
    }

    #[test]
    fn paths() {
        let j = jar("https://a.it/shop/cart", &["a=1", "b=2; Path=/", "c=3; Path=/shop/cart"]);
        assert_eq!(j.get("https://a.it/shop/cart", NOW).as_deref(), Some("c=3; a=1; b=2"));
        assert_eq!(j.get("https://a.it/shopping", NOW).as_deref(), Some("b=2"));
    }

    #[test]
    fn replaced_and_expired() {
        let mut j = jar("https://a.it/", &["a=1", "a=2", "b=1; Max-Age=60"]);
        assert_eq!(j.get("https://a.it/", NOW).as_deref(), Some("a=2; b=1"));
        assert_eq!(j.get("https://a.it/", NOW + 61).as_deref(), Some("a=2"));
        j.set("https://a.it/", "a=; Expires=Thu, 01 Jan 1970 00:00:00 GMT", NOW);
        assert_eq!(j.get("https://a.it/", NOW).as_deref(), Some("b=1"));
    }

    #[test]
    fn secure_ones() {
        let mut j = jar("http://a.it/", &["a=1; Secure", "__Host-b=1"]);
        assert_eq!(j.get("https://a.it/", NOW), None);
        j.set("https://a.it/", "__Host-b=1; Secure; Path=/", NOW);
        j.set("http://a.it/", "__Host-b=evil; Path=/", NOW);
        assert_eq!(j.get("https://a.it/", NOW).as_deref(), Some("__Host-b=1"));
    }

    #[test]
    fn never_too_many() {
        let mut j = Jar::new();
        for i in 0..100 {
            j.set("https://a.it/", &alloc::format!("c{i}=1"), NOW);
        }
        let sent = j.get("https://a.it/", NOW).unwrap_or_default();
        assert_eq!(sent.split("; ").count(), MAX_PER_DOMAIN);
        assert!(sent.contains("c99=1") && !sent.contains("c0=1;"));
    }
}
