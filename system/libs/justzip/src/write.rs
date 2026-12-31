//! Writing archives: DEFLATE (RFC 1951), with an LZ77 search over a hash
//! chain and, block by block, the shorter of codes made for the data, the
//! fixed codes and the bytes as they are; and zip files made of it.

use alloc::vec::Vec;

use crate::crc32;

/// The window LZ77 looks back into, and the lengths it can copy.
const WINDOW: usize = 32 * 1024;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
/// How many earlier places with the same three bytes are tried; in a
/// picture, where they are seldom longer, fewer.
const CHAIN: usize = 64;
const CHAIN_PICTURE: usize = 8;
const HASH_BITS: u32 = 15;

struct BitOut {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitOut {
    fn new() -> Self {
        Self { out: Vec::new(), acc: 0, n: 0 }
    }

    /// `n` bits of `v`, low bit first (as DEFLATE packs its fields).
    fn bits(&mut self, v: u32, n: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// On to the next whole byte.
    fn align(&mut self) {
        if self.n > 0 {
            self.out.push(self.acc as u8);
            (self.acc, self.n) = (0, 0);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.align();
        self.out
    }
}

/// How many symbols a block holds: enough for its codes to pay for their
/// table, few enough to follow data that changes.
const BLOCK: usize = 32 * 1024;
/// The end of a block, among the literals and lengths.
const END: usize = 256;

/// A Huffman code: for each symbol its bits, already reversed as DEFLATE
/// writes them, and how many (0: the symbol does not occur).
struct Code {
    bits: Vec<u16>,
    lens: Vec<u8>,
}

impl Code {
    /// The canonical code with these lengths (RFC 1951 3.2.2).
    fn new(lens: Vec<u8>) -> Code {
        let mut next = [0u16; 16];
        for len in 1..16 {
            let shorter = lens.iter().filter(|&&l| l as usize == len - 1 && l != 0).count() as u16;
            next[len] = (next[len - 1] + shorter) << 1;
        }
        let bits = lens.iter().map(|&l| {
            if l == 0 {
                return 0;
            }
            let code = next[l as usize];
            next[l as usize] += 1;
            code.reverse_bits() >> (16 - l)
        });
        Code { bits: bits.collect(), lens }
    }

    /// The code of RFC 1951 3.2.6 for literals and lengths.
    fn fixed() -> Code {
        Code::new([[8u8; 144].as_slice(), &[9; 112], &[7; 24], &[8; 8]].concat())
    }

    /// The bits it takes to write what `freq` counts.
    fn cost(&self, freq: &[u32]) -> usize {
        freq.iter().zip(&self.lens).map(|(&f, &l)| f as usize * l as usize).sum()
    }

    fn put(&self, w: &mut BitOut, s: usize) {
        w.bits(self.bits[s] as u32, self.lens[s] as u32);
    }
}

/// The lengths, up to `max`, of the best Huffman code for symbols that
/// occur `freq` times. At least two symbols get one, so that the code is
/// complete.
fn lengths(freq: &[u32], max: u8) -> Vec<u8> {
    let mut freq = freq.to_vec();
    while freq.iter().filter(|&&f| f > 0).count() < 2 {
        if let Some(f) = freq.iter_mut().find(|f| **f == 0) {
            *f = 1;
        }
    }
    loop {
        // The symbols, then the nodes that join two of them: both in order
        // of weight, so the two lightest are at the front of one or both.
        let mut leaves: Vec<usize> = (0..freq.len()).filter(|&s| freq[s] > 0).collect();
        leaves.sort_by_key(|&s| freq[s]);
        let n = leaves.len();
        let mut weight: Vec<u64> = leaves.iter().map(|&s| freq[s] as u64).collect();
        let mut parent = alloc::vec![0usize; 2 * n - 1];
        let (mut leaf, mut node) = (0, n);
        for k in n..2 * n - 1 {
            let mut sum = 0;
            for _ in 0..2 {
                let at = if leaf < n && (node >= k || weight[leaf] <= weight[node]) { &mut leaf } else { &mut node };
                sum += weight[*at];
                parent[*at] = k;
                *at += 1;
            }
            weight.push(sum);
        }
        let mut depth = alloc::vec![0u8; 2 * n - 1];
        for k in (0..2 * n - 2).rev() {
            depth[k] = depth[parent[k]].saturating_add(1);
        }
        if depth.iter().all(|&d| d <= max) {
            let mut out = alloc::vec![0u8; freq.len()];
            for (&s, &d) in leaves.iter().zip(&depth) {
                out[s] = d;
            }
            return out;
        }
        // Too deep: weights nearer to each other make a flatter tree.
        freq.iter_mut().filter(|f| **f > 0).for_each(|f| *f = *f / 2 + 1);
    }
}

/// The order in which the lengths of the code for lengths are written.
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Code lengths with their runs folded: (symbol, extra bits, how many).
fn folded(lens: &[u8]) -> Vec<(u8, u32, u32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lens.len() {
        let l = lens[i];
        let mut run = lens[i..].iter().take_while(|&&x| x == l).count();
        i += run;
        if l != 0 {
            out.push((l, 0, 0));
            run -= 1;
        }
        while run >= 3 {
            let n = run.min(if l != 0 { 6 } else { 138 });
            out.push(match (l, n) {
                (0, 11..) => (18, n as u32 - 11, 7),
                (0, _) => (17, n as u32 - 3, 3),
                _ => (16, n as u32 - 3, 2),
            });
            run -= n;
        }
        (0..run).for_each(|_| out.push((l, 0, 0)));
    }
    out
}

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] =
    [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// The symbol of a length (3 to 258) and of a distance (1 to 32768).
fn len_symbol(len: usize) -> usize {
    LEN_BASE.partition_point(|&b| b as usize <= len) - 1
}

fn dist_symbol(dist: usize) -> usize {
    DIST_BASE.partition_point(|&b| b as usize <= dist) - 1
}

/// What the search leaves: a byte (distance 0), or a length and how far
/// back to copy it from.
#[derive(Clone, Copy)]
struct Token {
    value: u16,
    dist: u16,
}

/// Writes a block of `tokens`, which stand for the bytes `raw`.
fn put_block(w: &mut BitOut, tokens: &[Token], raw: &[u8], last: bool) {
    let (mut lit, mut dist) = ([0u32; 286], [0u32; 30]);
    let mut extra = 0usize;
    for t in tokens {
        if t.dist == 0 {
            lit[t.value as usize] += 1;
        } else {
            let (l, d) = (len_symbol(t.value as usize), dist_symbol(t.dist as usize));
            lit[END + 1 + l] += 1;
            dist[d] += 1;
            extra += LEN_EXTRA[l] as usize + DIST_EXTRA[d] as usize;
        }
    }
    lit[END] = 1;
    let (fixed_lit, fixed_dist) = (Code::fixed(), Code::new(alloc::vec![5u8; 30]));
    let fixed = 3 + fixed_lit.cost(&lit) + fixed_dist.cost(&dist) + extra;

    // The codes for this block, and their lengths, coded in turn.
    let (own_lit, own_dist) = (Code::new(lengths(&lit, 15)), Code::new(lengths(&dist, 15)));
    let used = |c: &Code, min: usize| c.lens.iter().rposition(|&l| l != 0).map_or(min, |i| (i + 1).max(min));
    let (nlit, ndist) = (used(&own_lit, 257), used(&own_dist, 1));
    let mut table = own_lit.lens[..nlit].to_vec();
    table.extend_from_slice(&own_dist.lens[..ndist]);
    let table = folded(&table);
    let mut count = [0u32; 19];
    table.iter().for_each(|t| count[t.0 as usize] += 1);
    let small = Code::new(lengths(&count, 7));
    let nsmall = ORDER.iter().rposition(|&s| small.lens[s] != 0).map_or(4, |i| (i + 1).max(4));
    let head = 14 + 3 * nsmall + small.cost(&count) + table.iter().map(|t| t.2 as usize).sum::<usize>();
    let own = 3 + head + own_lit.cost(&lit) + own_dist.cost(&dist) + extra;

    // As they are, in pieces of 65535 bytes at most, each from a whole byte.
    let stored = raw.len() * 8 + raw.len().div_ceil(0xFFFF).max(1) * 42;
    if stored < own.min(fixed) {
        let mut pieces = raw.chunks(0xFFFF).peekable();
        while let Some(p) = pieces.next() {
            w.bits((last && pieces.peek().is_none()) as u32, 1);
            w.bits(0, 2);
            w.align();
            w.out.extend_from_slice(&(p.len() as u16).to_le_bytes());
            w.out.extend_from_slice(&(!(p.len() as u16)).to_le_bytes());
            w.out.extend_from_slice(p);
        }
        return;
    }
    w.bits(last as u32, 1);
    let (lit, dist) = if own < fixed {
        w.bits(2, 2);
        w.bits(nlit as u32 - 257, 5);
        w.bits(ndist as u32 - 1, 5);
        w.bits(nsmall as u32 - 4, 4);
        ORDER[..nsmall].iter().for_each(|&s| w.bits(small.lens[s] as u32, 3));
        for &(s, v, n) in &table {
            small.put(w, s as usize);
            w.bits(v, n);
        }
        (&own_lit, &own_dist)
    } else {
        w.bits(1, 2);
        (&fixed_lit, &fixed_dist)
    };
    for t in tokens {
        if t.dist == 0 {
            lit.put(w, t.value as usize);
            continue;
        }
        let (l, d) = (len_symbol(t.value as usize), dist_symbol(t.dist as usize));
        lit.put(w, END + 1 + l);
        w.bits((t.value - LEN_BASE[l]) as u32, LEN_EXTRA[l] as u32);
        dist.put(w, d);
        w.bits((t.dist - DIST_BASE[d]) as u32, DIST_EXTRA[d] as u32);
    }
    lit.put(w, END);
}

fn hash(d: &[u8], i: usize) -> usize {
    let v = (d[i] as u32) << 16 | (d[i + 1] as u32) << 8 | d[i + 2] as u32;
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// How many bytes `a` and `b` start with in common.
fn same(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).take_while(|(a, b)| a == b).count()
}

/// The Adler-32 sum at the end of a zlib stream.
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // So many bytes cannot overflow the sums.
    for part in data.chunks(5552) {
        for &x in part {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

/// The rows of a picture as a zlib stream (RFC 1950), as PNG files hold it.
pub fn deflate_zlib(data: &[u8]) -> Vec<u8> {
    let mut out = alloc::vec![0x78, 0x9C];
    out.extend_from_slice(&deflate(data, CHAIN_PICTURE));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// `data` as one raw DEFLATE stream (no zlib or gzip wrapper).
pub fn deflate_raw(data: &[u8]) -> Vec<u8> {
    deflate(data, CHAIN)
}

fn deflate(data: &[u8], chain: usize) -> Vec<u8> {
    let mut w = BitOut::new();
    let mut tokens: Vec<Token> = Vec::with_capacity(BLOCK);
    // Where the block being filled starts.
    let mut start = 0;
    let mut head = alloc::vec![usize::MAX; 1 << HASH_BITS];
    let mut prev = alloc::vec![usize::MAX; WINDOW];
    let insert = |head: &mut [usize], prev: &mut [usize], i: usize| {
        if i + MIN_MATCH <= data.len() {
            let h = hash(data, i);
            prev[i % WINDOW] = head[h];
            head[h] = i;
        }
    };
    let mut i = 0;
    while i < data.len() {
        let mut best = (0, 0);
        if i + MIN_MATCH <= data.len() {
            let mut cand = head[hash(data, i)];
            let limit = (data.len() - i).min(MAX_MATCH);
            let mut tries = 0;
            while cand != usize::MAX && i - cand <= WINDOW && tries < chain {
                // One that differs where the best so far ends is no longer.
                let n = if best.0 > 0 && data[cand + best.0] != data[i + best.0] { 0 } else { same(&data[cand..], &data[i..i + limit]) };
                if n > best.0 {
                    best = (n, i - cand);
                    if n == limit {
                        break;
                    }
                }
                let next = prev[cand % WINDOW];
                if next == usize::MAX || next >= cand {
                    break;
                }
                cand = next;
                tries += 1;
            }
        }
        if best.0 >= MIN_MATCH {
            tokens.push(Token { value: best.0 as u16, dist: best.1 as u16 });
            for j in i..i + best.0 {
                insert(&mut head, &mut prev, j);
            }
            i += best.0;
        } else {
            tokens.push(Token { value: data[i] as u16, dist: 0 });
            insert(&mut head, &mut prev, i);
            i += 1;
        }
        if tokens.len() == BLOCK && i < data.len() {
            put_block(&mut w, &tokens, &data[start..i], false);
            tokens.clear();
            start = i;
        }
    }
    put_block(&mut w, &tokens, &data[start..], true);
    w.finish()
}

/// A file to put in a zip archive: its name inside it (folders with '/'),
/// its bytes, its Unix permission bits (0 for the default).
pub struct NewEntry<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub mode: u32,
}

/// A zip archive of `entries`: each deflated, or stored where that does
/// not make it smaller. Names ending in '/' are folders.
pub fn zip(entries: &[NewEntry<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    for e in entries {
        let dir = e.name.ends_with('/');
        let crc = if dir { 0 } else { crc32(e.data) };
        let packed = if dir || e.data.is_empty() { Vec::new() } else { deflate_raw(e.data) };
        let (method, body): (u16, &[u8]) = if !dir && !e.data.is_empty() && packed.len() < e.data.len() { (8, &packed) } else { (0, if dir { &[] } else { e.data }) };
        let size = if dir { 0 } else { e.data.len() as u32 };
        let offset = out.len() as u32;
        // UTF-8 names (bit 11), a DOS time of 1 January 1980.
        let (flags, time, date) = (0x0800u16, 0u16, 0x0021u16);
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 20);
        le16(&mut out, flags);
        le16(&mut out, method);
        le16(&mut out, time);
        le16(&mut out, date);
        le32(&mut out, crc);
        le32(&mut out, body.len() as u32);
        le32(&mut out, size);
        le16(&mut out, e.name.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(body);
        let mode = if e.mode != 0 {
            e.mode
        } else if dir {
            0o755
        } else {
            0o644
        };
        let kind = if dir { 0o040000 } else { 0o100000 };
        le32(&mut central, 0x0201_4b50);
        // Made by Unix (3), zip 2.0.
        le16(&mut central, 0x0314);
        le16(&mut central, 20);
        le16(&mut central, flags);
        le16(&mut central, method);
        le16(&mut central, time);
        le16(&mut central, date);
        le32(&mut central, crc);
        le32(&mut central, body.len() as u32);
        le32(&mut central, size);
        le16(&mut central, e.name.len() as u16);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le32(&mut central, (kind | mode) << 16 | if dir { 0x10 } else { 0 });
        le32(&mut central, offset);
        central.extend_from_slice(e.name.as_bytes());
    }
    let cd_at = out.len() as u32;
    let cd_len = central.len() as u32;
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, entries.len() as u16);
    le16(&mut out, entries.len() as u16);
    le32(&mut out, cd_len);
    le32(&mut out, cd_at);
    le16(&mut out, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{inflate_raw, unzip};
    use alloc::vec;

    fn round(data: &[u8]) {
        let packed = deflate_raw(data);
        let (back, used) = inflate_raw(&packed).expect("inflates");
        assert_eq!(back, data);
        assert_eq!(used, packed.len());
    }

    #[test]
    fn deflate_round_trips() {
        round(b"");
        round(b"a");
        round(b"abcabcabcabcabcabcabcabcabcabc");
        let text = b"Il gatto dorme sul divano. Il gatto dorme sul tappeto. ".repeat(200);
        round(&text);
        assert!(deflate_raw(&text).len() < text.len() / 30);
        let mut noise = vec![0u8; 70_000];
        let mut x = 12345u32;
        for b in noise.iter_mut() {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            *b = (x >> 16) as u8;
        }
        round(&noise);
        // What cannot shrink grows by next to nothing.
        assert!(deflate_raw(&noise).len() < noise.len() + 64);
        // Blocks of every kind one after the other.
        round(&[&text[..], &noise, &text, &[0; 300_000], &noise[..50_000]].concat());
        // Two bytes in turn, at odd and growing distances.
        let odd: Vec<u8> = (0..200_000u32).map(|i| (i.isqrt() % 7) as u8).collect();
        round(&odd);
        // Long runs: lengths up to 258, distance 1.
        round(&vec![7u8; 100_000]);
    }

    #[test]
    fn code_lengths_are_complete_and_bounded() {
        // Fibonacci weights ask for the deepest tree there is.
        let mut fib = vec![1u32, 1];
        while fib.len() < 40 {
            fib.push(fib[fib.len() - 1] + fib[fib.len() - 2]);
        }
        for (freq, max) in [(fib, 15), (vec![0, 0, 9, 0], 7), (vec![0; 30], 15), (vec![5; 19], 7)] {
            let l = lengths(&freq, max);
            assert!(l.iter().all(|&l| l <= max));
            assert!(freq.iter().zip(&l).all(|(&f, &l)| f == 0 || l > 0));
            assert_eq!(l.iter().filter(|&&l| l > 0).map(|&l| 1u32 << (15 - l)).sum::<u32>(), 1 << 15);
        }
    }

    #[test]
    fn zlib_streams_read_back() {
        let data: Vec<u8> = (0..60_000u32).map(|i| (i * i >> 7) as u8).collect();
        let z = deflate_zlib(&data);
        assert_eq!(crate::zlib(&z).as_deref(), Some(&data[..]));
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn zip_reads_back() {
        let text = b"riga di testo\n".repeat(100);
        let bin = [0u8, 1, 2, 3, 250, 251];
        let z = zip(&[
            NewEntry { name: "cartella/", data: &[], mode: 0 },
            NewEntry { name: "cartella/nota.txt", data: &text, mode: 0 },
            NewEntry { name: "dati.bin", data: &bin, mode: 0o600 },
        ]);
        let e = unzip(&z).expect("unzips");
        assert_eq!(e.len(), 3);
        assert!(e[0].dir && e[0].name == "cartella/");
        assert_eq!(e[1].name, "cartella/nota.txt");
        assert_eq!(e[1].data, text);
        assert_eq!(e[2].data, bin);
        assert_eq!(e[2].mode, 0o600);
        assert!(z.len() < text.len());
    }
}
