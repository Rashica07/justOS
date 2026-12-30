//! Finding peers: trackers over HTTP and UDP, and the DHT.

use crate::{bencode, compact, meta::escape, Addr, Hash};
use alloc::string::String;
use alloc::vec::Vec;

/// How the download is doing, which trackers want to know.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tell {
    pub hash: Hash,
    pub id: Hash,
    pub port: u16,
    pub down: u64,
    pub up: u64,
    pub left: u64,
    /// 0 nothing new, 1 completed, 2 started, 3 stopped (BEP 15's numbers).
    pub event: u8,
}

/// What a tracker answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub peers: Vec<Addr>,
    /// Ask again after so many seconds.
    pub wait: u32,
}

/// The address to ask an HTTP tracker at.
pub fn http_url(tracker: &str, t: &Tell) -> String {
    let event = ["", "&event=completed", "&event=started", "&event=stopped"][t.event as usize & 3];
    alloc::format!(
        "{tracker}{}info_hash={}&peer_id={}&port={}&uploaded={}&downloaded={}&left={}&compact=1&numwant=80{event}",
        if tracker.contains('?') { '&' } else { '?' },
        escape(&t.hash),
        escape(&t.id),
        t.port,
        t.up,
        t.down,
        t.left
    )
}

pub fn http_reply(body: &[u8]) -> Result<Told, String> {
    let (v, _) = bencode::parse(body).ok_or("the tracker's answer is not one")?;
    if let Some(why) = v.get("failure reason").and_then(|w| w.bytes()) {
        return Err(String::from_utf8_lossy(why).into_owned());
    }
    let peers = match v.get("peers") {
        Some(bencode::Value::Bytes(b)) => compact(b),
        Some(l) => l
            .list()
            .iter()
            .filter_map(|p| {
                let ip = ::core::str::from_utf8(p.get("ip")?.bytes()?).ok()?;
                let q: Vec<u8> = ip.split('.').filter_map(|n| n.parse().ok()).collect();
                Some((q.try_into().ok()?, u16::try_from(p.get("port")?.int()?).ok()?))
            })
            .collect(),
        None => Vec::new(),
    };
    let wait = v.get("interval").and_then(|i| i.int()).unwrap_or(1800).clamp(60, 7200) as u32;
    Ok(Told { peers, wait })
}

/// Host and port of a "udp://" tracker.
pub fn udp_host(tracker: &str) -> Option<(&str, u16)> {
    let (host, port) = tracker.strip_prefix("udp://")?.split('/').next()?.rsplit_once(':')?;
    Some((host, port.parse().ok()?))
}

/// The first question to a UDP tracker, which answers with a number to use
/// in the second.
pub fn udp_hello(tx: u32) -> [u8; 16] {
    let mut b = [0; 16];
    b[..8].copy_from_slice(&0x417_2710_1980u64.to_be_bytes());
    b[12..].copy_from_slice(&tx.to_be_bytes());
    b
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The number in the answer to [`udp_hello`].
pub fn udp_welcome(b: &[u8], tx: u32) -> Option<u64> {
    (u32_at(b, 0)? == 0 && u32_at(b, 4)? == tx).then_some(())?;
    Some(u64::from_be_bytes(b.get(8..16)?.try_into().ok()?))
}

pub fn udp_ask(conn: u64, tx: u32, key: u32, t: &Tell) -> Vec<u8> {
    let mut b = Vec::with_capacity(98);
    b.extend_from_slice(&conn.to_be_bytes());
    b.extend_from_slice(&1u32.to_be_bytes());
    b.extend_from_slice(&tx.to_be_bytes());
    b.extend_from_slice(&t.hash);
    b.extend_from_slice(&t.id);
    for n in [t.down, t.left, t.up] {
        b.extend_from_slice(&n.to_be_bytes());
    }
    b.extend_from_slice(&(t.event as u32).to_be_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&key.to_be_bytes());
    b.extend_from_slice(&80u32.to_be_bytes());
    b.extend_from_slice(&t.port.to_be_bytes());
    b
}

pub fn udp_reply(b: &[u8], tx: u32) -> Option<Told> {
    (u32_at(b, 0)? == 1 && u32_at(b, 4)? == tx).then_some(())?;
    Some(Told { wait: u32_at(b, 8)?.clamp(60, 7200), peers: compact(b.get(20..)?) })
}

// ---- The DHT ----------------------------------------------------------

/// Where the DHT is entered.
pub const DOORS: [(&str, u16); 3] = [("router.bittorrent.com", 6881), ("dht.transmissionbt.com", 6881), ("router.utorrent.com", 6881)];

/// A question to a node: who has `hash`? "ro" says we answer none
/// ourselves (BEP 43).
pub fn dht_ask(id: &Hash, hash: &Hash, tx: u16) -> Vec<u8> {
    let mut b = b"d1:ad2:id20:".to_vec();
    b.extend_from_slice(id);
    b.extend_from_slice(b"9:info_hash20:");
    b.extend_from_slice(hash);
    b.extend_from_slice(b"e1:q9:get_peers2:roi1e1:t2:");
    b.extend_from_slice(&tx.to_be_bytes());
    b.extend_from_slice(b"1:y1:qe");
    b
}

/// A search in the DHT: ever closer to the torrent's name.
pub struct Lookup {
    hash: Hash,
    /// Nodes: distance, address, asked already.
    nodes: Vec<(Hash, Addr, bool)>,
    pub peers: Vec<Addr>,
    asked: usize,
}

/// Nodes asked in one search, at most.
const ASKED: usize = 160;

impl Lookup {
    pub fn new(hash: Hash, doors: &[Addr]) -> Lookup {
        Lookup { hash, nodes: doors.iter().map(|a| ([0xFF; 20], *a, false)).collect(), peers: Vec::new(), asked: 0 }
    }

    /// The nodes to ask now: the closest not asked yet. Empty: over.
    pub fn next(&mut self, n: usize) -> Vec<Addr> {
        if self.asked >= ASKED {
            return Vec::new();
        }
        let v: Vec<Addr> = self.nodes.iter_mut().take(24).filter(|n| !n.2).take(n).map(|n| {
            n.2 = true;
            n.1
        }).collect();
        self.asked += v.len();
        v
    }

    /// A node's answer.
    pub fn answer(&mut self, b: &[u8]) {
        let Some((v, _)) = bencode::parse(b) else { return };
        let Some(r) = v.get("r") else { return };
        for p in r.get("values").map(|l| l.list()).unwrap_or(&[]).iter().filter_map(|p| p.bytes()).filter(|p| p.len() == 6).flat_map(compact) {
            if !self.peers.contains(&p) && self.peers.len() < 400 {
                self.peers.push(p);
            }
        }
        for n in r.get("nodes").and_then(|n| n.bytes()).unwrap_or(&[]).chunks_exact(26).take(16) {
            let mut far = self.hash;
            for (f, x) in far.iter_mut().zip(n) {
                *f ^= x;
            }
            if let Some(&a) = compact(&n[20..]).first() {
                if !self.nodes.iter().any(|x| x.1 == a) {
                    self.nodes.push((far, a, false));
                }
            }
        }
        self.nodes.sort_by_key(|n| n.0);
        self.nodes.truncate(200);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trackers() {
        let t = Tell { hash: [0xAB; 20], id: *b"-JO0200-abcdefghijkl", port: 6881, left: 9, event: 2, ..Tell::default() };
        let u = http_url("http://t/a?k=1", &t);
        assert!(u.starts_with("http://t/a?k=1&info_hash=%AB%AB") && u.contains("&left=9&") && u.ends_with("&event=started"), "{u}");
        let r = http_reply(b"d8:intervali5e5:peers6:\x01\x02\x03\x04\x1a\xe1e").unwrap();
        assert_eq!((r.wait, r.peers.as_slice()), (60, &[([1, 2, 3, 4], 6881)][..]));
        let r = http_reply(b"d5:peersld2:ip7:1.2.3.44:porti7eed2:ip3:::14:porti7eeee").unwrap();
        assert_eq!(r.peers, [([1, 2, 3, 4], 7)]);
        assert_eq!(http_reply(b"d14:failure reason3:whye").unwrap_err(), "why");
        assert!(http_reply(b"<html>").is_err());
        assert_eq!(udp_host("udp://a.b:80/announce"), Some(("a.b", 80)));
        assert_eq!(udp_ask(1, 2, 3, &t).len(), 98);
        assert_eq!(udp_welcome(&[0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 9], 5), Some(9));
        assert!(udp_welcome(&[0; 9], 0).is_none());
        let mut b = [0u8; 26];
        (b[3], b[7], b[11]) = (1, 5, 200);
        b[20..].copy_from_slice(&[9, 8, 7, 6, 0, 80]);
        assert_eq!(udp_reply(&b, 5), Some(Told { peers: [([9, 8, 7, 6], 80)].to_vec(), wait: 200 }));
        assert!(udp_reply(&b, 6).is_none());
    }

    #[test]
    fn the_dht_gets_closer() {
        // A made-up DHT: node n knows n/2, and only node 1 has peers.
        let mut l = Lookup::new([0; 20], &[([10, 0, 0, 1], 64)]);
        let mut asked = 0;
        loop {
            let v = l.next(8);
            if v.is_empty() {
                break;
            }
            for (_, port) in v {
                asked += 1;
                let mut r = b"d1:rd".to_vec();
                if port > 1 {
                    let mut n = [0u8; 26];
                    n[19] = (port / 2) as u8;
                    n[20..].copy_from_slice(&[10, 0, 0, 1, 0, (port / 2) as u8]);
                    r.extend_from_slice(b"5:nodes26:");
                    r.extend_from_slice(&n);
                } else {
                    r.extend_from_slice(b"6:valuesl6:\x01\x02\x03\x04\x00\x09e");
                }
                r.extend_from_slice(b"e1:y1:re");
                l.answer(&r);
            }
        }
        assert_eq!((asked, l.peers.as_slice()), (7, &[([1, 2, 3, 4], 9)][..]));
        assert!(bencode::parse(&dht_ask(&[1; 20], &[2; 20], 7)).is_some_and(|(v, n)| n == dht_ask(&[1; 20], &[2; 20], 7).len() && v.get("ro").is_some()));
    }
}
