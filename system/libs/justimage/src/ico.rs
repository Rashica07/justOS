//! ICO / CUR (Windows icon and web favicon) decoder.
//!
//! Picks the highest-resolution / highest-bit-depth image in the icon
//! directory and decodes both PNG-encoded entries and classic DIB (XOR +
//! 1-bit AND transparency mask) entries.

use super::MAX_PIXELS;
use alloc::vec;
use alloc::vec::Vec;
use justgfx::Canvas;

fn le16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]))
}

fn le32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*b.get(o)?, *b.get(o + 1)?, *b.get(o + 2)?, *b.get(o + 3)?]))
}

/// Checks whether `d` starts with a valid ICO (`type=1`) or CUR (`type=2`) header.
pub fn sniff(d: &[u8]) -> bool {
    if d.len() < 22 {
        return false;
    }
    let reserved = u16::from_le_bytes([d[0], d[1]]);
    let kind = u16::from_le_bytes([d[2], d[3]]);
    let count = u16::from_le_bytes([d[4], d[5]]);
    reserved == 0 && matches!(kind, 1 | 2) && count > 0 && d.len() >= 6 + (count as usize) * 16
}

#[derive(Clone, Copy)]
struct Entry {
    w: u32,
    h: u32,
    bpp: u16,
    size: usize,
    offset: usize,
}

fn best_entry(d: &[u8]) -> Option<Entry> {
    if !sniff(d) {
        return None;
    }
    let count = le16(d, 4)? as usize;
    let mut best: Option<Entry> = None;
    for i in 0..count.min(256) {
        let base = 6 + i * 16;
        let w = match *d.get(base)? {
            0 => 256u32,
            v => u32::from(v),
        };
        let h = match *d.get(base + 1)? {
            0 => 256u32,
            v => u32::from(v),
        };
        let bpp = le16(d, base + 6)?;
        let size = le32(d, base + 8)? as usize;
        let offset = le32(d, base + 12)? as usize;
        if size == 0 || offset.checked_add(size)? > d.len() {
            continue;
        }
        let cand = Entry { w, h, bpp, size, offset };
        let better = match best {
            None => true,
            Some(cur) => (cand.w * cand.h, cand.bpp) > (cur.w * cur.h, cur.bpp),
        };
        if better {
            best = Some(cand);
        }
    }
    best
}

/// Returns the `(width, height)` of the largest icon in `d`.
pub fn size(d: &[u8]) -> Option<(u32, u32)> {
    let e = best_entry(d)?;
    let slice = d.get(e.offset..e.offset + e.size)?;
    if slice.starts_with(b"\x89PNG\r\n\x1a\n") {
        super::size(slice).or(Some((e.w, e.h)))
    } else {
        Some((e.w, e.h))
    }
}

/// Decodes the largest / highest-depth icon in `d` into a [`Canvas`].
pub fn decode(d: &[u8]) -> Option<Canvas> {
    let e = best_entry(d)?;
    let slice = d.get(e.offset..e.offset + e.size)?;
    if slice.starts_with(b"\x89PNG\r\n\x1a\n") {
        return super::png::decode(slice);
    }
    decode_dib(slice, e.w as usize, e.h as usize)
}

fn decode_dib(dib: &[u8], fallback_w: usize, fallback_h: usize) -> Option<Canvas> {
    let hdr_size = le32(dib, 0)? as usize;
    if hdr_size < 40 || hdr_size > dib.len() {
        return None;
    }
    let w_raw = le32(dib, 4)? as i32;
    let h_raw = le32(dib, 8)? as i32;
    let bpp = le16(dib, 14)?;
    let compression = le32(dib, 16)?;
    let colors_used = le32(dib, 32)?;
    if compression != 0 || w_raw <= 0 || h_raw == 0 || h_raw == i32::MIN {
        return None;
    }
    let w = (w_raw as usize).max(1);
    // In ICO DIBs, biHeight is normally 2 * actual height (XOR bitmap + AND mask).
    let raw_h = h_raw.unsigned_abs() as usize;
    let h = if raw_h == fallback_h * 2 { fallback_h } else { (raw_h / 2).max(1) };
    let _ = fallback_w;
    if w.checked_mul(h)? > MAX_PIXELS {
        return None;
    }

    let mut palette: Vec<u32> = Vec::new();
    let mut pix_off = hdr_size;
    if bpp <= 8 {
        if !matches!(bpp, 1 | 4 | 8) {
            return None;
        }
        let max_entries = 1usize << bpp;
        let count = if colors_used == 0 { max_entries } else { (colors_used as usize).min(max_entries) };
        let pal_bytes = dib.get(pix_off..pix_off.checked_add(count * 4)?)?;
        palette.reserve(count);
        for c in pal_bytes.as_chunks::<4>().0 {
            palette.push(0xFF00_0000 | (u32::from(c[2]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[0]));
        }
        pix_off += count * 4;
    }

    let xor_stride = (w.checked_mul(bpp as usize)?).div_ceil(32).checked_mul(4)?;
    let xor_size = xor_stride.checked_mul(h)?;
    let xor_bytes = dib.get(pix_off..pix_off.checked_add(xor_size)?)?;

    let mut out = vec![0u32; w * h];
    let mut any_alpha = false;
    for y in 0..h {
        let dst_y = if h_raw < 0 { y } else { h - 1 - y };
        let row = &xor_bytes[y * xor_stride..(y + 1) * xor_stride];
        let dst_row = &mut out[dst_y * w..(dst_y + 1) * w];
        match bpp {
            1 => {
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    let idx = ((row[x / 8] >> (7 - (x % 8))) & 1) as usize;
                    *dst = palette.get(idx).copied().unwrap_or(0xFF00_0000);
                }
            }
            4 => {
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    let byte = row[x / 2];
                    let idx = (if x % 2 == 0 { byte >> 4 } else { byte & 0x0F }) as usize;
                    *dst = palette.get(idx).copied().unwrap_or(0xFF00_0000);
                }
            }
            8 => {
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    *dst = palette.get(row[x] as usize).copied().unwrap_or(0xFF00_0000);
                }
            }
            24 => {
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    let (b, g, r) = (u32::from(row[x * 3]), u32::from(row[x * 3 + 1]), u32::from(row[x * 3 + 2]));
                    *dst = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                }
            }
            32 => {
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    let (b, g, r, a) = (
                        u32::from(row[x * 4]),
                        u32::from(row[x * 4 + 1]),
                        u32::from(row[x * 4 + 2]),
                        u32::from(row[x * 4 + 3]),
                    );
                    if a != 0 {
                        any_alpha = true;
                    }
                    *dst = (a << 24) | (r << 16) | (g << 8) | b;
                }
            }
            _ => return None,
        }
    }

    // Apply 1-bit AND transparency mask when present and no per-pixel alpha channel is used.
    if bpp != 32 || !any_alpha {
        if bpp == 32 && !any_alpha {
            for p in &mut out {
                *p |= 0xFF00_0000;
            }
        }
        let and_off = pix_off + xor_size;
        let and_stride = w.div_ceil(32) * 4;
        if let Some(and_bytes) = dib.get(and_off..and_off + and_stride * h) {
            for y in 0..h {
                let dst_y = if h_raw < 0 { y } else { h - 1 - y };
                let row = &and_bytes[y * and_stride..(y + 1) * and_stride];
                let dst_row = &mut out[dst_y * w..(dst_y + 1) * w];
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    if (row[x / 8] >> (7 - (x % 8))) & 1 != 0 {
                        *dst = 0; // transparent
                    }
                }
            }
        }
    }

    Some(Canvas::from_pixels(w as i32, h as i32, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrap_ico(entries: &[(u8, u8, u16, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // ICO
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        let mut offset = 6 + entries.len() * 16;
        for &(w, h, bpp, data) in entries {
            out.push(w);
            out.push(h);
            out.push(0);
            out.push(0);
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&bpp.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(offset as u32).to_le_bytes());
            offset += data.len();
        }
        for &(_, _, _, data) in entries {
            out.extend_from_slice(data);
        }
        out
    }

    #[test]
    fn decodes_png_embedded_ico_and_picks_largest() {
        let small = crate::encode_png(&Canvas::from_pixels(2, 2, vec![0xFF00_00FF; 4]), true);
        let big = crate::encode_png(&Canvas::from_pixels(4, 4, vec![0xFFFF_0000; 16]), true);
        let ico = wrap_ico(&[(2, 2, 32, &small), (4, 4, 32, &big)]);
        assert_eq!(crate::size(&ico), Some((4, 4)));
        let c = crate::decode(&ico).expect("decodes PNG ICO");
        assert_eq!((c.w, c.h), (4, 4));
        assert_eq!(c.px[0], 0xFFFF_0000);
    }

    #[test]
    fn decodes_dib_ico_with_and_mask() {
        // 2x2 24-bit DIB (biHeight = 4 = 2*2) with top-left pixel masked transparent
        let mut dib = vec![0u8; 40 + 2 * 8 + 2 * 4];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&4i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        // Bottom row (y=1): Blue, Green
        dib[40..46].copy_from_slice(&[0xFF, 0x00, 0x00, 0x00, 0xFF, 0x00]);
        // Top row (y=0): Red, White
        dib[48..54].copy_from_slice(&[0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF]);
        // AND mask: bottom row 0x00 (opaque), top row 0x80 (x=0 transparent, x=1 opaque)
        dib[56] = 0x00;
        dib[60] = 0x80;

        let ico = wrap_ico(&[(2, 2, 24, &dib)]);
        let c = crate::decode(&ico).expect("decodes DIB ICO");
        assert_eq!(c.px, [0x0000_0000, 0xFFFF_FFFF, 0xFF00_00FF, 0xFF00_FF00]);
    }

    #[test]
    fn rejects_invalid_ico() {
        assert!(!sniff(&[0, 0, 1, 0, 0, 0]));
        assert!(decode(&[0, 0, 1, 0, 1, 0, 16, 16]).is_none());
    }
}
