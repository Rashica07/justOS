use super::*;

const SERIF: &[u8] = include_bytes!("../../../../tools/assets/fonts/LiberationSerif-Regular.ttf");

#[test]
fn letters_have_their_width_and_shape() {
    let f = Font::open(SERIF).unwrap();
    let p = Place::default();
    let g = f.glyph('A');
    assert_eq!(f.advance(g, &p) / f.units, 1479.0 / 2048.0);
    let m = mask(&f.outline(f.glyph('I'), &p), 32.0 / f.units, 0.0, 0.0, 0.0);
    assert_eq!(m.h, 22);
    // The stem is black in the middle.
    let row = &m.cover[(m.w * (m.h / 2)) as usize..][..m.w as usize];
    assert!(row.iter().any(|c| *c > 250), "{row:?}");
    assert!(f.kern(f.glyph('A'), f.glyph('V')) < 0.0);
    assert_eq!(f.glyph('\u{E123}'), 0);
}

#[test]
fn a_broken_font_is_no_font() {
    for n in [0, 4, 12, 100, 5000] {
        assert!(Font::open(&SERIF[..n]).is_none());
    }
    let mut bad = SERIF.to_vec();
    for i in (300..bad.len()).step_by(97) {
        bad[i] ^= 0x5A;
    }
    if let Some(f) = Font::open(&bad) {
        for g in 0..500 {
            mask(&f.outline(g, &Place::default()), 0.01, 0.0, 0.0, 0.0);
        }
    }
}
