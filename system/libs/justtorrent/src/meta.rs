//! Torrent files and magnet links.

use crate::{bencode, sha1, Addr, Hash};
use alloc::string::String;
use alloc::vec::Vec;

/// A file of the torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its path under the download folder, "name/folder/file": made safe
    /// (no "..", no empty parts).
    pub path: String,
    pub len: u64,
    /// Where it starts in the torrent's bytes.
    pub at: u64,
    /// Zeros between files, which are not kept (BEP 47).
    pub pad: bool,
}

/// What a torrent holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub hash: Hash,
    pub name: String,
    pub piece_len: u32,
    pub pieces: Vec<Hash>,
    pub files: Vec<File>,
    pub total: u64,
    /// Peers only from the trackers (BEP 27).
    pub private: bool,
    /// More than one file, in a folder with the torrent's name.
    pub folder: bool,
}

/// Where to look for a torrent, from its file or its magnet link.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub hash: Hash,
    pub name: String,
    pub trackers: Vec<String>,
    /// Web servers that have the files too (BEP 19).
    pub web: Vec<String>,
    pub peers: Vec<Addr>,
}

/// A part of a path that stays inside its folder on any disk.
fn part(b: &[u8]) -> String {
    let s: String = String::from_utf8_lossy(b).chars().map(|c| if c < ' ' || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{7f}') { '_' } else { c }).collect();
    let mut s = String::from(s.trim());
    while s.len() > 200 {
        s.pop();
    }
    if s.is_empty() || s == "." || s == ".." {
        s = String::from("_");
    }
    s
}

impl Meta {
    /// Reads the description alone (the "info" dictionary's bytes).
    pub fn from_info(raw: &[u8]) -> Option<Meta> {
        let (info, n) = bencode::parse(raw)?;
        if n != raw.len() {
            return None;
        }
        let name = part(info.get("name.utf-8").or_else(|| info.get("name"))?.bytes()?);
        let piece_len = u32::try_from(info.get("piece length")?.int()?).ok()?;
        // Up to 64 MiB: a piece is kept in memory until it is whole.
        if !(1024..=64 << 20).contains(&piece_len) {
            return None;
        }
        let hashes = info.get("pieces")?.bytes()?;
        if hashes.len() % 20 != 0 {
            return None;
        }
        let pieces: Vec<Hash> = hashes.chunks_exact(20).filter_map(|c| c.try_into().ok()).collect();
        let mut files: Vec<File> = Vec::new();
        let mut at = 0u64;
        let folder = info.get("files").is_some();
        if let Some(list) = info.get("files") {
            for f in list.list() {
                let len = u64::try_from(f.get("length")?.int()?).ok()?;
                let mut path = name.clone();
                for p in f.get("path.utf-8").or_else(|| f.get("path"))?.list() {
                    path.push('/');
                    path.push_str(&part(p.bytes()?));
                }
                let pad = f.get("attr").and_then(|a| a.bytes()).is_some_and(|a| a.contains(&b'p'));
                files.push(File { path, len, at, pad });
                at = at.checked_add(len)?;
            }
        } else {
            let len = u64::try_from(info.get("length")?.int()?).ok()?;
            files.push(File { path: name.clone(), len, at: 0, pad: false });
            at = len;
        }
        // Two files never share a path: the second would overwrite the first.
        let mut names: Vec<&str> = files.iter().filter(|f| !f.pad).map(|f| f.path.as_str()).collect();
        names.sort_unstable();
        if names.windows(2).any(|w| w[0] == w[1]) || files.is_empty() || at == 0 || pieces.len() as u64 != at.div_ceil(piece_len as u64) {
            return None;
        }
        let private = info.get("private").and_then(|p| p.int()) == Some(1);
        Some(Meta { hash: sha1(raw), name, piece_len, pieces, files, total: at, private, folder })
    }

    /// A piece's length: the last one is shorter.
    pub fn len_of(&self, piece: u32) -> u32 {
        (self.total - (piece as u64 * self.piece_len as u64).min(self.total)).min(self.piece_len as u64) as u32
    }

    /// The parts of files that `len` bytes at `at` fall in: (file, where in
    /// the file, how many).
    pub fn spans(&self, at: u64, len: u64) -> Vec<(usize, u64, u64)> {
        let first = self.files.partition_point(|f| f.at + f.len <= at);
        let mut out = Vec::new();
        let (mut at, end) = (at, at + len);
        for (i, f) in self.files.iter().enumerate().skip(first) {
            if at >= end {
                break;
            }
            let n = (f.at + f.len).min(end) - at;
            if n > 0 {
                out.push((i, at - f.at, n));
                at += n;
            }
        }
        out
    }
}

/// Reads a torrent file: its description, where to look, and the bytes of
/// the "info" dictionary.
pub fn parse(file: &[u8]) -> Option<(Meta, Source, Vec<u8>)> {
    let (v, _) = bencode::parse(file)?;
    let bencode::Value::Dict(_, raw) = v.get("info")? else { return None };
    let meta = Meta::from_info(raw)?;
    let text = |b: &bencode::Value<'_>| b.bytes().and_then(|b| ::core::str::from_utf8(b).ok()).map(String::from);
    let mut s = Source { hash: meta.hash, name: meta.name.clone(), ..Source::default() };
    let tiers = v.get("announce-list").map(|l| l.list().iter().flat_map(|t| t.list().iter().filter_map(text)).collect::<Vec<_>>()).unwrap_or_default();
    for t in v.get("announce").and_then(text).into_iter().chain(tiers) {
        if !s.trackers.contains(&t) {
            s.trackers.push(t);
        }
    }
    if let Some(w) = v.get("url-list") {
        s.web = text(w).into_iter().chain(w.list().iter().filter_map(text)).filter(|u| u.starts_with("http")).collect();
    }
    Some((meta, s, raw.to_vec()))
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let code = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        match (b[i], code) {
            (_, Some(c)) => {
                out.push(c);
                i += 2;
            }
            (b'+', _) => out.push(b' '),
            (c, _) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Everything but letters, digits and "-_.~" as %XX.
pub fn escape(b: &[u8]) -> String {
    let mut s = String::new();
    for &c in b {
        if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) {
            s.push(c as char);
        } else {
            s.push_str(&alloc::format!("%{c:02X}"));
        }
    }
    s
}

fn hash(s: &str) -> Option<Hash> {
    let mut h = [0u8; 20];
    if s.len() == 40 && s.is_ascii() {
        for (i, x) in h.iter_mut().enumerate() {
            *x = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
        }
        return Some(h);
    }
    if s.len() != 32 {
        return None;
    }
    // Base 32: 8 letters are 5 bytes.
    for (chunk, out) in s.as_bytes().chunks(8).zip(h.chunks_mut(5)) {
        let mut n = 0u64;
        for c in chunk {
            n = n << 5
                | match c.to_ascii_uppercase() {
                    c @ b'A'..=b'Z' => (c - b'A') as u64,
                    c @ b'2'..=b'7' => (c - b'2') as u64 + 26,
                    _ => return None,
                };
        }
        out.copy_from_slice(&n.to_be_bytes()[3..]);
    }
    Some(h)
}

/// Reads a magnet link.
pub fn magnet(link: &str) -> Option<Source> {
    let mut s = Source::default();
    let mut found = false;
    let query = link.trim().get(8..).filter(|_| link.trim()[..8].eq_ignore_ascii_case("magnet:?"))?;
    for (k, v) in query.split('&').filter_map(|p| p.split_once('=')) {
        let v = unescape(v);
        match k {
            "xt" if v.len() > 9 && v.is_ascii() && v[..9].eq_ignore_ascii_case("urn:btih:") => {
                s.hash = hash(&v[9..])?;
                found = true;
            }
            "dn" => s.name = part(v.as_bytes()),
            "tr" if !s.trackers.contains(&v) => s.trackers.push(v),
            "ws" if v.starts_with("http") => s.web.push(v),
            "x.pe" => {
                if let Some((ip, port)) = v.rsplit_once(':') {
                    let q: Vec<u8> = ip.split('.').filter_map(|n| n.parse().ok()).collect();
                    if let (Ok(ip), Ok(port)) = (q.try_into(), port.parse()) {
                        s.peers.push((ip, port));
                    }
                }
            }
            _ => {}
        }
    }
    if s.name.is_empty() {
        s.name = crate::hex(&s.hash);
    }
    found.then_some(s)
}

impl Source {
    /// The magnet link that leads here.
    pub fn magnet(&self) -> String {
        let mut m = alloc::format!("magnet:?xt=urn:btih:{}&dn={}", crate::hex(&self.hash), escape(self.name.as_bytes()));
        for t in &self.trackers {
            m.push_str("&tr=");
            m.push_str(&escape(t.as_bytes()));
        }
        for w in &self.web {
            m.push_str("&ws=");
            m.push_str(&escape(w.as_bytes()));
        }
        m
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use alloc::format;
    use alloc::vec;

    /// A torrent of two files with a padding one between them.
    pub fn sample(data: &[u8], piece: usize) -> Vec<u8> {
        let mut info = format!("d5:filesld6:lengthi{}e4:pathl1:a5:x.bineed4:attr1:p6:lengthi100e4:pathl4:.pad3:100eed6:lengthi{}e4:pathl2:..5:y.bineee4:name4:demo12:piece lengthi{piece}e6:pieces", 1000, data.len() - 1100).into_bytes();
        let hashes: Vec<u8> = data.chunks(piece).flat_map(sha1).collect();
        bencode::put(&mut info, &hashes);
        info.push(b'e');
        info
    }

    #[test]
    fn torrent_files() {
        let data = vec![0u8; 50_000];
        let info = sample(&data, 16384);
        let mut file = b"d8:announce9:http://t/13:announce-listll9:http://t/el9:udp://u:1ee4:info".to_vec();
        file.extend_from_slice(&info);
        file.extend_from_slice(b"8:url-list9:https://we");
        let (m, s, raw) = parse(&file).unwrap();
        assert_eq!((m.pieces.len(), m.total, m.len_of(3), m.folder), (4, 50_000, 50_000 - 3 * 16384, true));
        assert_eq!(m.files[0].path, "demo/a/x.bin");
        assert_eq!(m.files[2].path, "demo/_/y.bin");
        assert!(m.files[1].pad);
        assert_eq!((s.trackers.len(), s.web.len()), (2, 1));
        assert_eq!(raw, info);
        assert_eq!(m.spans(900, 300), [(0, 900, 100), (1, 0, 100), (2, 0, 100)]);
        // Cut or changed anywhere it never breaks.
        for i in 0..file.len() {
            let _ = parse(&file[..i]);
            let mut f = file.clone();
            f[i] ^= 0x15;
            let _ = parse(&f);
        }
    }

    #[test]
    fn magnet_links() {
        let s = magnet("magnet:?xt=urn:btih:0123456789abcdef0123456789ABCDEF01234567&dn=A+b%2Fc&tr=udp%3A%2F%2Ft%3A80&x.pe=1.2.3.4:5").unwrap();
        assert_eq!((s.hash[0], s.hash[19], s.name.as_str(), s.trackers[0].as_str()), (0x01, 0x67, "A b_c", "udp://t:80"));
        assert_eq!(s.peers, [([1, 2, 3, 4], 5)]);
        let again = magnet(&s.magnet()).unwrap();
        assert_eq!((again.hash, again.trackers), (s.hash, s.trackers));
        assert_eq!(magnet("magnet:?xt=urn:btih:AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH").unwrap().hash, s.hash);
        for bad in ["", "magnet:", "magnet:?dn=x", "magnet:?xt=urn:btih:12", "http://x", "magnét:?xt=1", "magnet:?xt=urn:btihàààààà"] {
            assert!(magnet(bad).is_none(), "{bad}");
        }
    }
}
