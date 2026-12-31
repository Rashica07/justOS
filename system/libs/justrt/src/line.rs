//! Connections that stay open (`LINE`), with TLS or without: nothing here
//! waits.

use crate::sys;

/// A connection; closed when dropped.
pub struct Line(u64);

fn call(what: u64, id: u64, a: u64, b: u64) -> crate::Result<u64> {
    sys::check(sys::call(sys::LINE, what, id, a, b, 0))
}

impl Line {
    /// `to`: `http://host:port`, or `https://…` for TLS.
    pub fn open(to: &str) -> crate::Result<Line> {
        call(sys::LINE_OPEN, 0, to.as_ptr() as u64, to.len() as u64).map(Line)
    }

    /// What has come: None when nothing has yet, 0 bytes once the other side
    /// has closed.
    pub fn read(&self, to: &mut [u8]) -> crate::Result<Option<usize>> {
        match call(sys::LINE_READ, self.0, to.as_mut_ptr() as u64, to.len() as u64) {
            Ok(n) => Ok(Some(n as usize)),
            Err(crate::Error::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Sends all of it. False while the connection is not open yet.
    pub fn write(&self, data: &[u8]) -> crate::Result<bool> {
        match call(sys::LINE_WRITE, self.0, data.as_ptr() as u64, data.len() as u64) {
            Ok(_) => Ok(true),
            Err(crate::Error::Timeout) => Ok(false),
            Err(e) => Err(e),
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        let _ = call(sys::LINE_CLOSE, self.0, 0, 0);
    }
}

/// Random bytes fit for keys. False on a system too old to have them.
pub fn random(to: &mut [u8]) -> bool {
    to.chunks_mut(4096).all(|c| sys::check(sys::call(sys::RANDOM, c.as_mut_ptr() as u64, c.len() as u64, 0, 0, 0)).is_ok())
}
