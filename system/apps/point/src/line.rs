//! Text being typed: in the address field, in the find bar, in the fields of
//! a page.

use alloc::string::String;
use alloc::vec::Vec;
use justrt::console::{Key, KeyEvent};

#[derive(Default)]
pub struct Line {
    pub text: Vec<char>,
    /// The caret, and where the selection began (the same: none).
    pub at: usize,
    pub from: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Did {
    Nothing,
    Moved,
    Typed,
}

impl Line {
    pub fn new(text: &str) -> Line {
        let text: Vec<char> = text.chars().collect();
        Line { at: text.len(), from: 0, text }
    }

    pub fn string(&self) -> String {
        self.text.iter().collect()
    }

    /// Replaces it with what it became elsewhere, the caret where it was.
    pub fn sync(&mut self, text: &str) {
        if !text.chars().eq(self.text.iter().copied()) {
            let end = self.at == self.text.len();
            self.text = text.chars().collect();
            self.at = if end { self.text.len() } else { self.at.min(self.text.len()) };
            self.from = self.at;
        }
    }

    pub fn chosen(&self) -> (usize, usize) {
        (self.at.min(self.from), self.at.max(self.from))
    }

    pub fn insert(&mut self, s: &str) {
        let (a, b) = self.chosen();
        self.text.splice(a..b, s.chars());
        self.at = a + s.chars().count();
        self.from = self.at;
    }

    fn word(&self, back: bool) -> usize {
        let mut i = self.at;
        let blank = |c: char| !c.is_alphanumeric();
        if back {
            while i > 0 && blank(self.text[i - 1]) {
                i -= 1;
            }
            while i > 0 && !blank(self.text[i - 1]) {
                i -= 1;
            }
        } else {
            while i < self.text.len() && blank(self.text[i]) {
                i += 1;
            }
            while i < self.text.len() && !blank(self.text[i]) {
                i += 1;
            }
        }
        i
    }

    /// The word around a letter is chosen.
    pub fn word_at(&mut self, i: usize) {
        self.at = i.min(self.text.len());
        let end = self.word(false);
        self.from = self.word(true);
        self.at = end;
    }

    fn go(&mut self, to: usize, keep: bool) -> Did {
        self.at = to;
        if !keep {
            self.from = to;
        }
        Did::Moved
    }

    /// A key; `several`: Enter begins a line, and pasted ones stay.
    pub fn key(&mut self, e: &KeyEvent, several: bool) -> Did {
        let (a, b) = self.chosen();
        let len = self.text.len();
        match e.key {
            Key::Char(c) if e.ctrl && !e.alt => match c.to_ascii_lowercase() {
                'a' => {
                    self.from = 0;
                    self.at = len;
                    Did::Moved
                }
                k @ ('c' | 'x') if a != b => {
                    let s: String = self.text[a..b].iter().collect();
                    let _ = justrt::process::copy(&s);
                    if k == 'x' {
                        self.insert("");
                        return Did::Typed;
                    }
                    Did::Moved
                }
                'v' => match justrt::process::paste() {
                    Ok(s) => {
                        let s = s.replace('\r', "");
                        if several { self.insert(&s) } else { self.insert(&s.trim().replace('\n', " ")) }
                        Did::Typed
                    }
                    Err(_) => Did::Nothing,
                },
                _ => Did::Nothing,
            },
            Key::Char(c) if !e.alt && !c.is_control() => {
                self.insert(c.encode_utf8(&mut [0; 4]));
                Did::Typed
            }
            Key::Enter if several => {
                self.insert("\n");
                Did::Typed
            }
            Key::Backspace | Key::Delete => {
                if a == b {
                    let back = e.key == Key::Backspace;
                    self.from = match (back, e.ctrl) {
                        (true, true) => self.word(true),
                        (false, true) => self.word(false),
                        (true, false) => self.at.saturating_sub(1),
                        (false, false) => (self.at + 1).min(len),
                    };
                    if self.from == self.at {
                        return Did::Nothing;
                    }
                }
                self.insert("");
                Did::Typed
            }
            Key::Left if a != b && !e.shift => self.go(a, false),
            Key::Right if a != b && !e.shift => self.go(b, false),
            Key::Left => self.go(if e.ctrl { self.word(true) } else { self.at.saturating_sub(1) }, e.shift),
            Key::Right => self.go(if e.ctrl { self.word(false) } else { (self.at + 1).min(len) }, e.shift),
            Key::Home => {
                let to = if several && !e.ctrl { self.text[..self.at].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1) } else { 0 };
                self.go(to, e.shift)
            }
            Key::End => {
                let to = if several && !e.ctrl { self.text[self.at..].iter().position(|c| *c == '\n').map_or(len, |i| self.at + i) } else { len };
                self.go(to, e.shift)
            }
            _ => Did::Nothing,
        }
    }
}
