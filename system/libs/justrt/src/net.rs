//! HTTP and HTTPS for programs (`HTTP`): the kernel makes the connection,
//! TLS included, once the app has the network permission.

use crate::sys;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// A reply: status code, headers, body.
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Sends `method` to `url` with `headers` and `body`, and waits for the
/// reply.
pub fn request(method: &str, url: &str, headers: &[(&str, &str)], body: &[u8]) -> crate::Result<Reply> {
    let req = write(method, url, headers, body);
    let mut buf = vec![0u8; 256 << 10];
    let n = sys::check(sys::call(sys::HTTP, req.as_ptr() as u64, req.len() as u64, buf.as_mut_ptr() as u64, buf.len() as u64, 0))? as usize;
    if n > buf.len() {
        buf = vec![0u8; n];
        sys::check(sys::call(sys::HTTP_READ, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0))?;
    }
    buf.truncate(n);
    parse(&buf)
}

/// A request under way, given up when dropped.
pub struct Pending(u64);

/// As [`request`], without waiting for the reply: ask [`Pending::poll`].
pub fn start(method: &str, url: &str, headers: &[(&str, &str)], body: &[u8]) -> crate::Result<Pending> {
    let req = write(method, url, headers, body);
    sys::check(sys::call(sys::HTTP_START, req.as_ptr() as u64, req.len() as u64, 0, 0, 0)).map(Pending)
}

impl Pending {
    /// The reply, once it has come.
    pub fn poll(&mut self) -> Option<crate::Result<Reply>> {
        let got = |buf: &mut [u8]| sys::check(sys::call(sys::HTTP_POLL, self.0, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0));
        // Its length first; a real buffer, as an empty one gives it up.
        let n = match got(&mut [0]) {
            Err(crate::Error::Timeout) => return None,
            Err(e) => {
                self.0 = 0;
                return Some(Err(e));
            }
            Ok(n) => n as usize,
        };
        let mut buf = vec![0u8; n.max(1)];
        let r = got(&mut buf);
        self.0 = 0;
        Some(r.and_then(|_| parse(&buf)))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.0 != 0 {
            sys::call(sys::HTTP_POLL, self.0, 0, 0, 0, 0);
        }
    }
}

fn write(method: &str, url: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut req = Vec::with_capacity(url.len() + body.len() + 64);
    req.extend_from_slice(method.as_bytes());
    req.push(b' ');
    req.extend_from_slice(url.as_bytes());
    req.push(b'\n');
    for (k, v) in headers {
        req.extend_from_slice(k.as_bytes());
        req.extend_from_slice(b": ");
        req.extend_from_slice(v.as_bytes());
        req.push(b'\n');
    }
    req.push(b'\n');
    req.extend_from_slice(body);
    req
}

/// A GET of `url`.
pub fn get(url: &str) -> crate::Result<Reply> {
    request("GET", url, &[], &[])
}

fn parse(raw: &[u8]) -> crate::Result<Reply> {
    let split = raw.windows(2).position(|w| w == b"\n\n").ok_or(crate::Error::Io)?;
    let head = core::str::from_utf8(&raw[..split]).map_err(|_| crate::Error::Io)?;
    let mut lines = head.split('\n');
    let status = lines.next().and_then(|l| l.trim().parse().ok()).ok_or(crate::Error::Io)?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (String::from(k.trim()), String::from(v.trim())))
        .collect();
    Ok(Reply { status, headers, body: raw[split + 2..].to_vec() })
}
