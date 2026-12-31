//! The text of a reply, in the encoding it says it has.

use alloc::string::String;

/// The characters of bytes 0x80 to 0x9F in windows-1252, which browsers use
/// for latin-1 too. The five bytes it leaves out stand for themselves.
const HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ',
    '\u{9d}', 'ž', 'Ÿ',
];

/// The name after `charset=` in `text`, lowercase.
fn named(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let rest = lower.split_once("charset=")?.1.trim_start_matches(['"', '\'', ' ']);
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
    (end > 0).then(|| String::from(&rest[..end]))
}

/// `body` as text. The encoding is the one of `content_type`, else of a
/// `<meta>` near the start; without either, a body that is not UTF-8 is read
/// as windows-1252. Encodings other than these two are read as UTF-8.
pub fn decode(body: &[u8], content_type: &str) -> String {
    let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    if let Ok(text) = core::str::from_utf8(body) {
        return String::from(text);
    }
    let name = named(content_type).or_else(|| named(&String::from_utf8_lossy(&body[..body.len().min(1024)])));
    let western = match name.as_deref() {
        None => true,
        Some(n) => matches!(n, "iso-8859-1" | "iso-8859-15" | "latin1" | "latin-1" | "us-ascii" | "ascii" | "windows-1252" | "cp1252"),
    };
    if western {
        body.iter().map(|&b| if (0x80..0xa0).contains(&b) { HIGH[usize::from(b) - 0x80] } else { char::from(b) }).collect()
    } else {
        String::from_utf8_lossy(body).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings() {
        assert_eq!(decode("città €".as_bytes(), "text/html"), "città €");
        assert_eq!(decode(b"citt\xe0 \x80", "text/html; charset=ISO-8859-1"), "città €");
        assert_eq!(decode(b"citt\xe0", ""), "città");
        assert_eq!(decode(b"<meta charset=\"windows-1252\">\xe8", "text/html"), "<meta charset=\"windows-1252\">è");
        // One damaged byte does not spoil the accents of a UTF-8 page.
        assert_eq!(decode(b"\xc3\xa0 \xff", "text/html; charset=utf-8"), "à \u{fffd}");
        assert_eq!(decode(b"\xef\xbb\xbfa", ""), "a");
    }
}
