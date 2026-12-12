//! The 802.1X supplicant's EAP side (RFC 3748), for WPA2/WPA3-Enterprise
//! networks such as eduroam: EAP-PEAP (version 0, with EAP-MSCHAPv2 inside)
//! and EAP-TTLS (with MS-CHAPv2 or PAP inside), over a TLS 1.2 tunnel from
//! justtls. The access point relays EAP between the station and the
//! network's authentication server; once the server is satisfied both
//! derive the same key (the MSK), whose first half is the PMK of the 4-way
//! handshake.
//!
//! The server's certificate: with a domain configured it must be for that
//! domain (or one of its subdomains) and come from a trusted authority;
//! without, the certificate seen the first time can be remembered
//! ([`Peer::server_pin`]) and must be the same the next times.

use crate::mschap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use justtls::sha2::Sha256;
use justtls::tls::{Client, Error as TlsError};
use justtls::x509::Root;

pub const CODE_REQUEST: u8 = 1;
pub const CODE_RESPONSE: u8 = 2;
pub const CODE_SUCCESS: u8 = 3;
pub const CODE_FAILURE: u8 = 4;
pub const TYPE_IDENTITY: u8 = 1;
pub const TYPE_NOTIFICATION: u8 = 2;
pub const TYPE_NAK: u8 = 3;
pub const TYPE_TTLS: u8 = 21;
pub const TYPE_PEAP: u8 = 25;
pub const TYPE_MSCHAPV2: u8 = 26;
pub const TYPE_TLV: u8 = 33;

const FLAG_LENGTH: u8 = 0x80;
const FLAG_MORE: u8 = 0x40;
const FLAG_START: u8 = 0x20;
/// TLS bytes per EAP message (the access point's frames stay under 1400).
const FRAGMENT: usize = 1000;

/// How to log in to an Enterprise network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EapConfig {
    /// The user name ("mario.rossi@uni.example").
    pub identity: Vec<u8>,
    /// The name shown outside the tunnel; default: "anonymous@" and the
    /// realm of the identity (or the identity, without a realm).
    pub anonymous: Option<Vec<u8>>,
    pub password: Vec<u8>,
    /// EAP-TTLS with PAP inside instead of MS-CHAPv2.
    pub ttls_pap: bool,
    /// The server's certificate must be for this domain.
    pub domain: Option<String>,
    /// Without a domain: the SHA-256 of the server's certificate seen before.
    pub pin: Option<[u8; 32]>,
}

impl EapConfig {
    pub fn outer_identity(&self) -> Vec<u8> {
        if let Some(a) = &self.anonymous {
            return a.clone();
        }
        match self.identity.iter().position(|&c| c == b'@') {
            Some(at) => [b"anonymous".as_slice(), &self.identity[at..]].concat(),
            None => self.identity.clone(),
        }
    }
}

/// Why the authentication failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EapError {
    /// The server refused the user name or the password.
    Credentials,
    /// The server's certificate is not the expected one.
    Certificate,
    /// The server offers only methods justOS does not speak.
    Unsupported,
    /// The server did not follow the protocol (or proved it does not know
    /// the password: not the real server).
    Protocol,
}

/// What [`Peer::input`] asks for.
#[derive(Debug, Default)]
pub struct Step {
    /// An EAP packet to send.
    pub reply: Option<Vec<u8>>,
    /// Authenticated (the MSK) or failed.
    pub done: Option<Result<Vec<u8>, EapError>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Outer,
    /// The TLS handshake.
    Tunnel,
    /// Inside the tunnel.
    Inner,
    /// The inner method succeeded: waiting for EAP-Success.
    Done,
}

pub struct Peer {
    cfg: EapConfig,
    roots: &'static [Root],
    now: u64,
    rng: fn(&mut [u8]),
    method: u8,
    phase: Phase,
    tls: Option<Client<'static>>,
    /// TLS bytes of a fragmented message from the server.
    inbuf: Vec<u8>,
    /// TLS bytes still to send (in fragments).
    outbuf: Vec<u8>,
    out_first: bool,
    out_total: usize,
    /// MS-CHAPv2: the challenges, to check the server's answer.
    chap: Option<([u8; 16], [u8; 16], [u8; 24])>,
    inner_ok: bool,
    pin: Option<[u8; 32]>,
}

fn packet(code: u8, id: u8, typ: Option<u8>, data: &[u8]) -> Vec<u8> {
    let len = 4 + typ.map_or(0, |_| 1) + data.len();
    let mut p = vec![code, id];
    p.extend_from_slice(&(len as u16).to_be_bytes());
    if let Some(t) = typ {
        p.push(t);
    }
    p.extend_from_slice(data);
    p
}

/// A TTLS attribute (RFC 5281: Diameter AVP), padded to four bytes.
fn avp(code: u32, vendor: Option<u32>, data: &[u8]) -> Vec<u8> {
    let mut a = code.to_be_bytes().to_vec();
    let flags = 0x40 | if vendor.is_some() { 0x80 } else { 0 };
    let len = 8 + vendor.map_or(0, |_| 4) + data.len();
    a.push(flags);
    a.extend_from_slice(&(len as u32).to_be_bytes()[1..]);
    if let Some(v) = vendor {
        a.extend_from_slice(&v.to_be_bytes());
    }
    a.extend_from_slice(data);
    while a.len() % 4 != 0 {
        a.push(0);
    }
    a
}

/// The attributes in a TTLS message: (code, vendor, data).
fn parse_avps(mut b: &[u8]) -> Vec<(u32, u32, &[u8])> {
    let mut v = Vec::new();
    while b.len() >= 8 {
        let code = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let flags = b[4];
        let len = u32::from_be_bytes([0, b[5], b[6], b[7]]) as usize;
        if len < 8 || len > b.len() {
            break;
        }
        let (vendor, data) = if flags & 0x80 != 0 && len >= 12 {
            (u32::from_be_bytes([b[8], b[9], b[10], b[11]]), &b[12..len])
        } else {
            (0, &b[8..len])
        };
        v.push((code, vendor, data));
        let step = (len + 3) & !3;
        b = b.get(step..).unwrap_or(&[]);
    }
    v
}

const MS: u32 = 311;

impl Peer {
    pub fn new(cfg: EapConfig, roots: &'static [Root], now: u64, rng: fn(&mut [u8])) -> Peer {
        Peer {
            cfg,
            roots,
            now,
            rng,
            method: 0,
            phase: Phase::Outer,
            tls: None,
            inbuf: Vec::new(),
            outbuf: Vec::new(),
            out_first: true,
            out_total: 0,
            chap: None,
            inner_ok: false,
            pin: None,
        }
    }

    /// The SHA-256 of the server's certificate (once the tunnel is up).
    pub fn server_pin(&self) -> Option<[u8; 32]> {
        self.pin
    }

    /// The method in use ("PEAP", "TTLS"), for the log.
    pub fn method_name(&self) -> &'static str {
        match self.method {
            TYPE_PEAP => "PEAP/MSCHAPv2",
            TYPE_TTLS if self.cfg.ttls_pap => "TTLS/PAP",
            TYPE_TTLS => "TTLS/MSCHAPv2",
            _ => "EAP",
        }
    }

    fn fail(e: EapError) -> Step {
        Step { reply: None, done: Some(Err(e)) }
    }

    /// An EAP packet from the authenticator.
    pub fn input(&mut self, p: &[u8]) -> Step {
        if p.len() < 4 {
            return Step::default();
        }
        let (code, id) = (p[0], p[1]);
        let len = (u16::from_be_bytes([p[2], p[3]]) as usize).min(p.len());
        match code {
            CODE_SUCCESS => {
                if self.phase == Phase::Done || (self.method == TYPE_TTLS && self.phase == Phase::Inner && self.cfg.ttls_pap) {
                    return match self.msk() {
                        Some(k) => Step { reply: None, done: Some(Ok(k)) },
                        None => Self::fail(EapError::Protocol),
                    };
                }
                return Self::fail(EapError::Protocol);
            }
            CODE_FAILURE => {
                let e = match self.phase {
                    Phase::Inner | Phase::Done => EapError::Credentials,
                    Phase::Tunnel => EapError::Protocol,
                    Phase::Outer if self.method == 0 => EapError::Credentials,
                    Phase::Outer => EapError::Unsupported,
                };
                return Self::fail(e);
            }
            CODE_REQUEST if len >= 5 => {}
            _ => return Step::default(),
        }
        let typ = p[4];
        let data = &p[5..len];
        let reply = |t: u8, d: &[u8]| Step { reply: Some(packet(CODE_RESPONSE, id, Some(t), d)), done: None };
        match typ {
            TYPE_IDENTITY => reply(TYPE_IDENTITY, &self.cfg.outer_identity()),
            TYPE_NOTIFICATION => reply(TYPE_NOTIFICATION, &[]),
            TYPE_PEAP | TYPE_TTLS => self.tunnel(id, typ, data),
            _ if self.method == 0 => reply(TYPE_NAK, &[TYPE_PEAP, TYPE_TTLS]),
            _ => Self::fail(EapError::Unsupported),
        }
    }

    fn msk(&self) -> Option<Vec<u8>> {
        let label: &[u8] = if self.method == TYPE_PEAP { b"client EAP encryption" } else { b"ttls keying material" };
        self.tls.as_ref()?.export_keying_material(label, 64)
    }

    /// A message of the TLS tunnel (PEAP or TTLS framing).
    fn tunnel(&mut self, id: u8, typ: u8, data: &[u8]) -> Step {
        let Some(&flags) = data.first() else { return Self::fail(EapError::Protocol) };
        if self.method == 0 {
            if flags & FLAG_START == 0 {
                return Self::fail(EapError::Protocol);
            }
            self.method = typ;
            self.phase = Phase::Tunnel;
            let domain = self.cfg.domain.clone();
            let mut c = Client::new_eap(domain.as_deref(), self.roots, self.now, self.rng);
            self.outbuf = c.take_output();
            self.out_first = true;
            self.out_total = self.outbuf.len();
            self.tls = Some(c);
            return self.send_fragment(id);
        }
        if typ != self.method {
            return Self::fail(EapError::Protocol);
        }
        let mut off = 1;
        if flags & FLAG_LENGTH != 0 {
            off += 4;
        }
        let payload = data.get(off..).unwrap_or(&[]);
        if payload.is_empty() && !self.outbuf.is_empty() {
            // The server acknowledged a fragment: the next one.
            return self.send_fragment(id);
        }
        self.inbuf.extend_from_slice(payload);
        if flags & FLAG_MORE != 0 {
            return self.ack(id);
        }
        let input = core::mem::take(&mut self.inbuf);
        let Some(tls) = self.tls.as_mut() else { return Self::fail(EapError::Protocol) };
        if !input.is_empty() {
            if let Err(e) = tls.feed(&input) {
                return Self::fail(match e {
                    TlsError::Certificate(_) => EapError::Certificate,
                    TlsError::Unsupported => EapError::Unsupported,
                    _ => EapError::Protocol,
                });
            }
        }
        // The server's certificate, before anything goes back.
        if self.pin.is_none() {
            if let Some(leaf) = tls.peer_certificates().first() {
                let mut h = Sha256::new();
                h.update(leaf);
                let pin = h.finish();
                if self.cfg.domain.is_none() && self.cfg.pin.is_some_and(|p| !justtls::ct_eq(&p, &pin)) {
                    return Self::fail(EapError::Certificate);
                }
                self.pin = Some(pin);
            }
        }
        let mut sent = false;
        if tls.connected() {
            if self.phase == Phase::Tunnel {
                self.phase = Phase::Inner;
                if self.method == TYPE_TTLS {
                    if let Err(e) = self.ttls_send() {
                        return Self::fail(e);
                    }
                    sent = true;
                }
            }
            let tls = self.tls.as_mut().unwrap();
            let mut plain = vec![0u8; tls.pending()];
            let n = tls.read(&mut plain);
            plain.truncate(n);
            if !plain.is_empty() {
                let r = if self.method == TYPE_PEAP { self.peap_inner(id, &plain) } else { self.ttls_inner(&plain) };
                match r {
                    Ok(s) => sent |= s,
                    Err(e) => return Self::fail(e),
                }
            }
        }
        let tls = self.tls.as_mut().unwrap();
        let out = tls.take_output();
        if out.is_empty() && !sent {
            return self.ack(id);
        }
        self.outbuf = out;
        self.out_first = true;
        self.out_total = self.outbuf.len();
        self.send_fragment(id)
    }

    fn ack(&self, id: u8) -> Step {
        Step { reply: Some(packet(CODE_RESPONSE, id, Some(self.method), &[0])), done: None }
    }

    fn send_fragment(&mut self, id: u8) -> Step {
        let n = self.outbuf.len().min(FRAGMENT);
        let more = n < self.outbuf.len();
        let mut d = Vec::with_capacity(n + 5);
        if self.out_first && more {
            d.push(FLAG_LENGTH | FLAG_MORE);
            d.extend_from_slice(&(self.out_total as u32).to_be_bytes());
        } else {
            d.push(if more { FLAG_MORE } else { 0 });
        }
        d.extend(self.outbuf.drain(..n));
        self.out_first = false;
        Step { reply: Some(packet(CODE_RESPONSE, id, Some(self.method), &d)), done: None }
    }

    fn write(&mut self, data: &[u8]) -> Result<(), EapError> {
        self.tls.as_mut().unwrap().write(data).map_err(|_| EapError::Protocol)
    }

    fn random16(&self) -> [u8; 16] {
        let mut r = [0u8; 16];
        (self.rng)(&mut r);
        r
    }

    // ------------------------------------------------------------------------
    // PEAP version 0: EAP inside, without its header (but for EAP-TLV)

    fn peap_inner(&mut self, outer_id: u8, plain: &[u8]) -> Result<bool, EapError> {
        let full = plain.len() >= 4
            && (CODE_REQUEST..=CODE_FAILURE).contains(&plain[0])
            && u16::from_be_bytes([plain[2], plain[3]]) as usize == plain.len()
            && (plain[0] != CODE_REQUEST || plain.get(4) == Some(&TYPE_TLV));
        if full {
            let (code, id) = (plain[0], plain[1]);
            match code {
                CODE_SUCCESS if self.inner_ok => {
                    self.phase = Phase::Done;
                    return Ok(false);
                }
                CODE_SUCCESS | CODE_FAILURE => return Err(EapError::Credentials),
                _ => {}
            }
            // EAP-TLV: the result of the inner method; echo it if success.
            let tlvs = &plain[5..];
            let mut i = 0;
            let mut result = None;
            while i + 4 <= tlvs.len() {
                let t = u16::from_be_bytes([tlvs[i], tlvs[i + 1]]) & 0x3FFF;
                let l = u16::from_be_bytes([tlvs[i + 2], tlvs[i + 3]]) as usize;
                if t == 3 && l == 2 && i + 6 <= tlvs.len() {
                    result = Some(u16::from_be_bytes([tlvs[i + 4], tlvs[i + 5]]));
                }
                i += 4 + l;
            }
            let ok = result == Some(1) && self.inner_ok;
            let status: u16 = if ok { 1 } else { 2 };
            let mut d = vec![0x80, 0x03, 0x00, 0x02];
            d.extend_from_slice(&status.to_be_bytes());
            let p = packet(CODE_RESPONSE, id, Some(TYPE_TLV), &d);
            self.write(&p)?;
            if ok {
                self.phase = Phase::Done;
            }
            return Ok(true);
        }
        let _ = outer_id;
        let typ = plain[0];
        let data = &plain[1..];
        let resp = match typ {
            TYPE_IDENTITY => [&[TYPE_IDENTITY][..], &self.cfg.identity].concat(),
            TYPE_MSCHAPV2 => self.mschapv2(data)?,
            _ => vec![TYPE_NAK, TYPE_MSCHAPV2],
        };
        self.write(&resp)?;
        Ok(true)
    }

    /// EAP-MSCHAPv2 (headerless: the type first).
    fn mschapv2(&mut self, d: &[u8]) -> Result<Vec<u8>, EapError> {
        let op = *d.first().ok_or(EapError::Protocol)?;
        match op {
            1 => {
                // Challenge: id, MS-Length, value size (16), challenge, name.
                if d.len() < 21 || d[4] != 16 {
                    return Err(EapError::Protocol);
                }
                let ms_id = d[1];
                let auth: [u8; 16] = d[5..21].try_into().unwrap();
                let peer = self.random16();
                let user = self.cfg.identity.clone();
                let nt = mschap::nt_response(&auth, &peer, &user, &self.cfg.password);
                self.chap = Some((auth, peer, nt));
                let ms_len = 4 + 1 + 49 + user.len();
                let mut r = vec![TYPE_MSCHAPV2, 2, ms_id];
                r.extend_from_slice(&(ms_len as u16).to_be_bytes());
                r.push(49);
                r.extend_from_slice(&peer);
                r.extend_from_slice(&[0; 8]);
                r.extend_from_slice(&nt);
                r.push(0);
                r.extend_from_slice(&user);
                Ok(r)
            }
            3 => {
                // Success: "S=<40 hex> M=...".
                let msg = d.get(4..).unwrap_or(&[]);
                if !self.check_authenticator(msg) {
                    return Err(EapError::Protocol);
                }
                self.inner_ok = true;
                Ok(vec![TYPE_MSCHAPV2, 3])
            }
            4 => Err(EapError::Credentials),
            _ => Err(EapError::Protocol),
        }
    }

    fn check_authenticator(&self, msg: &[u8]) -> bool {
        let Some((auth, peer, nt)) = &self.chap else { return false };
        let want = mschap::authenticator_response(&self.cfg.password, nt, peer, auth, &self.cfg.identity);
        msg.len() >= 42 && msg[..42].eq_ignore_ascii_case(want.as_bytes())
    }

    // ------------------------------------------------------------------------
    // TTLS: attributes inside

    fn ttls_send(&mut self) -> Result<(), EapError> {
        let mut m = avp(1, None, &self.cfg.identity);
        if self.cfg.ttls_pap {
            let mut pw = self.cfg.password.clone();
            while pw.is_empty() || pw.len() % 16 != 0 {
                pw.push(0);
            }
            m.extend(avp(2, None, &pw));
        } else {
            let c = self.tls.as_ref().unwrap().export_keying_material(b"ttls challenge", 17).ok_or(EapError::Protocol)?;
            let auth: [u8; 16] = c[..16].try_into().unwrap();
            let ident = c[16];
            let peer = self.random16();
            let nt = mschap::nt_response(&auth, &peer, &self.cfg.identity, &self.cfg.password);
            self.chap = Some((auth, peer, nt));
            let mut resp = vec![ident, 0];
            resp.extend_from_slice(&peer);
            resp.extend_from_slice(&[0; 8]);
            resp.extend_from_slice(&nt);
            m.extend(avp(11, Some(MS), &auth));
            m.extend(avp(25, Some(MS), &resp));
        }
        self.write(&m)
    }

    fn ttls_inner(&mut self, plain: &[u8]) -> Result<bool, EapError> {
        for (code, vendor, data) in parse_avps(plain) {
            match (vendor, code) {
                (MS, 26) => {
                    // MS-CHAP2-Success: ident, "S=...".
                    if !self.check_authenticator(data.get(1..).unwrap_or(&[])) {
                        return Err(EapError::Protocol);
                    }
                    self.inner_ok = true;
                    self.phase = Phase::Done;
                }
                (MS, 2) => return Err(EapError::Credentials),
                _ => {}
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outer_identity() {
        let mut c = EapConfig { identity: b"mario@uni.example".to_vec(), ..EapConfig::default() };
        assert_eq!(c.outer_identity(), b"anonymous@uni.example");
        c.identity = b"mario".to_vec();
        assert_eq!(c.outer_identity(), b"mario");
        c.anonymous = Some(b"x@y".to_vec());
        assert_eq!(c.outer_identity(), b"x@y");
    }

    #[test]
    fn avps() {
        let m = [avp(1, None, b"abc"), avp(26, Some(MS), b"\x07S=1")].concat();
        assert_eq!(m.len(), 12 + 16);
        let v = parse_avps(&m);
        assert_eq!(v, vec![(1, 0, &b"abc"[..]), (26, MS, &b"\x07S=1"[..])]);
    }
}
