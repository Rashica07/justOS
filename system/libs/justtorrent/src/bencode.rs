//! Bencode: numbers, byte strings, lists and dictionaries.

use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<Value<'a>>),
    /// The entries, and the bytes the whole dictionary was read from (the
    /// info dictionary's SHA-1 is taken of them).
    Dict(Vec<(&'a [u8], Value<'a>)>, &'a [u8]),
}

/// Deeper than any real torrent: what is nested more is refused.
const DEPTH: usize = 24;

impl<'a> Value<'a> {
    pub fn get(&self, key: &str) -> Option<&Value<'a>> {
        match self {
            Value::Dict(d, _) => d.iter().find(|(k, _)| *k == key.as_bytes()).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn bytes(&self) -> Option<&'a [u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Value<'a>] {
        match self {
            Value::List(l) => l,
            _ => &[],
        }
    }
}

/// One value at the start of `b`, and how many bytes it took.
pub fn parse(b: &[u8]) -> Option<(Value<'_>, usize)> {
    let mut at = 0;
    let v = value(b, &mut at, 0)?;
    Some((v, at))
}

fn number(b: &[u8], at: &mut usize, end: u8) -> Option<i64> {
    let len = b.get(*at..)?.iter().take(21).position(|&c| c == end)?;
    let n = ::core::str::from_utf8(&b[*at..*at + len]).ok()?.parse().ok()?;
    *at += len + 1;
    Some(n)
}

fn string<'a>(b: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let n = usize::try_from(number(b, at, b':')?).ok()?;
    let s = b.get(*at..at.checked_add(n)?)?;
    *at += n;
    Some(s)
}

fn value<'a>(b: &'a [u8], at: &mut usize, depth: usize) -> Option<Value<'a>> {
    if depth > DEPTH {
        return None;
    }
    let start = *at;
    match b.get(*at)? {
        b'i' => {
            *at += 1;
            number(b, at, b'e').map(Value::Int)
        }
        b'0'..=b'9' => string(b, at).map(Value::Bytes),
        b'l' => {
            *at += 1;
            let mut l = Vec::new();
            while *b.get(*at)? != b'e' {
                l.push(value(b, at, depth + 1)?);
            }
            *at += 1;
            Some(Value::List(l))
        }
        b'd' => {
            *at += 1;
            let mut d = Vec::new();
            while *b.get(*at)? != b'e' {
                let k = string(b, at)?;
                d.push((k, value(b, at, depth + 1)?));
            }
            *at += 1;
            Some(Value::Dict(d, &b[start..*at]))
        }
        _ => None,
    }
}

/// Writes a byte string.
pub fn put(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(alloc::format!("{}:", s.len()).as_bytes());
    out.extend_from_slice(s);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_refuses() {
        let (v, n) = parse(b"d3:fooi-7e4:listl1:a0:ee rest").unwrap();
        assert_eq!(n, 24);
        assert_eq!(v.get("foo").unwrap().int(), Some(-7));
        assert_eq!(v.get("list").unwrap().list().len(), 2);
        assert!(matches!(v, Value::Dict(_, raw) if raw.len() == 24));
        for bad in [&b"d3:foo"[..], b"5:abc", b"i12", b"-1:a", b"99999999999999999999:a", b"l", b""] {
            assert!(parse(bad).is_none(), "{bad:?}");
        }
        assert!(parse(&[b'l'; 100_000]).is_none());
    }
}
