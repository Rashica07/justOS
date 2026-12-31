//! Text written from right to left, in the Arabic script (Persian and
//! Arabic), for a font drawn letter by letter: the letters take the shape
//! they have next to their neighbours, and the line is put in the order it
//! is seen in, from left to right.
//!
//! [`line`] does both. The shapes are Unicode's presentation forms, from
//! an atlas of their own ([`LETTERS`]) with the faces of the system's: it
//! is read only by who meets such a text. The order is the Unicode Bidirectional Algorithm
//! (UAX #9) without explicit embeddings nor paired brackets: a line has
//! the direction of its first letter; numbers and Latin words inside
//! Persian text keep their own; brackets are mirrored.
//!
//! Text with no Arabic letter, almost all there is, is told apart by its
//! bytes ([`has`]) and never gets here.

use crate::extra::Extra;
use alloc::vec::Vec;

/// The letters' atlas.
pub static LETTERS: Extra = Extra::new();

/// Is `c` drawn from the letters' atlas?
#[inline]
pub(crate) fn ours(c: char) -> bool {
    matches!(c, '\u{0600}'..='\u{06FF}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}')
}

/// A character to draw, in the order seen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Seen {
    pub ch: char,
    /// The byte of the text its letter starts at (the first letter's, for
    /// a ligature).
    pub at: usize,
    /// Written from right to left?
    pub rtl: bool,
}

/// Is there any Arabic letter, digit or mark in `s`?
#[inline]
pub fn has(s: &str) -> bool {
    // U+0600..=U+07FF start with D8..DF in UTF-8; the presentation forms
    // (U+FB50 on) with EF AD..BB, which emoji selectors (EF B8) also do.
    // Hebrew (U+0590..=U+05FF) starts with D6 or D7.
    s.bytes().any(|b| matches!(b, 0xD6..=0xDB | 0xEF)) && s.chars().any(|c| arabic(c) || hebrew(c) || arabic_digit(c) || persian_digit(c))
}

/// Does `s` run from right to left (its first letter is Arabic)?
pub fn starts_rtl(s: &str) -> bool {
    has(s) && s.chars().find_map(strong).unwrap_or(false)
}

/// A vowel or another mark, drawn over the letter before it.
#[inline]
pub fn mark(c: char) -> bool {
    matches!(c, '\u{064B}'..='\u{065F}' | '\u{0670}')
}

/// The joiners, which only change how letters join.
fn joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

fn persian_digit(c: char) -> bool {
    matches!(c, '\u{06F0}'..='\u{06F9}')
}

/// A Persian or Arabic digit as the Latin one, for a PIN; any other
/// character as it is.
pub fn latin_digit(c: char) -> char {
    match c {
        '\u{06F0}'..='\u{06F9}' => (b'0' + (c as u32 - 0x06F0) as u8) as char,
        '\u{0660}'..='\u{0669}' => (b'0' + (c as u32 - 0x0660) as u8) as char,
        c => c,
    }
}

fn arabic_digit(c: char) -> bool {
    matches!(c, '\u{0660}'..='\u{0669}' | '\u{066B}' | '\u{066C}')
}

/// A Hebrew letter or sign: written from right to left, each as it is.
fn hebrew(c: char) -> bool {
    matches!(c, '\u{05BE}' | '\u{05D0}'..='\u{05F4}')
}

/// A letter or a sign written from right to left.
fn arabic(c: char) -> bool {
    matches!(c, '\u{0608}' | '\u{060B}' | '\u{060D}' | '\u{061B}'..='\u{064A}' | '\u{066D}'..='\u{06EF}' | '\u{06FA}'..='\u{06FF}'
        | '\u{FB50}'..='\u{FD3D}' | '\u{FD50}'..='\u{FDFC}' | '\u{FE70}'..='\u{FEFC}')
        && !mark(c)
}

/// The direction of a character that has one: right to left?
fn strong(c: char) -> Option<bool> {
    if arabic(c) || hebrew(c) {
        Some(true)
    } else if c.is_alphabetic() {
        Some(false)
    } else {
        None
    }
}

/// How a letter joins its neighbours.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Join {
    /// Not at all.
    None,
    /// Only the letter before it (alef, dal, reh, waw...).
    Right,
    /// Both sides.
    Both,
}

/// The letters: how they join and their presentation forms: alone, at the
/// end, at the start, in the middle (the first two for [`Join::Right`]).
fn forms(c: char) -> Option<(Join, [u16; 4])> {
    let right = |first: u16| Some((Join::Right, [first, first + 1, first, first + 1]));
    let both = |first: u16| Some((Join::Both, [first, first + 1, first + 2, first + 3]));
    match c as u32 {
        0x0621 => Some((Join::None, [0xFE80; 4])),
        0x0622 => right(0xFE81),
        0x0623 => right(0xFE83),
        0x0624 => right(0xFE85),
        0x0625 => right(0xFE87),
        0x0626 => both(0xFE89),
        0x0627 => right(0xFE8D),
        0x0628 => both(0xFE8F),
        0x0629 => right(0xFE93),
        0x062A => both(0xFE95),
        0x062B => both(0xFE99),
        0x062C => both(0xFE9D),
        0x062D => both(0xFEA1),
        0x062E => both(0xFEA5),
        0x062F => right(0xFEA9),
        0x0630 => right(0xFEAB),
        0x0631 => right(0xFEAD),
        0x0632 => right(0xFEAF),
        // Seen to ghain, four forms each; feh to heh.
        n @ 0x0633..=0x063A => both(0xFEB1 + (n as u16 - 0x0633) * 4),
        n @ 0x0641..=0x0647 => both(0xFED1 + (n as u16 - 0x0641) * 4),
        0x0648 => right(0xFEED),
        0x0649 => Some((Join::Both, [0xFEEF, 0xFEF0, 0xFBE8, 0xFBE9])),
        0x064A => both(0xFEF1),
        0x0671 => right(0xFB50),
        0x067E => both(0xFB56),
        0x0686 => both(0xFB7A),
        0x0698 => right(0xFB8A),
        0x06A9 => both(0xFB8E),
        0x06AF => both(0xFB92),
        0x06C0 => right(0xFBA4),
        0x06CC => both(0xFBFC),
        _ => None,
    }
}

/// The shape of a letter by itself; any other character as it is.
#[inline]
pub fn alone(c: char) -> char {
    if !matches!(c, '\u{0621}'..='\u{06CC}') {
        return c;
    }
    forms(c).map_or(c, |(_, f)| char_of(f[0]))
}

/// Lam and this alef are one shape: alone (at the end is the next one).
fn lam_alef(alef: char) -> Option<u16> {
    match alef {
        '\u{0622}' => Some(0xFEF5),
        '\u{0623}' => Some(0xFEF7),
        '\u{0625}' => Some(0xFEF9),
        '\u{0627}' => Some(0xFEFB),
        _ => None,
    }
}

/// The letters of `s` in their shapes, in the order written; the joiners
/// are gone.
fn shape(s: &str) -> Vec<(char, usize)> {
    let text: Vec<(usize, char)> = s.char_indices().collect();
    // Does the character hold on to the letter after it, and to the one
    // before it? The tatweel and U+200D hold on to both sides.
    let holds_next = |c: char| matches!(c, '\u{0640}' | '\u{200D}') || forms(c).is_some_and(|(j, _)| j == Join::Both);
    let holds_prev = |c: char| matches!(c, '\u{0640}' | '\u{200D}') || forms(c).is_some_and(|(j, _)| j != Join::None);
    let mut out = Vec::with_capacity(text.len());
    // The last character that is not a mark.
    let mut prev: Option<char> = None;
    let mut i = 0;
    while i < text.len() {
        let (at, c) = text[i];
        i += 1;
        if joiner(c) {
            prev = Some(c);
            continue;
        }
        if mark(c) {
            out.push((c, at));
            continue;
        }
        let from_prev = prev.is_some_and(holds_next) && holds_prev(c);
        if c == '\u{0644}' {
            if let Some(form) = text.get(i).and_then(|&(_, next)| lam_alef(next)) {
                out.push((char_of(form + from_prev as u16), at));
                prev = Some(text[i].1);
                i += 1;
                continue;
            }
        }
        let next = text[i..].iter().map(|&(_, c)| c).find(|&c| !mark(c));
        let to_next = holds_next(c) && next.is_some_and(holds_prev);
        let ch = match forms(c) {
            Some((_, f)) => char_of(f[to_next as usize * 2 + from_prev as usize]),
            None => c,
        };
        out.push((ch, at));
        prev = Some(c);
    }
    out
}

fn char_of(code: u16) -> char {
    char::from_u32(code as u32).unwrap_or('?')
}

/// The bidirectional types that matter here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Type {
    Left,
    Right,
    /// A number: European (Persian digits are too), Arabic.
    Number,
    ArabicNumber,
    /// + and -; % and currencies; , . : /
    Sign,
    Unit,
    Point,
    Neutral,
}

fn kind(c: char) -> Type {
    match c {
        '0'..='9' | '²' | '³' | '¹' => Type::Number,
        '+' | '-' | '−' => Type::Sign,
        '#' | '$' | '%' | '£' | '€' | '°' | '±' | '\u{066A}' => Type::Unit,
        ',' | '.' | ':' | '/' | '\u{060C}' | '\u{A0}' => Type::Point,
        c if persian_digit(c) => Type::Number,
        c if arabic_digit(c) => Type::ArabicNumber,
        c if arabic(c) || hebrew(c) => Type::Right,
        c if c.is_alphabetic() => Type::Left,
        _ => Type::Neutral,
    }
}

/// How a character looks in text from right to left.
fn mirrored(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        c => c,
    }
}

/// The levels of the characters (odd: from right to left) in a line of
/// level `base`, by the rules of UAX #9 (W2 to W7, N1, N2, I1, I2, L1).
fn levels(chars: &[char], base: u8) -> Vec<u8> {
    use Type::*;
    let n = chars.len();
    let edge = if base == 1 { Right } else { Left };
    let mut t: Vec<Type> = chars.iter().map(|&c| kind(c)).collect();
    // W2: a number after an Arabic letter is an Arabic one.
    let mut last = edge;
    let mut letter = false;
    for x in t.iter_mut() {
        match *x {
            Left | Right => (last, letter) = (*x, true),
            Number if last == Right && letter => *x = ArabicNumber,
            _ => {}
        }
    }
    // W4: one separator between two numbers of a kind is part of them.
    for i in 1..n.saturating_sub(1) {
        let (a, b) = (t[i - 1], t[i + 1]);
        if a == b && ((t[i] == Point && matches!(a, Number | ArabicNumber)) || (t[i] == Sign && a == Number)) {
            t[i] = a;
        }
    }
    // W5 and W6: units beside a number are part of it; the rest is neutral.
    let mut i = 0;
    while i < n {
        if t[i] == Unit {
            let end = (i..n).find(|&k| t[k] != Unit).unwrap_or(n);
            let number = (i > 0 && t[i - 1] == Number) || (end < n && t[end] == Number);
            t[i..end].fill(if number { Number } else { Neutral });
            i = end;
        } else {
            if matches!(t[i], Sign | Point) {
                t[i] = Neutral;
            }
            i += 1;
        }
    }
    // W7: a number after a Latin letter goes along with it.
    let mut last = edge;
    for x in t.iter_mut() {
        match *x {
            Left | Right => last = *x,
            Number if last == Left => *x = Left,
            _ => {}
        }
    }
    // N1 and N2: neutrals between two of a direction take it (numbers
    // count as from right to left), the others the line's.
    let side = |x: Type| if x == Left { Left } else { Right };
    let mut i = 0;
    while i < n {
        if t[i] != Neutral {
            i += 1;
            continue;
        }
        let end = (i..n).find(|&k| t[k] != Neutral).unwrap_or(n);
        let before = if i == 0 { edge } else { side(t[i - 1]) };
        let after = if end == n { edge } else { side(t[end]) };
        t[i..end].fill(if before == after { before } else { edge });
        i = end;
    }
    let mut level: Vec<u8> = t
        .iter()
        .map(|x| match (x, base) {
            (Right, _) => 1,
            (Left, 0) => 0,
            _ => 2,
        })
        .collect();
    // L1: spaces at the end of the line are the line's.
    for i in (0..n).rev() {
        if chars[i] != ' ' {
            break;
        }
        level[i] = base;
    }
    level
}

/// `s`, one line, as it is drawn from left to right.
pub fn line(s: &str) -> Vec<Seen> {
    let base = starts_rtl(s) as u8;
    let shaped = shape(s);
    // A letter and the marks on it move together: (start, how many).
    let mut groups: Vec<(usize, usize)> = Vec::with_capacity(shaped.len());
    for (i, &(c, _)) in shaped.iter().enumerate() {
        match groups.last_mut() {
            Some(g) if mark(c) => g.1 += 1,
            _ => groups.push((i, 1)),
        }
    }
    let letters: Vec<char> = groups.iter().map(|&(i, _)| shaped[i].0).collect();
    let level = levels(&letters, base);
    // L2: every run of a level or higher is turned over, from the highest.
    let mut order: Vec<usize> = (0..groups.len()).collect();
    for l in [2u8, 1] {
        let mut i = 0;
        while i < order.len() {
            if level[order[i]] < l {
                i += 1;
                continue;
            }
            let end = (i..order.len()).find(|&k| level[order[k]] < l).unwrap_or(order.len());
            order[i..end].reverse();
            i = end;
        }
    }
    let mut out = Vec::with_capacity(shaped.len());
    for g in order {
        let (start, n) = groups[g];
        let rtl = level[g] % 2 == 1;
        for &(c, at) in &shaped[start..start + n] {
            out.push(Seen { ch: if rtl { mirrored(c) } else { c }, at, rtl });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    fn seen(s: &str) -> String {
        line(s).iter().map(|x| x.ch).collect()
    }

    /// Made with two other implementations (arabic_reshaper for the
    /// shapes, python-bidi for the order), see `rtl_cases.txt`: the text,
    /// a tab, what is seen.
    #[test]
    fn as_other_implementations_do() {
        let mut n = 0;
        for l in include_str!("rtl_cases.txt").lines().filter(|l| !l.starts_with('#')) {
            let (text, want) = l.split_once('\t').expect("a tab");
            assert_eq!(seen(text), want, "{text}");
            n += 1;
        }
        assert!(n > 30, "{n} cases");
    }

    #[test]
    fn hebrew_is_seen_from_right_to_left() {
        assert!(has("שלום") && starts_rtl("שלום"));
        assert_eq!(seen("שלום"), "םולש");
        // A number and a Latin word keep their own order.
        assert_eq!(seen("קובץ 12"), "12 ץבוק");
        assert_eq!(seen("פתח justOS"), "justOS חתפ");
    }

    #[test]
    fn letters_join() {
        // Salam: seen at the start, lam-alef at the end, meem alone.
        assert_eq!(seen("سلام"), "\u{FEE1}\u{FEFC}\u{FEB3}");
        // The non-joiner of "mikhaham" keeps the yeh in its final shape.
        assert_eq!(seen("می‌خ"), "\u{FEA5}\u{FBFD}\u{FEE3}");
    }

    #[test]
    fn marks_stay_on_their_letter() {
        // Beh with a fatha, then dal: the fatha follows the beh.
        assert_eq!(seen("بَد"), "\u{FEAA}\u{FE91}\u{064E}");
    }

    #[test]
    fn other_text_is_left_alone() {
        for s in ["", "justOS 0.19", "È già qui: 12,50 €", "Straße", "👍️ ok", "←→ ﬁ"] {
            assert!(!has(s), "{s}");
            assert!(!starts_rtl(s), "{s}");
        }
        assert!(has("a ۱"));
        assert!(!starts_rtl("a ب"));
        assert!(starts_rtl("12 ب"));
    }

    #[test]
    fn digits_of_a_pin() {
        assert_eq!("۰۱۹٠٩7a".chars().map(latin_digit).collect::<String>(), "019097a");
    }

    #[test]
    fn places_point_into_the_text() {
        let s = "ab سلام 12";
        for x in line(s) {
            assert!(s.is_char_boundary(x.at));
        }
        // Every letter but the alef, which is inside the ligature.
        assert_eq!(line(s).len(), s.chars().count() - 1);
    }
}
