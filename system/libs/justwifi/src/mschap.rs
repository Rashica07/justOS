//! MS-CHAPv2 (RFC 2759), the password check inside the tunnels of
//! EAP-PEAP and EAP-TTLS that most company and university networks
//! (eduroam) use, with the old ciphers it is built on: MD4 (RFC 1320) and
//! DES (FIPS 46-3). Both are broken as general ciphers; here they only do
//! what the protocol asks, inside TLS.

use crate::crypto::Sha1;
use alloc::string::String;
use alloc::vec::Vec;

// ----------------------------------------------------------------------------
// MD4

pub fn md4(data: &[u8]) -> [u8; 16] {
    let mut h: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_le_bytes());
    for block in msg.chunks(64) {
        let mut x = [0u32; 16];
        for (i, w) in x.iter_mut().enumerate() {
            *w = u32::from_le_bytes(block[4 * i..4 * i + 4].try_into().unwrap());
        }
        let [mut a, mut b, mut c, mut d] = h;
        let f = |x: u32, y: u32, z: u32| (x & y) | (!x & z);
        let g = |x: u32, y: u32, z: u32| (x & y) | (x & z) | (y & z);
        let hh = |x: u32, y: u32, z: u32| x ^ y ^ z;
        for &i in &[0usize, 4, 8, 12] {
            a = a.wrapping_add(f(b, c, d)).wrapping_add(x[i]).rotate_left(3);
            d = d.wrapping_add(f(a, b, c)).wrapping_add(x[i + 1]).rotate_left(7);
            c = c.wrapping_add(f(d, a, b)).wrapping_add(x[i + 2]).rotate_left(11);
            b = b.wrapping_add(f(c, d, a)).wrapping_add(x[i + 3]).rotate_left(19);
        }
        for &i in &[0usize, 1, 2, 3] {
            let k = 0x5a827999u32;
            a = a.wrapping_add(g(b, c, d)).wrapping_add(x[i]).wrapping_add(k).rotate_left(3);
            d = d.wrapping_add(g(a, b, c)).wrapping_add(x[i + 4]).wrapping_add(k).rotate_left(5);
            c = c.wrapping_add(g(d, a, b)).wrapping_add(x[i + 8]).wrapping_add(k).rotate_left(9);
            b = b.wrapping_add(g(c, d, a)).wrapping_add(x[i + 12]).wrapping_add(k).rotate_left(13);
        }
        for &i in &[0usize, 2, 1, 3] {
            let k = 0x6ed9eba1u32;
            a = a.wrapping_add(hh(b, c, d)).wrapping_add(x[i]).wrapping_add(k).rotate_left(3);
            d = d.wrapping_add(hh(a, b, c)).wrapping_add(x[i + 8]).wrapping_add(k).rotate_left(9);
            c = c.wrapping_add(hh(d, a, b)).wrapping_add(x[i + 4]).wrapping_add(k).rotate_left(11);
            b = b.wrapping_add(hh(c, d, a)).wrapping_add(x[i + 12]).wrapping_add(k).rotate_left(15);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, w) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

// ----------------------------------------------------------------------------
// DES (one block, encryption only)

const IP: [u8; 64] = [
    58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6, 64, 56, 48, 40, 32, 24, 16, 8, 57, 49, 41,
    33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61, 53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
];
const FP: [u8; 64] = [
    40, 8, 48, 16, 56, 24, 64, 32, 39, 7, 47, 15, 55, 23, 63, 31, 38, 6, 46, 14, 54, 22, 62, 30, 37, 5, 45, 13, 53, 21, 61, 29, 36, 4, 44,
    12, 52, 20, 60, 28, 35, 3, 43, 11, 51, 19, 59, 27, 34, 2, 42, 10, 50, 18, 58, 26, 33, 1, 41, 9, 49, 17, 57, 25,
];
const E: [u8; 48] = [
    32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11, 12, 13, 12, 13, 14, 15, 16, 17, 16, 17, 18, 19, 20, 21, 20, 21, 22, 23, 24, 25, 24, 25,
    26, 27, 28, 29, 28, 29, 30, 31, 32, 1,
];
const P: [u8; 32] = [16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, 2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30, 6, 22, 11, 4, 25];
const PC1: [u8; 56] = [
    57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60, 52, 44, 36, 63, 55, 47, 39, 31, 23, 15, 7,
    62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29, 21, 13, 5, 28, 20, 12, 4,
];
const PC2: [u8; 48] = [
    14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41, 52, 31, 37, 47, 55, 30, 40, 51, 45, 33, 48,
    44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
];
const SHIFTS: [u8; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];
const S: [[u8; 64]; 8] = [
    [
        14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7, 0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11, 9, 5, 3, 8, 4, 1, 14, 8, 13, 6, 2, 11,
        15, 12, 9, 7, 3, 10, 5, 0, 15, 12, 8, 2, 4, 9, 1, 7, 5, 11, 3, 14, 10, 0, 6, 13,
    ],
    [
        15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10, 3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1, 10, 6, 9, 11, 5, 0, 14, 7, 11, 10, 4, 13, 1,
        5, 8, 12, 6, 9, 3, 2, 15, 13, 8, 10, 1, 3, 15, 4, 2, 11, 6, 7, 12, 0, 5, 14, 9,
    ],
    [
        10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8, 13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14, 12, 11, 15, 1, 13, 6, 4, 9, 8, 15, 3, 0,
        11, 1, 2, 12, 5, 10, 14, 7, 1, 10, 13, 0, 6, 9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12,
    ],
    [
        7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15, 13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12, 1, 10, 14, 9, 10, 6, 9, 0, 12, 11, 7, 13,
        15, 1, 3, 14, 5, 2, 8, 4, 3, 15, 0, 6, 10, 1, 13, 8, 9, 4, 5, 11, 12, 7, 2, 14,
    ],
    [
        2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9, 14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10, 3, 9, 8, 6, 4, 2, 1, 11, 10, 13, 7, 8,
        15, 9, 12, 5, 6, 3, 0, 14, 11, 8, 12, 7, 1, 14, 2, 13, 6, 15, 0, 9, 10, 4, 5, 3,
    ],
    [
        12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11, 10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14, 0, 11, 3, 8, 9, 14, 15, 5, 2, 8, 12, 3,
        7, 0, 4, 10, 1, 13, 11, 6, 4, 3, 2, 12, 9, 5, 15, 10, 11, 14, 1, 7, 6, 0, 8, 13,
    ],
    [
        4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1, 13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12, 2, 15, 8, 6, 1, 4, 11, 13, 12, 3, 7, 14,
        10, 15, 6, 8, 0, 5, 9, 2, 6, 11, 13, 8, 1, 4, 10, 7, 9, 5, 0, 15, 14, 2, 3, 12,
    ],
    [
        13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7, 1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11, 0, 14, 9, 2, 7, 11, 4, 1, 9, 12, 14, 2,
        0, 6, 10, 13, 15, 3, 5, 8, 2, 1, 14, 7, 4, 10, 8, 13, 15, 12, 9, 0, 3, 5, 6, 11,
    ],
];

/// Picks bits (numbered from 1, most significant first) of the `width`-bit
/// value `v`.
fn permute(v: u64, width: u32, table: &[u8]) -> u64 {
    let mut out = 0u64;
    for &t in table {
        out = (out << 1) | ((v >> (width - t as u32)) & 1);
    }
    out
}

pub fn des_encrypt(key: &[u8; 8], block: &[u8; 8]) -> [u8; 8] {
    let k = permute(u64::from_be_bytes(*key), 64, &PC1);
    let (mut c, mut d) = ((k >> 28) as u32 & 0x0FFF_FFFF, k as u32 & 0x0FFF_FFFF);
    let mut subkeys = [0u64; 16];
    for (i, sk) in subkeys.iter_mut().enumerate() {
        for _ in 0..SHIFTS[i] {
            c = ((c << 1) | (c >> 27)) & 0x0FFF_FFFF;
            d = ((d << 1) | (d >> 27)) & 0x0FFF_FFFF;
        }
        *sk = permute(((c as u64) << 28) | d as u64, 56, &PC2);
    }
    let v = permute(u64::from_be_bytes(*block), 64, &IP);
    let (mut l, mut r) = ((v >> 32) as u32, v as u32);
    for sk in subkeys {
        let x = permute(r as u64, 32, &E) ^ sk;
        let mut s = 0u32;
        for (i, sbox) in S.iter().enumerate() {
            let six = ((x >> (42 - 6 * i)) & 0x3F) as usize;
            let row = ((six & 0x20) >> 4) | (six & 1);
            let col = (six >> 1) & 0x0F;
            s = (s << 4) | sbox[row * 16 + col] as u32;
        }
        let f = permute(s as u64, 32, &P) as u32;
        let nl = r;
        r = l ^ f;
        l = nl;
    }
    permute(((r as u64) << 32) | l as u64, 64, &FP).to_be_bytes()
}

/// A DES key from 7 bytes (the eighth bit of each byte is parity, unused).
fn des_key(k7: &[u8]) -> [u8; 8] {
    let mut v = 0u64;
    for &b in k7 {
        v = (v << 8) | b as u64;
    }
    let mut k = [0u8; 8];
    for (i, b) in k.iter_mut().enumerate() {
        *b = (((v >> (49 - 7 * i)) & 0x7F) as u8) << 1;
    }
    k
}

// ----------------------------------------------------------------------------
// MS-CHAPv2

/// The NT password hash: MD4 of the password in UTF-16LE.
pub fn nt_hash(password: &[u8]) -> [u8; 16] {
    let text = String::from_utf8_lossy(password);
    let mut u = Vec::with_capacity(password.len() * 2);
    for c in text.encode_utf16() {
        u.extend_from_slice(&c.to_le_bytes());
    }
    md4(&u)
}

/// The user name the hashes use: without a "DOMAIN\" in front.
fn bare_user(user: &[u8]) -> &[u8] {
    match user.iter().rposition(|&c| c == b'\\') {
        Some(i) => &user[i + 1..],
        None => user,
    }
}

pub fn challenge_hash(peer: &[u8; 16], auth: &[u8; 16], user: &[u8]) -> [u8; 8] {
    let mut h = Sha1::new();
    h.update(peer);
    h.update(auth);
    h.update(bare_user(user));
    h.finish()[..8].try_into().unwrap()
}

/// The 24-byte answer to the server's challenge.
pub fn nt_response(auth: &[u8; 16], peer: &[u8; 16], user: &[u8], password: &[u8]) -> [u8; 24] {
    let ch = challenge_hash(peer, auth, user);
    let mut z = [0u8; 21];
    z[..16].copy_from_slice(&nt_hash(password));
    let mut out = [0u8; 24];
    for i in 0..3 {
        out[8 * i..8 * i + 8].copy_from_slice(&des_encrypt(&des_key(&z[7 * i..7 * i + 7]), &ch));
    }
    out
}

const MAGIC1: &[u8] = b"Magic server to client signing constant";
const MAGIC2: &[u8] = b"Pad to make it do more than one iteration";

/// What the server must answer ("S=" and 40 hex digits) if it knows the
/// password: proof that it is the real one.
pub fn authenticator_response(password: &[u8], nt_resp: &[u8; 24], peer: &[u8; 16], auth: &[u8; 16], user: &[u8]) -> String {
    let hh = md4(&nt_hash(password));
    let mut h = Sha1::new();
    h.update(&hh);
    h.update(nt_resp);
    h.update(MAGIC1);
    let digest = h.finish();
    let mut h = Sha1::new();
    h.update(&digest);
    h.update(&challenge_hash(peer, auth, user));
    h.update(MAGIC2);
    let d = h.finish();
    let mut s = String::from("S=");
    for b in d {
        s.push_str(&alloc::format!("{b:02X}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn md4_vectors() {
        assert_eq!(md4(b"").to_vec(), hex("31d6cfe0d16ae931b73c59d7e0c089c0"));
        assert_eq!(md4(b"abc").to_vec(), hex("a448017aaf21d8525fc10ae87aa6729d"));
        assert_eq!(
            md4(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890").to_vec(),
            hex("e33b4ddc9c38f2199c3e7b164fcc0536")
        );
    }

    #[test]
    fn des_vector() {
        let k: [u8; 8] = hex("133457799BBCDFF1").try_into().unwrap();
        let p: [u8; 8] = hex("0123456789ABCDEF").try_into().unwrap();
        assert_eq!(des_encrypt(&k, &p).to_vec(), hex("85E813540F0AB405"));
    }

    /// RFC 2759, section 9.2.
    #[test]
    fn rfc2759() {
        let auth: [u8; 16] = hex("5B5D7C7D7B3F2F3E3C2C602132262628").try_into().unwrap();
        let peer: [u8; 16] = hex("21402324255E262A28295F2B3A337C7E").try_into().unwrap();
        assert_eq!(challenge_hash(&peer, &auth, b"User").to_vec(), hex("D02E4386BCE91226"));
        assert_eq!(nt_hash(b"clientPass").to_vec(), hex("44EBBA8D5312B8D611474411F56989AE"));
        let r = nt_response(&auth, &peer, b"User", b"clientPass");
        assert_eq!(r.to_vec(), hex("82309ECD8D708B5EA08FAA3981CD83544233114A3D85D6DF"));
        assert_eq!(authenticator_response(b"clientPass", &r, &peer, &auth, b"User"), "S=407A5589115FD0D6209F510FE9C04566932CDA56");
    }
}
