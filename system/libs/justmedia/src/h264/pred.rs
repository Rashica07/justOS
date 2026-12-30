//! What a block is guessed from (its neighbours, other pictures) and the
//! transforms that give the difference.

/// A plane being written: samples, and how far a row is from the next.
pub struct Plane<'a> {
    pub d: &'a mut [u8],
    pub stride: usize,
}

#[inline]
fn clip(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Adds the transform of a 4x4 block, which it leaves empty.
pub fn add4(p: &mut Plane<'_>, at: usize, c: &mut [i32]) {
    let c: &mut [i32; 16] = (&mut c[..16]).try_into().unwrap();
    let mut t = *c;
    *c = [0; 16];
    if t[1..].iter().all(|v| *v == 0) {
        let v = (t[0] + 32) >> 6;
        for y in 0..4 {
            for s in &mut p.d[at + y * p.stride..][..4] {
                *s = clip(*s as i32 + v);
            }
        }
        return;
    }
    for r in t.chunks_exact_mut(4) {
        let (e, f) = (r[0] + r[2], r[0] - r[2]);
        let (g, h) = ((r[1] >> 1) - r[3], r[1] + (r[3] >> 1));
        (r[0], r[1], r[2], r[3]) = (e + h, f + g, f - g, e - h);
    }
    for x in 0..4 {
        let (e, f) = (t[x] + t[8 + x], t[x] - t[8 + x]);
        let (g, h) = ((t[4 + x] >> 1) - t[12 + x], t[4 + x] + (t[12 + x] >> 1));
        (t[x], t[4 + x], t[8 + x], t[12 + x]) = (e + h, f + g, f - g, e - h);
    }
    for y in 0..4 {
        for (s, v) in p.d[at + y * p.stride..][..4].iter_mut().zip(&t[y * 4..]) {
            *s = clip(*s as i32 + ((v + 32) >> 6));
        }
    }
}

#[inline]
fn eight(v: [i32; 8]) -> [i32; 8] {
    let (a0, a2) = (v[0] + v[4], v[0] - v[4]);
    let (a4, a6) = ((v[2] >> 1) - v[6], v[2] + (v[6] >> 1));
    let (b0, b2, b4, b6) = (a0 + a6, a2 + a4, a2 - a4, a0 - a6);
    let a1 = -v[3] + v[5] - v[7] - (v[7] >> 1);
    let a3 = v[1] + v[7] - v[3] - (v[3] >> 1);
    let a5 = -v[1] + v[7] + v[5] + (v[5] >> 1);
    let a7 = v[3] + v[5] + v[1] + (v[1] >> 1);
    let (b1, b7) = (a1 + (a7 >> 2), a7 - (a1 >> 2));
    let (b3, b5) = (a3 + (a5 >> 2), (a3 >> 2) - a5);
    [b0 + b7, b2 + b5, b4 + b3, b6 + b1, b6 - b1, b4 - b3, b2 - b5, b0 - b7]
}

/// The same for an 8x8 one.
pub fn add8(p: &mut Plane<'_>, at: usize, c: &mut [i32]) {
    let c: &mut [i32; 64] = (&mut c[..64]).try_into().unwrap();
    let mut t = *c;
    *c = [0; 64];
    for r in t.chunks_exact_mut(8) {
        let v = eight([r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7]]);
        r.copy_from_slice(&v);
    }
    for x in 0..8 {
        let v = eight([t[x], t[8 + x], t[16 + x], t[24 + x], t[32 + x], t[40 + x], t[48 + x], t[56 + x]]);
        for (y, v) in v.into_iter().enumerate() {
            t[y * 8 + x] = v;
        }
    }
    for y in 0..8 {
        for (s, v) in p.d[at + y * p.stride..][..8].iter_mut().zip(&t[y * 8..]) {
            *s = clip(*s as i32 + ((v + 32) >> 6));
        }
    }
}

/// Which neighbours of a block there are: left, above, above right, above
/// left.
#[derive(Clone, Copy)]
pub struct Around {
    pub a: bool,
    pub b: bool,
    pub c: bool,
    pub d: bool,
}

/// The directional guesses, the same for 4x4 and 8x8: `t[0]` is the corner,
/// `t[1..]` above and above right, `l` the left.
fn direct<const N: usize>(p: &mut Plane<'_>, at: usize, mode: u8, t: &[i32], l: &[i32]) {
    // One line round the corner, from the bottom left up and to the right:
    // e[N] is the corner.
    let mut e = [0i32; 17];
    for i in 0..N {
        e[i] = l[N - 1 - i];
        e[N + 1 + i] = t[1 + i];
    }
    e[N] = t[0];
    let two = |a: i32, b: i32| (a + b + 1) >> 1;
    let three = |a: i32, b: i32, c: i32| (a + 2 * b + c + 2) >> 2;
    let n = N as i32;
    let up = |i: i32| t[(1 + i) as usize];
    let e = |i: i32| e[(n + i) as usize];
    for y in 0..n {
        for x in 0..n {
            let v = match mode {
                3 => {
                    let i = x + y;
                    three(up(i), up((i + 1).min(2 * n - 1)), up((i + 2).min(2 * n - 1)))
                }
                4 => {
                    let i = x - y;
                    three(e(i - 1), e(i), e(i + 1))
                }
                5 => {
                    let z = 2 * x - y;
                    let i = x - (y >> 1);
                    if z >= 0 && z & 1 == 0 {
                        two(e(i), e(i + 1))
                    } else if z >= 0 {
                        three(e(i - 1), e(i), e(i + 1))
                    } else if z == -1 {
                        three(e(-1), e(0), e(1))
                    } else {
                        let i = y - 2 * x;
                        three(e(-i), e(1 - i), e(2 - i))
                    }
                }
                6 => {
                    let z = 2 * y - x;
                    let i = y - (x >> 1);
                    if z >= 0 && z & 1 == 0 {
                        two(e(-i), e(-i - 1))
                    } else if z >= 0 {
                        three(e(1 - i), e(-i), e(-i - 1))
                    } else if z == -1 {
                        three(e(-1), e(0), e(1))
                    } else {
                        let i = x - 2 * y;
                        three(e(i), e(i - 1), e(i - 2))
                    }
                }
                7 => {
                    let i = x + (y >> 1);
                    if y & 1 == 0 { two(up(i), up(i + 1)) } else { three(up(i), up(i + 1), up(i + 2)) }
                }
                _ => {
                    let z = x + 2 * y;
                    let i = y + (x >> 1);
                    let left = |i: i32| l[i.min(n - 1) as usize];
                    if z > 2 * n - 3 {
                        left(n - 1)
                    } else if z == 2 * n - 3 {
                        (left(n - 2) + 3 * left(n - 1) + 2) >> 2
                    } else if z & 1 == 0 {
                        two(left(i), left(i + 1))
                    } else {
                        three(left(i), left(i + 1), left(i + 2))
                    }
                }
            };
            p.d[at + y as usize * p.stride + x as usize] = v as u8;
        }
    }
}

/// Guesses that are all alike: down, across, the mean.
fn plain<const N: usize>(p: &mut Plane<'_>, at: usize, mode: u8, near: Around, t: &[i32], l: &[i32]) {
    let shift = N.trailing_zeros();
    let sum = |v: &[i32]| v[..N].iter().sum::<i32>();
    let mean = match (near.a, near.b) {
        (true, true) => (sum(l) + sum(&t[1..]) + N as i32) >> (shift + 1),
        (true, false) => (sum(l) + N as i32 / 2) >> shift,
        (false, true) => (sum(&t[1..]) + N as i32 / 2) >> shift,
        _ => 128,
    };
    for y in 0..N {
        for (x, s) in p.d[at + y * p.stride..][..N].iter_mut().enumerate() {
            *s = match mode {
                0 => t[1 + x],
                1 => l[y],
                _ => mean,
            } as u8;
        }
    }
}

pub fn intra4(p: &mut Plane<'_>, at: usize, mode: u8, near: Around) {
    let (mut t, mut l) = ([128i32; 9], [128i32; 4]);
    if near.b {
        for (o, s) in t[1..].iter_mut().zip(&p.d[at - p.stride..][..if near.c { 8 } else { 4 }]) {
            *o = *s as i32;
        }
        if !near.c {
            let v = t[4];
            t[5..].fill(v);
        }
    }
    if near.a {
        for (y, o) in l.iter_mut().enumerate() {
            *o = p.d[at + y * p.stride - 1] as i32;
        }
    }
    if near.d {
        t[0] = p.d[at - p.stride - 1] as i32;
    }
    if mode <= 2 { plain::<4>(p, at, mode, near, &t, &l) } else { direct::<4>(p, at, mode, &t, &l) }
}

pub fn intra8(p: &mut Plane<'_>, at: usize, mode: u8, near: Around) {
    let (mut t, mut l) = ([128i32; 17], [128i32; 8]);
    let corner = if near.d { p.d[at - p.stride - 1] as i32 } else { 0 };
    if near.b {
        let mut r = [0i32; 16];
        for (o, s) in r.iter_mut().zip(&p.d[at - p.stride..][..if near.c { 16 } else { 8 }]) {
            *o = *s as i32;
        }
        if !near.c {
            let v = r[7];
            r[8..].fill(v);
        }
        t[1] = if near.d { (corner + 2 * r[0] + r[1] + 2) >> 2 } else { (3 * r[0] + r[1] + 2) >> 2 };
        for i in 1..15 {
            t[1 + i] = (r[i - 1] + 2 * r[i] + r[i + 1] + 2) >> 2;
        }
        t[16] = (r[14] + 3 * r[15] + 2) >> 2;
    }
    let first_up = if near.b { p.d[at - p.stride] as i32 } else { 0 };
    let mut first_left = 0;
    if near.a {
        let mut r = [0i32; 8];
        for (y, o) in r.iter_mut().enumerate() {
            *o = p.d[at + y * p.stride - 1] as i32;
        }
        first_left = r[0];
        l[0] = if near.d { (corner + 2 * r[0] + r[1] + 2) >> 2 } else { (3 * r[0] + r[1] + 2) >> 2 };
        for i in 1..7 {
            l[i] = (r[i - 1] + 2 * r[i] + r[i + 1] + 2) >> 2;
        }
        l[7] = (r[6] + 3 * r[7] + 2) >> 2;
    }
    if near.d {
        t[0] = match (near.a, near.b) {
            (true, true) => (first_left + 2 * corner + first_up + 2) >> 2,
            (true, false) => (3 * corner + first_left + 2) >> 2,
            (false, true) => (3 * corner + first_up + 2) >> 2,
            _ => corner,
        };
    }
    if mode <= 2 { plain::<8>(p, at, mode, near, &t, &l) } else { direct::<8>(p, at, mode, &t, &l) }
}

/// The plane guess: luma 16x16 and chroma 8x8.
fn slope<const N: usize>(p: &mut Plane<'_>, at: usize) {
    let half = N as i32 / 2;
    let st = p.stride;
    let up = |i: i32| p.d[(at as i32 - st as i32 + i) as usize] as i32;
    let left = |i: i32| p.d[(at as i32 + i * st as i32 - 1) as usize] as i32;
    let (mut h, mut v) = (0, 0);
    for i in 0..half {
        h += (i + 1) * (up(half + i) - up(half - 2 - i));
        v += (i + 1) * (left(half + i) - left(half - 2 - i));
    }
    let a = 16 * (left(N as i32 - 1) + up(N as i32 - 1));
    let (b, c) = if N == 16 { ((5 * h + 32) >> 6, (5 * v + 32) >> 6) } else { ((34 * h + 32) >> 6, (34 * v + 32) >> 6) };
    for y in 0..N {
        let mut k = a + b * (1 - half) + c * (y as i32 + 1 - half) + 16;
        for s in &mut p.d[at + y * st..][..N] {
            *s = clip(k >> 5);
            k += b;
        }
    }
}

pub fn intra16(p: &mut Plane<'_>, at: usize, mode: u8, near: Around) {
    if mode == 3 && near.a && near.b && near.d {
        return slope::<16>(p, at);
    }
    let (mut t, mut l) = ([128i32; 17], [128i32; 16]);
    if near.b {
        for (o, s) in t[1..].iter_mut().zip(&p.d[at - p.stride..][..16]) {
            *o = *s as i32;
        }
    }
    if near.a {
        for (y, o) in l.iter_mut().enumerate() {
            *o = p.d[at + y * p.stride - 1] as i32;
        }
    }
    plain::<16>(p, at, mode, near, &t, &l);
}

pub fn chroma(p: &mut Plane<'_>, at: usize, mode: u8, near: Around) {
    if mode == 3 && near.a && near.b && near.d {
        return slope::<8>(p, at);
    }
    let (mut t, mut l) = ([128i32; 8], [128i32; 8]);
    if near.b {
        for (o, s) in t.iter_mut().zip(&p.d[at - p.stride..][..8]) {
            *o = *s as i32;
        }
    }
    if near.a {
        for (y, o) in l.iter_mut().enumerate() {
            *o = p.d[at + y * p.stride - 1] as i32;
        }
    }
    for by in 0..2 {
        for bx in 0..2 {
            let (st, sl): (i32, i32) = (t[bx * 4..][..4].iter().sum(), l[by * 4..][..4].iter().sum());
            // The corner blocks take both sides, the others the nearer.
            let mean = match (near.a, near.b) {
                (true, true) if bx == by => (st + sl + 4) >> 3,
                (_, true) if bx == 1 && by == 0 => (st + 2) >> 2,
                (true, _) if bx == 0 && by == 1 => (sl + 2) >> 2,
                (true, false) => (sl + 2) >> 2,
                (false, true) => (st + 2) >> 2,
                _ => 128,
            };
            for y in 0..4 {
                let row = by * 4 + y;
                for (x, s) in p.d[at + row * p.stride + bx * 4..][..4].iter_mut().enumerate() {
                    *s = match mode {
                        0 => mean,
                        1 => l[row],
                        _ => t[bx * 4 + x],
                    } as u8;
                }
            }
        }
    }
}

/// A block of another picture, `w`x`h` at (x, y): from where to read it, with
/// the picture's edge going on outside it.
fn reach<'a>(d: &'a [u8], stride: usize, size: (i32, i32), x: i32, y: i32, w: usize, h: usize, buf: &'a mut [u8; 21 * 24]) -> (&'a [u8], usize) {
    if x >= 0 && y >= 0 && x + w as i32 <= size.0 && y + h as i32 <= size.1 {
        return (&d[y as usize * stride + x as usize..], stride);
    }
    for (j, row) in buf.chunks_exact_mut(24).enumerate().take(h) {
        let from = &d[(y + j as i32).clamp(0, size.1 - 1) as usize * stride..][..size.0 as usize];
        for (i, o) in row[..w].iter_mut().enumerate() {
            *o = from[(x + i as i32).clamp(0, size.0 - 1) as usize];
        }
    }
    (&buf[..], 24)
}

/// A plane read from.
#[derive(Clone, Copy)]
pub struct From<'a> {
    pub d: &'a [u8],
    pub stride: usize,
    pub size: (i32, i32),
}

pub struct Part {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

#[inline(always)]
fn six(a: i32, b: i32, c: i32, d: i32, e: i32, f: i32) -> i32 {
    a - 5 * b + 20 * c + 20 * d - 5 * e + f
}

#[inline(always)]
fn row<const W: usize>(d: &[u8]) -> &[u8; W] {
    d[..W].try_into().unwrap()
}

/// The same in 16 bits, which hold it when the samples are whole.
#[inline(always)]
fn half(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8) -> i16 {
    (a as i16 + f as i16) + 20 * (c as i16 + d as i16) - 5 * (b as i16 + e as i16)
}

#[inline(always)]
fn luma_w<const W: usize>(s: &[u8], st: usize, h: usize, fx: usize, fy: usize, out: &mut [u8], os: usize) {
    // `s` starts two up and two left of the block.
    let at = 2 * st + 2;
    // The halfway samples across (of the row `dy` down) and down (`dx` on).
    let across = |tmp: &mut [[u8; W]; 16], dy: usize| {
        for (y, o) in tmp.iter_mut().enumerate().take(h) {
            let r = &s[at - 2 + (y + dy) * st..][..W + 5];
            let (a, b, c, d, e, f) = (row::<W>(r), row::<W>(&r[1..]), row::<W>(&r[2..]), row::<W>(&r[3..]), row::<W>(&r[4..]), row::<W>(&r[5..]));
            for x in 0..W {
                o[x] = ((half(a[x], b[x], c[x], d[x], e[x], f[x]) + 16) >> 5).clamp(0, 255) as u8;
            }
        }
    };
    let down = |tmp: &mut [[u8; W]; 16], dx: usize| {
        for (y, o) in tmp.iter_mut().enumerate().take(h) {
            let r = |k: usize| row::<W>(&s[2 + dx + (y + k) * st..]);
            let (a, b, c, d, e, f) = (r(0), r(1), r(2), r(3), r(4), r(5));
            for x in 0..W {
                o[x] = ((half(a[x], b[x], c[x], d[x], e[x], f[x]) + 16) >> 5).clamp(0, 255) as u8;
            }
        }
    };
    let whole = |tmp: &mut [[u8; W]; 16], dx: usize, dy: usize| {
        for (y, o) in tmp.iter_mut().enumerate().take(h) {
            o.copy_from_slice(&s[at + dx + (y + dy) * st..][..W]);
        }
    };
    let middle = |tmp: &mut [[u8; W]; 16]| {
        let mut m = [[0i16; 24]; 21];
        for (y, o) in m.iter_mut().enumerate().take(h + 5) {
            let r = &s[y * st..][..W + 5];
            let (a, b, c, d, e, f) = (row::<W>(r), row::<W>(&r[1..]), row::<W>(&r[2..]), row::<W>(&r[3..]), row::<W>(&r[4..]), row::<W>(&r[5..]));
            for x in 0..W {
                o[x] = half(a[x], b[x], c[x], d[x], e[x], f[x]);
            }
        }
        for (y, o) in tmp.iter_mut().enumerate().take(h) {
            let (a, b, c, d, e, f) = (&m[y], &m[y + 1], &m[y + 2], &m[y + 3], &m[y + 4], &m[y + 5]);
            for x in 0..W {
                o[x] = clip((six(a[x] as i32, b[x] as i32, c[x] as i32, d[x] as i32, e[x] as i32, f[x] as i32) + 512) >> 10);
            }
        }
    };
    if fx | fy == 0 {
        for y in 0..h {
            out[y * os..][..W].copy_from_slice(row::<W>(&s[at + y * st..]));
        }
        return;
    }
    let (mut a, mut b) = ([[0u8; W]; 16], [[0u8; W]; 16]);
    let both = match (fx, fy) {
        (_, 0) => {
            across(&mut a, 0);
            if fx != 2 {
                whole(&mut b, fx / 2, 0);
            }
            fx != 2
        }
        (0, _) => {
            down(&mut a, 0);
            if fy != 2 {
                whole(&mut b, 0, fy / 2);
            }
            fy != 2
        }
        (2, 2) => {
            middle(&mut a);
            false
        }
        (2, _) => {
            middle(&mut a);
            across(&mut b, fy / 2);
            true
        }
        (_, 2) => {
            middle(&mut a);
            down(&mut b, fx / 2);
            true
        }
        _ => {
            across(&mut a, fy / 2);
            down(&mut b, fx / 2);
            true
        }
    };
    for (y, (a, b)) in a.iter().zip(&b).enumerate().take(h) {
        let mut o = *a;
        if both {
            for x in 0..W {
                o[x] = ((a[x] as u16 + b[x] as u16 + 1) >> 1) as u8;
            }
        }
        out[y * os..][..W].copy_from_slice(&o);
    }
}

/// A block of luma moved by `mv`, in quarters of a sample.
pub fn luma(f: From<'_>, p: &Part, mv: [i16; 2], out: &mut [u8], os: usize) {
    let (fx, fy) = (mv[0] as usize & 3, mv[1] as usize & 3);
    let (x, y) = (p.x as i32 + (mv[0] >> 2) as i32 - 2, p.y as i32 + (mv[1] >> 2) as i32 - 2);
    let mut buf = [0u8; 21 * 24];
    let (s, st) = reach(f.d, f.stride, f.size, x, y, p.w + 5, p.h + 5, &mut buf);
    match p.w {
        16 => luma_w::<16>(s, st, p.h, fx, fy, out, os),
        8 => luma_w::<8>(s, st, p.h, fx, fy, out, os),
        _ => luma_w::<4>(s, st, p.h, fx, fy, out, os),
    }
}

/// A block of chroma, in eighths.
pub fn colour(f: From<'_>, p: &Part, mv: [i16; 2], out: &mut [u8], os: usize) {
    let (fx, fy) = (mv[0] as u16 & 7, mv[1] as u16 & 7);
    let (x, y) = (p.x as i32 + (mv[0] >> 3) as i32, p.y as i32 + (mv[1] >> 3) as i32);
    let mut buf = [0u8; 21 * 24];
    let (s, st) = reach(f.d, f.stride, f.size, x, y, p.w + 1, p.h + 1, &mut buf);
    match p.w {
        8 => colour_w::<8>(s, st, p.h, fx, fy, out, os),
        4 => colour_w::<4>(s, st, p.h, fx, fy, out, os),
        _ => colour_w::<2>(s, st, p.h, fx, fy, out, os),
    }
}

#[inline(always)]
fn colour_w<const W: usize>(s: &[u8], st: usize, h: usize, fx: u16, fy: u16, out: &mut [u8], os: usize) {
    if fx | fy == 0 {
        for y in 0..h {
            out[y * os..][..W].copy_from_slice(row::<W>(&s[y * st..]));
        }
        return;
    }
    let (a, b, c, d) = ((8 - fx) * (8 - fy), fx * (8 - fy), (8 - fx) * fy, fx * fy);
    for y in 0..h {
        let (r, q) = (&s[y * st..][..W + 1], &s[(y + 1) * st..][..W + 1]);
        let (r0, r1, q0, q1) = (row::<W>(r), row::<W>(&r[1..]), row::<W>(q), row::<W>(&q[1..]));
        let mut o = [0u8; W];
        for x in 0..W {
            o[x] = ((a * r0[x] as u16 + b * r1[x] as u16 + c * q0[x] as u16 + d * q1[x] as u16 + 32) >> 6) as u8;
        }
        out[y * os..][..W].copy_from_slice(&o);
    }
}

/// How one or two guesses are weighed: the weights, their offsets, the shift.
#[derive(Clone, Copy, PartialEq)]
pub struct Weight {
    pub w: [i32; 2],
    pub o: [i32; 2],
    pub shift: u32,
}

/// Puts the block in place, from one guess.
pub fn put(p: &mut Plane<'_>, at: usize, w: usize, h: usize, a: &[u8], weight: Option<(i32, i32, u32)>) {
    for y in 0..h {
        let (o, a) = (&mut p.d[at + y * p.stride..][..w], &a[y * 16..][..w]);
        match weight {
            None => o.copy_from_slice(a),
            Some((k, plus, shift)) => {
                let round = if shift > 0 { 1 << (shift - 1) } else { 0 };
                for (o, a) in o.iter_mut().zip(a) {
                    *o = clip(((*a as i32 * k + round) >> shift) + plus);
                }
            }
        }
    }
}

/// And from two.
pub fn put2(p: &mut Plane<'_>, at: usize, w: usize, h: usize, a: &[u8], b: &[u8], weight: Option<Weight>) {
    for y in 0..h {
        let (o, a, b) = (&mut p.d[at + y * p.stride..][..w], &a[y * 16..][..w], &b[y * 16..][..w]);
        match weight {
            None => {
                for ((o, a), b) in o.iter_mut().zip(a).zip(b) {
                    *o = ((*a as u16 + *b as u16 + 1) >> 1) as u8;
                }
            }
            Some(k) => {
                let plus = (k.o[0] + k.o[1] + 1) >> 1;
                for ((o, a), b) in o.iter_mut().zip(a).zip(b) {
                    *o = clip(((*a as i32 * k.w[0] + *b as i32 * k.w[1] + (1 << k.shift)) >> (k.shift + 1)) + plus);
                }
            }
        }
    }
}
