//! What the wheel over dragged files does (see the kernel's `gui/wheel.rs`):
//! which operations suit which files, the wheel's geometry, and the
//! conversions themselves, from bytes to bytes.
//!
//! The idea (drag a file, tap a key, drop it on a format) is that of Miko,
//! by AndreaZero (<https://github.com/AndreaZero/miko>, MIT). The code is
//! justOS's own: Miko is a Windows program that has FFmpeg and LibreOffice
//! do most of the work, here only what the system can do by itself is
//! offered.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod archive;
mod formats;
#[cfg(test)]
mod tests;

pub use archive::{safe_name, unpack, Unpacked};
pub use formats::{bmp, ico, loud, pdf, table, wav, Page};

use alloc::string::String;
use alloc::vec::Vec;
use justgfx::gfx::{angle_permille, Canvas};
use justimage::edit::{Edit, Look, Shape};

/// The three wheels, by the key that brings each up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wheel {
    /// Shift.
    Convert,
    /// Ctrl.
    Tools,
    /// Alt.
    Actions,
}

impl Wheel {
    pub fn title(self) -> &'static str {
        match self {
            Wheel::Convert => "Converti",
            Wheel::Tools => "Strumenti",
            Wheel::Actions => "Azioni",
        }
    }
}

/// What a file is, by its name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Picture,
    Sound,
    Pdf,
    Table,
    Archive,
    Folder,
    Other,
}

/// The extension of `name` in small letters ("tar.gz" as "gz"), or "".
pub fn ext(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() => e.to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn kind(name: &str, folder: bool) -> Kind {
    if folder {
        return Kind::Folder;
    }
    match ext(name).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "qoi" => Kind::Picture,
        "mp3" | "flac" | "wav" => Kind::Sound,
        "pdf" => Kind::Pdf,
        "csv" | "tsv" => Kind::Table,
        "zip" | "tar" | "gz" | "tgz" => Kind::Archive,
        _ => Kind::Other,
    }
}

/// One slice of a wheel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Png,
    Jpg,
    Bmp,
    Qoi,
    Ico,
    Pdf,
    Wav,
    Txt,
    Csv,
    Tsv,
    Zip,
    Compress,
    Half,
    Left,
    Right,
    Mirror,
    Square,
    Grey,
    Loud,
    Extract,
    CopyPath,
    Duplicate,
    Bin,
}

impl Op {
    pub fn label(self) -> &'static str {
        match self {
            Op::Png => "PNG",
            Op::Jpg => "JPG",
            Op::Bmp => "BMP",
            Op::Qoi => "QOI",
            Op::Ico => "ICO",
            Op::Pdf => "PDF",
            Op::Wav => "WAV",
            Op::Txt => "TXT",
            Op::Csv => "CSV",
            Op::Tsv => "TSV",
            Op::Zip => "ZIP",
            Op::Compress => "Comprimi",
            Op::Half => "Dimezza",
            Op::Left => "Ruota a sinistra",
            Op::Right => "Ruota a destra",
            Op::Mirror => "Specchia",
            Op::Square => "Quadrata",
            Op::Grey => "Bianco e nero",
            Op::Loud => "Volume al massimo",
            Op::Extract => "Estrai",
            Op::CopyPath => "Copia percorso",
            Op::Duplicate => "Crea una copia",
            Op::Bin => "Cestino",
        }
    }

    /// Makes one file of all those dropped, rather than one of each.
    pub fn joins(self) -> bool {
        matches!(self, Op::Pdf | Op::Zip | Op::CopyPath | Op::Bin)
    }
}

/// The slices of `wheel` for files with these names (and whether each is a
/// folder), clockwise from the top: only what works for all of them.
pub fn ops(wheel: Wheel, files: &[(&str, bool)]) -> Vec<Op> {
    let Some(&(first, folder)) = files.first() else { return Vec::new() };
    let k = kind(first, folder);
    let same = files.iter().all(|&(n, d)| kind(n, d) == k);
    let every = |e: &[&str]| files.iter().all(|&(n, _)| e.contains(&ext(n).as_str()));
    let mut list = Vec::new();
    match wheel {
        Wheel::Convert => {
            if same {
                let offered: &[(Op, &[&str])] = match k {
                    Kind::Picture => &[
                        (Op::Png, &["png"]),
                        (Op::Jpg, &["jpg", "jpeg"]),
                        (Op::Pdf, &[]),
                        (Op::Bmp, &[]),
                        (Op::Ico, &[]),
                        (Op::Qoi, &["qoi"]),
                    ],
                    Kind::Sound => &[(Op::Wav, &["wav"])],
                    Kind::Pdf => &[(Op::Txt, &[])],
                    Kind::Table => &[(Op::Csv, &["csv"]), (Op::Tsv, &["tsv"])],
                    _ => &[],
                };
                // Not into what they all are already.
                list.extend(offered.iter().filter(|(_, is)| is.is_empty() || !every(is)).map(|o| o.0));
            }
            if k != Kind::Archive || files.len() > 1 {
                list.push(Op::Zip);
            }
        }
        Wheel::Tools if same => match k {
            Kind::Picture => list.extend([Op::Compress, Op::Right, Op::Mirror, Op::Square, Op::Grey, Op::Half, Op::Left]),
            Kind::Sound => list.push(Op::Loud),
            _ => {}
        },
        Wheel::Tools => {}
        Wheel::Actions => {
            if same && k == Kind::Archive {
                list.push(Op::Extract);
            }
            list.extend([Op::CopyPath, Op::Duplicate, Op::Bin]);
        }
    }
    list
}

/// Which of `n` slices the pointer is on, `dx`, `dy` from the centre: the
/// first is centred at the top and they go clockwise. None in the hole
/// (`inner`) or beyond the rim (`outer`).
pub fn slice_at(dx: i32, dy: i32, n: usize, inner: i32, outer: i32) -> Option<usize> {
    let d2 = dx as i64 * dx as i64 + dy as i64 * dy as i64;
    if n == 0 || d2 < inner as i64 * inner as i64 || d2 > outer as i64 * outer as i64 {
        return None;
    }
    let turn = angle_permille(dx, dy) as usize;
    Some((turn * 2 * n + 1000) / 2000 % n)
}

/// A picture changed by a tool.
pub fn edited(img: Canvas, op: Op) -> Canvas {
    let mut e = Edit::new(img.w, img.h);
    match op {
        Op::Left => e.turn(false),
        Op::Right => e.turn(true),
        Op::Mirror => e.mirror(),
        Op::Square => e.shape(Shape::Ratio(1, 1)),
        Op::Grey => e.look = Look { colour: -100, ..Look::default() },
        Op::Half => return img.scaled((img.w / 2).max(1), (img.h / 2).max(1)),
        _ => {}
    }
    e.made(img)
}

/// A picture written as `op` (PNG, JPG, BMP, QOI or ICO); None for anything
/// else.
pub fn picture(img: &Canvas, op: Op) -> Option<Vec<u8>> {
    Some(match op {
        Op::Png => justimage::encode_png(img, formats::clear(img)),
        Op::Jpg => formats::jpeg(img, 90),
        Op::Compress => formats::jpeg(img, 60),
        Op::Bmp => bmp(img),
        Op::Qoi => justgfx::qoi::encode(img),
        Op::Ico => ico(img),
        _ => return None,
    })
}
