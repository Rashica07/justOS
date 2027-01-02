//! Truevision TARGA (TGA) decoder: uncompressed and RLE-compressed
//! true-color (15/16/24/32-bit) and grayscale (8-bit) images, with full
//! origin flip handling (top/bottom, left/right).

use crate::MAX_PIXELS;
use justgfx::Canvas;

const HEADER_LEN: usize = 18;

/// Lightweight check for a plausible TGA header (TGA has no magic bytes).
pub fn sniff(data: &[u8]) -> bool {
    let Some(hdr) = data.get(..HEADER_LEN) else {
        return false;
    };
    let id_len = hdr[0] as usize;
    let cmap_type = hdr[1];
    let img_type = hdr[2];
    let cmap_len = u16::from_le_bytes([hdr[5], hdr[6]]) as usize;
    let cmap_bits = hdr[7] as usize;
    let w = u16::from_le_bytes([hdr[12], hdr[13]]) as usize;
    let h = u16::from_le_bytes([hdr[14], hdr[15]]) as usize;
    let bpp = hdr[16];
    let desc = hdr[17];

    if cmap_type > 1 || w == 0 || h == 0 {
        return false;
    }
    if w.checked_mul(h).is_none_or(|p| p > MAX_PIXELS) {
        return false;
    }
    let valid_type = matches!(img_type, 2 | 3 | 10 | 11);
    let valid_bpp = match img_type {
        2 | 10 => matches!(bpp, 15 | 16 | 24 | 32),
        3 | 11 => bpp == 8,
        _ => false,
    };
    if !valid_type || !valid_bpp {
        return false;
    }
    if desc & 0xC0 != 0 {
        return false;
    }
    let cmap_bytes = if cmap_type == 1 { cmap_len.saturating_mul(cmap_bits.div_ceil(8)) } else { 0 };
    let data_off = HEADER_LEN.saturating_add(id_len).saturating_add(cmap_bytes);
    data.len() > data_off
}

/// Reads dimensions from a TGA header without decoding pixels.
pub fn size(data: &[u8]) -> Option<(u32, u32)> {
    if !sniff(data) {
        return None;
    }
    let w = u16::from_le_bytes([data[12], data[13]]) as u32;
    let h = u16::from_le_bytes([data[14], data[15]]) as u32;
    Some((w, h))
}

fn read_pixel(src: &[u8], bpp: u8, alpha_bits: u8) -> Option<(u32, usize)> {
    match bpp {
        8 => {
            let g = *src.first()? as u32;
            Some((0xFF00_0000 | (g << 16) | (g << 8) | g, 1))
        }
        15 | 16 => {
            let p = u16::from_le_bytes([*src.first()?, *src.get(1)?]);
            let r = (((p >> 10) & 0x1F) * 255 / 31) as u32;
            let g = (((p >> 5) & 0x1F) * 255 / 31) as u32;
            let b = ((p & 0x1F) * 255 / 31) as u32;
            let a = if bpp == 16 && alpha_bits > 0 && (p & 0x8000) == 0 { 0 } else { 0xFF };
            Some(((a << 24) | (r << 16) | (g << 8) | b, 2))
        }
        24 => {
            let b = *src.first()? as u32;
            let g = *src.get(1)? as u32;
            let r = *src.get(2)? as u32;
            Some((0xFF00_0000 | (r << 16) | (g << 8) | b, 3))
        }
        32 => {
            let b = *src.first()? as u32;
            let g = *src.get(1)? as u32;
            let r = *src.get(2)? as u32;
            let a = if alpha_bits > 0 { *src.get(3)? as u32 } else { 0xFF };
            Some(((a << 24) | (r << 16) | (g << 8) | b, 4))
        }
        _ => None,
    }
}

/// Decodes an uncompressed or RLE-compressed TGA image into a [`Canvas`].
pub fn decode(data: &[u8]) -> Option<Canvas> {
    if !sniff(data) {
        return None;
    }
    let id_len = data[0] as usize;
    let cmap_type = data[1];
    let img_type = data[2];
    let cmap_len = u16::from_le_bytes([data[5], data[6]]) as usize;
    let cmap_bits = data[7] as usize;
    let w = u16::from_le_bytes([data[12], data[13]]) as usize;
    let h = u16::from_le_bytes([data[14], data[15]]) as usize;
    let bpp = data[16];
    let desc = data[17];
    let alpha_bits = desc & 0x0F;
    let right_to_left = (desc & 0x10) != 0;
    let top_to_bottom = (desc & 0x20) != 0;
    let rle = matches!(img_type, 10 | 11);

    let cmap_bytes = if cmap_type == 1 { cmap_len.checked_mul(cmap_bits.div_ceil(8))? } else { 0 };
    let mut pos = HEADER_LEN.checked_add(id_len)?.checked_add(cmap_bytes)?;
    let total = w.checked_mul(h)?;

    let mut canvas = Canvas::new(w as i32, h as i32, 0);
    let mut idx = 0usize;

    let mut put = |i: usize, argb: u32| {
        let sx = i % w;
        let sy = i / w;
        let dx = if right_to_left { w - 1 - sx } else { sx };
        let dy = if top_to_bottom { sy } else { h - 1 - sy };
        canvas.px[dy * w + dx] = argb;
    };

    if !rle {
        while idx < total {
            let (px, step) = read_pixel(data.get(pos..)?, bpp, alpha_bits)?;
            pos += step;
            put(idx, px);
            idx += 1;
        }
    } else {
        while idx < total {
            let packet = *data.get(pos)?;
            pos += 1;
            let count = ((packet & 0x7F) as usize) + 1;
            if packet & 0x80 != 0 {
                let (px, step) = read_pixel(data.get(pos..)?, bpp, alpha_bits)?;
                pos += step;
                for _ in 0..count {
                    if idx >= total {
                        break;
                    }
                    put(idx, px);
                    idx += 1;
                }
            } else {
                for _ in 0..count {
                    if idx >= total {
                        break;
                    }
                    let (px, step) = read_pixel(data.get(pos..)?, bpp, alpha_bits)?;
                    pos += step;
                    put(idx, px);
                    idx += 1;
                }
            }
        }
    }

    Some(canvas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    fn make_header(img_type: u8, w: u16, h: u16, bpp: u8, desc: u8) -> Vec<u8> {
        let mut hbuf = vec![0u8; HEADER_LEN];
        hbuf[2] = img_type;
        hbuf[12..14].copy_from_slice(&w.to_le_bytes());
        hbuf[14..16].copy_from_slice(&h.to_le_bytes());
        hbuf[16] = bpp;
        hbuf[17] = desc;
        hbuf
    }

    #[test]
    fn decode_uncompressed_24bit_bottom_left() {
        let mut data = make_header(2, 2, 2, 24, 0x00);
        // Bottom row: red, green; Top row: blue, white (BGR order)
        data.extend_from_slice(&[0x00, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0x00, 0xFF, 0xFF, 0xFF]);
        assert_eq!(size(&data), Some((2, 2)));
        let c = decode(&data).expect("decodes");
        assert_eq!(c.px, vec![0xFF00_00FF, 0xFFFF_FFFF, 0xFFFF_0000, 0xFF00_FF00]);
    }

    #[test]
    fn decode_rle_32bit_top_left() {
        let mut data = make_header(10, 2, 2, 32, 0x28);
        // RLE packet: 3 red pixels (0x80 | 2), raw packet: 1 blue pixel (0x00)
        data.extend_from_slice(&[0x82, 0x00, 0x00, 0xFF, 0x80, 0x00, 0xFF, 0x00, 0x00, 0xFF]);
        let c = decode(&data).expect("decodes");
        assert_eq!(c.px, vec![0x80FF_0000, 0x80FF_0000, 0x80FF_0000, 0xFF00_00FF]);
    }

    #[test]
    fn decode_8bit_grayscale() {
        let mut data = make_header(3, 2, 1, 8, 0x20);
        data.extend_from_slice(&[0x10, 0xE0]);
        let c = decode(&data).expect("decodes");
        assert_eq!(c.px, vec![0xFF10_1010, 0xFFE0_E0E0]);
    }

    #[test]
    fn rejects_invalid_or_truncated() {
        assert!(!sniff(b"hello"));
        let mut data = make_header(2, 2, 2, 24, 0x00);
        data.extend_from_slice(&[1, 2, 3]);
        assert!(decode(&data).is_none());
    }
}
