//! Pictures of the screen, written as PNG files: any other computer opens
//! them. A large screen takes a second to compress, so a thread of its own
//! does it, and says when it is done.

use super::gfx::Canvas;
use crate::fs;
use alloc::format;
use alloc::string::String;

/// What the notification says when it is over.
pub struct Says {
    pub saved: &'static str,
    pub failed: &'static str,
    pub body: String,
    pub icon: &'static str,
}

/// Writes `shot` as `name` in `dir` (made if it is not there).
pub fn save(shot: Canvas, dir: &'static str, name: String, says: Says) {
    let failed = says.failed;
    let started = crate::task::spawn("shot-save", move || {
        let data = justimage::encode_png(&shot, false);
        drop(shot);
        let r = fs::abs(dir).and_then(|p| {
            for d in [p.parent(), p.clone()] {
                if !fs::exists(&d) {
                    fs::make_dir(&d)?;
                }
            }
            fs::write_file(&p.join(&name), &data)
        });
        match r {
            Ok(()) => super::notify(says.saved, &says.body, says.icon),
            Err(e) => super::notify(says.failed, &format!("{e}"), says.icon),
        }
        crate::dev::input::wake_gui_soon();
    });
    if started.is_none() {
        super::notify(failed, "Manca la memoria", "photos");
    }
}
