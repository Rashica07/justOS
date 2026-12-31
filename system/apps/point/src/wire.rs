//! Connections a page keeps open: `WebSocket` (RFC 6455) and `EventSource`.

use crate::net::{self, Net};
use crate::tab::{quote, Tab};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use justjson::Value;
use justrt::line::Line;
use justui::now_ms;

/// How often they are looked at, in milliseconds: soon after something came,
/// less often when they are quiet.
const SOON: u64 = 15;
const QUIET: u64 = 120;
/// The longest message, and the longest time to open.
const MESSAGE_MAX: usize = 32 << 20;
const OPEN_MS: u64 = 30_000;

enum Kind {
    Socket,
    /// The bytes of a chunk still to come, for a reply in chunks.
    Events { chunk: Option<usize> },
}

struct Wire {
    line: Line,
    kind: Kind,
    /// The request, until it is sent.
    hello: Vec<u8>,
    /// The head of the reply came.
    open: bool,
    /// What a page sent before that.
    got: Vec<u8>,
    /// A message in several frames: whether it is text, and what came.
    message: Option<(bool, Vec<u8>)>,
    /// The page closed it: with this code and reason.
    closing: Option<(u16, String)>,
    since: u64,
    active: u64,
    url: String,
}

#[derive(Default)]
pub struct Wires {
    all: BTreeMap<u32, Wire>,
}

/// What the page hears.
enum Heard {
    Say(String),
    Bytes(Vec<u8>),
    End(String),
}

impl Wires {
    pub fn clear(&mut self) {
        self.all.clear();
    }

    pub fn wakes(&self) -> u64 {
        let now = now_ms();
        self.all.values().map(|w| now + if now < w.active + 1500 { SOON } else { QUIET }).min().unwrap_or(u64::MAX)
    }
}

fn frame(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | kind];
    match data.len() {
        n @ 0..126 => out.push(0x80 | n as u8),
        n @ 126..0x1_0000 => {
            out.push(0x80 | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    let mut mask = [0; 4];
    justrt::line::random(&mut mask);
    out.extend_from_slice(&mask);
    out.extend(data.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
    out
}

/// A whole frame at the start of `b`: the end of the message, its kind, its
/// data, and how long all of it is.
fn unframe(b: &[u8]) -> Option<(bool, u8, Vec<u8>, usize)> {
    let (first, second) = (*b.first()?, *b.get(1)?);
    let (len, mut at) = match second & 127 {
        126 => (u16::from_be_bytes(b.get(2..4)?.try_into().ok()?) as usize, 4),
        127 => (u64::from_be_bytes(b.get(2..10)?.try_into().ok()?).min(usize::MAX as u64 / 2) as usize, 10),
        n => (n as usize, 2),
    };
    let mut mask = [0; 4];
    if second & 128 != 0 {
        mask.copy_from_slice(b.get(at..at + 4)?);
        at += 4;
    }
    let data = b.get(at..at + len)?;
    Some((first & 128 != 0, first & 15, data.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m).collect(), at + len))
}

fn base64(b: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

impl Wire {
    /// Goes on with what came.
    fn turn(&mut self, out: &mut Vec<Heard>, cookies: &mut Vec<String>) -> Result<(), String> {
        let now = now_ms();
        if !self.hello.is_empty() {
            match self.line.write(&self.hello) {
                Ok(true) => self.hello.clear(),
                Ok(false) if now > self.since + OPEN_MS => return Err(String::from("{e:'close'}")),
                Ok(false) => return Ok(()),
                Err(_) => return Err(String::from("{e:'close'}")),
            }
        }
        let mut buf = vec![0; 64 << 10];
        let mut ended = false;
        // A few times, so that a fast sender leaves time for the rest.
        for _ in 0..16 {
            match self.line.read(&mut buf) {
                Ok(Some(0)) | Err(_) => {
                    ended = true;
                    break;
                }
                Ok(Some(n)) => self.got.extend_from_slice(&buf[..n]),
                Ok(None) => break,
            }
            self.active = now;
        }
        if !self.open {
            self.head(out, cookies)?;
        }
        if self.open {
            match self.kind {
                Kind::Socket => self.frames(out)?,
                Kind::Events { .. } => self.chunks(out)?,
            }
        }
        if ended {
            return Err(match self.closing.take() {
                Some((code, _)) => format!("{{e:'close',clean:true,code:{code}}}"),
                None => String::from("{e:'close'}"),
            });
        }
        Ok(())
    }

    fn head(&mut self, out: &mut Vec<Heard>, cookies: &mut Vec<String>) -> Result<(), String> {
        let Some(end) = self.got.windows(4).position(|w| w == b"\r\n\r\n") else {
            return if self.got.len() > 64 << 10 { Err(String::from("{e:'close',never:true}")) } else { Ok(()) };
        };
        let head = String::from_utf8_lossy(&self.got[..end]).into_owned();
        self.got.drain(..end + 4);
        let status = head.split(' ').nth(1).unwrap_or("");
        let of = |name: &str| head.lines().skip(1).filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map_or("", |(_, v)| v.trim());
        cookies.extend(head.lines().skip(1).filter_map(|l| l.split_once(':')).filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).map(|(_, v)| String::from(v.trim())));
        let good = match &mut self.kind {
            Kind::Socket => status == "101",
            Kind::Events { chunk } => {
                *chunk = of("transfer-encoding").to_ascii_lowercase().contains("chunked").then_some(0);
                status == "200" && of("content-type").starts_with("text/event-stream")
            }
        };
        if !good {
            return Err(String::from("{e:'close',never:true}"));
        }
        self.open = true;
        out.push(Heard::Say(format!("{{e:'open',protocol:{}}}", quote(of("sec-websocket-protocol")))));
        Ok(())
    }

    fn frames(&mut self, out: &mut Vec<Heard>) -> Result<(), String> {
        while let Some((last, kind, data, len)) = unframe(&self.got) {
            self.got.drain(..len);
            match kind {
                0..=2 => {
                    let m = self.message.get_or_insert((kind == 1, Vec::new()));
                    m.1.extend(data);
                    if last {
                        if let Some((text, all)) = self.message.take() {
                            out.push(if text { Heard::Say(format!("{{e:'text',text:{}}}", quote(&String::from_utf8_lossy(&all)))) } else { Heard::Bytes(all) });
                        }
                    }
                }
                8 => {
                    let code = data.get(..2).map_or(1005, |c| u16::from_be_bytes([c[0], c[1]]));
                    if self.closing.is_none() {
                        let _ = self.line.write(&frame(8, &data));
                    }
                    return Err(format!("{{e:'close',clean:true,code:{code},reason:{}}}", quote(&String::from_utf8_lossy(data.get(2..).unwrap_or(&[])))));
                }
                9 => {
                    let _ = self.line.write(&frame(10, &data));
                }
                _ => {}
            }
        }
        if self.got.len() > MESSAGE_MAX || self.message.as_ref().is_some_and(|m| m.1.len() > MESSAGE_MAX) {
            return Err(String::from("{e:'close',code:1009}"));
        }
        Ok(())
    }

    fn chunks(&mut self, out: &mut Vec<Heard>) -> Result<(), String> {
        let Kind::Events { chunk } = &mut self.kind else { return Ok(()) };
        let Some(left) = chunk else {
            if !self.got.is_empty() {
                out.push(Heard::Bytes(core::mem::take(&mut self.got)));
            }
            return Ok(());
        };
        let mut all = Vec::new();
        let mut over = false;
        loop {
            if *left > 0 {
                let n = self.got.len().min(*left);
                all.extend(self.got.drain(..n));
                *left -= n;
                if *left > 0 {
                    break;
                }
            }
            // The size of the next one, after the end of the line of the last.
            let from = if self.got.starts_with(b"\r\n") { 2 } else { 0 };
            let Some(end) = self.got[from..].iter().position(|b| *b == b'\n') else { break };
            let line = String::from_utf8_lossy(&self.got[from..from + end]).into_owned();
            self.got.drain(..=from + end);
            *left = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
            if *left == 0 {
                over = true;
                break;
            }
        }
        if !all.is_empty() {
            out.push(Heard::Bytes(all));
        }
        if over { Err(String::from("{e:'close'}")) } else { Ok(()) }
    }
}

impl Tab {
    /// Does what the scripts asked of a connection.
    pub fn wire(&mut self, c: &Value, net: &Net) {
        let id = c.get("line").as_i64().unwrap_or(0) as u32;
        let what = c.get("do").str();
        if matches!(what, "socket" | "events") {
            match self.connect(what == "socket", c, net) {
                Some(w) => {
                    self.wires.all.insert(id, w);
                }
                None => {
                    self.call(&format!("__page.line({id},{{e:'close'}})"));
                }
            }
            return;
        }
        let raw = c.get("raw").as_i64().map(|n| self.body(n));
        let Some(w) = self.wires.all.get_mut(&id) else { return };
        w.active = now_ms();
        let _ = match what {
            "text" => w.line.write(&frame(1, c.get("text").str().as_bytes())),
            "bytes" => w.line.write(&frame(2, &raw.unwrap_or_default())),
            "close" => {
                let (code, reason) = (c.get("code").as_i64().unwrap_or(1000) as u16, c.get("reason").str());
                let mut data = code.to_be_bytes().to_vec();
                data.extend_from_slice(reason.as_bytes());
                w.closing = Some((code, reason.to_string()));
                w.line.write(&frame(8, &data))
            }
            _ => {
                self.wires.all.remove(&id);
                Ok(true)
            }
        };
    }

    fn connect(&self, socket: bool, c: &Value, net: &Net) -> Option<Wire> {
        let url = c.get("url").str();
        let site = net::origin(url);
        let rest = url.get(site.len()..).unwrap_or("").split('#').next().unwrap_or("");
        let path = if rest.starts_with('/') { rest.to_string() } else { format!("/{rest}") };
        let host = site.split("://").nth(1)?;
        let own = net::origin(&self.url);
        let mut head = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {}\r\nOrigin: {own}\r\nAccept-Language: {}\r\nCache-Control: no-cache\r\nPragma: no-cache\r\n", net.agent, net.languages);
        if socket || site == own || c.get("credentials").as_bool() == Some(true) {
            if let Some(k) = net.cookies(url) {
                head += &format!("Cookie: {k}\r\n");
            }
        }
        if socket {
            let mut key = [0; 16];
            justrt::line::random(&mut key);
            head += &format!("Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {}\r\n", base64(&key));
            let p = c.get("protocols").str();
            if !p.is_empty() {
                head += &format!("Sec-WebSocket-Protocol: {}\r\n", p.replace(['\r', '\n'], ""));
            }
        } else {
            head += "Accept: text/event-stream\r\n";
            let last = c.get("last").str();
            if !last.is_empty() {
                head += &format!("Last-Event-ID: {}\r\n", last.replace(['\r', '\n'], ""));
            }
        }
        head += "\r\n";
        let now = now_ms();
        Some(Wire {
            line: Line::open(site).ok()?,
            kind: if socket { Kind::Socket } else { Kind::Events { chunk: None } },
            hello: head.into_bytes(),
            open: false,
            got: Vec::new(),
            message: None,
            closing: None,
            since: now,
            active: now,
            url: String::from(url),
        })
    }

    /// Takes what came on the open connections.
    pub fn listen(&mut self, net: &mut Net) {
        let mut heard: Vec<(u32, Heard)> = Vec::new();
        let mut cookies = Vec::new();
        for (id, w) in &mut self.wires.all {
            let (mut out, mut set) = (Vec::new(), Vec::new());
            let end = w.turn(&mut out, &mut set).err();
            heard.extend(out.into_iter().map(|h| (*id, h)));
            heard.extend(end.map(|e| (*id, Heard::End(e))));
            cookies.extend(set.into_iter().map(|c| (w.url.clone(), c)));
        }
        for (url, c) in cookies {
            net.set_cookie(&url, &c);
        }
        for (id, h) in heard {
            let what = match h {
                Heard::Say(s) => s,
                Heard::Bytes(b) => {
                    if !self.js.as_mut().is_some_and(|js| js.put(&b)) {
                        continue;
                    }
                    String::from("{e:'bytes'}")
                }
                Heard::End(s) => {
                    self.wires.all.remove(&id);
                    s
                }
            };
            self.call(&format!("__page.line({id},{what})"));
            self.hurry();
        }
    }
}
