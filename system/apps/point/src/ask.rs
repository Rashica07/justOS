//! What a page asks and waits for: random numbers, `confirm()` and
//! `prompt()`, in a small window of their own.

use crate::line::{Did, Line};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use justgfx::{Font, Rect};
use justkit::color::text;
use justkit::kit::{Button, Field, FieldKind, Kit, Style};
use justlang::tr;
use justrt::console::Key;
use justui::{now_ms, Event, Window};

const WIDTH: i32 = 420;
const PAD: i32 = 20;
const MOST_LINES: usize = 14;

/// The program's side of `__host`.
pub fn host(what: u32, said: &str, _: &[u8]) -> Option<Vec<u8>> {
    match what {
        1 => {
            let mut b = vec![0; said.parse::<usize>().ok()?.min(4096)];
            justrt::line::random(&mut b).then_some(b)
        }
        2 => dialog(said, None).map(String::into_bytes),
        3 => {
            let (said, first) = said.split_once('\0').unwrap_or((said, ""));
            dialog(said, Some(first)).map(String::into_bytes)
        }
        _ => None,
    }
}

/// Asks; `first`: a text to type is wanted, and what it is at the start.
fn dialog(said: &str, first: Option<&str>) -> Option<String> {
    let mut line = first.map(Line::new);
    // Measured by a window as large as it can be: there are no letters
    // before one is open.
    let fonts = Window::new("Point", WIDTH, 80).ok()?.fonts;
    let kit = Kit::new(fonts, None);
    let mut rows = fonts.wrap(Font::Body, said, WIDTH - 2 * PAD);
    rows.truncate(MOST_LINES);
    let high = kit.line(Font::Body) + 3;
    let field = Rect::new(PAD, PAD + rows.len() as i32 * high + 10, WIDTH - 2 * PAD, kit.field_height(FieldKind::Input, 1));
    let below = if line.is_some() { field.bottom() } else { field.y };
    let of = |label: &str| kit.button_size(&Button { text: label, ..Button::default() });
    let (yes, no) = (tr("OK"), tr("Annulla"));
    let (w, h) = of(&yes);
    let ok = Rect::new(WIDTH - PAD - w.max(80), below + 14, w.max(80), h);
    let w = of(&no).0;
    let cancel = Rect::new(ok.x - 10 - w, ok.y, w, h);
    let mut win = Window::new(&tr("Messaggio"), WIDTH, ok.bottom() + PAD).ok()?;
    let (mut at, mut down) = ((-1, -1), false);
    loop {
        let c = &mut win.canvas;
        c.px.fill(0);
        for (i, r) in rows.iter().enumerate() {
            fonts.draw(c, Font::Body, PAD, PAD + i as i32 * high, r, text());
        }
        if let Some(l) = &line {
            let s = l.string();
            let (a, b) = l.chosen();
            // The field shows the end of what does not fit.
            kit.field(c, field, &Field { text: &s, focused: true, caret: now_ms() % 1000 < 500, selected: b > a && b - a == l.text.len(), lines: 1, ..Field::default() });
        }
        for (r, label, style) in [(cancel, &no, Style::default()), (ok, &yes, Style::Primary)] {
            let over = r.contains(at.0, at.1);
            kit.button(c, r, &Button { text: label, style, hover: over, pressed: over && down, ..Button::default() });
        }
        win.present();
        let answer = |line: &Option<Line>| Some(line.as_ref().map_or(String::from("1"), Line::string));
        match win.event(500) {
            None => {}
            Some(Event::Close) => return None,
            Some(Event::Move { x, y, .. }) => at = (x, y),
            Some(Event::Press { x, y, .. }) => {
                at = (x, y);
                down = true;
            }
            Some(Event::Release) => {
                down = false;
                if ok.contains(at.0, at.1) {
                    return answer(&line);
                }
                if cancel.contains(at.0, at.1) {
                    return None;
                }
            }
            Some(Event::Key(k)) => match k.key {
                Key::Enter => return answer(&line),
                Key::Escape => return None,
                _ => {
                    if let Some(l) = &mut line {
                        let _: Did = l.key(&k, false);
                    }
                }
            },
            Some(_) => {}
        }
    }
}
