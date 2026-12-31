//! System reset: settings-only reset or full macOS-style "Erase All Content
//! and Settings" without touching A/B kernel slots or system drivers.

use crate::fs::{self, Path};
use alloc::format;
use alloc::string::String;

/// Recursively removes everything inside `dir_path` while leaving `dir_path`
/// itself intact (best-effort on missing paths).
fn clear_dir_contents(dir_path: &str, depth: u32) -> Result<(), String> {
    if depth > 16 {
        return Ok(());
    }
    let Ok(p) = fs::abs(dir_path) else { return Ok(()) };
    let Ok(entries) = fs::list_dir(&p) else { return Ok(()) };
    for (entry, stat) in entries {
        let child = format!("{dir_path}/{}", entry.name);
        if stat.kind == justfs::Kind::Dir {
            clear_dir_contents(&child, depth + 1)?;
        }
        if let Ok(cp) = fs::abs(&child) {
            let _ = fs::remove(&cp);
        }
    }
    Ok(())
}

/// Resets user preferences to defaults while keeping files and apps intact.
pub fn reset_settings() -> Result<(), String> {
    let keep_setup = crate::gui::settings::get().setup_done;
    for file in ["sys:/system/settings", "sys:/system/settings.tmp", "sys:/system/settings.json"] {
        if let Ok(p) = fs::abs(file) {
            let _ = fs::remove(&p);
        }
    }
    crate::gui::settings::update(|s| {
        *s = crate::gui::settings::Settings::default();
        s.setup_done = keep_setup;
    });
    fs::sync_all();
    crate::info!("reset", "settings reset to defaults");
    Ok(())
}

/// Erases user content (`sys:/home`, `sys:/inbox`, `sys:/apps`, update cache)
/// and resets settings so the next boot starts the First-Time Setup wizard.
/// Kernel slots, drivers, and system rootfs are preserved.
pub fn factory_reset() -> Result<(), String> {
    if fs::volume("sys").is_none() {
        return Err(String::from("il volume di sistema non è montato"));
    }
    for dir in ["sys:/home", "sys:/inbox", "sys:/apps", "sys:/system/updates"] {
        clear_dir_contents(dir, 0)?;
    }
    for file in ["sys:/system/settings", "sys:/system/settings.tmp", "sys:/system/settings.json", "sys:/system/wifi"] {
        if let Ok(p) = fs::abs(file) {
            let _ = fs::remove(&p);
        }
    }
    // Ensure standard user directories exist cleanly for first boot.
    for dir in ["sys:/home", "sys:/inbox", "sys:/apps"] {
        if let Ok(p) = Path::parse(dir, &Path::root("sys")) {
            let _ = fs::make_dir(&p);
        }
    }
    crate::gui::settings::update(|s| {
        *s = crate::gui::settings::Settings::default();
        s.setup_done = false;
    });
    fs::sync_all();
    crate::info!("reset", "factory reset complete; ready for reboot");
    Ok(())
}
