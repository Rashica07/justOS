//! Torrents to look for: the Internet Archive's, which makes one for each
//! of its things (free books, films, concerts, programs) and serves the
//! files itself, so each one downloads even without other people.

use crate::meta::escape;
use alloc::string::String;
use alloc::vec::Vec;

pub struct Found {
    pub title: String,
    /// "movies", "audio", "texts", "software"...
    pub kind: String,
    pub size: u64,
    pub torrent: String,
}

/// The address that answers a search.
pub fn url(words: &str) -> String {
    let words: Vec<String> = words.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| escape(w.to_lowercase().as_bytes())).collect();
    alloc::format!(
        "https://archive.org/advancedsearch.php?q=%28{}%29%20AND%20format%3A%22Archive%20BitTorrent%22&fl%5B%5D=identifier&fl%5B%5D=title&fl%5B%5D=item_size&fl%5B%5D=mediatype&sort%5B%5D=downloads%20desc&rows=50&page=1&output=json",
        words.join("%20")
    )
}

pub fn parse(body: &[u8]) -> Option<Vec<Found>> {
    let v = justjson::parse_bytes(body)?;
    let docs = v.get("response").get("docs");
    if docs.is_null() {
        return None;
    }
    let text = |d: &justjson::Value, k: &str| {
        let x = d.get(k);
        String::from(x.as_str().unwrap_or_else(|| x.at(0).str()))
    };
    Some(
        docs.as_array()
            .iter()
            .filter_map(|d| {
                let id = text(d, "identifier");
                // The name goes into an address: only what the Archive uses.
                if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.@".contains(&b)) {
                    return None;
                }
                let title = text(d, "title");
                Some(Found {
                    title: if title.is_empty() { id.clone() } else { title },
                    kind: text(d, "mediatype"),
                    size: d.get("item_size").as_f64().unwrap_or(0.0) as u64,
                    torrent: alloc::format!("https://archive.org/download/{id}/{id}_archive.torrent"),
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches() {
        assert!(url("Città \"x\" AND").contains("%28citt%C3%A0%20x%20and%29"));
        let f = parse(br#"{"response":{"numFound":2,"docs":[{"identifier":"a_b","title":["T"],"item_size":12,"mediatype":"movies"},{"identifier":"../x"}]}}"#).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].title.as_str(), f[0].size, f[0].torrent.as_str()), ("T", 12, "https://archive.org/download/a_b/a_b_archive.torrent"));
        assert!(parse(b"<html>").is_none());
    }
}
