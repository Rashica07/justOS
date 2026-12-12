//! TKIP (IEEE 802.11-2020 §12.5.2), receive side only: the group cipher of
//! mixed WPA/WPA2 networks, whose stations all use CCMP between themselves
//! and the access point while broadcasts stay under TKIP for older devices.
//! Key mixing, RC4, the CRC-32 ICV and Michael.

use alloc::vec::Vec;
use justtls::aes::SBOX;

/// The TKIP S-box entry: two AES S-box products in one 16-bit word.
fn s16(v: u16) -> u16 {
    let t = |b: u8| -> u16 {
        let s = SBOX[b as usize];
        let x2 = (s << 1) ^ if s & 0x80 != 0 { 0x1B } else { 0 };
        ((x2 as u16) << 8) | (x2 ^ s) as u16
    };
    t(v as u8) ^ t((v >> 8) as u8).swap_bytes()
}

fn tk16(tk: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([tk[i], tk[i + 1]])
}

/// Phase 1: the transmitter's address and the high 32 bits of the counter.
pub fn phase1(tk: &[u8], ta: &[u8; 6], iv32: u32) -> [u16; 5] {
    let mut p = [iv32 as u16, (iv32 >> 16) as u16, tk16(ta, 0), tk16(ta, 2), tk16(ta, 4)];
    for i in 0..8usize {
        let j = 2 * (i & 1);
        p[0] = p[0].wrapping_add(s16(p[4] ^ tk16(tk, j)));
        p[1] = p[1].wrapping_add(s16(p[0] ^ tk16(tk, 4 + j)));
        p[2] = p[2].wrapping_add(s16(p[1] ^ tk16(tk, 8 + j)));
        p[3] = p[3].wrapping_add(s16(p[2] ^ tk16(tk, 12 + j)));
        p[4] = p[4].wrapping_add(s16(p[3] ^ tk16(tk, j))).wrapping_add(i as u16);
    }
    p
}

/// Phase 2: the per-packet RC4 key.
pub fn phase2(tk: &[u8], p1: &[u16; 5], iv16: u16) -> [u8; 16] {
    let mut k = [p1[0], p1[1], p1[2], p1[3], p1[4], p1[4].wrapping_add(iv16)];
    for i in 0..6 {
        let prev = k[(i + 5) % 6];
        k[i] = k[i].wrapping_add(s16(prev ^ tk16(tk, 2 * i)));
    }
    k[0] = k[0].wrapping_add((k[5] ^ tk16(tk, 12)).rotate_right(1));
    k[1] = k[1].wrapping_add((k[0] ^ tk16(tk, 14)).rotate_right(1));
    for i in 2..6 {
        k[i] = k[i].wrapping_add(k[i - 1].rotate_right(1));
    }
    let mut seed = [0u8; 16];
    seed[0] = (iv16 >> 8) as u8;
    seed[1] = (((iv16 >> 8) as u8) | 0x20) & 0x7F;
    seed[2] = iv16 as u8;
    seed[3] = ((k[5] ^ tk16(tk, 0)) >> 1) as u8;
    for i in 0..6 {
        seed[4 + 2 * i..6 + 2 * i].copy_from_slice(&k[i].to_le_bytes());
    }
    seed
}

pub fn rc4(key: &[u8], data: &mut [u8]) {
    let mut s: [u8; 256] = core::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    for b in data.iter_mut() {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        *b ^= s[s[i as usize].wrapping_add(s[j as usize]) as usize];
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// Michael over the destination, the source, the priority and the data.
pub fn michael(key: &[u8], da: &[u8], sa: &[u8], priority: u8, data: &[u8]) -> [u8; 8] {
    let mut m = Vec::with_capacity(data.len() + 24);
    m.extend_from_slice(da);
    m.extend_from_slice(sa);
    m.extend_from_slice(&[priority, 0, 0, 0]);
    m.extend_from_slice(data);
    michael_raw(key, &m)
}

pub fn michael_raw(key: &[u8], msg: &[u8]) -> [u8; 8] {
    let mut l = u32::from_le_bytes([key[0], key[1], key[2], key[3]]);
    let mut r = u32::from_le_bytes([key[4], key[5], key[6], key[7]]);
    let mut m = msg.to_vec();
    m.push(0x5A);
    m.extend_from_slice(&[0; 4]);
    while m.len() % 4 != 0 {
        m.push(0);
    }
    for w in m.chunks(4) {
        l ^= u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        r ^= l.rotate_left(17);
        l = l.wrapping_add(r);
        r ^= ((l & 0xFF00_FF00) >> 8) | ((l & 0x00FF_00FF) << 8);
        l = l.wrapping_add(r);
        r ^= l.rotate_left(3);
        l = l.wrapping_add(r);
        r ^= l.rotate_right(2);
        l = l.wrapping_add(r);
    }
    let mut out = [0u8; 8];
    out[..4].copy_from_slice(&l.to_le_bytes());
    out[4..].copy_from_slice(&r.to_le_bytes());
    out
}

/// The 48-bit counter of a TKIP header (IV and extended IV).
pub fn tsc(h: &[u8]) -> u64 {
    u64::from_le_bytes([h[2], h[0], h[4], h[5], h[6], h[7], 0, 0])
}

/// Decrypts a frame body under a 32-byte TKIP key (the encryption key, then
/// the sender's Michael key): the counter and the MSDU, or None if forged.
/// `ta` sends it; `da`, `sa` and `priority` are what Michael covers.
pub fn decrypt(key: &[u8], ta: &[u8; 6], da: &[u8], sa: &[u8], priority: u8, body: &[u8]) -> Option<(u64, Vec<u8>)> {
    if key.len() < 24 || body.len() < 8 + 8 + 4 || body[3] & 0x20 == 0 {
        return None;
    }
    let pn = tsc(body);
    let tk = &key[..16];
    let p1 = phase1(tk, ta, (pn >> 16) as u32);
    let seed = phase2(tk, &p1, pn as u16);
    let mut p = body[8..].to_vec();
    rc4(&seed, &mut p);
    let n = p.len() - 4;
    if crc32(&p[..n]).to_le_bytes() != p[n..] {
        return None;
    }
    p.truncate(n);
    let d = p.len() - 8;
    if michael(&key[16..24], da, sa, priority, &p[..d]) != p[d..] {
        return None;
    }
    p.truncate(d);
    Some((pn, p))
}

/// Encrypts as [`decrypt`] expects (for the tests and the simulator side).
pub fn encrypt(key: &[u8], ta: &[u8; 6], da: &[u8], sa: &[u8], priority: u8, pn: u64, key_id: u8, msdu: &[u8]) -> Vec<u8> {
    let tk = &key[..16];
    let iv16 = pn as u16;
    let mut out = alloc::vec![(iv16 >> 8) as u8, (((iv16 >> 8) as u8) | 0x20) & 0x7F, iv16 as u8, (key_id << 6) | 0x20];
    out.extend_from_slice(&((pn >> 16) as u32).to_le_bytes());
    let mut p = msdu.to_vec();
    p.extend_from_slice(&michael(&key[16..24], da, sa, priority, msdu));
    let icv = crc32(&p);
    p.extend_from_slice(&icv.to_le_bytes());
    let seed = phase2(tk, &phase1(tk, ta, (pn >> 16) as u32), iv16);
    rc4(&seed, &mut p);
    out.extend_from_slice(&p);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn michael_vectors() {
        // The chain of the Michael specification.
        let mut key = [0u8; 8];
        for (msg, want) in [
            ("", "82925c1ca1d130b8"),
            ("M", "434721ca40639b3f"),
            ("Mi", "e8f9becae97e5d29"),
            ("Mic", "90038fc6cf13c1db"),
            ("Mich", "d55e100510128986"),
            ("Michael", "0a942b124ecaa546"),
        ] {
            let out = michael_raw(&key, msg.as_bytes());
            assert_eq!(out.to_vec(), hex(want), "{msg}");
            key = out;
        }
    }

    #[test]
    fn crc_and_rc4() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let mut d = *b"Plaintext";
        rc4(b"Key", &mut d);
        assert_eq!(d.to_vec(), hex("bbf316e8d940af0ad3"));
    }

    #[test]
    fn sbox() {
        assert_eq!(s16(0x0000), 0xC6A5 ^ 0xA5C6);
        assert_eq!(s16(0x0001), 0xF884 ^ 0xA5C6);
        assert_eq!(s16(0x0100), 0xC6A5 ^ 0x84F8);
    }

    #[test]
    fn round_trip() {
        let key: Vec<u8> = (0..32).collect();
        let ta = [2, 0xA0, 0, 0, 0, 9];
        let da = [0xFF; 6];
        let sa = [2, 0xB0, 0, 0, 0, 9];
        let f = encrypt(&key, &ta, &da, &sa, 0, 0x1_0002, 1, b"hello, mixed network");
        let (pn, p) = decrypt(&key, &ta, &da, &sa, 0, &f).unwrap();
        assert_eq!((pn, p.as_slice()), (0x1_0002, &b"hello, mixed network"[..]));
        let mut bad = f.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(decrypt(&key, &ta, &da, &sa, 0, &bad).is_none());
        assert!(decrypt(&key, &ta, &da, &sa, 3, &f).is_none(), "Michael covers the priority");
    }
}
