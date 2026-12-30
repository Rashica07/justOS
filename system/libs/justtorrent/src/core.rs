//! The exchange with the peers of one torrent: bytes that arrived go in
//! ([`Core::input`]), bytes to send come out ([`Core::out`]), and what
//! happened comes back as [`Event`]s. Nothing here waits or touches a disk.

use crate::meta::Meta;
use crate::{bencode, compact, sha1, Addr, Hash};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;

/// What is asked for at a time.
pub const BLOCK: u32 = 16 * 1024;
/// The longest message taken.
const LONGEST: usize = 1 << 20;
/// The longest torrent description taken from peers.
const LONGEST_INFO: usize = 16 << 20;
/// Pieces not whole yet stay in memory: about this many bytes of them.
const ROOM: u64 = 48 << 20;
/// Peers we send to at once.
const UPLOADS: usize = 8;
/// Bytes waiting to be sent to a peer before more are read for it.
const OUT_FULL: usize = 256 * 1024;
const PROTOCOL: &[u8; 20] = b"\x13BitTorrent protocol";
/// Our numbers for the extension messages (BEP 10).
const OUR_META: u8 = 1;
const OUR_PEX: u8 = 2;

const CHOKE: u8 = 0;
const UNCHOKE: u8 = 1;
const INTERESTED: u8 = 2;
const NOT_INTERESTED: u8 = 3;
const HAVE: u8 = 4;
const BITFIELD: u8 = 5;
const REQUEST: u8 = 6;
const PIECE: u8 = 7;
const CANCEL: u8 = 8;
const EXTENDED: u8 = 20;

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// The description came from the peers: these bytes ([`Core::describe`]
    /// is still to be called with it).
    Info(Vec<u8>),
    /// A piece is whole and right: to be written.
    Piece(u32, Vec<u8>),
    /// Other peers, told by one.
    Peers(Vec<Addr>),
    /// This peer is to be disconnected.
    Drop(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Is {
    Missing,
    /// Some of its blocks came or were asked for.
    Started,
    /// A web server is giving it.
    Web,
    Here,
}

struct Part {
    data: Vec<u8>,
    got: Vec<bool>,
    /// How many peers each block was asked to.
    asked: Vec<u8>,
    from: Vec<u64>,
}

struct Peer {
    inb: Vec<u8>,
    out: Vec<u8>,
    greeted: bool,
    /// They do not send to us now.
    choked: bool,
    interested: bool,
    /// We do not send to them now.
    choking: bool,
    wants: bool,
    has: Vec<bool>,
    count: usize,
    /// Its bitfield and pieces from before the description was known.
    early: (Vec<u8>, Vec<u32>),
    asked: Vec<(u32, u32)>,
    queue: VecDeque<(u32, u32, u32)>,
    /// Their number for the description's messages, and its size.
    meta: Option<(u8, usize)>,
    meta_asked: Option<(usize, u64)>,
    /// Bytes this second, and the speed (bytes a second, smoothed).
    now: u64,
    speed: u64,
    heard: u64,
    block_at: u64,
    said: u64,
    strikes: u8,
    dead: bool,
}

/// One torrent and its peers.
pub struct Core {
    hash: Hash,
    id: Hash,
    meta: Option<Meta>,
    info: Vec<u8>,
    info_parts: Vec<Option<Vec<u8>>>,
    info_size: usize,
    /// The description came whole from the peers.
    info_told: bool,
    is: Vec<Is>,
    here: usize,
    /// How many peers have each piece.
    common: Vec<u16>,
    parts: BTreeMap<u32, Part>,
    /// Pieces web servers gave wrong, and how often: a file changed there.
    web_bad: BTreeMap<u32, u8>,
    peers: BTreeMap<u64, Peer>,
    dice: u32,
    second: u64,
    pub down: u64,
    pub up: u64,
}

fn put(out: &mut Vec<u8>, kind: u8, body: &[&[u8]]) {
    let n = 1 + body.iter().map(|b| b.len()).sum::<usize>();
    out.extend_from_slice(&(n as u32).to_be_bytes());
    out.push(kind);
    for b in body {
        out.extend_from_slice(b);
    }
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(4 * i..4 * i + 4)?.try_into().ok()?))
}

impl Core {
    pub fn new(hash: Hash, id: Hash) -> Core {
        let dice = u32::from_le_bytes([id[16], id[17], id[18], id[19]]) | 1;
        Core {
            hash,
            id,
            meta: None,
            info: Vec::new(),
            info_parts: Vec::new(),
            info_size: 0,
            info_told: false,
            is: Vec::new(),
            here: 0,
            common: Vec::new(),
            parts: BTreeMap::new(),
            web_bad: BTreeMap::new(),
            peers: BTreeMap::new(),
            dice,
            second: 0,
            down: 0,
            up: 0,
        }
    }

    /// The description is known: its bytes, and the pieces there already.
    pub fn describe(&mut self, meta: Meta, info: Vec<u8>, here: &[bool]) {
        let n = meta.pieces.len();
        self.is = (0..n).map(|i| if here.get(i) == Some(&true) { Is::Here } else { Is::Missing }).collect();
        self.here = self.is.iter().filter(|s| **s == Is::Here).count();
        self.common = vec![0; n];
        self.meta = Some(meta);
        self.info = info;
        self.info_parts = Vec::new();
        self.info_told = true;
        for p in self.peers.values_mut() {
            p.has = vec![false; n];
            let (field, pieces) = ::core::mem::take(&mut p.early);
            for i in (0..n).filter(|&i| field.get(i / 8).is_some_and(|b| b & (0x80 >> (i % 8)) != 0) || pieces.contains(&(i as u32))) {
                p.has[i] = true;
                p.count += 1;
                self.common[i] = self.common[i].saturating_add(1);
            }
            // Too late for a bitfield, which only comes first: each piece.
            if p.greeted {
                for (i, _) in self.is.iter().enumerate().filter(|(_, s)| **s == Is::Here) {
                    put(&mut p.out, HAVE, &[&(i as u32).to_be_bytes()]);
                }
            }
        }
    }

    pub fn meta(&self) -> Option<&Meta> {
        self.meta.as_ref()
    }

    /// The pieces there, one bit each, as a bitfield message has them.
    pub fn bits(&self) -> Vec<u8> {
        let mut b = vec![0u8; self.is.len().div_ceil(8)];
        for (i, _) in self.is.iter().enumerate().filter(|(_, s)| **s == Is::Here) {
            b[i / 8] |= 0x80 >> (i % 8);
        }
        b
    }

    /// Bytes still missing.
    pub fn left(&self) -> u64 {
        let Some(m) = &self.meta else { return u64::MAX };
        self.is.iter().enumerate().filter(|(_, s)| **s != Is::Here).map(|(i, _)| m.len_of(i as u32) as u64).sum()
    }

    pub fn complete(&self) -> bool {
        self.meta.is_some() && self.here == self.is.len()
    }

    /// Peers that greeted, and those with every piece.
    pub fn peers(&self) -> (usize, usize) {
        let n = self.is.len();
        (self.peers.values().filter(|p| p.greeted).count(), self.peers.values().filter(|p| n > 0 && p.count == n).count())
    }

    /// Whether someone is downloading from us.
    pub fn giving(&self) -> bool {
        self.peers.values().any(|p| p.wants)
    }

    fn roll(&mut self) -> u32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        self.dice
    }

    /// A connection to a peer is open: greets it.
    pub fn join(&mut self, who: u64, now: u64) {
        let mut out = PROTOCOL.to_vec();
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0x10, 0, 0]);
        out.extend_from_slice(&self.hash);
        out.extend_from_slice(&self.id);
        let p = Peer {
            inb: Vec::new(),
            out,
            greeted: false,
            choked: true,
            interested: false,
            choking: true,
            wants: false,
            has: vec![false; self.is.len()],
            count: 0,
            early: (Vec::new(), Vec::new()),
            asked: Vec::new(),
            queue: VecDeque::new(),
            meta: None,
            meta_asked: None,
            now: 0,
            speed: 0,
            heard: now,
            block_at: now,
            said: now,
            strikes: 0,
            dead: false,
        };
        self.peers.insert(who, p);
    }

    /// The connection is gone.
    pub fn leave(&mut self, who: u64) {
        let Some(p) = self.peers.remove(&who) else { return };
        for (i, _) in p.has.iter().enumerate().filter(|(_, h)| **h) {
            self.common[i] = self.common[i].saturating_sub(1);
        }
        self.release(&p.asked);
    }

    /// Blocks asked for that will not come from there.
    fn release(&mut self, asked: &[(u32, u32)]) {
        for (piece, block) in asked {
            if let Some(n) = self.parts.get_mut(piece).and_then(|p| p.asked.get_mut(*block as usize)) {
                *n = n.saturating_sub(1);
            }
        }
    }

    /// What is to be sent to a peer: the caller takes out what it sent.
    pub fn out(&mut self, who: u64) -> Option<&mut Vec<u8>> {
        self.peers.get_mut(&who).map(|p| &mut p.out)
    }

    /// Bytes came from a peer.
    pub fn input(&mut self, who: u64, data: &[u8], now: u64) -> Vec<Event> {
        let mut ev = Vec::new();
        let Some(p) = self.peers.get_mut(&who) else { return ev };
        p.heard = now;
        p.inb.extend_from_slice(data);
        let inb = ::core::mem::take(&mut p.inb);
        let mut at = 0;
        let mut good = true;
        if !p.greeted {
            if inb.len() < 68 {
                good = PROTOCOL.starts_with(&inb[..inb.len().min(20)]);
            } else if inb[..20] != PROTOCOL[..] || inb[28..48] != self.hash || inb[48..68] == self.id {
                good = false;
            } else {
                at = 68;
                p.greeted = true;
                if inb[25] & 0x10 != 0 {
                    let mut d = alloc::format!("d1:md11:ut_metadatai{OUR_META}e6:ut_pexi{OUR_PEX}ee").into_bytes();
                    if !self.info.is_empty() {
                        d.extend_from_slice(alloc::format!("13:metadata_sizei{}e", self.info.len()).as_bytes());
                    }
                    d.extend_from_slice(b"1:v11:justOS 0.20e");
                    put(&mut p.out, EXTENDED, &[&[0], &d]);
                }
                if self.here > 0 {
                    let bits = self.bits();
                    if let Some(p) = self.peers.get_mut(&who) {
                        put(&mut p.out, BITFIELD, &[&bits]);
                    }
                }
            }
        }
        while good && self.peers.get(&who).is_some_and(|p| p.greeted) {
            let Some(n) = inb.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize) else { break };
            if n > LONGEST {
                good = false;
                break;
            }
            let Some(m) = inb.get(at + 4..at + 4 + n) else { break };
            at += 4 + n;
            if let Some((kind, body)) = m.split_first() {
                good = self.message(who, *kind, body, now, &mut ev).is_some();
            }
        }
        if let Some(p) = self.peers.get_mut(&who) {
            if good {
                p.inb = inb[at..].to_vec();
            } else {
                p.dead = true;
            }
            if p.dead {
                ev.push(Event::Drop(who));
                return ev;
            }
        }
        self.ask(who, now);
        ev
    }

    /// One message. None: the peer does not speak properly.
    fn message(&mut self, who: u64, kind: u8, b: &[u8], now: u64, ev: &mut Vec<Event>) -> Option<()> {
        let known = self.meta.is_some();
        let n = self.is.len();
        let p = self.peers.get_mut(&who)?;
        match kind {
            CHOKE => {
                p.choked = true;
                let asked = ::core::mem::take(&mut p.asked);
                self.release(&asked);
            }
            UNCHOKE => {
                p.choked = false;
                p.block_at = now;
            }
            INTERESTED => p.wants = true,
            NOT_INTERESTED => p.wants = false,
            HAVE => {
                let i = u32_at(b, 0)?;
                if !known {
                    // More than any torrent has pieces: enough.
                    (p.early.1.len() < 1 << 20).then_some(())?;
                    p.early.1.push(i);
                } else {
                    let has = p.has.get_mut(i as usize)?;
                    if !*has {
                        *has = true;
                        p.count += 1;
                        self.common[i as usize] = self.common[i as usize].saturating_add(1);
                    }
                }
            }
            BITFIELD => {
                if !known {
                    p.early.0 = b.to_vec();
                } else {
                    (b.len() == n.div_ceil(8)).then_some(())?;
                    for i in (0..n).filter(|i| b[i / 8] & (0x80 >> (i % 8)) != 0) {
                        if !p.has[i] {
                            p.has[i] = true;
                            p.count += 1;
                            self.common[i] = self.common[i].saturating_add(1);
                        }
                    }
                }
            }
            REQUEST => {
                let r = (u32_at(b, 0)?, u32_at(b, 1)?, u32_at(b, 2)?);
                let len = self.meta.as_ref()?.len_of(r.0);
                let fits = self.is.get(r.0 as usize) == Some(&Is::Here) && r.2 > 0 && r.2 <= 8 * BLOCK && r.1.checked_add(r.2)? <= len;
                if !p.choking && fits && p.queue.len() < 512 {
                    p.queue.push_back(r);
                }
            }
            CANCEL => {
                let r = (u32_at(b, 0)?, u32_at(b, 1)?, u32_at(b, 2)?);
                p.queue.retain(|q| *q != r);
            }
            PIECE => {
                let (piece, begin) = (u32_at(b, 0)?, u32_at(b, 1)?);
                self.block(who, piece, begin, &b[8..], now, ev);
            }
            EXTENDED => {
                let (kind, b) = b.split_first()?;
                self.extended(who, *kind, b, ev)?;
            }
            // Others (the DHT's port, the fast extension's) say nothing we
            // need.
            _ => {}
        }
        Some(())
    }

    fn block(&mut self, who: u64, piece: u32, begin: u32, data: &[u8], now: u64, ev: &mut Vec<Event>) {
        let Some(m) = &self.meta else { return };
        let len = m.len_of(piece);
        let block = begin / BLOCK;
        let Some(p) = self.peers.get_mut(&who) else { return };
        p.now += data.len() as u64;
        p.block_at = now;
        self.down += data.len() as u64;
        // Only what was asked for.
        let Some(k) = p.asked.iter().position(|a| *a == (piece, block)) else { return };
        p.asked.swap_remove(k);
        if begin % BLOCK != 0 || data.len() as u32 != (len - begin).min(BLOCK) {
            self.release(&[(piece, block)]);
            return;
        }
        let Some(part) = self.parts.get_mut(&piece) else { return };
        let i = block as usize;
        if part.got[i] {
            return;
        }
        part.data[begin as usize..begin as usize + data.len()].copy_from_slice(data);
        part.got[i] = true;
        if !part.from.contains(&who) {
            part.from.push(who);
        }
        if part.asked[i] > 1 {
            let size = data.len() as u32;
            for p in self.peers.values_mut() {
                if let Some(k) = p.asked.iter().position(|a| *a == (piece, block)) {
                    p.asked.swap_remove(k);
                    put(&mut p.out, CANCEL, &[&piece.to_be_bytes(), &begin.to_be_bytes(), &size.to_be_bytes()]);
                }
            }
        }
        if part.got.iter().all(|g| *g) {
            let Some(part) = self.parts.remove(&piece) else { return };
            if !self.whole(piece, part.data, ev) {
                // Whoever gave it alone is out; among more, at the third.
                for who in &part.from {
                    if let Some(p) = self.peers.get_mut(who) {
                        p.strikes += if part.from.len() == 1 { 3 } else { 1 };
                        if p.strikes >= 3 {
                            p.dead = true;
                            ev.push(Event::Drop(*who));
                        }
                    }
                }
            }
        }
    }

    /// Every byte of a piece came: is it the right one?
    fn whole(&mut self, piece: u32, data: Vec<u8>, ev: &mut Vec<Event>) -> bool {
        let Some(m) = &self.meta else { return false };
        let i = piece as usize;
        if data.len() as u32 != m.len_of(piece) || sha1(&data) != m.pieces[i] {
            self.is[i] = Is::Missing;
            return false;
        }
        self.is[i] = Is::Here;
        self.here += 1;
        for p in self.peers.values_mut().filter(|p| p.greeted && !p.has[i]) {
            put(&mut p.out, HAVE, &[&piece.to_be_bytes()]);
        }
        ev.push(Event::Piece(piece, data));
        true
    }

    /// A piece written badly or not at all: it is missing again.
    pub fn lost(&mut self, piece: u32) {
        if self.is.get(piece as usize) == Some(&Is::Here) {
            self.is[piece as usize] = Is::Missing;
            self.here -= 1;
        }
    }

    fn extended(&mut self, who: u64, kind: u8, b: &[u8], ev: &mut Vec<Event>) -> Option<()> {
        let (v, n) = bencode::parse(b)?;
        let p = self.peers.get_mut(&who)?;
        match kind {
            0 => {
                let id = v.get("m").and_then(|m| m.get("ut_metadata")).and_then(|i| i.int()).and_then(|i| u8::try_from(i).ok());
                let size = v.get("metadata_size").and_then(|s| s.int()).and_then(|s| usize::try_from(s).ok()).unwrap_or(0);
                p.meta = id.filter(|i| *i != 0 && size <= LONGEST_INFO).map(|i| (i, size));
            }
            OUR_META => {
                let part = usize::try_from(v.get("piece")?.int()?).ok()?;
                match v.get("msg_type")?.int()? {
                    0 => {
                        let id = p.meta?.0;
                        let from = part.checked_mul(BLOCK as usize)?;
                        // A peer that takes nothing in gets nothing more.
                        if p.out.len() > OUT_FULL {
                            return Some(());
                        }
                        match self.info.get(from..).filter(|r| !r.is_empty()) {
                            Some(rest) => {
                                let head = alloc::format!("d8:msg_typei1e5:piecei{part}e10:total_sizei{}ee", self.info.len());
                                put(&mut p.out, EXTENDED, &[&[id], head.as_bytes(), &rest[..rest.len().min(BLOCK as usize)]]);
                            }
                            None => put(&mut p.out, EXTENDED, &[&[id], alloc::format!("d8:msg_typei2e5:piecei{part}ee").as_bytes()]),
                        }
                    }
                    1 => {
                        p.meta_asked = None;
                        let data = &b[n..];
                        let right = self.info_size.saturating_sub(part.checked_mul(BLOCK as usize)?).min(BLOCK as usize);
                        // Two peers may give the last one: the first counts.
                        if self.info_told {
                            return Some(());
                        }
                        if data.len() == right {
                            *self.info_parts.get_mut(part)? = Some(data.to_vec());
                        }
                        if !self.info_parts.is_empty() && self.info_parts.iter().all(|p| p.is_some()) {
                            let all: Vec<u8> = ::core::mem::take(&mut self.info_parts).into_iter().flatten().flatten().collect();
                            if sha1(&all) == self.hash {
                                self.info_told = true;
                                ev.push(Event::Info(all));
                            }
                        }
                    }
                    // It does not have it (yet).
                    _ => p.meta = None,
                }
            }
            OUR_PEX => {
                let peers = compact(v.get("added").and_then(|a| a.bytes()).unwrap_or(&[]));
                if self.meta.as_ref().is_none_or(|m| !m.private) {
                    ev.push(Event::Peers(peers.into_iter().take(100).collect()));
                }
            }
            _ => {}
        }
        Some(())
    }

    /// Asks a peer for what it can give.
    fn ask(&mut self, who: u64, now: u64) {
        if self.meta.is_none() {
            return self.ask_info(who, now);
        }
        let Some(p) = self.peers.get_mut(&who) else { return };
        if !p.greeted || p.dead {
            return;
        }
        if !p.interested && p.has.iter().zip(&self.is).any(|(h, s)| *h && *s != Is::Here) {
            p.interested = true;
            put(&mut p.out, INTERESTED, &[]);
        }
        if p.choked {
            return;
        }
        // About three seconds of what it gives.
        let line = (p.speed * 3 / BLOCK as u64).clamp(8, 250) as usize;
        // Refilled when half empty: many questions in one packet.
        if p.asked.len() > line / 2 {
            return;
        }
        while self.peers.get(&who).is_some_and(|p| p.asked.len() < line) {
            let Some((piece, block)) = self.choose(who) else { break };
            let Some(m) = &self.meta else { return };
            let begin = block * BLOCK;
            let len = (m.len_of(piece) - begin).min(BLOCK);
            let Some(p) = self.peers.get_mut(&who) else { return };
            if p.asked.is_empty() {
                p.block_at = now;
            }
            p.asked.push((piece, block));
            put(&mut p.out, REQUEST, &[&piece.to_be_bytes(), &begin.to_be_bytes(), &len.to_be_bytes()]);
            if let Some(part) = self.parts.get_mut(&piece) {
                part.asked[block as usize] += 1;
            }
        }
    }

    /// The next block to ask a peer for: of a piece already started; else
    /// of the rarest one it has; else, when every block was asked for, one
    /// another peer is slow to give.
    fn choose(&mut self, who: u64) -> Option<(u32, u32)> {
        let start = self.roll() as usize;
        let p = self.peers.get(&who)?;
        for (&piece, part) in self.parts.iter().filter(|(i, _)| p.has[**i as usize]) {
            if let Some(b) = (0..part.got.len()).find(|&b| !part.got[b] && part.asked[b] == 0) {
                return Some((piece, b as u32));
            }
        }
        let n = self.is.len();
        let m = self.meta.as_ref()?;
        if self.parts.len() < (ROOM / m.piece_len as u64).clamp(2, 256) as usize {
            let best = (0..n).map(|k| (k + start) % n).filter(|&i| p.has[i] && self.is[i] == Is::Missing).min_by_key(|&i| self.common[i]);
            if let Some(i) = best {
                let len = m.len_of(i as u32);
                let blocks = len.div_ceil(BLOCK) as usize;
                self.is[i] = Is::Started;
                self.parts.insert(i as u32, Part { data: vec![0; len as usize], got: vec![false; blocks], asked: vec![0; blocks], from: Vec::new() });
                return Some((i as u32, 0));
            }
        }
        if self.is.contains(&Is::Missing) {
            return None;
        }
        for (&piece, part) in self.parts.iter().filter(|(i, _)| p.has[**i as usize]) {
            if let Some(b) = (0..part.got.len()).find(|&b| !part.got[b] && part.asked[b] < 3 && !p.asked.contains(&(piece, b as u32))) {
                return Some((piece, b as u32));
            }
        }
        None
    }

    /// Asks a peer for a part of the description.
    fn ask_info(&mut self, who: u64, now: u64) {
        let Some(p) = self.peers.get(&who) else { return };
        let Some((id, size)) = p.meta.filter(|m| m.1 > 0) else { return };
        if p.meta_asked.is_some() || self.info_told {
            return;
        }
        if self.info_parts.is_empty() || (size != self.info_size && self.info_parts.iter().all(|p| p.is_none())) {
            self.info_size = size;
            self.info_parts = vec![None; size.div_ceil(BLOCK as usize)];
        }
        if size != self.info_size {
            return;
        }
        let taken: Vec<usize> = self.peers.values().filter_map(|p| p.meta_asked.map(|m| m.0)).collect();
        let missing = || self.info_parts.iter().enumerate().filter(|(_, p)| p.is_none()).map(|(i, _)| i);
        let Some(part) = missing().find(|i| !taken.contains(i)).or_else(|| missing().next()) else { return };
        if let Some(p) = self.peers.get_mut(&who) {
            p.meta_asked = Some((part, now));
            put(&mut p.out, EXTENDED, &[&[id], alloc::format!("d8:msg_typei0e5:piecei{part}ee").as_bytes()]);
        }
    }

    /// The next block a peer wants, to be read and handed to [`Core::give`].
    pub fn wanted(&mut self) -> Option<(u64, u32, u32, u32)> {
        self.peers.iter_mut().find_map(|(who, p)| if p.out.len() < OUT_FULL { p.queue.pop_front().map(|(i, b, n)| (*who, i, b, n)) } else { None })
    }

    pub fn give(&mut self, who: u64, piece: u32, begin: u32, data: &[u8], now: u64) {
        if let Some(p) = self.peers.get_mut(&who) {
            put(&mut p.out, PIECE, &[&piece.to_be_bytes(), &begin.to_be_bytes(), data]);
            p.said = now;
            self.up += data.len() as u64;
        }
    }

    /// Missing pieces for a web server to give: the first, and how many in
    /// a row (up to `most` bytes).
    pub fn web(&mut self, most: u64) -> Option<(u32, u32)> {
        let m = self.meta.as_ref()?;
        let free = |i: usize| self.is[i] == Is::Missing && self.web_bad.get(&(i as u32)).is_none_or(|n| *n < 2);
        let first = (0..self.is.len()).find(|i| free(*i))?;
        let row = (first..self.is.len()).take_while(|i| free(*i)).count().min((most / m.piece_len as u64).max(1) as usize);
        self.is[first..first + row].fill(Is::Web);
        Some((first as u32, row as u32))
    }

    /// A piece from a web server (None: it did not give it). Says whether
    /// it was right.
    pub fn from_web(&mut self, piece: u32, data: Option<Vec<u8>>, ev: &mut Vec<Event>) -> bool {
        if self.is.get(piece as usize) != Some(&Is::Web) {
            return false;
        }
        match data {
            Some(d) => {
                self.down += d.len() as u64;
                let good = self.whole(piece, d, ev);
                if !good {
                    *self.web_bad.entry(piece).or_insert(0) += 1;
                }
                good
            }
            None => {
                self.is[piece as usize] = Is::Missing;
                false
            }
        }
    }

    /// Once a second or so: speeds, peers that stopped answering, whom to
    /// send to.
    pub fn tick(&mut self, now: u64) -> Vec<Event> {
        let mut ev = Vec::new();
        let passed = now.saturating_sub(self.second);
        if passed < 1000 {
            return ev;
        }
        self.second = now;
        let done = self.complete();
        let n = self.is.len();
        let ids: Vec<u64> = self.peers.keys().copied().collect();
        let mut sending = self.peers.values().filter(|p| !p.choking).count();
        for who in ids {
            let Some(p) = self.peers.get_mut(&who) else { continue };
            let speed = p.now * 1000 / passed;
            p.speed = if p.speed == 0 { speed } else { (p.speed * 3 + speed) / 4 };
            p.now = 0;
            // Silent, or as complete as we are: nothing to say to each other.
            let silent = now.saturating_sub(p.heard) > if p.greeted { 150_000 } else { 20_000 };
            if p.dead || silent || (done && p.count == n) {
                p.dead = true;
                ev.push(Event::Drop(who));
                continue;
            }
            if p.interested && !p.has.iter().zip(&self.is).any(|(h, s)| *h && *s != Is::Here) {
                p.interested = false;
                put(&mut p.out, NOT_INTERESTED, &[]);
            }
            if p.wants && p.choking && sending < UPLOADS && self.here > 0 {
                p.choking = false;
                sending += 1;
                put(&mut p.out, UNCHOKE, &[]);
            } else if !p.wants && !p.choking {
                p.choking = true;
                sending -= 1;
                p.queue.clear();
                put(&mut p.out, CHOKE, &[]);
            }
            if !p.out.is_empty() {
                p.said = now;
            } else if now.saturating_sub(p.said) > 90_000 {
                p.out.extend_from_slice(&[0; 4]);
                p.said = now;
            }
            if p.meta_asked.is_some_and(|m| now.saturating_sub(m.1) > 10_000) {
                p.meta_asked = None;
            }
            // Asked and nothing came for long: others can give those.
            if !p.asked.is_empty() && now.saturating_sub(p.block_at) > 20_000 {
                let asked = ::core::mem::take(&mut p.asked);
                p.speed = 0;
                p.block_at = now;
                for (piece, block) in &asked {
                    let begin = block * BLOCK;
                    put(&mut p.out, CANCEL, &[&piece.to_be_bytes(), &begin.to_be_bytes(), &BLOCK.to_be_bytes()]);
                }
                self.release(&asked);
                // Not again at once, or it would take the same ones.
                continue;
            }
            self.ask(who, now);
        }
        ev
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::tests::sample;

    fn data(n: usize) -> Vec<u8> {
        // Nothing where the padding file is.
        (0..n).map(|i| if (1000..1100).contains(&i) { 0 } else { (i * 7 + i / 255) as u8 }).collect()
    }

    /// Runs peers against `get` until it is complete: `seeds` hold the
    /// whole torrent; `flip` makes the first one lie.
    fn run(get: &mut Core, seeds: &mut [Core], whole: &[u8], flip: bool) -> (Vec<Option<Vec<u8>>>, bool, u64) {
        let piece = |m: &Meta, i: u32| i as usize * m.piece_len as usize;
        let mut got = Vec::new();
        let mut dropped = false;
        let mut now = 1000;
        for (i, s) in seeds.iter_mut().enumerate() {
            get.join(i as u64, now);
            s.join(9, now);
        }
        while !get.complete() && now < 300_000 {
            now += 250;
            let mut ev = get.tick(now);
            for (i, s) in seeds.iter_mut().enumerate() {
                s.tick(now);
                let to = get.out(i as u64).map(::core::mem::take).unwrap_or_default();
                // In odd pieces, as a network would.
                for c in to.chunks(1000) {
                    s.input(9, c, now);
                }
                while let Some((who, p, b, n)) = s.wanted() {
                    let at = piece(s.meta().unwrap(), p) + b as usize;
                    let mut d = whole[at..at + n as usize].to_vec();
                    d[0] ^= (flip && i == 0) as u8;
                    s.give(who, p, b, &d, now);
                }
                let back = s.out(9).map(::core::mem::take).unwrap_or_default();
                for c in back.chunks(7001) {
                    ev.extend(get.input(i as u64, c, now));
                }
            }
            for e in ev {
                match e {
                    Event::Info(raw) => {
                        let m = Meta::from_info(&raw).unwrap();
                        got = vec![None; m.pieces.len()];
                        get.describe(m, raw, &[]);
                    }
                    Event::Piece(i, d) => {
                        if got.is_empty() {
                            got = vec![None; get.is.len()];
                        }
                        assert!(got[i as usize].replace(d).is_none());
                    }
                    Event::Drop(who) => {
                        dropped = true;
                        get.leave(who);
                    }
                    Event::Peers(_) => {}
                }
            }
        }
        (got, dropped, now)
    }

    fn seed(raw: &[u8], id: u8) -> Core {
        let mut c = Core::new(sha1(raw), [id; 20]);
        let m = Meta::from_info(raw).unwrap();
        let here = vec![true; m.pieces.len()];
        c.describe(m, raw.to_vec(), &here);
        c
    }

    #[test]
    fn a_magnet_downloads_from_three() {
        let whole = data(3_000_000);
        let raw = sample(&whole, 65536);
        let mut seeds = [seed(&raw, 1), seed(&raw, 2), seed(&raw, 3)];
        let mut get = Core::new(sha1(&raw), [7; 20]);
        let (got, dropped, _) = run(&mut get, &mut seeds, &whole, false);
        assert!(get.complete() && !dropped);
        let all: Vec<u8> = got.into_iter().flatten().flatten().collect();
        assert!(all == whole);
        assert_eq!((get.left(), get.down >= whole.len() as u64), (0, true));
        assert!(seeds.iter().filter(|s| s.up > 0).count() > 1);
    }

    #[test]
    fn a_liar_is_dropped() {
        let whole = data(1_000_000);
        let raw = sample(&whole, 16384);
        let mut seeds = [seed(&raw, 1), seed(&raw, 2)];
        let mut get = Core::new(sha1(&raw), [7; 20]);
        let (got, dropped, _) = run(&mut get, &mut seeds, &whole, true);
        assert!(get.complete() && dropped);
        assert!(got.into_iter().flatten().flatten().collect::<Vec<u8>>() == whole);
    }

    #[test]
    fn web_servers_and_restarts() {
        let whole = data(200_000);
        let raw = sample(&whole, 16384);
        let m = Meta::from_info(&raw).unwrap();
        let mut c = Core::new(m.hash, [7; 20]);
        let mut here = vec![false; m.pieces.len()];
        here[1] = true;
        c.describe(m.clone(), raw.clone(), &here);
        assert_eq!(c.web(1 << 20), Some((0, 1)));
        assert_eq!(c.web(40_000), Some((2, 2)));
        let mut ev = Vec::new();
        assert!(c.from_web(0, Some(whole[..16384].to_vec()), &mut ev));
        assert!(!c.from_web(2, Some(whole[..16384].to_vec()), &mut ev));
        assert!(!c.from_web(3, None, &mut ev));
        assert!(!c.from_web(0, None, &mut ev));
        assert_eq!((ev.len(), c.bits()[0], c.web(1)), (1, 0xC0, Some((2, 1))));
        c.from_web(2, Some(vec![0; 16384]), &mut ev);
        assert_eq!(c.web(1), Some((3, 1)));
        c.lost(0);
        assert_eq!(c.bits()[0], 0x40);
    }

    #[test]
    fn nonsense_only_ends_the_connection() {
        let whole = data(100_000);
        let raw = sample(&whole, 16384);
        let mut dice = 12345u32;
        for round in 0..3000 {
            let mut c = if round % 2 == 0 { seed(&raw, 1) } else { Core::new(sha1(&raw), [1; 20]) };
            c.join(1, 0);
            let mut hello = PROTOCOL.to_vec();
            hello.extend_from_slice(&[0, 0, 0, 0, 0, 0x10, 0, 0]);
            hello.extend_from_slice(&sha1(&raw));
            hello.extend_from_slice(&[2; 20]);
            assert!(c.input(1, &hello, 0).is_empty());
            for _ in 0..6 {
                let mut r = || {
                    dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    dice >> 16
                };
                let kind = [0, 1, 2, 4, 5, 6, 7, 8, 20][r() as usize % 9];
                let body: Vec<u8> = (0..r() % 24).map(|_| if r() % 3 == 0 { r() as u8 } else { 0 }).collect();
                let mut m = Vec::new();
                put(&mut m, kind, &[&body]);
                c.input(1, &m, 0);
                while let Some((w, p, b, n)) = c.wanted() {
                    assert!(p as usize * 16384 + (b + n) as usize <= whole.len());
                    c.give(w, p, b, &vec![0; n as usize], 0);
                }
            }
            c.tick(5000);
            c.leave(1);
            assert!(c.common.iter().all(|n| *n == 0));
        }
        let mut c = seed(&raw, 1);
        c.join(1, 0);
        assert_eq!(c.input(1, b"GET / HTTP/1.1", 0), [Event::Drop(1)]);
    }
}
