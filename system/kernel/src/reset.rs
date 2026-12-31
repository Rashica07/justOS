//! Back to new: the settings alone, or everything the owner put on the
//! computer.
//!
//! The second is only asked for here (a file on the system's volume) and
//! done at the next start, before anything opens the files: if the power
//! goes halfway, the start after goes on. What came with justOS stays: the
//! two copies of the system, the drivers, the store and its apps in
//! `sys:/apps`, Point among them. So do the Linux programs of Debian's,
//! which are part of `sys:/usr`.

use crate::fs;
use crate::gui::settings::{self, Settings};
use alloc::format;
use alloc::string::{String, ToString};

const ASKED: &str = "sys:/system/reset";

/// What the owner made in `sys:/system`: networks, devices, permissions,
/// keys, certificates, the settings.
const OWN: [&str; 14] = [
    "settings",
    "settings.tmp",
    "wifi.json",
    "bluetooth.json",
    "permissions.json",
    "connect",
    "share",
    "share-parts",
    "machine.key",
    "setup-queue",
    "proxy",
    "certs",
    "just",
    "log",
];

/// Every preference as at the start, but who uses the computer and how it
/// is written on: name, password, language, keyboard, time zone.
pub fn settings() {
    settings::update(|s| {
        let old = core::mem::take(s);
        *s = Settings {
            name: old.name,
            device_name: old.device_name,
            password: old.password,
            pin: old.pin,
            language: old.language,
            layout: old.layout,
            timezone: old.timezone,
            rtc_utc: old.rtc_utc,
            setup_done: old.setup_done,
            welcomed: old.welcomed,
            profiles: old.profiles,
            features: old.features,
            ..Settings::default()
        };
    });
    crate::gui::restyle();
    crate::info!("reset", "the settings are the first ones again");
}

/// Asks the next start to erase everything of the owner's.
pub fn ask() -> Result<(), String> {
    let p = fs::abs(ASKED).map_err(|e| e.to_string())?;
    fs::write_file(&p, b"all\n").map_err(|e| e.to_string())?;
    fs::sync_all();
    Ok(())
}

/// At start, before anything reads the owner's files: does what was asked.
pub fn finish() {
    let Ok(asked) = fs::abs(ASKED) else { return };
    if !fs::exists(&asked) {
        return;
    }
    crate::info!("reset", "erasing the owner's files, apps and settings");
    let mut left = 0u32;
    let mut erase = |path: &str| {
        let Ok(p) = fs::abs(path) else { return };
        if fs::exists(&p) {
            if let Err(e) = fs::remove_all(&p) {
                crate::warn!("reset", "{path}: {e}");
                left += 1;
            }
        }
    };
    let names = |dir: &str| fs::abs(dir).and_then(|d| fs::list_dir(&d)).unwrap_or_default();
    // Only what the Negozio installed goes: the rest came with justOS.
    let apps = names("sys:/apps");
    for id in crate::store::added() {
        for (e, _) in &apps {
            if e.name == id || e.name.strip_prefix(id.as_str()).is_some_and(|r| r.starts_with('.')) {
                erase(&format!("sys:/apps/{}", e.name));
            }
        }
    }
    for dir in ["sys:/home", "sys:/inbox"] {
        for (e, _) in names(dir) {
            erase(&format!("{dir}/{}", e.name));
        }
    }
    for name in OWN {
        erase(&format!("sys:/system/{name}"));
    }
    // Last: a power cut before here starts again.
    let _ = fs::remove(&asked);
    fs::sync_all();
    crate::info!("reset", "done, {left} things could not go");
}
