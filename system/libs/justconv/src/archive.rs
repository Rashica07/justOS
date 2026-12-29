//! Archives taken apart: the names in them come from anywhere, so none may
//! lead out of the folder they are unpacked into.

use alloc::string::String;
use alloc::vec::Vec;

/// What was in an archive.
pub enum Unpacked {
    /// Files (path inside the folder, bytes) and folders (no bytes).
    Files(Vec<(String, Option<Vec<u8>>)>),
    /// A single compressed file (a `.gz` that is not an archive).
    One(Vec<u8>),
}

/// A name inside an archive as a path that stays in the folder: no drive,
/// no leading slash, no `..`; None when nothing is left of it.
pub fn safe_name(name: &str) -> Option<String> {
    let mut out = String::new();
    for part in name.split(['/', '\\']) {
        let part: String = part.chars().filter(|c| !c.is_control() && *c != ':').collect();
        let part = part.trim();
        if part == ".." {
            return None;
        }
        if part.is_empty() || part == "." {
            continue;
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(part);
    }
    (!out.is_empty()).then_some(out)
}

/// The archive's files, `max` bytes in all; links are left out. None when
/// it is damaged, in a format not read here, or larger.
pub fn unpack(data: &[u8], max: usize) -> Option<Unpacked> {
    let entries = if data.starts_with(b"PK") {
        justzip::unzip_up_to(data, max)?
    } else if data.starts_with(&[0x1f, 0x8b]) {
        let inner = justzip::gunzip_up_to(data, max)?;
        if !is_tar(&inner) {
            return Some(Unpacked::One(inner));
        }
        justzip::untar(&inner)?
    } else if is_tar(data) {
        justzip::untar(data)?
    } else {
        return None;
    };
    let files = entries.into_iter().filter(|e| e.link.is_none());
    Some(Unpacked::Files(files.filter_map(|e| Some((safe_name(&e.name)?, (!e.dir).then_some(e.data)))).collect()))
}

fn is_tar(data: &[u8]) -> bool {
    data.get(257..262) == Some(b"ustar")
}
