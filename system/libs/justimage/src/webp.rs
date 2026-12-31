//! WebP, lossy and lossless (of an animation, its first frame).

use crate::MAX_PIXELS;
use alloc::vec::Vec;
use justgfx::Canvas;

pub fn decode(data: &[u8]) -> Option<Canvas> {
    let mut decoder = justwebp::WebPDecoder::new(justwebp::Cursor::new(data)).ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || (w as usize).saturating_mul(h as usize) > MAX_PIXELS {
        return None;
    }
    let mut raw = alloc::vec![0; decoder.output_buffer_size()?];
    decoder.read_image(&mut raw).ok()?;
    let rgb = |p: &[u8]| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
    let px: Vec<u32> = if decoder.has_alpha() {
        raw.as_chunks::<4>().0.iter().map(|p| (p[3] as u32) << 24 | rgb(p)).collect()
    } else {
        raw.as_chunks::<3>().0.iter().map(|p| 0xFF00_0000 | rgb(p)).collect()
    };
    Some(Canvas::from_pixels(w as i32, h as i32, px))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 by 1 lossless picture: a red pixel and a half transparent blue one.
    #[test]
    fn lossless_pixels() {
        let img = decode(include_bytes!("../tests/two.webp")).expect("decodes");
        assert_eq!((img.w, img.h), (2, 1));
        assert_eq!(img.px, [0xFFFF_0000, 0x8000_00FF]);
    }
}
