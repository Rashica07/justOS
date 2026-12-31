//! What justScript's standard library asks of the system, done with justOS's
//! calls: files, the clock, programs, notifications, the network (HTTP and
//! HTTPS through the kernel, once the app has the network permission).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use arc_vm::system::{FileKind, Output, System};
use justrt::fs;

/// Seconds from 1970-01-01 to 2000-01-01, where justOS's clock starts.
const EPOCH_2000: u64 = 946_684_800;

/// justOS under a running program. Relative paths are taken from the
/// program's folder.
pub struct JustSystem {
    /// The folder of the program's file.
    pub base: String,
    /// What the web sites it talks to have set.
    pub cookies: justhttp::cookies::Jar,
}

impl JustSystem {
    fn path(&self, p: &str) -> String {
        absolute(&self.base, p)
    }
}

/// `p` as an absolute justOS path (`sys:/home/a.txt`), from `base` when relative.
pub fn absolute(base: &str, p: &str) -> String {
    if p.contains(":/") || base.is_empty() {
        return p.to_string();
    }
    let mut parts: Vec<&str> = base.split('/').collect();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn err(e: justrt::Error) -> String {
    format!("{e:?}")
}

impl System for JustSystem {
    fn os_name(&self) -> &str {
        "justos"
    }

    fn text_width(&mut self, text: &str, size: f64, weight: &str) -> Option<f64> {
        crate::view::page_text_width(text, (size + 0.5) as i32, weight)
    }

    fn read(&mut self, path: &str) -> Result<Vec<u8>, String> {
        fs::read(&self.path(path)).map_err(|e| format!("{path}: {}", err(e)))
    }

    fn write(&mut self, path: &str, data: &[u8], append: bool) -> Result<(), String> {
        let p = self.path(path);
        if append {
            let mut f = fs::File::append(&p).or_else(|_| fs::File::create(&p)).map_err(|e| format!("{path}: {}", err(e)))?;
            f.write(data).map(|_| ()).map_err(|e| format!("{path}: {}", err(e)))
        } else {
            fs::write(&p, data).map_err(|e| format!("{path}: {}", err(e)))
        }
    }

    fn kind(&mut self, path: &str) -> Option<FileKind> {
        let p = self.path(path);
        if fs::list_dir(&p).is_ok() {
            return Some(FileKind::Dir);
        }
        fs::File::open(&p).ok().map(|_| FileKind::File)
    }

    fn list(&mut self, path: &str) -> Result<Vec<String>, String> {
        fs::list_dir(&self.path(path)).map(|v| v.into_iter().map(|e| e.name).collect()).map_err(|e| format!("{path}: {}", err(e)))
    }

    fn make_dir(&mut self, path: &str) -> Result<(), String> {
        let p = self.path(path);
        // The folders above it first.
        let mut at = String::new();
        for (i, seg) in p.split('/').enumerate() {
            if i > 0 {
                at.push('/');
            }
            at.push_str(seg);
            if i > 0 && !seg.is_empty() && fs::list_dir(&at).is_err() {
                fs::make_dir(&at).map_err(|e| format!("{path}: {}", err(e)))?;
            }
        }
        Ok(())
    }

    fn remove(&mut self, path: &str) -> Result<(), String> {
        fs::remove(&self.path(path)).map_err(|e| format!("{path}: {}", err(e)))
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        fs::rename(&self.path(from), &self.path(to)).map_err(|e| format!("{from}: {}", err(e)))
    }

    fn copy(&mut self, from: &str, to: &str) -> Result<(), String> {
        let data = self.read(from)?;
        self.write(to, &data, false)
    }

    fn env(&mut self, name: &str) -> Option<String> {
        // The font text is drawn with, for programs that lay text out.
        if name == "TEXT_FONT" {
            return Some(String::from("Allo"));
        }
        let value = justrt::process::env(name)?;
        // A path (HOME, TMPDIR…) as the program's own paths are written.
        if matches!(name, "HOME" | "TMPDIR" | "PWD" | "XDG_RUNTIME_DIR") && value.starts_with('/') {
            return Some(format!("sys:{value}"));
        }
        Some(value)
    }

    fn cwd(&mut self) -> Result<String, String> {
        Ok(fs::current_dir())
    }

    fn run(&mut self, program: &str, args: &[String]) -> Result<Output, String> {
        // `os.run("open", [address])`: the desktop opens it.
        if let ("open", [address]) = (program, args) {
            let port = justrt::ipc::Port::lookup("just.open").map_err(|e| format!("open: {}", err(e)))?;
            let answer = port.call(address.as_bytes()).map_err(|e| format!("open: {}", err(e)))?;
            let ok = answer.starts_with(b"{\"ok\":true");
            return if ok { Ok(Output { code: 0, stdout: String::new(), stderr: String::new() }) } else { Err(format!("open: not an address: {address}")) };
        }
        // `os.run("download", [address, file])`: any file, as it is.
        if let ("download", [address, file]) = (program, args) {
            let (reply, _) = self.request("GET", address, None, &[])?;
            if reply.status >= 400 {
                return Err(format!("HTTP {}: {address}", reply.status));
            }
            fs::write(&self.path(file), &reply.body).map_err(|e| format!("{file}: {}", err(e)))?;
            return Ok(Output { code: 0, stdout: reply.body.len().to_string(), stderr: String::new() });
        }
        let quoted: Vec<String> = args.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.clone() }).collect();
        let pid = justrt::process::spawn_captured(program, &quoted.join(" ")).map_err(|e| match e {
            justrt::Error::NotFound => format!("{program}: program not found"),
            justrt::Error::Denied => format!("{program}: not allowed for this app"),
            e => format!("{program}: {}", err(e)),
        })?;
        let code = justrt::process::wait(pid).map_err(|e| format!("{program}: {}", err(e)))?;
        // justOS keeps one stream: standard error is in `stdout` too.
        let out = justrt::process::output(pid).unwrap_or_default();
        Ok(Output { code, stdout: String::from_utf8_lossy(&out).into_owned(), stderr: String::new() })
    }

    fn webview(&mut self, url: &str) -> Result<(), String> {
        justrt::process::open_web(url).map_err(|e| match e {
            justrt::Error::Denied => format!("{url}: not allowed to use the network"),
            justrt::Error::NotFound => String::from("Full mode needs Firefox: install it from the Store."),
            e => format!("{url}: {}", err(e)),
        })
    }

    fn notify(&mut self, app_title: &str, _app_id: &str, summary: &str, body: &str) -> Result<u32, String> {
        let title = if summary.is_empty() { app_title } else { summary };
        let msg = format!("{{\"title\":{},\"text\":{}}}", json(title), json(body));
        let port = justrt::ipc::Port::lookup("just.notify").map_err(|e| format!("notifications: {}", err(e)))?;
        let answer = port.call(msg.as_bytes()).map_err(|e| format!("notifications: {}", err(e)))?;
        let digits: String = String::from_utf8_lossy(&answer).chars().filter(char::is_ascii_digit).collect();
        Ok(digits.parse().unwrap_or(0))
    }

    fn now(&mut self) -> f64 {
        (justrt::time::now() + EPOCH_2000) as f64 + (justrt::time::uptime_ms() % 1000) as f64 / 1000.0
    }

    fn clock_ms(&mut self) -> u64 {
        justrt::time::uptime_ms()
    }

    fn sleep_ms(&mut self, ms: u64) {
        justrt::time::sleep_ms(ms);
    }

    fn random_seed(&mut self) -> u64 {
        let t = justrt::time::uptime_ms() ^ justrt::time::now().rotate_left(32);
        // SplitMix64 of the time: different seeds for close times.
        let mut z = t.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn http(
        &mut self,
        method: &str,
        url: &str,
        body: Option<&str>,
        headers: &[(String, String)],
    ) -> Result<arc_vm::system::Response, String> {
        let (reply, end) = self.request(method, url, body, headers)?;
        let kind = reply.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map_or("", |(_, v)| v.as_str());
        let text = justhttp::charset::decode(&reply.body, kind);
        // By name whatever the server's spelling.
        let mut headers: Vec<(String, String)> = reply.headers.into_iter().map(|(k, v)| (k.to_ascii_lowercase(), v)).collect();
        headers.push((String::from(":url"), end));
        Ok((i64::from(reply.status), text, headers))
    }
}

impl JustSystem {
    /// Sends a request, following redirects: each step may set cookies (a
    /// login sets its own on one). They are kept until the program ends. A
    /// request with its own `Cookie` header, even empty, uses none of them.
    /// The reply comes with the address it came from.
    fn request(&mut self, method: &str, url: &str, body: Option<&str>, headers: &[(String, String)]) -> Result<(justrt::net::Reply, String), String> {
        let own = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie"));
        let now = (justrt::time::now() + EPOCH_2000) as i64;
        let (mut method, mut url, mut body) = (method, String::from(url), body.unwrap_or(""));
        let start = String::from(origin(&url));
        for _ in 0..10 {
            let kept = if own { None } else { self.cookies.get(&url, now) };
            let mut pairs: Vec<(&str, &str)> = headers
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .filter(|(k, v)| !(v.is_empty() && k.eq_ignore_ascii_case("cookie")))
                // What proves who the user is stays with the site it was for.
                .filter(|(k, _)| origin(&url) == start || !(k.eq_ignore_ascii_case("authorization") || k.eq_ignore_ascii_case("cookie")))
                .collect();
            if let Some(c) = &kept {
                pairs.push(("Cookie", c));
            }
            pairs.push((justrt::sys::HTTP_NO_FOLLOW, "1"));
            let mut reply = justrt::net::request(method, &url, &pairs, body.as_bytes()).map_err(|e| match e {
                justrt::Error::Denied => String::from("the network is not allowed for this app"),
                justrt::Error::Io => format!("{url}: the server can't be reached"),
                e => format!("{url}: {}", err(e)),
            })?;
            if !own {
                for (_, v) in reply.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")) {
                    self.cookies.set(&url, v, now);
                }
            }
            let next = reply.headers.iter().position(|(k, _)| k == justrt::sys::HTTP_NEXT).map(|i| reply.headers.remove(i).1);
            match next {
                Some(to) if matches!(reply.status, 301 | 302 | 303 | 307 | 308) => {
                    if (reply.status == 303 && method != "HEAD") || (matches!(reply.status, 301 | 302) && method == "POST") {
                        method = "GET";
                        body = "";
                    }
                    url = to;
                }
                _ => return Ok((reply, url)),
            }
        }
        Err(format!("{url}: too many redirects"))
    }
}

/// "https://host:port" of an address.
fn origin(url: &str) -> &str {
    let from = url.find("://").map_or(0, |i| i + 3);
    url[from..].find(['/', '?', '#']).map_or(url, |i| &url[..from + i])
}

/// `s` as a JSON string.
fn json(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
