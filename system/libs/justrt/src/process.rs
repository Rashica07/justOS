//! Programs: starting, waiting, ending; system information.

use crate::sys;
use crate::Result;

pub fn exit(code: i32) -> ! {
    sys::call(sys::EXIT, code as i64 as u64, 0, 0, 0, 0);
    unreachable!("the kernel does not return from exit")
}

/// Starts a program (`name` from sys:/apps, or a path). Returns its id.
pub fn spawn(name: &str, args: &str) -> Result<u32> {
    sys::check(sys::call(sys::SPAWN, name.as_ptr() as u64, name.len() as u64, args.as_ptr() as u64, args.len() as u64, 0)).map(|p| p as u32)
}

/// Sets the running thread's FS base (the C thread pointer).
pub fn set_fs(address: *const u8) -> Result<()> {
    sys::check(sys::call(sys::SET_FS, address as u64, 0, 0, 0, 0)).map(|_| ())
}

/// Opens a web address in the desktop's browser, without waiting for it.
pub fn open_web(url: &str) -> Result<()> {
    sys::check(sys::call(sys::OPEN_WEB, url.as_ptr() as u64, url.len() as u64, 0, 0, 0)).map(|_| ())
}

/// Starts a program whose console output is kept: read it with [`output`].
pub fn spawn_captured(name: &str, args: &str) -> Result<u32> {
    sys::check(sys::call(sys::SPAWN, name.as_ptr() as u64, name.len() as u64, args.as_ptr() as u64, args.len() as u64, sys::SPAWN_CAPTURE)).map(|p| p as u32)
}

/// Everything a program started with [`spawn_captured`] has written so far
/// (after [`wait`], all of it).
pub fn output(pid: u32) -> Result<alloc::vec::Vec<u8>> {
    let mut all = alloc::vec::Vec::new();
    let mut buf = alloc::vec![0u8; 16 << 10];
    loop {
        let n = sys::check(sys::call(sys::PROC_OUTPUT, u64::from(pid), buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0))? as usize;
        if n == 0 {
            return Ok(all);
        }
        all.extend_from_slice(&buf[..n]);
    }
}

/// A variable of the environment (`HOME`, `LANG`, `PATH`, the Terminal's
/// `export`s…); `None` if it is not set.
pub fn env(name: &str) -> Option<alloc::string::String> {
    let mut buf = alloc::vec![0u8; 256];
    loop {
        let n = sys::check(sys::call(sys::ENV, name.as_ptr() as u64, name.len() as u64, buf.as_mut_ptr() as u64, buf.len() as u64, 0)).ok()? as usize;
        if n <= buf.len() {
            buf.truncate(n);
            return alloc::string::String::from_utf8(buf).ok();
        }
        buf.resize(n, 0);
    }
}

/// Waits for a program to end; returns its exit code.
pub fn wait(pid: u32) -> Result<i64> {
    let r = sys::call(sys::WAIT, pid as u64, 0, 0, 0, 0);
    if r == -(sys::Error::NotFound as i64) {
        return Err(sys::Error::NotFound);
    }
    Ok(r)
}

pub fn yield_now() {
    sys::call(sys::YIELD, 0, 0, 0, 0, 0);
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SysInfo {
    pub memory_total: u64,
    pub memory_free: u64,
    pub uptime_ms: u64,
    pub threads: u64,
    pub programs: u64,
    pub devices: u64,
    pub devices_with_driver: u64,
    pub disks: u64,
}

pub fn sysinfo() -> SysInfo {
    let mut w = [0u64; sys::SYSINFO_WORDS];
    sys::call(sys::SYSINFO, w.as_mut_ptr() as u64, 0, 0, 0, 0);
    SysInfo {
        memory_total: w[0],
        memory_free: w[1],
        uptime_ms: w[2],
        threads: w[3],
        programs: w[4],
        devices: w[5],
        devices_with_driver: w[6],
        disks: w[7],
    }
}

/// Puts text on the clipboard.
pub fn copy(text: &str) -> Result<()> {
    sys::check(sys::call(sys::CLIPBOARD, 1, text.as_ptr() as u64, text.len() as u64, 0, 0)).map(|_| ())
}

/// The text on the clipboard, for a window the user has just used.
pub fn paste() -> Result<alloc::string::String> {
    let mut buf = alloc::vec![0u8; 64 << 10];
    loop {
        let n = sys::check(sys::call(sys::CLIPBOARD, 0, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0))? as usize;
        if n <= buf.len() {
            buf.truncate(n);
            return Ok(alloc::string::String::from_utf8_lossy(&buf).into_owned());
        }
        buf = alloc::vec![0u8; n];
    }
}
