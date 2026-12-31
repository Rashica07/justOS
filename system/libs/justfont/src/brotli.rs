//! Brotli (RFC 7932), which WOFF2 fonts are packed with.
//!
//! The words and their transforms come from the reference implementation
//! (c) 2009, 2010, 2013-2016 by the Brotli Authors, MIT licence: see
//! `brotli-LICENSE.txt`.

use alloc::vec;
use alloc::vec::Vec;

/// The words every Brotli file may use, gzip-packed.
static WORDS: &[u8] = include_bytes!("brotli-words.gz");
/// Where the words of each length start, and how many bits number them.
const WORDS_AT: [usize; 25] = [0, 0, 0, 0, 0, 4096, 9216, 21504, 35840, 44032, 53248, 63488, 74752, 87040, 93696, 100864, 104704, 106752, 108928, 113536, 115968, 118528, 119872, 121280, 122016];
const WORDS_BITS: [u32; 25] = [0, 0, 0, 0, 10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5];

/// What goes before and after a word.
const AROUND: [&[u8]; 50] = [
    b" ", b", ", b" of the ", b" of ", b"s ", b".", b" and ", b" in ", b"\"", b" to ", b"\">", b"\n", b". ", b"]", b" for ", b" a ", b" that ", b"'",
    b" with ", b" from ", b" by ", b"(", b". The ", b" on ", b" as ", b" is ", b"ing ", b"\n\t", b":", b"ed ", b"=\"", b" at ", b"ly ", b",", b"='",
    b".com/", b". This ", b" not ", b"er ", b"al ", b"ful ", b"ive ", b"less ", b"est ", b"ize ", b"\xc2\xa0", b"ous ", b" the ", b"e ", b"",
];
/// Before, how (0: as it is; to 9: without the last ones; 10: first letter
/// large; 11: all large; then without the first ones), after.
const CHANGES: [(u8, u8, u8); 121] = [
    (49, 0, 49), (49, 0, 0), (0, 0, 0), (49, 12, 49), (49, 10, 0), (49, 0, 47), (0, 0, 49), (4, 0, 0), (49, 0, 3), (49, 10, 49), (49, 0, 6),
    (49, 13, 49), (49, 1, 49), (1, 0, 0), (49, 0, 1), (0, 10, 0), (49, 0, 7), (49, 0, 9), (48, 0, 0), (49, 0, 8), (49, 0, 5), (49, 0, 10), (49, 0, 11),
    (49, 3, 49), (49, 0, 13), (49, 0, 14), (49, 14, 49), (49, 2, 49), (49, 0, 15), (49, 0, 16), (0, 10, 49), (49, 0, 12), (5, 0, 49), (0, 0, 1),
    (49, 15, 49), (49, 0, 18), (49, 0, 17), (49, 0, 19), (49, 0, 20), (49, 16, 49), (49, 17, 49), (47, 0, 49), (49, 4, 49), (49, 0, 22), (49, 11, 49),
    (49, 0, 23), (49, 0, 24), (49, 0, 25), (49, 7, 49), (49, 1, 26), (49, 0, 27), (49, 0, 28), (0, 0, 12), (49, 0, 29), (49, 20, 49), (49, 18, 49),
    (49, 6, 49), (49, 0, 21), (49, 10, 1), (49, 8, 49), (49, 0, 31), (49, 0, 32), (47, 0, 3), (49, 5, 49), (49, 9, 49), (0, 10, 1), (49, 10, 8),
    (5, 0, 21), (49, 11, 0), (49, 10, 10), (49, 0, 30), (0, 0, 5), (35, 0, 49), (47, 0, 2), (49, 10, 17), (49, 0, 36), (49, 0, 33), (5, 0, 0),
    (49, 10, 21), (49, 10, 5), (49, 0, 37), (0, 0, 30), (49, 0, 38), (0, 11, 0), (49, 0, 39), (0, 11, 49), (49, 0, 34), (49, 11, 8), (49, 10, 12),
    (0, 0, 21), (49, 0, 40), (0, 10, 12), (49, 0, 41), (49, 0, 42), (49, 11, 17), (49, 0, 43), (0, 10, 5), (49, 11, 10), (0, 0, 34), (49, 10, 33),
    (49, 0, 44), (49, 11, 5), (45, 0, 49), (0, 0, 33), (49, 10, 30), (49, 11, 30), (49, 0, 46), (49, 11, 1), (49, 10, 34), (0, 10, 33), (0, 11, 30),
    (0, 11, 1), (49, 11, 33), (49, 11, 21), (49, 11, 12), (0, 11, 5), (49, 11, 34), (0, 11, 12), (0, 10, 30), (0, 11, 34), (0, 10, 34),
];

/// The kind of an ASCII byte, for the literal two after it.
const UTF8_LAST: [u8; 128] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 12, 16, 12, 12, 20, 12, 16, 24, 28, 12, 12, 32,
    12, 36, 12, 44, 44, 44, 44, 44, 44, 44, 44, 44, 44, 32, 32, 24, 40, 28, 12, 12, 48, 52, 52, 52, 48, 52, 52, 52, 48, 52, 52, 52, 52, 52, 48, 52, 52,
    52, 52, 52, 48, 52, 52, 52, 52, 52, 24, 12, 28, 12, 12, 12, 56, 60, 60, 60, 56, 60, 60, 60, 56, 60, 60, 60, 60, 60, 56, 60, 60, 60, 60, 60, 56, 60,
    60, 60, 60, 60, 24, 12, 28, 12, 0,
];

const INSERT: ([u32; 24], [u8; 24]) = ([0, 1, 2, 3, 4, 5, 6, 8, 10, 14, 18, 26, 34, 50, 66, 98, 130, 194, 322, 578, 1090, 2114, 6210, 22594], [0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 12, 14, 24]);
const COPY: ([u32; 24], [u8; 24]) = ([2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14, 18, 22, 30, 38, 54, 70, 102, 134, 198, 326, 582, 1094, 2118], [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 24]);
const COUNT: ([u32; 26], [u8; 26]) = ([1, 5, 9, 13, 17, 25, 33, 41, 49, 65, 81, 97, 113, 145, 177, 209, 241, 305, 369, 497, 753, 1265, 2289, 4337, 8433, 16625], [2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 7, 8, 9, 10, 11, 12, 13, 24]);

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    fn need(&mut self, n: u32) {
        while self.count < n {
            // Past the end there are zeros: `over` tells.
            self.held |= u64::from(self.data.get(self.at).copied().unwrap_or(0)) << self.count;
            self.at += 1;
            self.count += 8;
        }
    }

    fn take(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        self.need(n);
        let v = (self.held & ((1 << n) - 1)) as u32;
        self.held >>= n;
        self.count -= n;
        v
    }

    fn over(&self) -> bool {
        self.at > self.data.len() + 8
    }

    fn to_byte(&mut self) {
        let n = self.count % 8;
        self.held >>= n;
        self.count -= n;
    }

    /// A count of block types or trees, 1 to 256.
    fn types(&mut self) -> u32 {
        if self.take(1) == 0 {
            return 1;
        }
        let n = self.take(3);
        (1 << n) + 1 + self.take(n)
    }
}

/// How many bits the quick table of a code looks at.
const QUICK: u32 = 8;

/// A prefix code: how many symbols have each length, and the symbols.
struct Code {
    counts: [u16; 16],
    symbols: Vec<u16>,
    quick: Vec<(u16, u8)>,
}

impl Code {
    fn of(lengths: &[u8]) -> Code {
        let mut counts = [0u16; 16];
        for l in lengths {
            counts[*l as usize] += 1;
        }
        counts[0] = 0;
        let mut at = [0u16; 16];
        for i in 1..16 {
            at[i] = at[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; counts.iter().map(|c| *c as usize).sum()];
        for (s, l) in lengths.iter().enumerate().filter(|(_, l)| **l > 0) {
            symbols[at[*l as usize] as usize] = s as u16;
            at[*l as usize] += 1;
        }
        let mut code = Code { counts, symbols, quick: Vec::new() };
        code.quick = (0..1u64 << QUICK).map(|v| code.slow(v, QUICK).unwrap_or((0, 0))).collect();
        code
    }

    /// One symbol only: it takes no bits.
    fn one(symbol: u16) -> Code {
        Code { counts: [0; 16], symbols: vec![symbol], quick: Vec::new() }
    }

    fn slow(&self, mut v: u64, most: u32) -> Option<(u16, u8)> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=most.min(15) {
            code |= (v & 1) as i32;
            v >>= 1;
            let n = i32::from(self.counts[len as usize]);
            if code - n < first {
                return self.symbols.get((index + code - first) as usize).map(|s| (*s, len as u8));
            }
            index += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        None
    }

    fn read(&self, b: &mut Bits<'_>) -> Option<u32> {
        if self.quick.is_empty() {
            return self.symbols.first().map(|s| u32::from(*s));
        }
        b.need(15);
        let (s, n) = match self.quick[(b.held & ((1 << QUICK) - 1)) as usize] {
            (_, 0) => self.slow(b.held, 15)?,
            q => q,
        };
        b.take(u32::from(n));
        Some(u32::from(s))
    }

    fn load(b: &mut Bits<'_>, alphabet: u32) -> Option<Code> {
        let skip = b.take(2);
        if skip == 1 {
            let bits = 32 - (alphabet - 1).leading_zeros();
            let n = b.take(2) + 1;
            let mut s: Vec<u16> = (0..n).map(|_| b.take(bits) as u16).collect();
            if s.iter().any(|s| u32::from(*s) >= alphabet) {
                return None;
            }
            let deep: &[u8] = match n {
                1 => return Some(Code::one(s[0])),
                2 => &[1, 1],
                3 => &[1, 2, 2],
                _ if b.take(1) == 1 => &[1, 2, 3, 3],
                _ => &[2, 2, 2, 2],
            };
            // Those as deep as each other go in order.
            match (n, deep[0]) {
                (2, _) | (4, 2) => s.sort_unstable(),
                (3, _) => s[1..].sort_unstable(),
                _ => s[2..].sort_unstable(),
            }
            let mut lengths = vec![0u8; alphabet as usize];
            for (s, l) in s.iter().zip(deep) {
                lengths[*s as usize] = *l;
            }
            return Some(Code::of(&lengths));
        }
        const ORDER: [usize; 18] = [1, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15];
        let mut small = [0u8; 18];
        let (mut space, mut used) = (32i32, 0);
        for i in skip as usize..18 {
            if space <= 0 {
                break;
            }
            b.need(4);
            let (len, n) = match b.held & 15 {
                0b0000 | 0b0100 | 0b1000 | 0b1100 => (0, 2),
                0b0010 | 0b0110 | 0b1010 | 0b1110 => (3, 2),
                0b0001 | 0b0101 | 0b1001 | 0b1101 => (4, 2),
                0b0011 | 0b1011 => (2, 3),
                0b0111 => (1, 4),
                _ => (5, 4),
            };
            b.take(n);
            small[ORDER[i]] = len;
            if len > 0 {
                space -= 32 >> len;
                used += 1;
            }
        }
        if used == 0 || used > 1 && space != 0 {
            return None;
        }
        let code = if used == 1 { Code::one(small.iter().position(|l| *l > 0)? as u16) } else { Code::of(&small) };
        let mut lengths: Vec<u8> = Vec::with_capacity(alphabet as usize);
        let (mut space, mut last) = (32768i32, 8u8);
        let (mut run, mut run_of) = (0u32, 0u8);
        while lengths.len() < alphabet as usize && space > 0 {
            let s = code.read(b)?;
            if s < 16 {
                run = 0;
                lengths.push(s as u8);
                if s != 0 {
                    last = s as u8;
                    space -= 32768 >> s;
                }
                continue;
            }
            let (bits, of) = if s == 16 { (2, last) } else { (3, 0) };
            if run_of != of {
                run = 0;
                run_of = of;
            }
            let before = run;
            if run > 0 {
                run = (run - 2) << bits;
            }
            run += b.take(bits) + 3;
            let more = run - before;
            if lengths.len() + more as usize > alphabet as usize {
                return None;
            }
            lengths.resize(lengths.len() + more as usize, of);
            if of != 0 {
                space -= (more << (15 - of)) as i32;
            }
        }
        if space != 0 {
            return None;
        }
        lengths.resize(alphabet as usize, 0);
        Some(Code::of(&lengths))
    }
}

/// Which kind of block it is now: of literals, commands or distances.
struct Blocks {
    types: u32,
    now: u32,
    before: u32,
    left: u32,
    codes: Option<(Code, Code)>,
}

fn count(c: &Code, b: &mut Bits<'_>) -> Option<u32> {
    let s = c.read(b)? as usize;
    Some(COUNT.0.get(s)? + b.take(u32::from(COUNT.1[s])))
}

impl Blocks {
    fn load(b: &mut Bits<'_>) -> Option<Blocks> {
        let types = b.types();
        let mut out = Blocks { types, now: 0, before: 1, left: u32::MAX, codes: None };
        if types > 1 {
            let kinds = Code::load(b, types + 2)?;
            let counts = Code::load(b, 26)?;
            out.left = count(&counts, b)?;
            out.codes = Some((kinds, counts));
        }
        Some(out)
    }

    /// One more of these is about to be read.
    fn step(&mut self, b: &mut Bits<'_>) -> Option<()> {
        if self.left == 0 {
            let (kinds, counts) = self.codes.as_ref()?;
            let next = match kinds.read(b)? {
                0 => self.before,
                1 => (self.now + 1) % self.types,
                n => n - 2,
            };
            self.before = self.now;
            self.now = next;
            self.left = count(counts, b)?;
        }
        self.left -= 1;
        Some(())
    }
}

/// Which tree goes with each context.
fn contexts(b: &mut Bits<'_>, size: usize) -> Option<(u32, Vec<u8>)> {
    let trees = b.types();
    if trees == 1 {
        return Some((1, vec![0; size]));
    }
    let most = if b.take(1) == 1 { b.take(4) + 1 } else { 0 };
    let code = Code::load(b, trees + most)?;
    let mut map = Vec::with_capacity(size);
    while map.len() < size {
        let s = code.read(b)?;
        if s == 0 || s > most {
            map.push(if s == 0 { 0 } else { (s - most) as u8 });
        } else {
            let n = (1usize << s) + b.take(s) as usize;
            if map.len() + n > size {
                return None;
            }
            map.resize(map.len() + n, 0);
        }
    }
    if b.take(1) == 1 {
        let mut order: Vec<u8> = (0..=255).collect();
        for m in &mut map {
            let i = *m as usize;
            let v = order.remove(i);
            order.insert(0, v);
            *m = v;
        }
    }
    Some((trees, map))
}

fn signed(b: u8) -> u8 {
    match b {
        0 => 0,
        1..=15 => 1,
        16..=63 => 2,
        64..=127 => 3,
        128..=191 => 4,
        192..=239 => 5,
        240..=254 => 6,
        255 => 7,
    }
}

/// The kind of the literal after `a` (and `b` before it).
fn context(mode: u32, a: u8, b: u8) -> usize {
    (match mode {
        0 => a & 63,
        1 => a >> 2,
        2 => {
            let last = match a {
                0..=127 => UTF8_LAST[a as usize],
                128..=191 => a & 1,
                _ => 2 | a & 1,
            };
            last | match b {
                b'a'..=b'z' => 3,
                b'0'..=b'9' | b'A'..=b'Z' | 224..=255 => 2,
                33..=126 => 1,
                _ => 0,
            }
        }
        _ => signed(a) << 3 | signed(b),
    }) as usize
}

/// Puts word `index` of those `len` long, changed as it asks, at the end.
fn word(words: &[u8], len: usize, index: usize, out: &mut Vec<u8>) -> Option<()> {
    let bits = *WORDS_BITS.get(len).filter(|b| **b > 0)?;
    let (before, how, after) = *CHANGES.get(index >> bits)?;
    let from = WORDS_AT[len] + (index & ((1 << bits) - 1)) * len;
    let word = words.get(from..from + len)?;
    out.extend_from_slice(AROUND[before as usize]);
    let at = out.len();
    let how = how as usize;
    out.extend_from_slice(match how {
        1..=9 => &word[..len.saturating_sub(how)],
        12.. => &word[(how - 11).min(len)..],
        _ => word,
    });
    if how == 10 || how == 11 {
        let mut i = at;
        while i < out.len() {
            let step = match out[i] {
                c if c < 0xC0 => {
                    out[i] = c.to_ascii_uppercase();
                    1
                }
                c if c < 0xE0 => {
                    if let Some(x) = out.get_mut(i + 1) {
                        *x ^= 32;
                    }
                    2
                }
                _ => {
                    if let Some(x) = out.get_mut(i + 2) {
                        *x ^= 5;
                    }
                    3
                }
            };
            if how == 10 {
                break;
            }
            i += step;
        }
    }
    out.extend_from_slice(AROUND[after as usize]);
    Some(())
}

/// Unpacks `data`, which may not become larger than `max`.
pub fn unpack(data: &[u8], max: usize) -> Option<Vec<u8>> {
    let mut words: Option<Vec<u8>> = None;
    let mut b = Bits { data, at: 0, held: 0, count: 0 };
    let window = if b.take(1) == 0 {
        16
    } else {
        match b.take(3) {
            0 => match b.take(3) {
                0 => 17,
                1 => return None,
                n => 8 + n,
            },
            n => 17 + n,
        }
    };
    let window = (1usize << window) - 16;
    let mut out: Vec<u8> = Vec::new();
    let mut ring = [16usize, 15, 11, 4];
    let mut at = 0usize;
    loop {
        if b.over() {
            return None;
        }
        let last = b.take(1) == 1;
        if last && b.take(1) == 1 {
            return Some(out);
        }
        let nibbles = match b.take(2) {
            3 => {
                // Something that is not of the file.
                if b.take(1) != 0 {
                    return None;
                }
                let n = b.take(2);
                let skip = if n == 0 { 0 } else { b.take(n * 8) + 1 };
                b.to_byte();
                for _ in 0..skip {
                    b.take(8);
                    if b.over() {
                        return None;
                    }
                }
                if last {
                    return Some(out);
                }
                continue;
            }
            n => n + 4,
        };
        let len = (0..nibbles).fold(0usize, |v, i| v | (b.take(4) as usize) << (i * 4)) + 1;
        let end = out.len() + len;
        if end > max {
            return None;
        }
        if !last && b.take(1) == 1 {
            b.to_byte();
            for _ in 0..len {
                out.push(b.take(8) as u8);
            }
            if b.over() {
                return None;
            }
            continue;
        }
        let mut lit = Blocks::load(&mut b)?;
        let mut cmd = Blocks::load(&mut b)?;
        let mut dist = Blocks::load(&mut b)?;
        let postfix = b.take(2);
        let direct = b.take(4) << postfix;
        let modes: Vec<u32> = (0..lit.types).map(|_| b.take(2)).collect();
        let (lit_trees, lit_map) = contexts(&mut b, lit.types as usize * 64)?;
        let (dist_trees, dist_map) = contexts(&mut b, dist.types as usize * 4)?;
        let lits: Vec<Code> = (0..lit_trees).map(|_| Code::load(&mut b, 256)).collect::<Option<_>>()?;
        let cmds: Vec<Code> = (0..cmd.types).map(|_| Code::load(&mut b, 704)).collect::<Option<_>>()?;
        let dists: Vec<Code> = (0..dist_trees).map(|_| Code::load(&mut b, 16 + direct + (48 << postfix))).collect::<Option<_>>()?;
        while out.len() < end {
            if b.over() {
                return None;
            }
            cmd.step(&mut b)?;
            let c = cmds.get(cmd.now as usize)?.read(&mut b)? as usize;
            let (i0, c0) = [(0, 0), (0, 8), (0, 0), (0, 8), (8, 0), (8, 8), (0, 16), (16, 0), (8, 16), (16, 8), (16, 16)][c >> 6];
            let (i, k) = (i0 + (c >> 3 & 7), c0 + (c & 7));
            let insert = INSERT.0[i] + b.take(u32::from(INSERT.1[i]));
            let copy = (COPY.0[k] + b.take(u32::from(COPY.1[k]))) as usize;
            if out.len() + insert as usize > end {
                return None;
            }
            for _ in 0..insert {
                lit.step(&mut b)?;
                let n = out.len();
                let (p1, p2) = (if n > 0 { out[n - 1] } else { 0 }, if n > 1 { out[n - 2] } else { 0 });
                let ctx = lit.now as usize * 64 + context(*modes.get(lit.now as usize)?, p1, p2);
                let v = lits.get(*lit_map.get(ctx)? as usize)?.read(&mut b)?;
                out.push(v as u8);
            }
            if out.len() >= end {
                break;
            }
            let mut code = 0;
            if c >= 128 {
                dist.step(&mut b)?;
                let ctx = dist.now as usize * 4 + copy.min(5) - 2;
                code = dists.get(*dist_map.get(ctx)? as usize)?.read(&mut b)?;
            }
            let back = |n: usize| ring[(at + 4 - n) % 4];
            let distance = match code {
                0..=3 => back(code as usize + 1),
                4..=15 => {
                    let of = back(if code < 10 { 1 } else { 2 }) as isize;
                    let by = [-1, 1, -2, 2, -3, 3][((code - 4) % 6) as usize];
                    usize::try_from(of + by).ok().filter(|d| *d > 0)?
                }
                _ if code < 16 + direct => code as usize - 15,
                _ => {
                    let v = code - direct - 16;
                    let bits = 1 + (v >> (postfix + 1));
                    let high = v >> postfix;
                    let low = v & ((1 << postfix) - 1);
                    let from = ((2 + (high & 1)) << bits) - 4;
                    (((from + b.take(bits)) << postfix) + low + direct + 1) as usize
                }
            };
            let far = out.len().min(window);
            if distance > far {
                if words.is_none() {
                    words = justzip::gunzip(WORDS);
                }
                word(words.as_ref()?, copy, distance - far - 1, &mut out)?;
                if out.len() > end {
                    return None;
                }
                continue;
            }
            if code != 0 {
                ring[at % 4] = distance;
                at += 1;
            }
            if out.len() + copy > end {
                return None;
            }
            let from = out.len() - distance;
            for i in from..from + copy {
                out.push(out[i]);
            }
        }
        if last {
            return Some(out);
        }
    }
}
