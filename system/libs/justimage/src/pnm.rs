//! Netpbm PNM decoder: PBM (P1/P4), PGM (P2/P5), and PPM (P3/P6) images
//! with ASCII comments and arbitrary `maxval` scaling (1..=65535).

use crate::MAX_PIXELS;
use justgfx::Canvas;

/// Checks for a P1..=P6 Netpbm magic header followed by whitespace.
pub fn sniff(data: &[u8]) -> bool {
    data.len() >= 3 && data[0] == b'P' && matches!(data[1], b'1'..=b'6') && matches!(data[2], b' ' | b'\t' | b'\r' | b'\n' | b'#')
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn skip_ws_and_comments(&mut self) {
        while let Some(&b) = self.data.get(self.pos) {
            if b == b'#' {
                while let Some(&c) = self.data.get(self.pos) {
                    self.pos += 1;
                    if c == b'\n' {
                        break;
                    }
                }
            } else if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn next_u32(&mut self) -> Option<u32> {
        self.skip_ws_and_comments();
        let mut val: u32 = 0;
        let mut any = false;
        while let Some(&b) = self.data.get(self.pos) {
            if b.is_ascii_digit() {
                any = true;
                val = val.checked_mul(10)?.checked_add((b - b'0') as u32)?;
                self.pos += 1;
            } else {
                break;
            }
        }
        any.then_some(val)
    }

    fn consume_single_ws(&mut self) -> Option<()> {
        let &b = self.data.get(self.pos)?;
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            self.pos += 1;
            Some(())
        } else {
            None
        }
    }

    fn next_bit_ascii(&mut self) -> Option<u8> {
        self.skip_ws_and_comments();
        let &b = self.data.get(self.pos)?;
        match b {
            b'0' | b'1' => {
                self.pos += 1;
                Some(b - b'0')
            }
            _ => None,
        }
    }

    fn next_sample_bin(&mut self, maxval: u32) -> Option<u32> {
        if maxval <= 255 {
            let v = *self.data.get(self.pos)? as u32;
            self.pos += 1;
            Some(v)
        } else {
            let hi = *self.data.get(self.pos)? as u32;
            let lo = *self.data.get(self.pos + 1)? as u32;
            self.pos += 2;
            Some((hi << 8) | lo)
        }
    }
}

fn scale(v: u32, maxval: u32) -> u32 {
    if maxval == 255 { v.min(255) } else { (v.min(maxval) * 255 / maxval).min(255) }
}

fn parse_header(data: &[u8]) -> Option<(u8, usize, usize, u32, Reader<'_>)> {
    if !sniff(data) {
        return None;
    }
    let kind = data[1] - b'0';
    let mut r = Reader::new(data);
    r.pos = 2;
    let w = r.next_u32()? as usize;
    let h = r.next_u32()? as usize;
    if w == 0 || h == 0 || w.checked_mul(h).is_none_or(|p| p > MAX_PIXELS) {
        return None;
    }
    let maxval = if matches!(kind, 1 | 4) {
        1
    } else {
        let m = r.next_u32()?;
        if !(1..=65535).contains(&m) {
            return None;
        }
        m
    };
    Some((kind, w, h, maxval, r))
}

/// Reads dimensions from a Netpbm PNM header without decoding pixels.
pub fn size(data: &[u8]) -> Option<(u32, u32)> {
    let (_, w, h, _, _) = parse_header(data)?;
    Some((w as u32, h as u32))
}

/// Decodes a Netpbm P1..=P6 image into a [`Canvas`].
pub fn decode(data: &[u8]) -> Option<Canvas> {
    let (kind, w, h, maxval, mut r) = parse_header(data)?;
    let mut canvas = Canvas::new(w as i32, h as i32, 0);
    let total = w * h;

    match kind {
        1 => {
            for i in 0..total {
                let bit = r.next_bit_ascii()?;
                canvas.px[i] = if bit == 1 { 0xFF00_0000 } else { 0xFFFF_FFFF };
            }
        }
        2 => {
            for i in 0..total {
                let g = scale(r.next_u32()?, maxval);
                canvas.px[i] = 0xFF00_0000 | (g << 16) | (g << 8) | g;
            }
        }
        3 => {
            for i in 0..total {
                let red = scale(r.next_u32()?, maxval);
                let grn = scale(r.next_u32()?, maxval);
                let blu = scale(r.next_u32()?, maxval);
                canvas.px[i] = 0xFF00_0000 | (red << 16) | (grn << 8) | blu;
            }
        }
        4 => {
            r.consume_single_ws()?;
            let row_bytes = w.div_ceil(8);
            for y in 0..h {
                let row = r.data.get(r.pos..r.pos + row_bytes)?;
                r.pos += row_bytes;
                for x in 0..w {
                    let bit = (row[x / 8] >> (7 - (x % 8))) & 1;
                    canvas.px[y * w + x] = if bit == 1 { 0xFF00_0000 } else { 0xFFFF_FFFF };
                }
            }
        }
        5 => {
            r.consume_single_ws()?;
            for i in 0..total {
                let g = scale(r.next_sample_bin(maxval)?, maxval);
                canvas.px[i] = 0xFF00_0000 | (g << 16) | (g << 8) | g;
            }
        }
        6 => {
            r.consume_single_ws()?;
            for i in 0..total {
                let red = scale(r.next_sample_bin(maxval)?, maxval);
                let grn = scale(r.next_sample_bin(maxval)?, maxval);
                let blu = scale(r.next_sample_bin(maxval)?, maxval);
                canvas.px[i] = 0xFF00_0000 | (red << 16) | (grn << 8) | blu;
            }
        }
        _ => return None,
    }

    Some(canvas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn decode_p6_binary_ppm_with_comment() {
        let mut data = b"P6\n# test comment\n2 1\n255\n".to_vec();
        data.extend_from_slice(&[255, 0, 0, 0, 128, 255]);
        assert_eq!(size(&data), Some((2, 1)));
        let c = decode(&data).expect("decodes");
        assert_eq!(c.px, vec![0xFFFF_0000, 0xFF00_80FF]);
    }

    #[test]
    fn decode_p3_ascii_ppm_scaled() {
        let data = b"P3\n2 1\n15\n15 0 0  0 15 0\n";
        let c = decode(data).expect("decodes");
        assert_eq!(c.px, vec![0xFFFF_0000, 0xFF00_FF00]);
    }

    #[test]
    fn decode_p4_binary_pbm() {
        let mut data = b"P4\n2 1\n".to_vec();
        data.push(0b1000_0000);
        let c = decode(&data).expect("decodes");
        assert_eq!(c.px, vec![0xFF00_0000, 0xFFFF_FFFF]);
    }

    #[test]
    fn rejects_invalid_magic_or_maxval() {
        assert!(!sniff(b"P7\n1 1\n"));
        assert!(decode(b"P5\n1 1\n0\n\x00").is_none());
        assert!(decode(b"P6\n2 1\n255\n\x00\x01").is_none());
    }
}
