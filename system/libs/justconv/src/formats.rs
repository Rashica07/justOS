//! The formats written here: BMP, ICO, PDF, WAV and tables.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use justgfx::gfx::{blend, Canvas};

/// Is some of the picture see-through?
pub fn clear(img: &Canvas) -> bool {
    img.px.iter().any(|p| p >> 24 != 0xFF)
}

/// A pixel over white, for the formats without transparency.
fn on_white(p: u32) -> u32 {
    match p >> 24 {
        0xFF => p,
        a => blend(0xFFFF_FFFF, p, a),
    }
}

pub fn jpeg(img: &Canvas, quality: u32) -> Vec<u8> {
    let w = img.w as usize;
    if !clear(img) {
        return justimage::encode_jpeg(&img.px, w, img.h as usize, w, quality);
    }
    let px: Vec<u32> = img.px.iter().map(|&p| on_white(p)).collect();
    justimage::encode_jpeg(&px, w, img.h as usize, w, quality)
}

/// A Windows bitmap of 24 bits a pixel.
pub fn bmp(img: &Canvas) -> Vec<u8> {
    let (w, h) = (img.w as usize, img.h as usize);
    let row = (w * 3).next_multiple_of(4);
    let size = row * h;
    let mut out = Vec::with_capacity(54 + size);
    out.extend_from_slice(b"BM");
    for v in [54 + size as u32, 0, 54, 40, w as u32, h as u32, 1 | 24 << 16, 0, size as u32, 2835, 2835, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    // From the bottom row up.
    for line in img.px.chunks_exact(w.max(1)).rev() {
        for &p in line {
            out.extend_from_slice(&on_white(p).to_le_bytes()[..3]);
        }
        out.resize(out.len() + row - w * 3, 0);
    }
    out
}

/// A Windows icon: the picture in the middle of a clear square, as a PNG of
/// at most 256 pixels.
pub fn ico(img: &Canvas) -> Vec<u8> {
    let side = img.w.max(img.h).clamp(1, 256);
    let long = img.w.max(img.h).max(1);
    let (w, h) = ((img.w * side / long).max(1), (img.h * side / long).max(1));
    let small = img.scaled(w, h);
    let mut square = Canvas::new(side, side, 0);
    for (y, line) in small.px.chunks_exact(w as usize).enumerate() {
        let at = (y + ((side - h) / 2) as usize) * side as usize + ((side - w) / 2) as usize;
        square.px[at..at + w as usize].copy_from_slice(line);
    }
    let png = justimage::encode_png(&square, true);
    // One picture; a side of 256 is written 0.
    let mut out = Vec::from([0, 0, 1, 0, 1, 0, side as u8, side as u8, 0, 0, 1, 0, 32, 0]);
    out.extend_from_slice(&(png.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    out.extend_from_slice(&png);
    out
}

/// A page of a PDF: a colour JPEG file and its size in pixels.
pub struct Page {
    pub jpeg: Vec<u8>,
    pub w: i32,
    pub h: i32,
}

impl Page {
    pub fn new(img: &Canvas) -> Page {
        Page { jpeg: jpeg(img, 90), w: img.w, h: img.h }
    }
}

/// A PDF with a picture on each page, as wide as an A4 sheet (lying down
/// when the picture does).
pub fn pdf(pages: &[Page]) -> Vec<u8> {
    let mut out = Vec::from(*b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut at = Vec::new();
    let mut object = |out: &mut Vec<u8>, head: &str, stream: Option<&[u8]>| {
        at.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{head}\n", at.len()).as_bytes());
        if let Some(s) = stream {
            out.extend_from_slice(b"stream\n");
            out.extend_from_slice(s);
            out.extend_from_slice(b"\nendstream\n");
        }
        out.extend_from_slice(b"endobj\n");
    };
    object(&mut out, "<< /Type /Catalog /Pages 2 0 R >>", None);
    let kids: String = (0..pages.len()).map(|i| format!("{} 0 R ", 3 + i * 3)).collect();
    object(&mut out, &format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()), None);
    for (i, p) in pages.iter().enumerate() {
        let w = if p.w > p.h { 842 } else { 595 };
        let h = (w as i64 * p.h as i64 / p.w.max(1) as i64).clamp(1, 14_400);
        let n = 3 + i * 3;
        let head = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /XObject << /I {} 0 R >> >> /Contents {} 0 R >>",
            n + 1,
            n + 2
        );
        object(&mut out, &head, None);
        let head = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>",
            p.w,
            p.h,
            p.jpeg.len()
        );
        object(&mut out, &head, Some(&p.jpeg));
        let draw = format!("q {w} 0 0 {h} 0 0 cm /I Do Q");
        object(&mut out, &format!("<< /Length {} >>", draw.len()), Some(draw.as_bytes()));
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).as_bytes());
    for a in &at {
        out.extend_from_slice(format!("{a:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", at.len() + 1).as_bytes());
    out
}

/// Stereo sound of 16 bits as a WAV file.
pub fn wav(rate: u32, sound: &[[i16; 2]]) -> Vec<u8> {
    let size = (sound.len() * 4) as u32;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for v in [16, 1 | 2 << 16, rate, rate * 4, 4 | 16 << 16] {
        out.extend_from_slice(&u32::to_le_bytes(v));
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    for [l, r] in sound {
        out.extend_from_slice(&l.to_le_bytes());
        out.extend_from_slice(&r.to_le_bytes());
    }
    out
}

/// Makes the sound as loud as it goes without clipping (its peak at 97 %).
/// False when it is that loud already, or silent.
pub fn loud(sound: &mut [[i16; 2]]) -> bool {
    const TOP: i32 = 31_784;
    let peak = sound.iter().flatten().map(|s| (*s as i32).abs()).max().unwrap_or(0);
    if peak == 0 || peak >= TOP {
        return false;
    }
    for s in sound.iter_mut().flatten() {
        *s = (*s as i32 * TOP / peak) as i16;
    }
    true
}

/// A table (CSV with commas or semicolons, or TSV) written with tabs or
/// with commas.
pub fn table(text: &str, from_tabs: bool, to_tabs: bool) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first = text.lines().next().unwrap_or("");
    let sep = match from_tabs {
        true => '\t',
        false if first.matches(';').count() > first.matches(',').count() => ';',
        false => ',',
    };
    let to = if to_tabs { '\t' } else { ',' };
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut put = |cell: &mut String, end: char| {
        if cell.contains([to, '"', '\n', '\r']) {
            out.push('"');
            out.push_str(&cell.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(cell);
        }
        out.push(end);
        cell.clear();
    };
    let mut cell = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        any = c != '\n' || quoted;
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            _ if quoted => cell.push(c),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => put(&mut cell, '\n'),
            _ if c == sep => put(&mut cell, to),
            _ => cell.push(c),
        }
    }
    if any {
        put(&mut cell, '\n');
    }
    out
}
