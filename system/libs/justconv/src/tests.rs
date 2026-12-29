use super::*;
use alloc::vec;

fn photo(w: i32, h: i32) -> Canvas {
    let px = (0..w * h).map(|i| 0xFF00_0000 | (i % w * 255 / w) as u32 * 0x1_0000 | (i / w * 255 / h) as u32 * 0x100 | 0x40).collect();
    Canvas::from_pixels(w, h, px)
}

#[test]
fn wheels_suit_the_files() {
    let png = [("a.PNG", false)];
    assert_eq!(ops(Wheel::Convert, &png), [Op::Jpg, Op::Pdf, Op::Bmp, Op::Ico, Op::Qoi, Op::Zip]);
    // Different pictures: any format some of them are not in.
    assert!(ops(Wheel::Convert, &[("a.png", false), ("b.jpg", false)]).starts_with(&[Op::Png, Op::Jpg]));
    // Nothing in common but an archive.
    assert_eq!(ops(Wheel::Convert, &[("a.png", false), ("b.mp3", false)]), [Op::Zip]);
    assert_eq!(ops(Wheel::Convert, &[("x.csv", false)]), [Op::Tsv, Op::Zip]);
    assert_eq!(ops(Wheel::Convert, &[("cartella.png", true)]), [Op::Zip]);
    assert!(ops(Wheel::Convert, &[("x.zip", false)]).is_empty());
    assert!(ops(Wheel::Tools, &[("nota.txt", false)]).is_empty());
    assert_eq!(ops(Wheel::Actions, &[("x.tar.gz", false)])[0], Op::Extract);
    assert!(!ops(Wheel::Actions, &[("x.zip", false), ("a.txt", false)]).contains(&Op::Extract));
    assert!(ops(Wheel::Actions, &[]).is_empty());
    assert_eq!(kind(".png", false), Kind::Other);
}

#[test]
fn slices_go_clockwise_from_the_top() {
    let at = |x, y| slice_at(x, y, 4, 40, 130);
    assert_eq!([at(0, -80), at(80, 0), at(0, 80), at(-80, 0)], [Some(0), Some(1), Some(2), Some(3)]);
    assert_eq!(at(-20, -80), Some(0), "left of the top is still the first");
    assert_eq!([at(0, 0), at(20, 20), at(0, -131)], [None; 3]);
    assert_eq!(slice_at(5, 90, 1, 40, 130), Some(0));
    assert_eq!(slice_at(0, 80, 0, 40, 130), None);
    // Every direction is on some slice.
    for n in 1..9 {
        for d in 0..360 {
            let (s, c) = (d as f64).to_radians().sin_cos();
            assert!(slice_at((s * 90.0) as i32, (c * 90.0) as i32, n, 40, 130).unwrap() < n);
        }
    }
}

#[test]
fn pictures_come_back() {
    let img = photo(61, 40);
    for op in [Op::Png, Op::Jpg, Op::Qoi] {
        let data = picture(&img, op).unwrap();
        let back = justgfx::qoi::decode(&data).or_else(|| justimage::decode(&data)).unwrap();
        assert_eq!((back.w, back.h), (61, 40), "{op:?}");
        if op != Op::Jpg {
            assert!(back.px == img.px, "{op:?}");
        }
    }
    let b = bmp(&img);
    assert_eq!(b.len(), 54 + 184 * 40);
    assert_eq!(u32::from_le_bytes(b[2..6].try_into().unwrap()) as usize, b.len());
    // The last row comes first: blue, green, red.
    let p = img.px[39 * 61 + 5];
    assert_eq!(b[54 + 15..54 + 18], p.to_le_bytes()[..3]);
    let i = ico(&photo(600, 300));
    assert_eq!((i[6], i[7]), (0, 0));
    let inner = justimage::decode(&i[22..]).unwrap();
    assert_eq!((inner.w, inner.h), (256, 256));
    assert_eq!(inner.px[0], 0);
    assert_eq!(inner.px[128 * 256 + 128] >> 24, 255);
    assert_eq!(picture(&img, Op::Zip), None);
}

#[test]
fn clear_pixels_turn_white_without_transparency() {
    let b = bmp(&Canvas::from_pixels(1, 1, vec![0x0000_0000]));
    assert_eq!(b[54..57], [255, 255, 255]);
    let j = justimage::decode(&picture(&Canvas::from_pixels(8, 8, vec![0; 64]), Op::Jpg).unwrap()).unwrap();
    assert!(j.px.iter().all(|p| p & 0xFF > 250));
}

#[test]
fn tools_change_the_picture() {
    let img = || photo(60, 40);
    let size = |op| {
        let e = edited(img(), op);
        (e.w, e.h)
    };
    assert_eq!([size(Op::Left), size(Op::Right), size(Op::Square), size(Op::Half)], [(40, 60), (40, 60), (40, 40), (30, 20)]);
    assert!(edited(edited(img(), Op::Left), Op::Right).px == img().px);
    assert_eq!(edited(img(), Op::Mirror).px[0], img().px[59]);
    let g = edited(img(), Op::Grey).px[1000];
    assert!((g >> 16 & 0xFF).abs_diff(g & 0xFF) <= 1);
    assert_eq!(edited(photo(1, 1), Op::Half).w, 1);
}

#[test]
fn pdf_points_at_its_objects() {
    let data = pdf(&[Page::new(&photo(80, 40)), Page::new(&photo(30, 90))]);
    let find = |n: &[u8]| data.windows(n.len()).rposition(|w| w == n);
    let start = find(b"startxref\n").unwrap() + 10;
    let num = |at: usize| data[at..].iter().take_while(|b| b.is_ascii_digit()).fold(0usize, |n, b| n * 10 + (b - b'0') as usize);
    let xref = num(start);
    assert!(data[xref..].starts_with(b"xref\n0 9\n"));
    for i in 1..9 {
        let at = num(xref + 9 + i * 20);
        assert!(data[at..].starts_with(format!("{i} 0 obj\n").as_bytes()), "object {i}");
    }
    assert!(find(b"/Count 2").is_some() && find(b"[0 0 842 421]").is_some() && find(b"[0 0 595 1785]").is_some());
}

#[test]
fn sound_is_written_and_raised() {
    let mut s = vec![[100, -200], [1000, 50]];
    assert!(loud(&mut s));
    assert_eq!(s[1][0], 31_784);
    assert_eq!(s[0][1], -6356);
    assert!(!loud(&mut s) && !loud(&mut [[0, 0]]));
    assert!(!loud(&mut [[i16::MIN, 0]]));
    let file = wav(44_100, &s);
    let mut d = justaudio::Decoder::open(&file[..]).unwrap();
    assert_eq!((d.info().rate, d.info().channels, d.info().frames), (44_100, 2, 2));
    let mut out = Vec::new();
    while d.next(&mut out) {}
    assert_eq!(out, s);
}

#[test]
fn tables_keep_their_cells() {
    assert_eq!(table("a;b\r\n\"1;5\";\"di \"\"x\"\"\"\r\n", false, true), "a\tb\n1;5\t\"di \"\"x\"\"\"\n");
    assert_eq!(table("a\tb,c\n\t2", true, false), "a,\"b,c\"\n,2\n");
    assert_eq!(table("a,b\n\n1,2\n", false, true), "a\tb\n\n1\t2\n");
    assert_eq!(table("", false, true), "");
}

#[test]
fn archives_stay_in_their_folder() {
    assert_eq!(safe_name("a/./b//c.txt").as_deref(), Some("a/b/c.txt"));
    assert_eq!(safe_name("/etc/x").as_deref(), Some("etc/x"));
    assert_eq!(safe_name("sys:/home").as_deref(), Some("sys/home"));
    for bad in ["../x", "a/../../x", "a\\..\\x", "", "/"] {
        assert_eq!(safe_name(bad), None, "{bad}");
    }
    let new = |name, data| justzip::NewEntry { name, data, mode: 0 };
    let big = vec![7u8; 100_000];
    let zip = justzip::zip(&[new("d/", b""), new("d/a.txt", b"ciao"), new("../fuori", b"no"), new("big", &big)]);
    let Some(Unpacked::Files(f)) = unpack(&zip, 1 << 20) else { panic!("not read") };
    assert_eq!(f.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["d", "d/a.txt", "big"]);
    assert!(f[0].1.is_none() && f[1].1.as_deref() == Some(b"ciao"));
    // It would unpack to more than allowed.
    assert!(unpack(&zip, 50_000).is_none());
    assert!(unpack(b"not an archive", 1000).is_none());
}
