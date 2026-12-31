//! What `crypto.subtle` asks of Point: hashes, ciphers and keys, by the
//! system's own library.

use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;
use justjson::Value;
use justtls::aes::{Aes, Gcm};
use justtls::bigint::{self, Mont};
use justtls::ec::{self, Curve};
use justtls::hash::{self, Alg};
use justtls::{ct_eq, rsa};

/// The most rounds and bytes a page may ask for: it all stands still
/// meanwhile.
const MOST_ROUNDS: usize = 2_000_000;
const MOST_BYTES: usize = 1 << 20;

/// SHA-1, which only the oldest sites still use.
fn sha1(data: &[u8]) -> Vec<u8> {
    let mut h = [0x6745_2301u32, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut all = data.to_vec();
    all.push(0x80);
    while all.len() % 64 != 56 {
        all.push(0);
    }
    all.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for block in all.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (w, b) in w.iter_mut().zip(block.chunks_exact(4)) {
            *w = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => (b & c | !b & d, 0x5A82_7999),
                1 => (b ^ c ^ d, 0x6ED9_EBA1),
                2 => (b & c | b & d | c & d, 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *h = h.wrapping_add(v);
        }
    }
    h.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn alg(name: &str) -> Option<Alg> {
    match name {
        "SHA-256" => Some(Alg::Sha256),
        "SHA-384" => Some(Alg::Sha384),
        "SHA-512" => Some(Alg::Sha512),
        _ => None,
    }
}

fn digest(name: &str, data: &[u8]) -> Vec<u8> {
    alg(name).map_or_else(|| sha1(data), |a| hash::digest(a, data))
}

fn hmac(name: &str, key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    if let Some(a) = alg(name) {
        return hash::hmac_parts(a, key, parts);
    }
    let mut k = if key.len() > 64 { sha1(key) } else { key.to_vec() };
    k.resize(64, 0);
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    parts.iter().for_each(|p| inner.extend_from_slice(p));
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5C).collect();
    outer.extend(sha1(&inner));
    sha1(&outer)
}

fn pbkdf2(name: &str, password: &[u8], salt: &[u8], rounds: usize, bytes: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut n = 1u32;
    while out.len() < bytes {
        let mut u = hmac(name, password, &[salt, &n.to_be_bytes()]);
        let mut t = u.clone();
        for _ in 1..rounds {
            u = hmac(name, password, &[&u]);
            t.iter_mut().zip(&u).for_each(|(t, u)| *t ^= u);
        }
        out.extend(t);
        n += 1;
    }
    out.truncate(bytes);
    out
}

fn hkdf(name: &str, key: &[u8], salt: &[u8], info: &[u8], bytes: usize) -> Option<Vec<u8>> {
    let len = digest(name, &[]).len();
    if bytes > 255 * len {
        return None;
    }
    let prk = hmac(name, if salt.is_empty() { &[0; 64][..len] } else { salt }, &[key]);
    let (mut out, mut t, mut n) = (Vec::new(), Vec::new(), 1u8);
    while out.len() < bytes {
        t = hmac(name, &prk, &[&t, info, &[n]]);
        out.extend_from_slice(&t);
        n = n.wrapping_add(1);
    }
    out.truncate(bytes);
    Some(out)
}

fn cbc(key: &[u8], iv: &[u8], data: &[u8], seal: bool) -> Option<Vec<u8>> {
    let aes = Aes::new(key);
    let mut last: [u8; 16] = iv.try_into().ok()?;
    let mut all = data.to_vec();
    if seal {
        let pad = 16 - all.len() % 16;
        all.extend(vec![pad as u8; pad]);
    } else if all.is_empty() || all.len() % 16 != 0 {
        return None;
    }
    for b in all.chunks_exact_mut(16) {
        let was: [u8; 16] = (&*b).try_into().ok()?;
        let mut x = was;
        if seal {
            x.iter_mut().zip(last).for_each(|(x, l)| *x ^= l);
            aes.encrypt(&mut x);
            last = x;
        } else {
            aes.decrypt(&mut x);
            x.iter_mut().zip(last).for_each(|(x, l)| *x ^= l);
            last = was;
        }
        b.copy_from_slice(&x);
    }
    if !seal {
        let pad = *all.last()? as usize;
        if pad == 0 || pad > 16 || !all.ends_with(&vec![pad as u8; pad]) {
            return None;
        }
        all.truncate(all.len() - pad);
    }
    Some(all)
}

fn ctr(key: &[u8], counter: &[u8], bits: u32, data: &[u8]) -> Option<Vec<u8>> {
    let aes = Aes::new(key);
    let first = u128::from_be_bytes(counter.try_into().ok()?);
    let mask = if bits >= 128 { u128::MAX } else { (1 << bits) - 1 };
    let mut all = data.to_vec();
    for (i, b) in all.chunks_mut(16).enumerate() {
        let mut k = (first & !mask | first.wrapping_add(i as u128) & mask).to_be_bytes();
        aes.encrypt(&mut k);
        b.iter_mut().zip(k).for_each(|(b, k)| *b ^= k);
    }
    Some(all)
}

fn random(n: usize) -> Option<Vec<u8>> {
    let mut b = vec![0; n];
    justrt::line::random(&mut b).then_some(b)
}

/// The private number and the public point of `d`.
fn pair(curve: Curve, d: &[u8]) -> Option<Vec<u8>> {
    if d.len() != curve.len() || d.iter().all(|b| *b == 0) {
        return None;
    }
    let (k, point) = ec::keypair(curve, d);
    let mut out = bigint::to_be(&k, curve.len());
    out.extend(point);
    Some(out)
}

/// ECDSA (FIPS 186-4): r and s one after the other.
fn sign(curve: Curve, d: &[u8], hash: &[u8]) -> Option<Vec<u8>> {
    let len = curve.len();
    let group = ec::Group::new(curve);
    let n = Mont::new(group.order());
    let size = group.order().len();
    let below = |b: &[u8]| {
        let mut v = bigint::resize(&bigint::from_be(b), size);
        if bigint::cmp(&v, group.order()) != Ordering::Less {
            v = bigint::resize(&bigint::sub(&v, group.order()), size);
        }
        v
    };
    // The leftmost bytes of the hash, as many as the order has.
    let e = below(&hash[..hash.len().min(len)]);
    let d = below(d);
    for _ in 0..8 {
        let (k, point) = ec::keypair(curve, &random(len)?);
        let r = below(&point[1..=len]);
        if bigint::is_zero(&r) {
            continue;
        }
        let k = n.inv(&n.to(&bigint::resize(&k, size)));
        let rd = n.mul(&n.to(&r), &n.to(&d));
        let s = n.from(&n.mul(&k, &n.add(&n.to(&e), &rd)));
        if !bigint::is_zero(&s) {
            let mut out = bigint::to_be(&r, len);
            out.extend(bigint::to_be(&s, len));
            return Some(out);
        }
    }
    None
}

/// Does what `job` says with `data`; None when it cannot.
pub fn sum(job: &Value, data: &[u8]) -> Option<Vec<u8>> {
    let mut parts: Vec<&[u8]> = Vec::new();
    let mut rest = data;
    for n in job.get("cuts").as_array() {
        let (a, b) = rest.split_at_checked(n.as_i64()? as usize)?;
        parts.push(a);
        rest = b;
    }
    parts.resize(4, &[]);
    let [a, b, c, d] = [parts[0], parts[1], parts[2], parts[3]];
    let hash = job.get("hash").str();
    let curve = if job.get("curve").str() == "P-384" { Curve::P384 } else { Curve::P256 };
    let bytes = job.get("bytes").as_i64().unwrap_or(0).max(0) as usize;
    let seal = job.get("seal").as_bool() == Some(true);
    let yes = |good: bool| Some(vec![good as u8]);
    if bytes > MOST_BYTES {
        return None;
    }
    match job.get("op").str() {
        "digest" => Some(digest(hash, a)),
        "hmac" => Some(hmac(hash, a, &[b])),
        "hmac-verify" => yes(ct_eq(&hmac(hash, a, &[b]), c)),
        "pbkdf2" => {
            let rounds = job.get("rounds").as_i64()? as usize;
            (rounds > 0 && rounds <= MOST_ROUNDS).then(|| pbkdf2(hash, a, b, rounds, bytes))
        }
        "hkdf" => hkdf(hash, a, b, c, bytes),
        "aes-gcm" => {
            let iv = b.try_into().ok()?;
            let mut out = d.to_vec();
            if seal {
                Gcm::new(a).seal(iv, c, &mut out);
                return Some(out);
            }
            Gcm::new(a).open(iv, c, &mut out).then_some(out)
        }
        "aes-cbc" => cbc(a, b, d, seal),
        "aes-ctr" => ctr(a, b, job.get("bits").as_i64()? as u32, d),
        "pair" => pair(curve, &random(curve.len())?),
        "public" => pair(curve, a).map(|p| p[curve.len()..].to_vec()),
        "shared" => ec::shared(curve, &bigint::from_be(a), b),
        "sign" => sign(curve, a, &digest(hash, b)),
        "verify" => {
            let (r, s) = c.split_at_checked(curve.len())?;
            yes(ec::verify(curve, a, &digest(hash, b), r, s))
        }
        "rsa" => {
            let check = if job.get("pss").as_bool() == Some(true) { rsa::verify_pss } else { rsa::verify_pkcs1 };
            yes(check(a, b, alg(hash)?, c, d))
        }
        _ => None,
    }
}

