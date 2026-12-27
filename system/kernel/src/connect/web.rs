//! JustOS Link in a browser: the computer itself serves the client, on the
//! same port the app connects to. A request starts with `GET `, which as a
//! frame length is far past the largest frame, so the two can't be mixed up.
//! `GET /` is the page (web.html, everything in one file); `GET /ws` is a
//! WebSocket carrying the same bytes the app would send over TCP, so pairing
//! and encryption are the app's ([`super`]).
//!
//! The page comes over plain HTTP from the computer, on the user's own
//! network. Only requests addressed to an IP address are answered, and a
//! WebSocket only from that very page: a page on the Internet can't reach
//! in through the browser.

use crate::net::tcp;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const PAGE: &str = include_str!("web.html");
/// The longest request read.
const MAX_REQUEST: usize = 8 * 1024;
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Answers the request that starts with `head`. True when it became a
/// WebSocket: `head` then holds what came after the request.
pub fn accept(conn: tcp::Conn, head: &mut Vec<u8>) -> bool {
    let end = crate::time::uptime_ms() + 10_000;
    let mut tmp = [0u8; 2048];
    let len = loop {
        if let Some(i) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if head.len() > MAX_REQUEST || crate::time::uptime_ms() > end {
            return false;
        }
        match tcp::recv(conn, &mut tmp, 500) {
            Ok(0) => return false,
            Ok(n) => head.extend_from_slice(&tmp[..n]),
            Err("timed out") => {}
            Err(_) => return false,
        }
    };
    let request = String::from_utf8_lossy(&head[..len]).into_owned();
    head.drain(..len);
    let path = request.split(' ').nth(1).unwrap_or("").split('?').next().unwrap_or("");
    let header = |name: &str| {
        request
            .lines()
            .skip(1)
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
    };
    let host = header("host").unwrap_or("");
    if !is_address(host) {
        respond(conn, "403 Forbidden", "Open Link by the computer's IP address.\n");
        return false;
    }
    match path {
        "/" => {
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
                 Cache-Control: no-store\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n\
                 X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
                PAGE.len()
            );
            if tcp::send(conn, reply.as_bytes(), 10_000).is_ok() {
                let _ = tcp::send(conn, PAGE.as_bytes(), 15_000);
            }
            false
        }
        "/ws" => {
            let same_page = header("origin").and_then(|o| o.strip_prefix("http://")) == Some(host);
            let upgrade = header("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket"));
            let key = header("sec-websocket-key").unwrap_or("");
            if !same_page || !upgrade || key.is_empty() || key.len() > 64 {
                respond(conn, "403 Forbidden", "No.\n");
                return false;
            }
            let accept = base64(&sha1(format!("{key}{GUID}").as_bytes()));
            let reply = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
            );
            tcp::send(conn, reply.as_bytes(), 10_000).is_ok()
        }
        _ => {
            respond(conn, "404 Not Found", "Nothing here.\n");
            false
        }
    }
}

fn respond(conn: tcp::Conn, status: &str, text: &str) {
    let reply = format!("HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    let _ = tcp::send(conn, reply.as_bytes(), 5_000);
}

/// An IPv4 address, with or without a port.
fn is_address(host: &str) -> bool {
    let (ip, port) = host.split_once(':').unwrap_or((host, "80"));
    port.parse::<u16>().is_ok() && ip.split('.').count() == 4 && ip.split('.').all(|p| p.parse::<u8>().is_ok())
}

// ---------------------------------------------------------------------------
// WebSocket frames (RFC 6455).

/// What a WebSocket said.
pub enum Event {
    /// Part of the byte stream.
    Data(Vec<u8>),
    /// A ping, to answer with this.
    Ping(Vec<u8>),
    Close,
}

/// The next whole frame in `raw`, taken out of it. `max` bounds its size.
pub fn take(raw: &mut Vec<u8>, max: usize) -> Result<Option<Event>, &'static str> {
    if raw.len() < 2 {
        return Ok(None);
    }
    // A browser always masks what it sends.
    if raw[1] & 0x80 == 0 || raw[0] & 0x70 != 0 {
        return Err("bad websocket frame");
    }
    let (len, at) = match raw[1] & 0x7F {
        126 if raw.len() >= 4 => (u16::from_be_bytes([raw[2], raw[3]]) as u64, 4),
        127 if raw.len() >= 10 => (u64::from_be_bytes(raw[2..10].try_into().unwrap()), 10),
        126 | 127 => return Ok(None),
        n => (n as u64, 2),
    };
    if len > max as u64 {
        return Err("websocket frame too big");
    }
    let start = at + 4;
    let end = start + len as usize;
    if raw.len() < end {
        return Ok(None);
    }
    let mask = [raw[at], raw[at + 1], raw[at + 2], raw[at + 3]];
    let op = raw[0] & 0x0F;
    let data: Vec<u8> = raw[start..end].iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect();
    raw.drain(..end);
    Ok(Some(match op {
        0..=2 => Event::Data(data),
        8 => Event::Close,
        9 => Event::Ping(data),
        10 => Event::Data(Vec::new()),
        _ => return Err("bad websocket frame"),
    }))
}

/// `data` in one unmasked frame of kind `op` (2 binary, 10 pong).
pub fn frame(op: u8, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 10);
    out.push(0x80 | op);
    match data.len() {
        n if n < 126 => out.push(n as u8),
        n if n <= 0xFFFF => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(data);
    out
}

// ---------------------------------------------------------------------------
// The handshake's hash. SHA-1 is what WebSocket asks for; nothing secret
// rests on it.

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(v);
        }
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    s
}
