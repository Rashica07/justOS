//! BMP (Windows / OS/2 bitmap) decoder: 1, 4, 8, 16, 24 and 32 bits per pixel,
//! bottom-up and top-down, BI_RGB and BI_BITFIELDS.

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

fn le_i32(b: &[u8], o: usize) -> Option<i32> {
    Some(le32(b, o)? as i32)
}

/// Returns `(width, height)` from a BMP file header without decoding pixels.
pub fn size(d: &[u8]) -> Option<(u32, u32)> {
    if !d.starts_with(b"BM") || d.len() < 26 {
        return None;
    }
    let dib = le32(d, 14)?;
    let (w, h) = if dib == 12 {
        (u32::from(le16(d, 18)?), u32::from(le16(d, 20)?))
    } else if dib >= 40 {
        let w = le_i32(d, 18)?;
        let h = le_i32(d, 22)?;
        if w <= 0 || h == 0 || h == i32::MIN {
            return None;
        }
        (w as u32, h.unsigned_abs())
    } else {
        return None;
    };
    (w > 0 && h > 0).then_some((w, h))
}

fn extract_channel(v: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    if max == 0 {
        return 0;
    }
    let raw = (v & mask) >> shift;
    ((u64::from(raw) * 255) / u64::from(max)) as u8
}

/// Decodes a BMP file into a [`Canvas`] (`0xAARRGGBB`).
pub fn decode(d: &[u8]) -> Option<Canvas> {
    if !d.starts_with(b"BM") || d.len() < 26 {
        return None;
    }
    let pixel_off = le32(d, 10)? as usize;
    let dib = le32(d, 14)? as usize;
    if dib < 12 || 14usize.checked_add(dib)? > d.len() || pixel_off > d.len() {
        return None;
    }

    let (w, h, top_down, bpp, compression, colors_used, pal_entry_size) = if dib == 12 {
        // BITMAPCOREHEADER
        let w = le16(d, 18)? as usize;
        let h = le16(d, 20)? as usize;
        let bpp = le16(d, 24)?;
        (w, h, false, bpp, 0u32, 0u32, 3usize)
    } else if dib >= 40 {
        let w = le_i32(d, 18)?;
        let h_raw = le_i32(d, 22)?;
        if w <= 0 || h_raw == 0 || h_raw == i32::MIN {
            return None;
        }
        let bpp = le16(d, 28)?;
        let compression = le32(d, 30)?;
        let colors_used = le32(d, 46)?;
        (w as usize, h_raw.unsigned_abs() as usize, h_raw < 0, bpp, compression, colors_used, 4usize)
    } else {
        return None;
    };

    if w == 0 || h == 0 || w.checked_mul(h)? > MAX_PIXELS {
        return None;
    }
    if !matches!(compression, 0 | 3) {
        return None; // BI_RGB (0) and BI_BITFIELDS (3) only
    }

    // Channel masks for BI_BITFIELDS (or 16-bit default 5-5-5).
    let (mut rm, mut gm, mut bm, mut am) = if bpp == 16 {
        (0x7C00u32, 0x03E0u32, 0x001Fu32, 0u32)
    } else {
        (0x00FF_0000u32, 0x0000_FF00u32, 0x0000_00FFu32, 0xFF00_0000u32)
    };
    if compression == 3 {
        let mask_off = if dib >= 52 { 14 + 40 } else { 14 + dib };
        rm = le32(d, mask_off)?;
        gm = le32(d, mask_off + 4)?;
        bm = le32(d, mask_off + 8)?;
        am = if dib >= 56 { le32(d, mask_off + 12)? } else { 0 };
    }

    // Read color palette for indexed formats (1, 4, 8 bpp).
    let mut palette: Vec<u32> = Vec::new();
    if bpp <= 8 {
        if !matches!(bpp, 1 | 4 | 8) {
            return None;
        }
        let max_entries = 1usize << bpp;
        let count = if colors_used == 0 { max_entries } else { (colors_used as usize).min(max_entries) };
        let pal_off = 14 + dib;
        let pal_bytes = d.get(pal_off..pal_off.checked_add(count.checked_mul(pal_entry_size)?)?)?;
        palette.reserve(count);
        for chunk in pal_bytes.chunks_exact(pal_entry_size) {
            let (b, g, r) = (chunk[0] as u32, chunk[1] as u32, chunk[2] as u32);
            palette.push(0xFF00_0000 | (r << 16) | (g << 8) | b);
        }
    }

    let row_bits = w.checked_mul(bpp as usize)?;
    let row_stride = row_bits.div_ceil(32).checked_mul(4)?;
    let pixels = d.get(pixel_off..)?;
    if pixels.len() < row_stride.checked_mul(h)? {
        return None;
    }

    let mut out = vec![0u32; w * h];
    let mut any_alpha = false;
    for y in 0..h {
        let dst_y = if top_down { y } else { h - 1 - y };
        let row = &pixels[y * row_stride..(y + 1) * row_stride];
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
            16 => {
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    let v = u32::from(u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]));
                    let r = u32::from(extract_channel(v, rm));
                    let g = u32::from(extract_channel(v, gm));
                    let b = u32::from(extract_channel(v, bm));
                    let a = if am != 0 { u32::from(extract_channel(v, am)) } else { 0xFF };
                    if a != 0 {
                        any_alpha = true;
                    }
                    *dst = (a << 24) | (r << 16) | (g << 8) | b;
                }
            }
            24 => {
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    let b = row[x * 3] as u32;
                    let g = row[x * 3 + 1] as u32;
                    let r = row[x * 3 + 2] as u32;
                    *dst = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                }
            }
            32 => {
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    let v = u32::from_le_bytes([row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]]);
                    let (r, g, b, a) = if compression == 3 {
                        (
                            u32::from(extract_channel(v, rm)),
                            u32::from(extract_channel(v, gm)),
                            u32::from(extract_channel(v, bm)),
                            if am != 0 { u32::from(extract_channel(v, am)) } else { 0xFF },
                        )
                    } else {
                        ((v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF, (v >> 24) & 0xFF)
                    };
                    if a != 0 {
                        any_alpha = true;
                    }
                    *dst = (a << 24) | (r << 16) | (g << 8) | b;
                }
            }
            _ => return None,
        }
    }

    // Many 32-bit BI_RGB BMPs leave the alpha byte zero (BGRX); treat all-zero
    // alpha as fully opaque so they render visibly.
    if (bpp == 32 || (bpp == 16 && am != 0)) && !any_alpha {
        for p in &mut out {
            *p |= 0xFF00_0000;
        }
    }

    Some(Canvas::from_pixels(w as i32, h as i32, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_bmp_24(w: u32, h: i32, rows_bgr: &[&[u8]]) -> Vec<u8> {
        let stride = ((w as usize) * 3).div_ceil(4) * 4;
        let pix_size = stride * h.unsigned_abs() as usize;
        let file_size = 54 + pix_size;
        let mut out = vec![0u8; file_size];
        out[0..2].copy_from_slice(b"BM");
        out[2..6].copy_from_slice(&(file_size as u32).to_le_bytes());
        out[10..14].copy_from_slice(&54u32.to_le_bytes());
        out[14..18].copy_from_slice(&40u32.to_le_bytes());
        out[18..22].copy_from_slice(&(w as i32).to_le_bytes());
        out[22..26].copy_from_slice(&h.to_le_bytes());
        out[26..28].copy_from_slice(&1u16.to_le_bytes());
        out[28..30].copy_from_slice(&24u16.to_le_bytes());
        for (i, r) in rows_bgr.iter().enumerate() {
            out[54 + i * stride..54 + i * stride + r.len()].copy_from_slice(r);
        }
        out
    }

    #[test]
    fn decodes_24bit_bottom_up_and_top_down() {
        // 2x2: row 0 (bottom) = Blue, Green; row 1 (top) = Red, White
        let bmp = make_bmp_24(2, 2, &[&[0xFF, 0x00, 0x00, 0x00, 0xFF, 0x00], &[0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF]]);
        assert_eq!(size(&bmp), Some((2, 2)));
        let c = crate::decode(&bmp).expect("decodes 24-bit BMP");
        assert_eq!(c.px, [0xFFFF_0000, 0xFFFF_FFFF, 0xFF00_00FF, 0xFF00_FF00]);

        // Top-down (negative height): row 0 stays at top
        let td = make_bmp_24(2, -2, &[&[0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF], &[0xFF, 0x00, 0x00, 0x00, 0xFF, 0x00]]);
        assert_eq!(size(&td), Some((2, 2)));
        let c2 = crate::decode(&td).expect("decodes top-down BMP");
        assert_eq!(c2.px, c.px);
    }

    #[test]
    fn decodes_8bit_paletted_and_32bit_bgrx() {
        // 8-bit paletted 2x1: palette [Red, Blue], pixels [0, 1]
        let mut p8 = vec![0u8; 54 + 8 + 4];
        p8[0..2].copy_from_slice(b"BM");
        p8[10..14].copy_from_slice(&62u32.to_le_bytes());
        p8[14..18].copy_from_slice(&40u32.to_le_bytes());
        p8[18..22].copy_from_slice(&2i32.to_le_bytes());
        p8[22..26].copy_from_slice(&1i32.to_le_bytes());
        p8[26..28].copy_from_slice(&1u16.to_le_bytes());
        p8[28..30].copy_from_slice(&8u16.to_le_bytes());
        p8[46..50].copy_from_slice(&2u32.to_le_bytes());
        p8[54..58].copy_from_slice(&[0x00, 0x00, 0xFF, 0x00]); // Red
        p8[58..62].copy_from_slice(&[0xFF, 0x00, 0x00, 0x00]); // Blue
        p8[62] = 0;
        p8[63] = 1;
        let c = crate::decode(&p8).expect("decodes 8-bit BMP");
        assert_eq!(c.px, [0xFFFF_0000, 0xFF00_00FF]);

        // 32-bit BGRX (alpha byte = 0 -> treated as opaque)
        let mut p32 = vec![0u8; 54 + 4];
        p32[0..2].copy_from_slice(b"BM");
        p32[10..14].copy_from_slice(&54u32.to_le_bytes());
        p32[14..18].copy_from_slice(&40u32.to_le_bytes());
        p32[18..22].copy_from_slice(&1i32.to_le_bytes());
        p32[22..26].copy_from_slice(&1i32.to_le_bytes());
        p32[26..28].copy_from_slice(&1u16.to_le_bytes());
        p32[28..30].copy_from_slice(&32u16.to_le_bytes());
        p32[54..58].copy_from_slice(&[0x11, 0x22, 0x33, 0x00]);
        let c32 = crate::decode(&p32).expect("decodes 32-bit BGRX BMP");
        assert_eq!(c32.px, [0xFF33_2211]);
    }

    #[test]
    fn rejects_truncated_or_huge_bmp() {
        assert!(decode(b"BM").is_none());
        let mut huge = vec![0u8; 64];
        huge[0..2].copy_from_slice(b"BM");
        huge[10..14].copy_from_slice(&54u32.to_le_bytes());
        huge[14..18].copy_from_slice(&40u32.to_le_bytes());
        huge[18..22].copy_from_slice(&100_000i32.to_le_bytes());
        huge[22..26].copy_from_slice(&100_000i32.to_le_bytes());
        huge[28..30].copy_from_slice(&24u16.to_le_bytes());
        assert!(decode(&huge).is_none());
    }
}
