//! What the standard library asks of the operating system: files, the
//! clock, processes, notifications and the network.
//!
//! [`Vm`](crate::Vm) calls these through a [`System`]. With the `std`
//! feature the default is [`StdSystem`], which uses Rust's standard library
//! (and `ureq` for `http`, with the `net` feature). A runtime without `std`
//! (justOS runs programs this way) gives the VM its own with
//! [`Vm::set_system`](crate::Vm::set_system); whatever it leaves out
//! answers with an error the program can handle (`Err(message)`).

#[allow(unused_imports)]
use crate::prelude::*;

/// What `os.run` returns: the exit code, standard output and standard error.
pub struct Output {
    pub code: i64,
    pub stdout: String,
    pub stderr: String,
}

/// An HTTP response: status, body and headers.
pub type Response = (i64, String, Vec<(String, String)>);

/// Whether a path names a file or a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    File,
    Dir,
}

/// The operating system under a running program. Every method has a
/// default that reports the service as missing, so a system implements
/// only what it offers.
pub trait System {
    /// Shown in `os.name()`: `"linux"`, `"windows"`, `"macos"`, `"justos"`…
    fn os_name(&self) -> &str {
        "unknown"
    }

    /// The path separator, `os.sep()`.
    fn separator(&self) -> &str {
        "/"
    }

    fn missing(&self, what: &str) -> String {
        format!("{what} is not available on {}", self.os_name())
    }

    // ------------------------------------------------------------ files

    fn read(&mut self, path: &str) -> Result<Vec<u8>, String> {
        let _ = path;
        Err(self.missing("reading files"))
    }

    /// Replaces the file (or adds to its end with `append`), creating it.
    fn write(&mut self, path: &str, data: &[u8], append: bool) -> Result<(), String> {
        let _ = (path, data, append);
        Err(self.missing("writing files"))
    }

    /// `None` when nothing is there.
    fn kind(&mut self, path: &str) -> Option<FileKind> {
        let _ = path;
        None
    }

    /// The names in a folder, in any order.
    fn list(&mut self, path: &str) -> Result<Vec<String>, String> {
        let _ = path;
        Err(self.missing("listing folders"))
    }

    /// Makes the folder and the ones above it that are missing.
    fn make_dir(&mut self, path: &str) -> Result<(), String> {
        let _ = path;
        Err(self.missing("making folders"))
    }

    /// Removes a file or an empty folder.
    fn remove(&mut self, path: &str) -> Result<(), String> {
        let _ = path;
        Err(self.missing("removing files"))
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        let _ = (from, to);
        Err(self.missing("renaming files"))
    }

    fn copy(&mut self, from: &str, to: &str) -> Result<(), String> {
        let data = self.read(from)?;
        self.write(to, &data, false)
    }

    // ------------------------------------------------------- processes

    fn env(&mut self, name: &str) -> Option<String> {
        let _ = name;
        None
    }

    fn cwd(&mut self) -> Result<String, String> {
        Err(self.missing("the current folder"))
    }

    /// Runs a program to its end and collects what it printed.
    fn run(&mut self, program: &str, args: &[String]) -> Result<Output, String> {
        let _ = (program, args);
        Err(self.missing("running programs"))
    }

    /// Opens a web address in a window of the system's web engine, without
    /// waiting for it to close.
    fn webview(&mut self, url: &str) -> Result<(), String> {
        let _ = url;
        Err(self.missing("web windows"))
    }

    /// How wide a label draws `text` at `size` points; `None` when this
    /// system does not know its fonts.
    fn text_width(&mut self, text: &str, size: f64, weight: &str) -> Option<f64> {
        let _ = (text, size, weight);
        None
    }

    /// Shows a notification; returns its id.
    fn notify(&mut self, app_title: &str, app_id: &str, summary: &str, body: &str) -> Result<u32, String> {
        let _ = (app_title, app_id, summary, body);
        Err(self.missing("notifications"))
    }

    // ------------------------------------------------------------ time

    /// Seconds since 1970-01-01 00:00 UTC.
    fn now(&mut self) -> f64 {
        0.0
    }

    /// Milliseconds on a clock that only goes forward (`clock()`).
    fn clock_ms(&mut self) -> u64 {
        0
    }

    /// Waits; `time.sleep` calls it in short steps, so that the program
    /// can be interrupted.
    fn sleep_ms(&mut self, ms: u64) {
        let _ = ms;
    }

    /// A number that differs between runs, to seed `random`.
    fn random_seed(&mut self) -> u64 {
        0x2545_F491_4F6C_DD1D
    }

    // --------------------------------------------------------- network

    fn http(&mut self, method: &str, url: &str, body: Option<&str>, headers: &[(String, String)]) -> Result<Response, String> {
        let _ = (method, url, body, headers);
        Err(self.missing("the network"))
    }
}

/// A system that offers nothing: the default without `std`.
pub struct NoSystem;

impl System for NoSystem {}

/// The system of Rust's standard library.
#[cfg(feature = "std")]
pub struct StdSystem {
    started: std::time::Instant,
}

#[cfg(feature = "std")]
impl Default for StdSystem {
    fn default() -> Self {
        StdSystem { started: std::time::Instant::now() }
    }
}

#[cfg(feature = "std")]
impl System for StdSystem {
    fn os_name(&self) -> &str {
        std::env::consts::OS
    }

    fn separator(&self) -> &str {
        std::path::MAIN_SEPARATOR_STR
    }

    fn read(&mut self, path: &str) -> Result<Vec<u8>, String> {
        std::fs::read(path).map_err(|e| format!("{path}: {e}"))
    }

    fn write(&mut self, path: &str, data: &[u8], append: bool) -> Result<(), String> {
        use std::io::Write;
        let done = if append {
            std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| f.write_all(data))
        } else {
            std::fs::write(path, data)
        };
        done.map_err(|e| format!("{path}: {e}"))
    }

    fn kind(&mut self, path: &str) -> Option<FileKind> {
        let meta = std::fs::metadata(path).ok()?;
        Some(if meta.is_dir() { FileKind::Dir } else { FileKind::File })
    }

    fn list(&mut self, path: &str) -> Result<Vec<String>, String> {
        let entries = std::fs::read_dir(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(entries.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
    }

    fn make_dir(&mut self, path: &str) -> Result<(), String> {
        std::fs::create_dir_all(path).map_err(|e| format!("{path}: {e}"))
    }

    fn remove(&mut self, path: &str) -> Result<(), String> {
        let p = std::path::Path::new(path);
        let done = if p.is_dir() { std::fs::remove_dir(p) } else { std::fs::remove_file(p) };
        done.map_err(|e| format!("{path}: {e}"))
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        std::fs::rename(from, to).map_err(|e| format!("{from}: {e}"))
    }

    fn copy(&mut self, from: &str, to: &str) -> Result<(), String> {
        std::fs::copy(from, to).map(drop).map_err(|e| format!("{from}: {e}"))
    }

    fn env(&mut self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn cwd(&mut self) -> Result<String, String> {
        std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).map_err(|e| format!("`os.cwd`: {e}"))
    }

    fn run(&mut self, program: &str, args: &[String]) -> Result<Output, String> {
        let out = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        Ok(Output {
            code: out.status.code().map_or(-1, i64::from),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }

    #[cfg(feature = "gui")]
    fn text_width(&mut self, text: &str, size: f64, weight: &str) -> Option<f64> {
        Some(crate::gui::text_width(text, size as f32, weight) as f64)
    }

    fn webview(&mut self, url: &str) -> Result<(), String> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(format!("{url}: not a web address"));
        }
        // The helper named by ARC_WEBVIEW, or the one next to this program, or
        // on PATH (`cargo install` puts it there).
        let name = if cfg!(windows) { "arc-webview.exe" } else { "arc-webview" };
        let helper = std::env::var_os("ARC_WEBVIEW")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                let beside = std::env::current_exe().ok().map(|e| e.with_file_name(name));
                let path = std::env::var_os("PATH").unwrap_or_default();
                beside.into_iter().chain(std::env::split_paths(&path).map(|dir| dir.join(name))).find(|p| p.is_file())
            })
            .filter(|p| p.is_file())
            .ok_or_else(|| format!("{name} is not installed (see tools/arc-webview)"))?;
        let mut child = std::process::Command::new(&helper)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("{}: {e}", helper.display()))?;
        // Reap it when its window is closed.
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    fn notify(&mut self, app_title: &str, app_id: &str, summary: &str, body: &str) -> Result<u32, String> {
        crate::stdlib::notify::notify(app_title, app_id, summary, body)
    }

    fn now(&mut self) -> f64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_secs_f64(),
            Err(e) => -e.duration().as_secs_f64(),
        }
    }

    fn clock_ms(&mut self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn sleep_ms(&mut self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }

    fn random_seed(&mut self) -> u64 {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        let local = 0u8;
        nanos ^ (std::process::id() as u64).rotate_left(32) ^ (&local as *const u8 as u64)
    }

    fn http(&mut self, method: &str, url: &str, body: Option<&str>, headers: &[(String, String)]) -> Result<Response, String> {
        crate::stdlib::http::send(method, url, body, headers)
    }
}
