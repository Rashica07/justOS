//! What Point fetches: several things at once and never waiting, with
//! redirects, cookies, the rules between sites and a cache.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use justhttp::cookies::Jar;
use justrt::fs;
use justrt::net::{Pending, Reply};
use justrt::sys;

/// Seconds from 1970 to 2000, where the system's clock starts.
const EPOCH_2000: u64 = 946_684_800;
/// Requests on their way together (the system allows twelve).
const ALONGSIDE: usize = 10;
const MEMORY_MAX: usize = 24 << 20;
const DISK_MAX: u64 = 64 << 20;
const FILE_MAX: usize = 3 << 20;
const REDIRECTS: u8 = 10;

pub fn now() -> i64 {
    (justrt::time::now() + EPOCH_2000) as i64
}

/// What a file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Doc,
    Css,
    Script,
    /// A script the page added, by its number there.
    Added(i64),
    /// A request of the page's scripts, by its number there.
    Fetch(i64),
    Picture,
    Font,
    Icon,
    Save,
    /// A piece of a film, by the key of its element and its number.
    Film(u32, u64),
}

impl Want {
    /// The lowest goes first.
    fn rank(self) -> u8 {
        match self {
            Want::Doc => 0,
            Want::Css => 1,
            Want::Script | Want::Added(_) => 2,
            Want::Fetch(_) | Want::Save | Want::Film(..) => 3,
            Want::Font => 3,
            Want::Picture => 4,
            Want::Icon => 5,
        }
    }

    fn kept(self) -> bool {
        !matches!(self, Want::Doc | Want::Fetch(_) | Want::Save | Want::Film(..))
    }
}

/// What kind of file `name` is, by its ending.
pub fn kind_of(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "txt" | "log" => "text/plain",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "csv" => "text/csv",
        "js" => "text/javascript",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "",
    }
}

/// Whether what a server says it sent is text.
pub fn is_text(kind: &str) -> bool {
    let k = kind.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    k.starts_with("text/") || ["json", "xml", "javascript", "ecmascript", "x-www-form-urlencoded", "mpegurl"].iter().any(|e| k.ends_with(e))
}

pub struct Ask {
    pub tab: u32,
    pub want: Want,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The origin of the page whose script asks; empty when Point does.
    pub origin: String,
    /// The page it is for.
    pub page: String,
    /// The page's cookies go to another site too, if that one agrees.
    pub credentials: bool,
    /// Not from the cache.
    pub fresh: bool,
}

pub struct Done {
    pub tab: u32,
    pub want: Want,
    /// As it was asked for.
    pub url: String,
    pub got: Result<Got, String>,
}

#[derive(Clone)]
pub struct Got {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Rc<Vec<u8>>,
    /// Where it came from in the end.
    pub url: String,
}

/// What the system says went wrong, in words; its own ones after them.
fn explain(why: &str) -> String {
    let what = if why.contains("network is not configured") {
        "Il computer non è collegato a internet."
    } else if why.contains("DNS") {
        "La rete non risponde alla ricerca dell'indirizzo (DNS)."
    } else if why.contains("host not found") || why.contains("no address") {
        "Non esiste un sito con questo indirizzo."
    } else if why.contains("secure connection") {
        "La connessione sicura non è riuscita. Controlla anche data e ora."
    } else if why.contains("timed out") {
        "Il server non ha risposto in tempo."
    } else {
        "Il server non si raggiunge."
    };
    format!("{what}\n{why}")
}

impl Got {
    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v)
    }

    pub fn text(&self) -> String {
        justhttp::charset::decode(&self.body, self.header("content-type"))
    }
}

struct Job {
    ask: Ask,
    /// Where it is now, after redirects.
    url: String,
    hops: u8,
    /// Asking the other site whether it allows the request.
    probe: bool,
    /// It was lost once on the way and asked again.
    again: bool,
    pending: Option<Pending>,
}

struct Kept {
    got: Got,
    until: i64,
    used: u32,
}

pub struct Net {
    pub jar: Jar,
    jar_changed: bool,
    /// What servers are told Point is, as the system says.
    pub agent: String,
    pub languages: String,
    jobs: Vec<Job>,
    ready: Vec<Done>,
    memory: BTreeMap<String, Kept>,
    memory_size: usize,
    clock: u32,
    folder: String,
}

/// Where Point keeps its things.
static mut HOME: String = String::new();

/// An answer a script waits for, and the page with it: `importScripts` and
/// old requests. On a line of its own, with the cookies and the cache on the
/// disk. `said`: `{url, method, headers, body, any}`.
pub fn wait(said: &str, page: &str, from: &str) -> Option<Vec<u8>> {
    let v = justjson::parse(said)?;
    // SAFETY: a program has one thread, and `Net::new` set it at the start.
    let home = unsafe { (*core::ptr::addr_of!(HOME)).clone() };
    let mut net = Net::new(&home);
    let headers = match v.get("headers") {
        justjson::Value::Obj(o) => o.iter().map(|(k, v)| (k.clone(), v.str().to_string())).collect(),
        _ => Vec::new(),
    };
    // A script may be of any site.
    let any = v.get("any").as_bool() == Some(true);
    net.ask(Ask {
        tab: 0,
        want: if any { Want::Script } else { Want::Fetch(0) },
        method: v.get("method").str().to_string(),
        url: v.get("url").str().to_string(),
        headers,
        body: v.get("body").str().as_bytes().to_vec(),
        origin: if any { String::new() } else { String::from(from) },
        page: String::from(page),
        credentials: v.get("all").as_bool() == Some(true),
        fresh: false,
    });
    let end = justui::now_ms() + 15_000;
    while justui::now_ms() < end {
        if let Some(d) = net.poll().pop() {
            let got = d.got.ok()?;
            let head = got.headers.iter().map(|(k, v)| format!("{}: {v}\n", k.to_ascii_lowercase())).collect::<String>();
            let mut out = format!("{}\n{}\n{head}\n", got.status, got.url).into_bytes();
            out.extend_from_slice(&got.body);
            return Some(out);
        }
        justrt::time::sleep_ms(2);
    }
    None
}

/// The largest file of a site's data.
const DATA_MAX: usize = 32 << 20;

/// The file `name` of the data (`indexedDB`) of the site `from`: read, or
/// written with `said`, "name\0data" (no data: taken away).
pub fn data(what: u32, said: &str, from: &str) -> Option<Vec<u8>> {
    // SAFETY: as in `wait`.
    let home = unsafe { &*core::ptr::addr_of!(HOME) };
    if from.is_empty() {
        return None;
    }
    let file = |name: &str| format!("{home}/local/{:016x}-{:016x}.db", hash(from), hash(name));
    if what == 11 {
        return fs::read(&file(said)).ok();
    }
    // The name has zeros in it, what is JSON has none.
    let (name, data) = said.rsplit_once('\0')?;
    if data.is_empty() {
        let _ = fs::remove(&file(name));
        return Some(Vec::from(*b"1"));
    }
    (data.len() <= DATA_MAX && fs::write(&file(name), data.as_bytes()).is_ok()).then(|| Vec::from(*b"1"))
}

/// "https://host:port" of an address.
pub fn origin(url: &str) -> &str {
    let from = url.find("://").map_or(0, |i| i + 3);
    url[from..].find(['/', '?', '#']).map_or(url, |i| &url[..from + i])
}

/// Whether two addresses are of the same owner, as far as names tell.
fn same_site(a: &str, b: &str) -> bool {
    let end = |u| {
        let h = host(u);
        let dots: Vec<usize> = h.rmatch_indices('.').map(|(i, _)| i).collect();
        // `co.uk` and the like are nobody's.
        let n = if dots.len() > 1 && dots[0] - dots[1] <= 4 { 2 } else { 1 };
        dots.get(n).map_or(h, |i| &h[i + 1..])
    };
    end(a) == end(b)
}

pub fn host(url: &str) -> &str {
    let o = origin(url);
    let h = &o[o.find("://").map_or(0, |i| i + 3)..];
    let h = h.rsplit('@').next().unwrap_or(h);
    h.split(':').next().unwrap_or(h)
}

/// FNV-1a, for the names of files.
pub fn hash(s: &str) -> u64 {
    s.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3))
}

/// The bytes and the type of a `data:` address.
pub fn data_url(url: &str) -> Option<(String, Vec<u8>)> {
    let (head, body) = url.get(5..).filter(|_| url.starts_with("data:"))?.split_once(',')?;
    let bytes = unescape(body);
    let kind = head.strip_suffix(";base64");
    let data = if kind.is_some() { base64(&bytes) } else { bytes };
    Some((kind.unwrap_or(head).to_string(), data))
}

/// Undoes percent-encoding.
pub fn unescape(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let hex = |c: Option<&u8>| c.and_then(|c| (*c as char).to_digit(16));
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i], hex(b.get(i + 1)), hex(b.get(i + 2))) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

fn base64(b: &[u8]) -> Vec<u8> {
    let (mut out, mut acc, mut bits) = (Vec::with_capacity(b.len() / 4 * 3), 0u32, 0);
    for c in b {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// How many seconds a reply may be used again.
fn lasts(got: &Got) -> i64 {
    let c = got.header("cache-control").to_ascii_lowercase();
    if got.status != 200 || c.contains("no-store") || c.contains("no-cache") {
        return 0;
    }
    c.split(',').filter_map(|p| p.trim().strip_prefix("max-age=")).find_map(|n| n.parse().ok()).unwrap_or(300)
}

/// Whether a request is one a plain form could make, that other sites get
/// without being asked first.
fn simple(ask: &Ask) -> bool {
    matches!(ask.method.as_str(), "GET" | "HEAD" | "POST")
        && ask.headers.iter().all(|(k, v)| match k.to_ascii_lowercase().as_str() {
            "accept" | "accept-language" | "content-language" => true,
            "content-type" => ["application/x-www-form-urlencoded", "multipart/form-data", "text/plain"].iter().any(|t| v.starts_with(t)),
            _ => false,
        })
}

impl Net {
    pub fn new(home: &str) -> Net {
        // SAFETY: one thread; `wait` passes what is there already.
        unsafe {
            let kept = &mut *core::ptr::addr_of_mut!(HOME);
            if kept.is_empty() {
                *kept = String::from(home);
            }
        }
        let mut jar = Jar::new();
        if let Ok(t) = fs::read_to_string(&format!("{home}/cookies")) {
            jar.load(&t, now());
        }
        let folder = format!("{home}/cache");
        let _ = fs::make_dir(&folder);
        let net = Net {
            jar,
            jar_changed: false,
            agent: String::from("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Point/0.4"),
            languages: String::from("it,en;q=0.8"),
            jobs: Vec::new(),
            ready: Vec::new(),
            memory: BTreeMap::new(),
            memory_size: 0,
            clock: 0,
            folder,
        };
        // Too much: from the start again, it is only a cache.
        if fs::list_dir(&net.folder).is_ok_and(|l| l.iter().map(|e| e.size).sum::<u64>() > DISK_MAX) {
            net.clear_cache();
        }
        net
    }

    pub fn clear_cache(&self) {
        for e in fs::list_dir(&self.folder).unwrap_or_default() {
            let _ = fs::remove(&format!("{}/{}", self.folder, e.name));
        }
    }

    pub fn forget(&mut self, home: &str) {
        self.jar.clear();
        self.memory.clear();
        self.memory_size = 0;
        self.clear_cache();
        self.jar_changed = true;
        self.save(home);
    }

    pub fn cookies(&self, url: &str) -> Option<String> {
        self.jar.get(url, now())
    }

    /// Writes the cookies, if they changed.
    pub fn save(&mut self, home: &str) {
        if core::mem::take(&mut self.jar_changed) {
            let _ = fs::write(&format!("{home}/cookies"), self.jar.save(now()).as_bytes());
        }
    }

    pub fn set_cookie(&mut self, url: &str, line: &str) {
        self.jar.set_seen(url, line, now());
        self.jar_changed = true;
    }

    pub fn busy(&self) -> bool {
        !self.jobs.is_empty() || !self.ready.is_empty()
    }

    /// How many things a tab is waiting for.
    pub fn count(&self, tab: u32) -> usize {
        self.jobs.iter().filter(|j| j.ask.tab == tab).count()
    }

    /// Gives up what a tab asked for.
    pub fn drop_tab(&mut self, tab: u32) {
        self.jobs.retain(|j| j.ask.tab != tab || j.ask.want == Want::Save);
        self.ready.retain(|d| d.tab != tab);
    }

    pub fn ask(&mut self, ask: Ask) {
        let done = |got| Done { tab: ask.tab, want: ask.want, url: ask.url.clone(), got };
        if ask.url.starts_with("data:") {
            let got = data_url(&ask.url).map(|(kind, body)| Got { status: 200, headers: Vec::from([(String::from("content-type"), kind)]), body: Rc::new(body), url: ask.url.clone() });
            let d = done(got.ok_or_else(|| String::from("not an address")));
            return self.ready.push(d);
        }
        if !ask.url.starts_with("http://") && !ask.url.starts_with("https://") {
            let d = done(Err(String::from("not an address")));
            return self.ready.push(d);
        }
        if ask.want.kept() && !ask.fresh {
            if let Some(got) = self.kept(&ask.url) {
                let d = done(Ok(got));
                return self.ready.push(d);
            }
        }
        let other = !ask.origin.is_empty() && origin(&ask.url) != ask.origin;
        let probe = other && !simple(&ask);
        self.jobs.push(Job { url: ask.url.clone(), ask, hops: 0, probe, again: false, pending: None });
    }

    fn kept(&mut self, url: &str) -> Option<Got> {
        self.clock += 1;
        let t = now();
        if let Some(k) = self.memory.get_mut(url).filter(|k| k.until > t) {
            k.used = self.clock;
            return Some(k.got.clone());
        }
        let raw = fs::read(&format!("{}/{:016x}", self.folder, hash(url))).ok()?;
        let end = raw.iter().position(|b| *b == b'\n')?;
        let mut head = core::str::from_utf8(&raw[..end]).ok()?.splitn(3, ' ');
        let until: i64 = head.next()?.parse().ok()?;
        let (whose, kind) = (head.next()?, head.next()?);
        if until <= t || whose != url {
            return None;
        }
        let got = Got { status: 200, headers: Vec::from([(String::from("content-type"), String::from(kind))]), body: Rc::new(raw[end + 1..].to_vec()), url: String::from(url) };
        self.keep_here(url, &got, until);
        Some(got)
    }

    fn keep_here(&mut self, url: &str, got: &Got, until: i64) {
        if got.body.len() > MEMORY_MAX / 4 {
            return;
        }
        self.memory_size += got.body.len();
        if let Some(old) = self.memory.insert(String::from(url), Kept { got: got.clone(), until, used: self.clock }) {
            self.memory_size -= old.got.body.len();
        }
        while self.memory_size > MEMORY_MAX {
            let Some(k) = self.memory.iter().min_by_key(|(_, k)| k.used).map(|(k, _)| k.clone()) else { break };
            if let Some(old) = self.memory.remove(&k) {
                self.memory_size -= old.got.body.len();
            }
        }
    }

    fn keep(&mut self, url: &str, got: &Got) {
        let lasts = lasts(got);
        if lasts <= 0 {
            return;
        }
        let until = now() + lasts;
        self.keep_here(url, got, until);
        if lasts >= 3600 && got.body.len() <= FILE_MAX {
            let mut raw = format!("{until} {url} {}\n", got.header("content-type")).into_bytes();
            raw.extend_from_slice(&got.body);
            let _ = fs::write(&format!("{}/{:016x}", self.folder, hash(url)), &raw);
        }
    }

    /// Sends what can go and takes what came.
    pub fn poll(&mut self) -> Vec<Done> {
        let mut out = core::mem::take(&mut self.ready);
        let mut i = 0;
        while i < self.jobs.len() {
            match self.jobs[i].pending.as_mut().and_then(Pending::poll) {
                None => i += 1,
                Some(r) => {
                    let job = self.jobs.remove(i);
                    if let Some(d) = self.came(job, r) {
                        out.push(d);
                    }
                }
            }
        }
        while self.jobs.iter().filter(|j| j.pending.is_some()).count() < ALONGSIDE {
            let Some(i) = (0..self.jobs.len()).filter(|i| self.jobs[*i].pending.is_none()).min_by_key(|i| self.jobs[*i].ask.want.rank()) else { break };
            match self.send(i) {
                Ok(p) => self.jobs[i].pending = Some(p),
                // The system has as many as it takes: later.
                Err(justrt::Error::Full) => break,
                Err(e) => {
                    let job = self.jobs.remove(i);
                    if let Some(d) = self.came(job, Err(e)) {
                        out.push(d);
                    }
                }
            }
        }
        out
    }

    fn send(&self, i: usize) -> justrt::Result<Pending> {
        let j = &self.jobs[i];
        let a = &j.ask;
        let other = !a.origin.is_empty() && origin(&j.url) != a.origin;
        let mut h: Vec<(&str, &str)> = Vec::new();
        let names;
        let mut method = a.method.as_str();
        let mut body = a.body.as_slice();
        let cookies = self.jar.get(&j.url, now()).filter(|_| !j.probe && (!other || a.credentials));
        if j.probe {
            names = a.headers.iter().map(|(k, _)| k.to_ascii_lowercase()).collect::<Vec<_>>().join(",");
            h.push(("Access-Control-Request-Method", method));
            if !names.is_empty() {
                h.push(("Access-Control-Request-Headers", &names));
            }
            method = "OPTIONS";
            body = &[];
        } else {
            // What proves who the user is stays with the site it was for.
            let moved = origin(&j.url) != origin(&a.url);
            h.extend(a.headers.iter().filter(|(k, _)| {
                let k = k.to_ascii_lowercase();
                !matches!(k.as_str(), "cookie" | "host" | "origin" | "referer" | "user-agent" | "content-length" | "connection") && !(moved && k == "authorization")
            }).map(|(k, v)| (k.as_str(), v.as_str())));
        }
        if !h.iter().any(|(k, _)| k.eq_ignore_ascii_case("accept")) {
            h.push(("Accept", match a.want {
                Want::Doc => "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8",
                Want::Css => "text/css,*/*;q=0.1",
                Want::Picture | Want::Icon => "image/webp,image/png,image/svg+xml,image/*,*/*;q=0.8",
                _ => "*/*",
            }));
        }
        h.push(("Accept-Language", &self.languages));
        if !j.probe {
            // What kind of request it is: some sites take one without for a
            // machine's.
            let (dest, mode) = match a.want {
                Want::Doc | Want::Save => ("document", "navigate"),
                Want::Css => ("style", "no-cors"),
                Want::Script | Want::Added(_) => ("script", if a.origin.is_empty() { "no-cors" } else { "cors" }),
                Want::Fetch(_) => ("empty", "cors"),
                Want::Picture | Want::Icon => ("image", "no-cors"),
                Want::Font => ("font", "cors"),
                Want::Film(..) => ("video", "no-cors"),
            };
            h.push(("Sec-Fetch-Dest", dest));
            h.push(("Sec-Fetch-Mode", mode));
            h.push(("Sec-Fetch-Site", if a.page.is_empty() { "none" } else if origin(&a.page) == origin(&j.url) { "same-origin" } else if same_site(&a.page, &j.url) { "same-site" } else { "cross-site" }));
            if mode == "navigate" {
                h.push(("Upgrade-Insecure-Requests", "1"));
            }
        }
        if other || (!a.origin.is_empty() && a.method != "GET") {
            h.push(("Origin", &a.origin));
        }
        let from;
        if !a.page.is_empty() && !(a.page.starts_with("https:") && j.url.starts_with("http:")) {
            // Another site learns which site it is, not which page.
            from = if origin(&a.page) == origin(&j.url) { a.page.split('#').next().unwrap_or("").to_string() } else { format!("{}/", origin(&a.page)) };
            h.push(("Referer", &from));
        }
        if let Some(c) = &cookies {
            h.push(("Cookie", c));
        }
        h.push((sys::HTTP_NO_FOLLOW, "1"));
        justrt::net::start(method, &j.url, &h, body)
    }

    fn came(&mut self, mut j: Job, r: justrt::Result<Reply>) -> Option<Done> {
        let lost = match &r {
            Ok(r) => r.status == 0 && !r.headers.iter().any(|(k, v)| k == sys::HTTP_ERROR && ["not configured", "host not found", "no address"].iter().any(|w| v.contains(w))),
            Err(e) => !matches!(e, justrt::Error::Denied | justrt::Error::Timeout),
        };
        if lost && !j.again && (j.probe || j.ask.method == "GET") {
            // Asking twice for a page does no harm, and often it is there.
            j.again = true;
            j.pending = None;
            self.jobs.push(j);
            return None;
        }
        let end = |j: &Job, got| Some(Done { tab: j.ask.tab, want: j.ask.want, url: j.ask.url.clone(), got });
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                let why = match e {
                    justrt::Error::Denied => "Point non ha il permesso di usare la rete.",
                    justrt::Error::Timeout => "Il server non ha risposto in tempo.",
                    _ => "Il server non si raggiunge.",
                };
                return end(&j, Err(String::from(why)));
            }
        };
        if r.status == 0 {
            let why = r.headers.iter().find(|(k, _)| k == sys::HTTP_ERROR).map_or("", |(_, v)| v.as_str());
            return end(&j, Err(explain(why)));
        }
        let other = !j.ask.origin.is_empty() && origin(&j.url) != j.ask.origin;
        let of = |name: &str| r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v.as_str());
        if other {
            let allow = of("access-control-allow-origin");
            let ok = if j.ask.credentials { allow == j.ask.origin && of("access-control-allow-credentials") == "true" } else { allow == "*" || allow == j.ask.origin };
            if !ok {
                return end(&j, Err(String::from("the other site does not allow it")));
            }
            if j.probe {
                let methods = of("access-control-allow-methods").to_ascii_uppercase();
                let names = of("access-control-allow-headers").to_ascii_lowercase();
                let named = |k: &str| names == "*" || names.split(',').any(|n| n.trim() == k) || matches!(k, "accept" | "accept-language" | "content-language");
                let ok = r.status < 300
                    && (matches!(j.ask.method.as_str(), "GET" | "HEAD" | "POST") || methods == "*" || methods.split(',').any(|m| m.trim() == j.ask.method))
                    && j.ask.headers.iter().all(|(k, _)| named(&k.to_ascii_lowercase()));
                if !ok {
                    return end(&j, Err(String::from("the other site does not allow it")));
                }
                j.probe = false;
                self.jobs.push(j);
                return None;
            }
        }
        if !other || j.ask.credentials {
            for (_, v) in r.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")) {
                self.jar.set(&j.url, v, now());
                self.jar_changed = true;
            }
        }
        let agent = of(sys::HTTP_AGENT);
        if !agent.is_empty() && agent != self.agent {
            self.agent = String::from(agent);
        }
        let next = String::from(of(sys::HTTP_NEXT));
        if matches!(r.status, 301 | 302 | 303 | 307 | 308) && !next.is_empty() {
            j.hops += 1;
            if j.hops > REDIRECTS {
                return end(&j, Err(String::from("Il sito rimanda sempre a un altro indirizzo.")));
            }
            if (r.status == 303 && j.ask.method != "HEAD") || (r.status != 307 && r.status != 308 && j.ask.method == "POST") {
                j.ask.method = String::from("GET");
                j.ask.body.clear();
                j.ask.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
            }
            j.url = next;
            self.jobs.push(j);
            return None;
        }
        let got = Got { status: r.status, headers: r.headers, body: Rc::new(r.body), url: j.url.clone() };
        if j.ask.want.kept() {
            self.keep(&j.ask.url, &got);
        }
        end(&j, Ok(got))
    }
}
