//! Draws a program's view (a [`UiNode`] tree) in just UI on the window's
//! canvas, and turns the mouse and the keyboard into [`UiEvent`]s.
//!
//! The VM rebuilds the tree after every event; the little state that lasts
//! (scroll positions, open accordions, the focused field, the month shown
//! by a calendar) is kept here, keyed by the element's kind and its place
//! among the elements of that kind, as justScript's own renderer does.
//!
//! The layout follows justScript's desktop renderer: a window's content on
//! a MainContent panel (or a lone `split` as Sidebar and MainContent), the
//! open `panel` docked at the right or as a bottom sheet, `toast` and `fab`
//! floating over the content. On justOS a program's window is laid out as
//! the system's apps: the frame has the one line round it and the panes
//! under the content are the window's. A window of one column is drawn
//! straight on its pane; a `split` of a sidebar and the content asks the
//! window for its two panes (`WIN_SIDEBAR`, see [`View::sidebar`]), as File
//! and Impostazioni have them, and draws each part on its pane. Other
//! panels (a split of three, a docked drawer) are filled but have no line
//! of their own. Every element has a size from its
//! content and the width it is given ([`View::measure`]), and is drawn in
//! the box its parent gives it ([`View::draw`]).

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};
use arc_vm::theme::Scheme;
use arc_vm::ui::{ActionId, Attr, Color, UiEvent, UiKind, UiNode, UiValue};
use justgfx::{Canvas, Font, Fonts, Rect};
use justkit::color::*;
use justkit::kit::size::*;
use justkit::{corners, group_corners, Button, Chevron, Day, Field, FieldKind, Kit, Row, Style};
use justui::{Event, Key, KeyEvent};

/// An element's identity across frames: kind, ordinal, part.
pub type Id = u64;

/// What a click on a region does.
#[derive(Clone, Debug)]
enum Act {
    Click(ActionId),
    Toggle(ActionId, bool),
    Field(Id),
    Eye(Id),
    Accordion(Id),
    Month(Id, i32),
    Day(Id, ActionId, String),
    /// Takes the click so that nothing under it does.
    None,
}

struct Hit {
    rect: Rect,
    id: Id,
    act: Act,
}

struct Scroller {
    rect: Rect,
    id: Id,
    max: i32,
}

/// A text field drawn in the last frame.
#[derive(Clone)]
struct FieldInfo {
    id: Id,
    action: ActionId,
    text: String,
    digits: Option<usize>,
    multiline: bool,
}

/// What happened, for the program's loop.
#[derive(Default)]
pub struct Outcome {
    pub redraw: bool,
    pub event: Option<UiEvent>,
    pub close: bool,
}

/// Loads a picture's bytes by the name a program gives (`image "logo.png"`).
pub type Loader = Box<dyn Fn(&str) -> Option<Vec<u8>>>;

pub struct View {
    kit: Kit<'static>,
    loader: Loader,
    images: BTreeMap<String, Option<Canvas>>,
    /// Pictures on the web that showed up and are still to be fetched.
    wanted: BTreeSet<String>,
    /// Set while a page's own fields and buttons are drawn.
    on_page: bool,
    /// The faces of web pages (a `canvas`), read the first time one is drawn.
    web: Option<Option<&'static Fonts>>,
    /// What the last frame's canvas was, to start a new page from its top.
    page: (String, i32),
    /// The height a stretching canvas reaches at least (the view it is in).
    page_min: i32,
    /// Node address → id, for this frame.
    ids: BTreeMap<usize, Id>,
    /// What Enter does in a field: the click of the button beside it.
    enter: BTreeMap<Id, ActionId>,
    scroll: BTreeMap<Id, i32>,
    open: BTreeMap<Id, bool>,
    month: BTreeMap<Id, i32>,
    shown: BTreeMap<Id, bool>,
    focus: Option<Id>,
    pointer: Option<(i32, i32)>,
    pressed: Option<Id>,
    /// Ids under the pointer (the topmost region with an action, and the
    /// cards and tiles that light up).
    hot: Vec<Id>,
    hits: Vec<Hit>,
    glows: Vec<(Rect, Id)>,
    scrollers: Vec<Scroller>,
    fields: Vec<FieldInfo>,
    clip: Rect,
    scheme: Scheme,
    /// Spinners and skeletons move: draw again soon.
    pub animating: bool,
    caret: bool,
    /// The focused field's whole text is selected: typing replaces it.
    all: bool,
    /// Enter was the last key of the focused field: a click selects it again.
    entered: bool,
    /// An error of the program, shown over its view.
    pub error: Option<String>,
    /// What closes the open panel (its handler), for Escape.
    close_panel: Option<ActionId>,
    /// The width of the window's sidebar pane for the last frame (0: one
    /// pane): the program hands it to the window (`Window::set_sidebar`).
    pub sidebar: i32,
}

const MAIN: Id = 1 << 62;
const PANEL_BODY: Id = (1 << 62) | 1;

impl View {
    pub fn new(kit: Kit<'static>, loader: Loader) -> View {
        View {
            kit,
            loader,
            images: BTreeMap::new(),
            wanted: BTreeSet::new(),
            on_page: false,
            web: None,
            page: (String::new(), 0),
            page_min: 0,
            ids: BTreeMap::new(),
            enter: BTreeMap::new(),
            scroll: BTreeMap::new(),
            open: BTreeMap::new(),
            month: BTreeMap::new(),
            shown: BTreeMap::new(),
            focus: None,
            pointer: None,
            pressed: None,
            hot: Vec::new(),
            hits: Vec::new(),
            glows: Vec::new(),
            scrollers: Vec::new(),
            fields: Vec::new(),
            clip: Rect::EMPTY,
            scheme: Scheme::default(),
            animating: false,
            caret: true,
            all: false,
            entered: false,
            error: None,
            close_panel: None,
            sidebar: 0,
        }
    }

    /// The fonts change with the screen's density (a window moved to another screen).
    pub fn set_kit(&mut self, kit: Kit<'static>) {
        self.kit = kit;
    }

    /// Is a text field focused (the caret blinks)?
    pub fn editing(&self) -> bool {
        self.focus.is_some()
    }

    /// Turns the caret on or off; true when it changed something to draw.
    pub fn blink(&mut self) -> bool {
        self.caret = !self.caret;
        self.focus.is_some()
    }

    // ------------------------------------------------------------ the frame

    /// Draws `nodes` filling the canvas.
    pub fn frame(&mut self, c: &mut Canvas, nodes: &[UiNode]) {
        self.ids.clear();
        self.enter.clear();
        let mut counters = [0u32; 64];
        for n in nodes {
            index(n, &mut counters, &mut self.ids);
        }
        for n in nodes {
            enter_buttons(n, &self.ids, &mut self.enter);
        }
        // Another page on a canvas: from the top, not where the last one was.
        let height = nodes.iter().flat_map(UiNode::iter).find(|n| n.kind == UiKind::Canvas).and_then(|n| fixed(n, Attr::Height));
        if let Some(h) = height {
            let title = UiNode::window_title(nodes).unwrap_or("");
            if self.page.1 != h || self.page.0 != title {
                self.page = (title.to_string(), h);
                self.scroll.remove(&MAIN);
            }
        }
        self.hits.clear();
        self.glows.clear();
        self.scrollers.clear();
        self.fields.clear();
        self.animating = false;
        self.close_panel = None;
        self.sidebar = 0;
        c.px.fill(0);
        c.reset_clip();
        self.clip = c.bounds();
        let area = c.bounds();
        match nodes.iter().find(|n| n.kind == UiKind::Window) {
            Some(w) => {
                self.scheme = window_scheme(w);
                self.window(c, w, area);
            }
            None => {
                self.scheme = Scheme::default();
                let mut w = UiNode::new(UiKind::Window, String::new());
                w.children = nodes.to_vec();
                self.window(c, &w, area);
            }
        }
        // Focus goes away with its field.
        if let Some(f) = self.focus {
            if !self.fields.iter().any(|i| i.id == f) {
                self.focus = None;
            }
        }
        let hot = self.hot_ids();
        if hot != self.hot {
            // The layout moved under the pointer: once more with the right highlights.
            self.hot = hot;
            self.hits.clear();
            self.glows.clear();
            self.scrollers.clear();
            self.fields.clear();
            c.px.fill(0);
            c.reset_clip();
            self.clip = c.bounds();
            match nodes.iter().find(|n| n.kind == UiKind::Window) {
                Some(w) => self.window(c, w, area),
                None => {
                    let mut w = UiNode::new(UiKind::Window, String::new());
                    w.children = nodes.to_vec();
                    self.window(c, &w, area);
                }
            }
        }
    }

    fn hot_ids(&self) -> Vec<Id> {
        let Some((x, y)) = self.pointer else { return Vec::new() };
        let mut out = Vec::new();
        if let Some(h) = self.hits.iter().rev().find(|h| h.rect.contains(x, y)) {
            out.push(h.id);
        }
        out.extend(self.glows.iter().filter(|(r, _)| r.contains(x, y)).map(|(_, id)| *id));
        out
    }

    // --------------------------------------------------------------- events

    /// Handles a window event.
    pub fn handle(&mut self, ev: Event) -> Outcome {
        let mut out = Outcome::default();
        match ev {
            Event::Close => out.close = true,
            Event::Resize { .. } => out.redraw = true,
            Event::Move { x, y, .. } => {
                self.pointer = Some((x, y));
                let hot = self.hot_ids();
                if hot != self.hot {
                    self.hot = hot;
                    out.redraw = true;
                }
            }
            Event::Leave => {
                self.pointer = None;
                if !self.hot.is_empty() {
                    self.hot.clear();
                    out.redraw = true;
                }
            }
            Event::Press { x, y, .. } => {
                self.pointer = Some((x, y));
                let hit = self.hits.iter().rev().find(|h| h.rect.contains(x, y));
                self.pressed = hit.map(|h| h.id);
                let to_field = matches!(hit.map(|h| &h.act), Some(Act::Field(_)) | Some(Act::Eye(_)));
                if !to_field && self.focus.is_some() {
                    self.focus = None;
                    out.redraw = true;
                }
                let field = hit.map(|h| h.act.clone());
                self.all = false;
                if let Some(Act::Field(id)) = field {
                    // An address or a search is replaced as a whole.
                    self.all = (self.focus != Some(id) || self.entered) && self.enter.contains_key(&id);
                    self.entered = false;
                    self.focus = Some(id);
                    self.caret = true;
                    out.redraw = true;
                }
            }
            Event::Release => {
                let pressed = self.pressed.take();
                let Some((x, y)) = self.pointer else { return out };
                let Some(hit) = self.hits.iter().rev().find(|h| h.rect.contains(x, y)) else { return out };
                if Some(hit.id) != pressed {
                    return out;
                }
                out.redraw = true;
                match hit.act.clone() {
                    Act::Click(a) => out.event = Some(UiEvent::Click(a)),
                    Act::Toggle(a, on) => out.event = Some(UiEvent::Change(a, UiValue::Bool(!on))),
                    Act::Field(_) | Act::None => {}
                    Act::Eye(id) => {
                        let s = self.shown.entry(id).or_insert(false);
                        *s = !*s;
                    }
                    Act::Accordion(id) => {
                        let open = self.open.get(&id).copied().unwrap_or(false);
                        self.open.insert(id, !open);
                    }
                    Act::Month(id, step) => *self.month.entry(id).or_insert(0) += step,
                    Act::Day(id, a, date) => {
                        self.month.insert(id, 0);
                        out.event = Some(UiEvent::Change(a, UiValue::Text(date)));
                    }
                }
            }
            Event::Scroll(d) => {
                let Some((x, y)) = self.pointer else { return out };
                if let Some(s) = self.scrollers.iter().rev().find(|s| s.rect.contains(x, y) && s.max > 0) {
                    let at = self.scroll.entry(s.id).or_insert(0);
                    let new = (*at + d * 48).clamp(0, s.max);
                    if new != *at {
                        *at = new;
                        out.redraw = true;
                    }
                }
            }
            Event::Key(k) => self.key(k, &mut out),
            _ => {}
        }
        out
    }

    fn key(&mut self, k: KeyEvent, out: &mut Outcome) {
        // Also while typing: the page behind an address scrolls.
        if matches!(k.key, Key::PageDown | Key::PageUp) {
            let max = self.scrollers.iter().find(|s| s.id == MAIN).map_or(0, |s| s.max);
            let at = self.scroll.entry(MAIN).or_insert(0);
            *at = (*at + if k.key == Key::PageDown { 300 } else { -300 }).clamp(0, max);
            out.redraw = true;
            return;
        }
        let Some(id) = self.focus else {
            if k.key == Key::Escape {
                if let Some(a) = self.close_panel {
                    out.event = Some(UiEvent::Click(a));
                }
            } else if matches!(k.key, Key::Home | Key::End) {
                let max = self.scrollers.iter().find(|s| s.id == MAIN).map_or(0, |s| s.max);
                let at = self.scroll.entry(MAIN).or_insert(0);
                *at = if k.key == Key::Home { 0 } else { max };
                out.redraw = true;
            }
            return;
        };
        let Some(f) = self.fields.iter().find(|f| f.id == id).cloned() else { return };
        let mut text = f.text.clone();
        if k.ctrl && k.key == Key::Char('a') {
            self.all = !f.multiline && f.digits.is_none() && !text.is_empty();
            out.redraw = true;
            return;
        }
        self.entered = k.key == Key::Enter;
        let typed = matches!(k.key, Key::Char(_)) && !k.ctrl && !k.alt;
        if core::mem::take(&mut self.all) && (typed || k.key == Key::Backspace || k.key == Key::Delete) {
            text.clear();
        }
        match k.key {
            Key::Delete => {}
            Key::Escape => {
                self.focus = None;
                out.redraw = true;
                return;
            }
            Key::Tab => {
                let i = self.fields.iter().position(|g| g.id == id).unwrap_or(0);
                let n = self.fields.len();
                let next = if k.shift { (i + n - 1) % n } else { (i + 1) % n };
                self.focus = Some(self.fields[next].id);
                self.caret = true;
                out.redraw = true;
                return;
            }
            Key::Backspace if k.ctrl => {
                let trimmed = text.trim_end().len();
                let cut = text[..trimmed].rfind(' ').map_or(0, |p| p + 1);
                text.truncate(cut);
            }
            Key::Backspace => {
                text.pop();
            }
            Key::Enter if f.multiline => text.push('\n'),
            Key::Enter if self.enter.contains_key(&id) => {
                out.event = self.enter.get(&id).map(|a| UiEvent::Click(*a));
                return;
            }
            Key::Enter => {
                // To the next field, as a form does.
                let i = self.fields.iter().position(|g| g.id == id).unwrap_or(0);
                self.focus = self.fields.get(i + 1).map(|g| g.id);
                out.redraw = true;
                return;
            }
            Key::Char(c) if !k.ctrl && !k.alt => {
                if let Some(d) = f.digits {
                    if !c.is_ascii_digit() || text.chars().count() >= d {
                        return;
                    }
                }
                text.push(c);
            }
            _ => return,
        }
        self.caret = true;
        out.redraw = true;
        if text != f.text {
            out.event = Some(UiEvent::Change(f.action, UiValue::Text(text)));
        }
    }

    // -------------------------------------------------------------- helpers

    fn id(&self, n: &UiNode) -> Id {
        self.ids.get(&(n as *const UiNode as usize)).copied().unwrap_or(0)
    }

    fn is_hot(&self, id: Id) -> bool {
        self.hot.contains(&id)
    }

    fn hit(&mut self, r: Rect, id: Id, act: Act) {
        let rect = r.intersect(&self.clip);
        if !rect.is_empty() {
            self.hits.push(Hit { rect, id, act });
        }
    }

    fn glow(&mut self, r: Rect, id: Id) {
        let rect = r.intersect(&self.clip);
        if !rect.is_empty() {
            self.glows.push((rect, id));
        }
    }

    /// Draws inside `r` only, until [`unclip`](Self::unclip) with what this returns.
    fn clip_to(&mut self, c: &mut Canvas, r: Rect) -> Rect {
        let old = self.clip;
        self.clip = r.intersect(&old);
        c.set_clip(self.clip);
        old
    }

    fn unclip(&mut self, c: &mut Canvas, old: Rect) {
        self.clip = old;
        c.set_clip(old);
    }

    fn color(&self, n: &UiNode, attr: Attr) -> Option<u32> {
        n.color(attr).map(|c| argb(self.scheme.resolve(c)))
    }

    fn highlight(&self) -> u32 {
        argb(self.scheme.highlight())
    }

    fn enabled(n: &UiNode) -> bool {
        n.action.is_some() && n.flag(Attr::Enabled) != Some(false)
    }

    /// Width of elements that fill a column but not a row.
    fn default_width(n: &UiNode, max: i32, in_row: bool, natural: i32) -> i32 {
        match (fixed(n, Attr::Width), n.flag(Attr::Stretch)) {
            (Some(w), _) => w.min(max.max(0)),
            (None, Some(true)) => max,
            (None, Some(false)) => natural.min(max),
            (None, None) if !in_row => max,
            _ => natural.min(max),
        }
    }

    // --------------------------------------------------------------- window

    /// The inside of a window, as just UI's AppWindow.
    fn window(&mut self, c: &mut Canvas, n: &UiNode, area: Rect) {
        let apart = |k: UiKind| matches!(k, UiKind::Panel | UiKind::Fab | UiKind::Toast);
        let body: Vec<&UiNode> = n.children.iter().filter(|c| !apart(c.kind)).collect();
        let panel = n.children.iter().find(|c| c.kind == UiKind::Panel && c.flag(Attr::Open) == Some(true));
        let shown: Vec<&&UiNode> = body.iter().filter(|c| c.kind != UiKind::Spacer).collect();
        let lone_split = shown.len() == 1 && shown[0].kind == UiKind::Split;
        let docked = panel.filter(|_| area.w >= COMPACT_WIDTH);
        // A sidebar and the content: the window's own two panes, as the
        // system's apps (a drawer goes on the content's pane).
        if lone_split && kids(shown[0]).len() == 2 && area.w >= COMPACT_WIDTH {
            self.system_split(c, n, shown[0], area, docked);
            return;
        }
        // One column, no drawer, no colour of its own: the window's pane is
        // the MainContent.
        let fill = self.color(n, Attr::Fill);
        let bare = !lone_split && docked.is_none() && fill.is_none();
        let m = if bare { 0 } else { PANEL_MARGIN };
        let inner = area.grow(-m);
        let panel_w = docked.map(|p| fixed(p, Attr::Width).unwrap_or(SIDE_PANEL_WIDTH).min(inner.w * 3 / 5));
        let content_w = (inner.w - panel_w.map_or(0, |w| w + PANEL_GAP)).max(0);
        let content = Rect::new(inner.x, inner.y, content_w, inner.h);
        let (outer, meet) = (PANEL_RADIUS, PANEL_INNER_RADIUS);
        let gap = fixed(n, Attr::Gap).unwrap_or(12);
        if lone_split {
            self.split(c, shown[0], content, Some(content.h), docked.is_some());
        } else {
            if !bare {
                let radii = if docked.is_some() { [outer, meet, meet, outer] } else { [outer; 4] };
                self.kit.pane(c, content, radii, fill.unwrap_or(CONTENT), 0);
            }
            let pad = fixed(n, Attr::Padding).unwrap_or(24);
            let view = content.grow(-pad);
            // A window that ends with a page keeps what is above it in place
            // and scrolls the page alone, as a browser does.
            if let Some((page, above)) = body.split_last() {
                if page.kind == UiKind::Canvas && self.error.is_none() {
                    let used = self.column(c, above, Rect::new(view.x, view.y, view.w, 0), gap, Align::Start, false);
                    let top = view.y + used + if used > 0 { gap } else { 0 };
                    let rest = Rect::new(view.x, top, view.w, (view.bottom() - top).max(0));
                    let page = [*page];
                    // Without padding: nothing of the page may show over
                    // what stays. The bar of the scroll has a gutter.
                    // A short page that stretches still covers what shows.
                    self.page_min = rest.h;
                    self.scrolling(c, MAIN, rest, 0, |v, c, r| {
                        v.column(c, &page, Rect::new(r.x, r.y, r.w - 8, 0), gap, Align::Start, false)
                    });
                    self.page_min = 0;
                    self.after_body(c, n, area, content, docked, panel, inner);
                    return;
                }
            }
            self.scrolling(c, MAIN, view, pad, |v, c, r| {
                let mut y = r.y;
                if let Some(e) = v.error.clone() {
                    let h = v.kit.alert_height(r.w, "danger", None, "Errore nel programma", Some(&e));
                    v.kit.alert(c, Rect::new(r.x, y, r.w, h), "danger", None, "Errore nel programma", Some(&e));
                    y += h + gap;
                }
                y += v.column(c, &body, Rect::new(r.x, y, r.w, 0), gap, Align::Start, false);
                y - r.y
            });
        }
        self.after_body(c, n, area, content, docked, panel, inner);
    }

    /// What goes beside and over the window's content: the drawer, the
    /// toast and the fab.
    #[allow(clippy::too_many_arguments)]
    fn after_body(&mut self, c: &mut Canvas, n: &UiNode, area: Rect, content: Rect, docked: Option<&UiNode>, panel: Option<&UiNode>, inner: Rect) {
        let (outer, meet) = (PANEL_RADIUS, PANEL_INNER_RADIUS);
        let compact = area.w < COMPACT_WIDTH;
        let panel_w = docked.map(|p| fixed(p, Attr::Width).unwrap_or(SIDE_PANEL_WIDTH).min(inner.w * 3 / 5));
        if let (Some(p), Some(w)) = (docked, panel_w) {
            let r = Rect::new(content.right() + PANEL_GAP, inner.y, w, inner.h);
            self.kit.pane(c, r, [meet, outer, outer, meet], DRAWER, 0);
            self.panel_contents(c, p, r.grow(-20));
        }
        // The toast and the fab float over the content.
        let mut bottom = content.bottom() - 24;
        if let Some(t) = n.children.iter().find(|c| c.kind == UiKind::Toast) {
            let w = fixed(t, Attr::Width).unwrap_or(440).min(content.w - 28);
            let r = Rect::new(content.x + (content.w - w) / 2, bottom - TOAST_HEIGHT, w, TOAST_HEIGHT);
            self.toast(c, t, r);
            bottom = r.y - 12;
        }
        if let Some(f) = n.children.iter().find(|c| c.kind == UiKind::Fab) {
            self.fab(c, f, Rect::new(content.right() - 24 - FAB, bottom - FAB, FAB, FAB));
        }
        if let (true, Some(p)) = (compact, panel) {
            self.sheet(c, p, area);
        }
        if let Some(p) = panel {
            self.close_panel = p.action;
        }
    }

    /// A `split` of a sidebar and the content on the window's two panes
    /// (the window draws them: see [`View::sidebar`]), the docked drawer at
    /// the right of the content's pane, the toast and the fab over the
    /// content.
    fn system_split(&mut self, c: &mut Canvas, n: &UiNode, split: &UiNode, area: Rect, docked: Option<&UiNode>) {
        let gap = justui::PANE_GAP;
        let children = kids(split);
        let widths = split_widths(&children, area.w, gap);
        let side = widths[0].clamp(0, area.w / 2);
        self.sidebar = side;
        let main = Rect::new(area.x + side + gap, area.y, area.w - side - gap, area.h);
        let (m, outer, meet) = (PANEL_MARGIN, PANEL_RADIUS, PANEL_INNER_RADIUS);
        let drawer = docked.map(|p| {
            let w = fixed(p, Attr::Width).unwrap_or(SIDE_PANEL_WIDTH).min(main.w * 3 / 5);
            (p, Rect::new(main.right() - m - w, main.y + m, w, main.h - 2 * m))
        });
        let content = match drawer {
            Some((_, r)) => Rect::new(main.x, main.y, r.x - PANEL_GAP - main.x, main.h),
            None => main,
        };
        // The sidebar as the system's: its parts 12 from the pane's edges;
        // the content 24 from its pane's.
        let pad = fixed(split, Attr::Padding);
        let cells = [(Rect::new(area.x, area.y, side, area.h), pad.unwrap_or(12)), (content, pad.unwrap_or(24))];
        for (i, (ch, (cell, pad))) in children.iter().zip(cells).enumerate() {
            let view = cell.grow(-pad);
            // The content's scroll is the window's: the keys move it, and
            // another page on a canvas starts from the top.
            let id = if i == 1 { MAIN } else { self.id(ch) ^ 0x55 };
            let node: &UiNode = ch;
            let error = if i == 1 { self.error.clone() } else { None };
            // A side that ends with a page or a `scroll` keeps what is
            // above it in place, as a browser its address and its tabs.
            let last = ch.children.last().filter(|n| error.is_none() && ch.kind == UiKind::Column && moves(n));
            if let Some(last) = last {
                let gap = fixed(ch, Attr::Gap).unwrap_or(8);
                let above: Vec<&UiNode> = ch.children[..ch.children.len() - 1].iter().collect();
                let used = self.column(c, &above, view, gap, Align::Start, false);
                let top = view.y + if used > 0 { used + gap } else { 0 };
                let rest = Rect::new(view.x, top, view.w, (view.bottom() - top).max(0));
                let page = last.kind == UiKind::Canvas;
                // A page ends where its box does; the rest may cast its
                // shadows round it, but not over what stays.
                let m = pad.min(12);
                let room = match (page, used > 0) {
                    (true, _) => rest,
                    (_, true) => Rect::new(rest.x - m, rest.y, rest.w + 2 * m, rest.h + m),
                    _ => rest.grow(m),
                };
                self.page_min = if page { rest.h } else { 0 };
                self.scrolling(c, id, rest, m, |v, c, rr| {
                    let old = v.clip_to(c, room);
                    let body = if page { vec![last] } else { kids_all(last) };
                    let h = v.column(c, &body, Rect::new(rr.x, rr.y, rr.w, 0), gap, Align::Start, false);
                    v.unclip(c, old);
                    h
                });
                self.page_min = 0;
                if page {
                    c.round_off(rest, PANEL_RADIUS - pad);
                }
                continue;
            }
            self.scrolling(c, id, view, pad.min(12), |v, c, rr| {
                let mut y = rr.y;
                if let Some(e) = &error {
                    let h = v.kit.alert_height(rr.w, "danger", None, "Errore nel programma", Some(e));
                    v.kit.alert(c, Rect::new(rr.x, y, rr.w, h), "danger", None, "Errore nel programma", Some(e));
                    y += h + 12;
                }
                let (_, h) = v.measure(node, rr.w, false);
                v.draw(c, node, Rect::new(rr.x, y, rr.w, h), false);
                y + h - rr.y
            });
        }
        if let Some((p, r)) = drawer {
            self.kit.pane(c, r, [meet, outer, outer, meet], DRAWER, 0);
            self.panel_contents(c, p, r.grow(-20));
        }
        let mut bottom = content.bottom() - 24;
        if let Some(t) = n.children.iter().find(|c| c.kind == UiKind::Toast) {
            let w = fixed(t, Attr::Width).unwrap_or(440).min(content.w - 28);
            let r = Rect::new(content.x + (content.w - w) / 2, bottom - TOAST_HEIGHT, w, TOAST_HEIGHT);
            self.toast(c, t, r);
            bottom = r.y - 12;
        }
        if let Some(f) = n.children.iter().find(|c| c.kind == UiKind::Fab) {
            self.fab(c, f, Rect::new(content.right() - 24 - FAB, bottom - FAB, FAB, FAB));
        }
        if let Some(p) = docked {
            self.close_panel = p.action;
        }
    }

    /// Content taller than `r` scrolls: `draw` lays it out from the top of
    /// the box it gets (moved by the scroll position) and returns its height.
    fn scrolling(&mut self, c: &mut Canvas, id: Id, r: Rect, pad: i32, draw: impl FnOnce(&mut Self, &mut Canvas, Rect) -> i32) {
        let at = self.scroll.get(&id).copied().unwrap_or(0);
        // The clip takes the padding too, so shadows and rings are not cut
        // at the content's edge.
        let old = self.clip_to(c, r.grow(pad.min(12)));
        let h = draw(self, c, Rect::new(r.x, r.y - at, r.w, r.h));
        self.unclip(c, old);
        let max = (h - r.h).max(0);
        if at > max {
            self.scroll.insert(id, max);
        }
        self.scrollers.push(Scroller { rect: r.grow(pad).intersect(&self.clip), id, max });
        if max > 0 {
            // The scroll bar: a thin pill at the right edge.
            let track = r.h;
            let thumb = (track * r.h / h.max(1)).max(24);
            let y = r.y + (track - thumb) * at.min(max) / max.max(1);
            c.fill_round(Rect::new(r.right() + pad / 2 - 2, y, 4, thumb), 2, white(18));
        }
    }

    /// Header, scrolling body and the pinned footer of a panel, in `r`.
    fn panel_contents(&mut self, c: &mut Canvas, p: &UiNode, r: Rect) {
        let id = self.id(p);
        let header = self.drawer_header(c, p, Rect::new(r.x, r.y, r.w, 44), id);
        let children: Vec<&UiNode> = p.children.iter().collect();
        let footer = children.last().filter(|c| c.kind == UiKind::Row && children.len() > 1).copied();
        let body: Vec<&UiNode> = if footer.is_some() { children[..children.len() - 1].to_vec() } else { children };
        let footer_h = if footer.is_some() { 64 } else { 0 };
        let top = r.y + header + 16;
        let view = Rect::new(r.x, top, r.w, (r.bottom() - footer_h - top).max(40));
        self.scrolling(c, PANEL_BODY ^ id, view, 0, |v, c, rr| v.column(c, &body, rr, 18, Align::Start, false));
        if let Some(row) = footer {
            let y = r.bottom() - footer_h;
            self.kit.hline(c, r.x, y, r.w, white(8));
            // The buttons at the right, last at the end.
            let sizes: Vec<(i32, i32)> = row.children.iter().map(|ch| self.measure(ch, r.w, true)).collect();
            let total: i32 = sizes.iter().map(|s| s.0).sum::<i32>() + 8 * (sizes.len() as i32 - 1).max(0);
            let mut x = r.right() - total;
            let mid = y + 14 + (footer_h - 14) / 2;
            for (ch, (w, h)) in row.children.iter().zip(sizes) {
                self.draw(c, ch, Rect::new(x, mid - h / 2, w, h), true);
                x += w + 8;
            }
        }
    }

    /// Icon tile, title, subtitle and the round close button; returns its height.
    fn drawer_header(&mut self, c: &mut Canvas, p: &UiNode, r: Rect, id: Id) -> i32 {
        let mut x = r.x;
        if let Some(ch) = p.icon() {
            let tile = Rect::new(x, r.y, 32, 32);
            c.fill_round(tile, 10, white(8));
            self.kit.glyph_mid(c, ch, 18, x + 16, r.y + 16, rgb(0xE4E4E7));
            x += 42;
        }
        let close = Rect::new(r.right() - 28, r.y + 2, 28, 28);
        let (tf, sf) = (Font::Strong18, Font::Small);
        let sub = p.text_attr(Attr::Description);
        let block = self.kit.line(tf) + sub.map_or(0, |_| self.kit.line(sf) + 2);
        let mut y = r.y + 16 - block / 2;
        self.kit.text_fit(c, tf, x, y + self.kit.line(tf) / 2, close.x - 8 - x, &p.text, text());
        y += self.kit.line(tf) + 2;
        if let Some(s) = sub {
            self.kit.text_fit(c, sf, x, y + self.kit.line(sf) / 2, close.x - 8 - x, s, muted());
        }
        let hot = self.is_hot(id | 2);
        c.fill_round(close, 14, if hot { white(18) } else { white(6) });
        c.stroke_round(close, 14, 1, white(12));
        self.kit.icon_mid(c, "x", 16, close.x + 14, close.y + 14, if hot { text() } else { dim() });
        if let Some(a) = p.action {
            self.hit(close, id | 2, Act::Click(a));
        }
        self.kit.hline(c, r.x, r.bottom() - 1, r.w, white(8));
        r.h
    }

    /// The panel as a bottom sheet over a narrow window.
    fn sheet(&mut self, c: &mut Canvas, p: &UiNode, area: Rect) {
        let id = self.id(p);
        c.fill(area, SCRIM);
        if let Some(a) = p.action {
            self.hit(area, id | 3, Act::Click(a));
        }
        let w = area.w.min(640);
        let h = (area.h * 82 / 100).min(720);
        let r = Rect::new(area.x + (area.w - w) / 2, area.bottom() - h, w, h);
        self.kit.glass(c, r, [PANEL_RADIUS, PANEL_RADIUS, 0, 0], SHEET);
        // Clicks on the sheet stay on it.
        self.hit(r, id | 4, Act::None);
        self.panel_contents(c, p, r.grow(-20));
    }

    // --------------------------------------------------------------- layout

    /// The size of `n` given `max` units of width; `in_row`: its parent is a row.
    pub fn measure(&self, n: &UiNode, max: i32, in_row: bool) -> (i32, i32) {
        let k = &self.kit;
        let max = max.max(0);
        let (w, h) = match n.kind {
            UiKind::Window => (max, 0),
            UiKind::Canvas => {
                let page = fixed(n, Attr::Width).unwrap_or(max).max(1);
                let w = page.min(max);
                let h = scaled(fixed(n, Attr::Height).unwrap_or(0), w, page);
                (w, if n.flag(Attr::Stretch) == Some(true) { h.max(self.page_min) } else { h })
            }
            UiKind::Column | UiKind::Row => self.measure_stack(n, max, in_row, n.kind == UiKind::Row),
            UiKind::Card => {
                let pad = fixed(n, Attr::Padding).unwrap_or(24) + 1;
                let stretch = n.flag(Attr::Stretch).unwrap_or(!in_row && n.attr(Attr::Width).is_none());
                let outer = fixed(n, Attr::Width).map_or(max, |w| w.min(max));
                let (cw, ch) = self.measure_column(&kids(n), outer - 2 * pad, fixed(n, Attr::Gap).unwrap_or(8));
                let w = if stretch || n.attr(Attr::Width).is_some() { outer } else { cw + 2 * pad };
                (w, ch + 2 * pad)
            }
            UiKind::Label => self.measure_label(n, max),
            UiKind::Button => {
                let b = self.button_spec(n);
                let (nw, nh) = k.button_size(&b);
                let h = fixed(n, Attr::Height).unwrap_or(nh);
                let nw = match (fixed(n, Attr::Padding), b.text.is_empty()) {
                    (Some(p), false) => nw - 42 + 2 * p,
                    (_, true) => h,
                    _ => nw,
                };
                let w = match (fixed(n, Attr::Width), n.flag(Attr::Stretch)) {
                    (Some(w), _) => w.min(max),
                    (None, Some(true)) => max,
                    _ => nw.min(max),
                };
                (w, h)
            }
            UiKind::Image => self.measure_image(n, max),
            UiKind::Input | UiKind::Search => self.measure_input(n, max, in_row),
            UiKind::Switch => match switch_label(n).is_empty() {
                true => (TOGGLE_W, TOGGLE_H),
                false => (Self::default_width(n, max, in_row, 320), k.setting_height(n.attr(Attr::Description).is_some())),
            },
            UiKind::Progress => {
                let w = Self::default_width(n, max, in_row, 200);
                match n.text_attr(Attr::Text) {
                    Some(_) => (w, k.token_box_height()),
                    None => (w, fixed(n, Attr::Height).unwrap_or(4)),
                }
            }
            UiKind::Spacer => {
                let v = n.value.as_ref().and_then(UiValue::as_f64).unwrap_or(0.0) as i32;
                if in_row {
                    (v, 0)
                } else {
                    (0, v)
                }
            }
            UiKind::Divider => {
                if in_row {
                    (1, 16)
                } else if n.text.is_empty() {
                    (max, 9)
                } else {
                    (max, k.line(Font::Caps) + 8)
                }
            }
            UiKind::Group => self.measure_group(n, max, in_row),
            UiKind::Split => {
                let kids = kids(n);
                let pad = fixed(n, Attr::Padding).unwrap_or(24) + 1;
                let total = fixed(n, Attr::Width).map_or(max, |w| w.min(max));
                let widths = split_widths(&kids, total, fixed(n, Attr::Gap).unwrap_or(PANEL_GAP));
                let tallest = kids.iter().zip(&widths).map(|(ch, w)| self.measure(ch, w - 2 * pad, false).1).max().unwrap_or(0);
                (total, fixed(n, Attr::Height).unwrap_or(tallest + 2 * pad))
            }
            UiKind::Accordion => (max, self.accordion_height(n, max)),
            UiKind::Pill => (k.pill_width(&n.text, n.icon().is_some()), 20),
            UiKind::Item => {
                let w = fixed(n, Attr::Width).map_or(max, |w| w.min(max));
                (w, k.row_height(n.attr(Attr::Description).is_some()))
            }
            UiKind::Section => {
                let tw = k.caps_width(Font::Caps, &n.text, 1);
                let w = if n.attr(Attr::Trailing).is_some() && !in_row { max } else { tw.min(max) };
                (w, k.line(Font::Caps) + 4)
            }
            UiKind::Panel => {
                if n.flag(Attr::Open) != Some(true) {
                    (0, 0)
                } else {
                    let w = fixed(n, Attr::Width).unwrap_or(SIDE_PANEL_WIDTH).min(max);
                    let (_, ch) = self.measure_column(&n.children.iter().collect::<Vec<_>>(), w - 40, 18);
                    (w, ch + 40 + 44 + 16)
                }
            }
            UiKind::Alert => {
                let w = Self::default_width(n, max, in_row, 320);
                let tone = n.choice(Attr::Tone).unwrap_or("danger");
                (w, k.alert_height(w, tone, n.icon(), &n.text, n.text_attr(Attr::Description)))
            }
            UiKind::Spinner => {
                if n.text.is_empty() {
                    (28, 28)
                } else {
                    (k.width(Font::Body, &n.text).max(28), 28 + 16 + k.line(Font::Body))
                }
            }
            UiKind::Metric => k.metric_size(n.text_attr(Attr::Text), &n.text, n.text_attr(Attr::Description)),
            UiKind::Detail => (Self::default_width(n, max, in_row, 280), k.detail_height()),
            UiKind::Tag => k.tag_size(&n.text, n.icon().is_some()),
            UiKind::Price => k.price_size(&n.text, n.text_attr(Attr::Description)),
            UiKind::Check => {
                let tw = k.width(Font::Body, &n.text) + 22;
                let w = tw.min(max);
                (w, k.check_height(w, &n.text))
            }
            UiKind::Header => self.measure_header(n, max),
            UiKind::User => (Self::default_width(n, max, in_row, 320), 71),
            UiKind::Empty => {
                let w = Self::default_width(n, max, in_row, 320);
                (w, k.empty_height(w, n.icon().is_some(), &n.text, n.text_attr(Attr::Description)))
            }
            UiKind::Feature => {
                let w = Self::default_width(n, max, in_row, 320);
                (w, k.feature_height(w, &n.text, n.text_attr(Attr::Description)))
            }
            UiKind::List => self.measure_list(n, max),
            UiKind::Widget => {
                let w = fixed(n, Attr::Width).unwrap_or(max.min(220)).min(max);
                (w, fixed(n, Attr::Height).unwrap_or(w))
            }
            UiKind::Fab => (FAB, FAB),
            UiKind::Skeleton => {
                let rows = skeleton_rows(n);
                (Self::default_width(n, max, in_row, 360), rows * 72 + (rows - 1) * 4)
            }
            UiKind::Toast => (Self::default_width(n, max, in_row, 440), TOAST_HEIGHT),
            UiKind::Tabs => {
                let count = n.children.iter().filter(|c| c.kind == UiKind::Button).count() as i32;
                let stretch = n.flag(Attr::Stretch).unwrap_or(n.attr(Attr::Width).is_none());
                let w = fixed(n, Attr::Width).unwrap_or(if stretch { max } else { 120 * count + 12 }).min(max);
                (w, TAB_BAR_HEIGHT)
            }
            UiKind::Calendar => {
                let (_, grid_w, h) = self.calendar_size(n, max, in_row);
                (grid_w, h)
            }
            UiKind::Grid => {
                let cols = fixed(n, Attr::Columns).unwrap_or(2).max(1) as usize;
                let gap = fixed(n, Attr::Gap).unwrap_or(8);
                let w = fixed(n, Attr::Width).map_or(max, |w| w.min(max));
                let cell = ((w - gap * (cols as i32 - 1)) / cols as i32).max(0);
                let rows: Vec<i32> =
                    n.children.chunks(cols).map(|row| row.iter().map(|ch| self.measure(ch, cell, false).1).max().unwrap_or(0)).collect();
                let h = rows.iter().sum::<i32>() + gap * (rows.len() as i32 - 1).max(0);
                (w, h)
            }
            UiKind::Scroll => {
                let w = match (fixed(n, Attr::Width), n.flag(Attr::Stretch)) {
                    (Some(w), _) => w.min(max),
                    _ => max,
                };
                let (_, ch) = self.measure_column(&kids_all(n), w, fixed(n, Attr::Gap).unwrap_or(8));
                (w, fixed(n, Attr::Height).map_or(ch, |h| h.min(ch)))
            }
            UiKind::Checkbox | UiKind::Slider => (0, 0),
        };
        (w.max(0), h.max(0))
    }

    /// Draws `n` in `r`.
    pub fn draw(&mut self, c: &mut Canvas, n: &UiNode, r: Rect, in_row: bool) {
        // Nothing to do far outside what shows (long scrolled lists).
        if r.y > self.clip.bottom() + 200 || r.bottom() < self.clip.y - 200 {
            return;
        }
        match n.kind {
            UiKind::Window => {}
            UiKind::Canvas => self.canvas(c, n, r),
            UiKind::Column | UiKind::Row => self.draw_stack(c, n, r, n.kind == UiKind::Row),
            UiKind::Card => self.card(c, n, r),
            UiKind::Label => self.label(c, n, r),
            UiKind::Button => {
                let id = self.id(n);
                let mut b = self.button_spec(n);
                b.hover = self.is_hot(id);
                b.pressed = self.pressed == Some(id);
                self.kit.button(c, r, &b);
                if let (true, Some(a)) = (Self::enabled(n), n.action) {
                    self.hit(r, id, Act::Click(a));
                }
            }
            UiKind::Image => self.image(c, n, r),
            UiKind::Input | UiKind::Search => self.input(c, n, r),
            UiKind::Switch => self.switch(c, n, r, None),
            UiKind::Progress => {
                let v = n.value.as_ref().and_then(UiValue::as_f64).unwrap_or(0.0);
                let pm = if v.is_nan() { 0 } else { (v.clamp(0.0, 1.0) * 1000.0) as u32 };
                let bar = self.color(n, Attr::Color).unwrap_or_else(|| self.highlight());
                match n.text_attr(Attr::Text) {
                    Some(t) => self.kit.token_box(c, r, t, pm, bar),
                    None => self.kit.bar(c, r, pm, white(6), bar),
                }
            }
            UiKind::Spacer => {}
            UiKind::Divider => {
                let color = self.color(n, Attr::Color).unwrap_or(white(8));
                if in_row {
                    c.fill(Rect::new(r.x, r.y, 1, r.h), color);
                } else {
                    self.kit.divider(c, r.x, r.y, r.w, &n.text, color);
                }
            }
            UiKind::Group => self.group(c, n, r),
            UiKind::Split => self.split(c, n, r, None, false),
            UiKind::Accordion => self.accordion(c, n, r, None),
            UiKind::Pill => {
                self.kit.pill(c, r.x, r.y, &n.text, n.icon(), n.flag(Attr::Active) == Some(true));
            }
            UiKind::Item => self.item(c, n, r, None),
            UiKind::Section => {
                let color = self.color(n, Attr::Color).unwrap_or(muted());
                self.kit.section(c, r.x, r.y, r.w, &n.text, n.text_attr(Attr::Trailing), color);
            }
            UiKind::Panel => {
                if n.flag(Attr::Open) == Some(true) {
                    self.kit.glass(c, r, [GLASS_RADIUS; 4], DRAWER);
                    self.panel_contents(c, n, r.grow(-20));
                }
            }
            UiKind::Alert => {
                let tone = n.choice(Attr::Tone).unwrap_or("danger");
                self.kit.alert(c, r, tone, n.icon(), &n.text, n.text_attr(Attr::Description));
            }
            UiKind::Spinner => {
                self.animating = true;
                let phase = (justrt::time::uptime_ms() % 800) as u32 * 1000 / 800;
                self.kit.spinner(c, r.x + r.w / 2, r.y + 14, phase);
                if !n.text.is_empty() {
                    self.kit.text_center(c, Font::Body, r.x + r.w / 2, r.y + 44 + self.kit.line(Font::Body) / 2, &n.text, muted());
                }
            }
            UiKind::Metric => {
                let color = self.color(n, Attr::Color).unwrap_or(text());
                self.kit.metric(c, r.x, r.y, n.text_attr(Attr::Text), &n.text, n.text_attr(Attr::Description), color);
            }
            UiKind::Detail => self.kit.detail(c, r, &n.text, n.text_attr(Attr::Trailing)),
            UiKind::Tag => {
                self.kit.tag(c, r.x, r.y, &n.text, n.icon(), n.choice(Attr::Tone).unwrap_or("neutral"));
            }
            UiKind::Price => self.kit.price(c, r.x, r.y, &n.text, n.text_attr(Attr::Description)),
            UiKind::Check => self.kit.check(c, r.x, r.y, r.w, &n.text, n.flag(Attr::Active) != Some(false)),
            UiKind::Header => self.header(c, n, r),
            UiKind::User => {
                let id = self.id(n);
                let label = n.text_attr(Attr::Trailing).unwrap_or("Cambia");
                let button = Self::enabled(n).then_some(label);
                self.kit.chip(c, r, &n.text, n.text_attr(Attr::Description), button, self.is_hot(id));
                if let (Some(l), Some(a)) = (button, n.action) {
                    let b = self.kit.chip_button(r, l);
                    self.hit(b, id, Act::Click(a));
                }
            }
            UiKind::Empty => self.kit.empty(c, r, n.icon(), &n.text, n.text_attr(Attr::Description)),
            UiKind::Feature => self.kit.feature(c, r, n.icon(), &n.text, n.text_attr(Attr::Description)),
            UiKind::List => self.list(c, n, r),
            UiKind::Widget => self.widget(c, n, r),
            UiKind::Fab => self.fab(c, n, r),
            UiKind::Skeleton => self.skeleton(c, n, r),
            UiKind::Toast => self.toast(c, n, r),
            UiKind::Tabs => self.tabs(c, n, r),
            UiKind::Calendar => self.calendar(c, n, r),
            UiKind::Grid => {
                let cols = fixed(n, Attr::Columns).unwrap_or(2).max(1) as usize;
                let gap = fixed(n, Attr::Gap).unwrap_or(8);
                let cell = ((r.w - gap * (cols as i32 - 1)) / cols as i32).max(0);
                let mut y = r.y;
                for row in n.children.chunks(cols) {
                    let h = row.iter().map(|ch| self.measure(ch, cell, false).1).max().unwrap_or(0);
                    for (i, ch) in row.iter().enumerate() {
                        let (_, chh) = self.measure(ch, cell, false);
                        self.draw(c, ch, Rect::new(r.x + i as i32 * (cell + gap), y, cell, chh), false);
                    }
                    y += h + gap;
                }
            }
            UiKind::Scroll => {
                let id = self.id(n);
                let gap = fixed(n, Attr::Gap).unwrap_or(8);
                let children = kids_all(n);
                self.scrolling(c, id, r, 0, |v, c, rr| v.column(c, &children, rr, gap, Align::Start, false));
            }
            UiKind::Checkbox | UiKind::Slider => {}
        }
    }

    // ------------------------------------------------------ columns and rows

    /// The size of children laid out as a column `max` wide.
    fn measure_column(&self, children: &[&UiNode], max: i32, gap: i32) -> (i32, i32) {
        let mut w = 0;
        let mut h = 0;
        let mut count = 0;
        for ch in children {
            if ch.kind == UiKind::Spacer && ch.value.is_none() {
                continue;
            }
            let (cw, chh) = self.measure(ch, max, false);
            if ch.kind == UiKind::Panel && chh == 0 {
                continue;
            }
            w = w.max(cw);
            h += chh;
            count += 1;
        }
        (w, h + gap * (count - 1).max(0))
    }

    /// Draws children as a column in `r` (from its top); returns the height.
    fn column(&mut self, c: &mut Canvas, children: &[&UiNode], r: Rect, gap: i32, align: Align, _row: bool) -> i32 {
        let mut y = r.y;
        let mut first = true;
        for ch in children {
            if ch.kind == UiKind::Spacer && ch.value.is_none() {
                continue;
            }
            let (w, h) = self.measure(ch, r.w, false);
            if ch.kind == UiKind::Panel && h == 0 {
                continue;
            }
            if !first {
                y += gap;
            }
            first = false;
            let x = match align {
                Align::Start => r.x,
                Align::Center => r.x + (r.w - w) / 2,
                Align::End => r.right() - w,
            };
            self.draw(c, ch, Rect::new(x, y, w, h), false);
            y += h;
        }
        y - r.y
    }

    fn frame_of(&self, n: &UiNode) -> Option<(i32, i32)> {
        let framed = n.attr(Attr::Fill).is_some()
            || n.attr(Attr::Border).is_some()
            || n.attr(Attr::Padding).is_some()
            || n.attr(Attr::Radius).is_some();
        framed.then(|| {
            let bw = if n.attr(Attr::Border).is_some() { fixed(n, Attr::BorderWidth).unwrap_or(1) } else { 0 };
            (fixed(n, Attr::Padding).unwrap_or(0), bw)
        })
    }

    fn measure_stack(&self, n: &UiNode, max: i32, in_row: bool, row: bool) -> (i32, i32) {
        let inset = self.frame_of(n).map_or(0, |(p, b)| p + b);
        let outer = fixed(n, Attr::Width).map_or(max, |w| w.min(max));
        let inner = (outer - 2 * inset).max(0);
        let gap = fixed(n, Attr::Gap).unwrap_or(8);
        let stretch = n.flag(Attr::Stretch) == Some(true);
        let (cw, ch) = if row {
            let mut used = 0;
            let mut h = 0;
            let mut count = 0;
            let mut flexible = false;
            for ch in &n.children {
                if ch.kind == UiKind::Spacer && ch.value.is_none() {
                    flexible = true;
                    continue;
                }
                let gap_here = if count > 0 { gap } else { 0 };
                let (w, hh) = self.measure(ch, (inner - used - gap_here - self.beside(n, ch, gap)).max(0), true);
                used += gap_here + w;
                h = h.max(hh);
                count += 1;
            }
            (if flexible { inner } else { used }, h)
        } else {
            self.measure_column(&kids_all(n), inner, gap)
        };
        let framed = self.frame_of(n).is_some();
        let w = if n.attr(Attr::Width).is_some() || stretch {
            outer
        } else if row || framed || in_row {
            (cw + 2 * inset).min(outer)
        } else {
            outer
        };
        (w, fixed(n, Attr::Height).unwrap_or(ch + 2 * inset))
    }

    /// The room the buttons after the group `ch` of the row `n` take: many
    /// tabs get narrower, they do not push out what closes them.
    fn beside(&self, n: &UiNode, ch: &UiNode, gap: i32) -> i32 {
        if ch.kind != UiKind::Group {
            return 0;
        }
        let after = n.children.iter().skip_while(|c| !core::ptr::eq(*c, ch)).skip(1);
        after.filter(|c| c.kind == UiKind::Button).map(|c| self.measure(c, i32::MAX / 4, true).0 + gap).sum()
    }

    fn draw_stack(&mut self, c: &mut Canvas, n: &UiNode, r: Rect, row: bool) {
        let mut inner = r;
        if let Some((pad, bw)) = self.frame_of(n) {
            let rad = fixed(n, Attr::Radius).unwrap_or(0);
            if let Some(f) = self.color(n, Attr::Fill) {
                c.fill_round(r, rad, f);
            }
            if let Some(b) = self.color(n, Attr::Border) {
                c.stroke_round(r, rad, bw.max(1), b);
            }
            inner = r.grow(-(pad + bw));
        }
        let gap = fixed(n, Attr::Gap).unwrap_or(8);
        let align = match n.choice(Attr::Align) {
            Some("center") => Align::Center,
            Some("end") => Align::End,
            Some(_) => Align::Start,
            None if row => Align::Center,
            None => Align::Start,
        };
        let split = n.children.iter().position(|c| c.kind == UiKind::Spacer && c.value.is_none());
        if row {
            // Sizes first: what follows a bare spacer goes to the far end.
            let mut used = 0;
            let mut sizes = Vec::new();
            let mut count = 0;
            for (i, ch) in n.children.iter().enumerate() {
                if Some(i) == split || (ch.kind == UiKind::Spacer && ch.value.is_none()) {
                    sizes.push((0, 0));
                    continue;
                }
                let gap_here = if count > 0 { gap } else { 0 };
                let s = self.measure(ch, (inner.w - used - gap_here - self.beside(n, ch, gap)).max(0), true);
                used += gap_here + s.0;
                count += 1;
                sizes.push(s);
            }
            let tail: i32 = split.map_or(0, |s| {
                let after: Vec<&(i32, i32)> = sizes[s + 1..].iter().filter(|z| z.0 > 0 || z.1 > 0).collect();
                after.iter().map(|z| z.0).sum::<i32>() + gap * (after.len() as i32 - 1).max(0)
            });
            let mut x = inner.x;
            let mut placed = 0;
            for (i, (ch, (w, h))) in n.children.iter().zip(sizes).enumerate() {
                if ch.kind == UiKind::Spacer && ch.value.is_none() {
                    if Some(i) == split {
                        x = (inner.right() - tail).max(x);
                        placed = 0;
                    }
                    continue;
                }
                if placed > 0 {
                    x += gap;
                }
                placed += 1;
                let y = match align {
                    Align::Start => inner.y,
                    Align::Center => inner.y + (inner.h - h) / 2,
                    Align::End => inner.bottom() - h,
                };
                // A divider in a row spans the row's height.
                let h = if ch.kind == UiKind::Divider { inner.h } else { h };
                self.draw(c, ch, Rect::new(x, y, w, h), true);
                x += w;
            }
        } else {
            let all = kids_all(n);
            match split.filter(|_| n.attr(Attr::Height).is_some()) {
                Some(s) => {
                    let head: Vec<&UiNode> = n.children[..s].iter().collect();
                    let tail: Vec<&UiNode> = n.children[s + 1..].iter().collect();
                    self.column(c, &head, inner, gap, align, false);
                    let (_, th) = self.measure_column(&tail, inner.w, gap);
                    self.column(c, &tail, Rect::new(inner.x, inner.bottom() - th, inner.w, th), gap, align, false);
                }
                None => {
                    self.column(c, &all, inner, gap, align, false);
                }
            }
        }
    }

    fn card(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let id = self.id(n);
        let pad = fixed(n, Attr::Padding).unwrap_or(24);
        let glass = n.choice(Attr::Style) == Some("glass");
        let rad = fixed(n, Attr::Radius).unwrap_or(if glass { GLASS_RADIUS } else { CARD_RADIUS });
        if glass {
            let fill = self.color(n, Attr::Fill).unwrap_or(POPUP);
            c.fill_round(r, rad, fill);
            c.stroke_round(r, rad, 1, self.color(n, Attr::Border).unwrap_or(white(8)));
        } else if n.attr(Attr::Fill).is_some() || n.attr(Attr::Border).is_some() {
            let hot = self.is_hot(id);
            c.shadow(r, rad, 18, if hot { 90 } else { 64 });
            c.fill_round(r, rad, self.color(n, Attr::Fill).unwrap_or(white_permille(35)));
            c.stroke_round(r, rad, 1, self.color(n, Attr::Border).unwrap_or(white(9)));
        } else {
            self.kit.modular(c, r, [rad; 4], self.is_hot(id));
        }
        self.glow(r, id);
        let inner = r.grow(-(pad + 1));
        let gap = fixed(n, Attr::Gap).unwrap_or(8);
        self.column(c, &kids_all(n), inner, gap, align_of(n), false);
    }

    // --------------------------------------------------------------- labels

    fn label_font(n: &UiNode) -> (Font, i32) {
        let size = fixed(n, Attr::Size).unwrap_or(14);
        if n.flag(Attr::Mono) == Some(true) {
            return (Font::Mono, size);
        }
        let weight = justkit::Weight::named(n.choice(Attr::Weight).unwrap_or("regular"));
        (justkit::font(size, weight), size)
    }

    fn measure_label(&self, n: &UiNode, max: i32) -> (i32, i32) {
        let (f, size) = Self::label_font(n);
        let avail = fixed(n, Attr::Width).unwrap_or(max).min(max.max(1));
        let icon_w = if n.icon().is_some() { size * 13 / 10 + size * 4 / 10 } else { 0 };
        let line = self.kit.line(f);
        if n.flag(Attr::Wrap) == Some(false) {
            let w = (self.kit.width(f, &n.text) + icon_w).min(avail);
            return (fixed(n, Attr::Width).unwrap_or(w), line);
        }
        let lines = self.kit.wrap(f, &n.text, (avail - icon_w).max(8));
        let w = lines.iter().map(|l| self.kit.width(f, l)).max().unwrap_or(0) + icon_w;
        let h = (lines.len().max(1) as i32 * line).max(if icon_w > 0 { size * 13 / 10 } else { 0 });
        (fixed(n, Attr::Width).unwrap_or(w.min(avail)), h)
    }

    fn label(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let (f, size) = Self::label_font(n);
        let color = self.color(n, Attr::Color).unwrap_or(text());
        let line = self.kit.line(f);
        let mut x = r.x;
        if let Some(ch) = n.icon() {
            let s = size * 13 / 10;
            self.kit.glyph(c, ch, s, x, r.y + line / 2 - s / 2, color);
            x += s + size * 4 / 10;
        }
        let w = r.right() - x;
        if n.flag(Attr::Wrap) == Some(false) {
            self.kit.text_fit(c, f, x, r.y + line / 2, w, &n.text, color);
        } else {
            self.kit.paragraph(c, f, x, r.y, w.max(8), &n.text, color, justkit::Align::Start);
        }
    }

    // -------------------------------------------------------------- buttons

    fn button_spec<'n>(&self, n: &'n UiNode) -> Button<'n> {
        let style = match n.choice(Attr::Style) {
            Some("primary") => Style::Primary,
            Some("danger") => Style::Danger,
            Some("ghost" | "text" | "plain") => Style::Ghost,
            _ => Style::Secondary,
        };
        let font = (n.attr(Attr::Size).is_some() || n.attr(Attr::Weight).is_some()).then(|| {
            let w = justkit::Weight::named(n.choice(Attr::Weight).unwrap_or("medium"));
            justkit::font(fixed(n, Attr::Size).unwrap_or(14), w)
        });
        Button {
            text: &n.text,
            icon: n.icon(),
            style,
            selected: n.flag(Attr::Selected) == Some(true),
            disabled: !Self::enabled(n),
            corners: fixed(n, Attr::Radius).map(|r| [r; 4]),
            fill: self.color(n, Attr::Fill),
            color: self.color(n, Attr::Color),
            border: self.color(n, Attr::Border),
            font,
            ..Button::default()
        }
    }

    // ---------------------------------------------------------------- group

    fn group_parts(n: &UiNode) -> (Vec<&UiNode>, bool, bool, Option<usize>) {
        let children = kids(n);
        let nav = |c: &UiNode| c.kind == UiKind::Button && c.attr(Attr::Style).is_none();
        let buttons_only = !children.is_empty() && children.iter().all(|c| nav(c));
        let active = children.iter().position(|c| nav(c) && c.flag(Attr::Selected) == Some(true));
        let row = n.choice(Attr::Direction) == Some("row");
        (children, row, buttons_only, active)
    }

    /// Width and the shared item width of a group `max` wide.
    fn group_width(&self, n: &UiNode, max: i32, in_row: bool) -> (i32, Option<i32>) {
        let (children, row, buttons_only, _) = Self::group_parts(n);
        let gap = fixed(n, Attr::Gap).unwrap_or(if buttons_only { 3 } else { 4 });
        let stretch = n.flag(Attr::Stretch).unwrap_or(!row && !in_row && n.attr(Attr::Width).is_none());
        let width = match fixed(n, Attr::Width) {
            Some(w) => w.min(max),
            None if stretch => max,
            None if row => 0,
            None => 280.min(max),
        };
        let count = children.len() as i32;
        let share = (row && (stretch || n.attr(Attr::Width).is_some()) && count > 0).then(|| (width - gap * (count - 1)) / count);
        (width, share)
    }

    /// The size of a group's item `ch` (`w`: the width it gets, if fixed).
    fn group_item_size(&self, n: &UiNode, ch: &UiNode, w: Option<i32>, row: bool, max: i32) -> (i32, i32) {
        let pad = fixed(n, Attr::Padding).unwrap_or(20);
        let nav = ch.kind == UiKind::Button && ch.attr(Attr::Style).is_none();
        if nav {
            let h = fixed(ch, Attr::Height).unwrap_or(SEGMENT_HEIGHT);
            let natural = self.kit.segment_width(&ch.text, ch.icon().is_some(), ch.flag(Attr::Selected) == Some(true));
            return (w.unwrap_or(if row { natural } else { max }), h);
        }
        match ch.kind {
            UiKind::Button => {
                let (bw, bh) = self.measure(ch, max, row);
                (w.unwrap_or(if row { bw } else { max }), bh)
            }
            UiKind::Item => (w.unwrap_or(if row { 240.min(max) } else { max }), self.kit.row_height(ch.attr(Attr::Description).is_some())),
            UiKind::Accordion => {
                let w = w.unwrap_or(max);
                (w, self.accordion_height(ch, w))
            }
            UiKind::Switch => {
                let w = w.unwrap_or(max);
                (w, self.kit.setting_height(ch.attr(Attr::Description).is_some()))
            }
            _ => {
                let inner = w.unwrap_or(max) - 2 * (pad + 4);
                let (cw, chh) = self.measure(ch, inner.max(0), row);
                (w.unwrap_or(if row { cw + 2 * (pad + 4) } else { max }), chh + 2 * pad)
            }
        }
    }

    fn measure_group(&self, n: &UiNode, max: i32, in_row: bool) -> (i32, i32) {
        let (children, row, buttons_only, _) = Self::group_parts(n);
        let gap = fixed(n, Attr::Gap).unwrap_or(if buttons_only { 3 } else { 4 });
        let (width, share) = self.group_width(n, max, in_row);
        if row {
            let sizes: Vec<(i32, i32)> = children.iter().map(|ch| self.group_item_size(n, ch, share, true, max)).collect();
            let w = sizes.iter().map(|s| s.0).sum::<i32>() + gap * (sizes.len() as i32 - 1).max(0);
            let h = sizes.iter().map(|s| s.1).max().unwrap_or(0);
            (if share.is_some() { width } else { w.min(max) }, h)
        } else {
            let h = children.iter().map(|ch| self.group_item_size(n, ch, Some(width), false, width).1).sum::<i32>()
                + gap * (children.len() as i32 - 1).max(0);
            (width, h)
        }
    }

    fn group(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let (children, row, buttons_only, active) = Self::group_parts(n);
        let outer = fixed(n, Attr::Radius).unwrap_or(if buttons_only { GROUP_RADIUS } else { CARD_RADIUS });
        let inner = SEGMENT_RADIUS.min(outer);
        let gap = fixed(n, Attr::Gap).unwrap_or(if buttons_only { 3 } else { 4 });
        let pad = fixed(n, Attr::Padding).unwrap_or(20);
        let count = children.len();
        let fixed_width = row && (n.flag(Attr::Stretch) == Some(true) || n.attr(Attr::Width).is_some());
        let share = (fixed_width && count > 0).then(|| (r.w - gap * (count as i32 - 1)) / count as i32);
        let fill = self.color(n, Attr::Fill).unwrap_or(white_permille(35));
        let border = self.color(n, Attr::Border).unwrap_or(white(9));
        let mut at = if row { r.x } else { r.y };
        let row_h = r.h;
        for (i, ch) in children.iter().enumerate() {
            let radii = group_corners(i, count, active, outer, inner, row);
            let (w, h) =
                if row { self.group_item_size(n, ch, share, true, r.w) } else { self.group_item_size(n, ch, Some(r.w), false, r.w) };
            let cell = if row { Rect::new(at, r.y, w, row_h) } else { Rect::new(r.x, at, r.w, h) };
            let nav = ch.kind == UiKind::Button && ch.attr(Attr::Style).is_none();
            let id = self.id(ch);
            if nav {
                let enabled = Self::enabled(ch);
                let hot = enabled && self.is_hot(id);
                let rr = if self.pressed == Some(id) { cell.grow(-1) } else { cell };
                self.kit.segment(c, rr, radii, &ch.text, ch.icon(), ch.flag(Attr::Selected) == Some(true), hot, !enabled, row);
                if let (true, Some(a)) = (enabled, ch.action) {
                    self.hit(cell, id, Act::Click(a));
                }
            } else {
                match ch.kind {
                    UiKind::Button => {
                        let mut b = self.button_spec(ch);
                        b.corners = Some(radii);
                        b.hover = self.is_hot(id);
                        b.pressed = self.pressed == Some(id);
                        self.kit.button(c, cell, &b);
                        if let (true, Some(a)) = (Self::enabled(ch), ch.action) {
                            self.hit(cell, id, Act::Click(a));
                        }
                    }
                    UiKind::Item => self.item(c, ch, cell, Some(radii)),
                    UiKind::Accordion => self.accordion(c, ch, cell, Some(radii)),
                    UiKind::Switch => self.switch(c, ch, cell, Some(radii)),
                    _ => {
                        c.fill_round_corners(cell, radii, fill);
                        c.stroke_round_corners(cell, radii, 1, border);
                        c.sheen_round(cell, radii[0].min(radii[1]), 1, white(9));
                        let inner = Rect::new(cell.x + pad + 4, cell.y + pad, cell.w - 2 * (pad + 4), cell.h - 2 * pad);
                        let (cw, chh) = self.measure(ch, inner.w, row);
                        let w = if row { cw } else { inner.w.max(cw.min(inner.w)) };
                        self.draw(c, ch, Rect::new(inner.x, inner.y, w.min(inner.w), chh), row);
                    }
                }
            }
            at += if row { w } else { h } + gap;
        }
    }

    // ---------------------------------------------------------------- split

    fn split(&mut self, c: &mut Canvas, n: &UiNode, r: Rect, fill_height: Option<i32>, docked: bool) {
        let children = kids(n);
        if children.is_empty() {
            return;
        }
        let outer = fixed(n, Attr::Radius).unwrap_or(PANEL_RADIUS);
        let inner = PANEL_INNER_RADIUS.min(outer);
        let gap = fixed(n, Attr::Gap).unwrap_or(PANEL_GAP);
        let pad = fixed(n, Attr::Padding).unwrap_or(24);
        let widths = split_widths(&children, r.w, gap);
        let height = fixed(n, Attr::Height).or(fill_height).unwrap_or(r.h);
        let mut x = r.x;
        let count = children.len();
        for (i, (ch, w)) in children.iter().zip(widths).enumerate() {
            let mut radii = corners(i, count, outer, inner, true);
            if docked && i + 1 == count {
                (radii[1], radii[2]) = (inner, inner);
            }
            let fill = match self.color(n, Attr::Fill) {
                Some(f) => f,
                None if i == 0 && count > 1 => SIDEBAR,
                None => CONTENT,
            };
            let cell = Rect::new(x, r.y, w, height);
            self.kit.pane(c, cell, radii, fill, 0);
            let view = cell.grow(-(pad + 1));
            let id = self.id(ch) ^ 0x55;
            let node: &UiNode = ch;
            self.scrolling(c, id, view, pad.min(12), |v, c, rr| {
                let (_, h) = v.measure(node, rr.w, false);
                v.draw(c, node, Rect::new(rr.x, rr.y, rr.w, h), false);
                h
            });
            x += w + gap;
        }
    }

    // ------------------------------------------------------------ list rows

    fn accordion_height(&self, n: &UiNode, w: i32) -> i32 {
        let id = self.id(n);
        let open = self.open.get(&id).copied().unwrap_or(n.flag(Attr::Open) == Some(true));
        let head = self.kit.row_height(n.attr(Attr::Description).is_some());
        if !open {
            return head;
        }
        let (_, h) = self.measure_column(&kids_all(n), w - 2 * ROW_PAD_X, 10);
        head + 1 + 16 + h + ROW_PAD_X
    }

    fn accordion(&mut self, c: &mut Canvas, n: &UiNode, r: Rect, radii: Option<[i32; 4]>) {
        let id = self.id(n);
        let open = *self.open.entry(id).or_insert(n.flag(Attr::Open) == Some(true));
        let radii = radii.unwrap_or([CARD_RADIUS; 4]);
        let head = self.kit.row_height(n.attr(Attr::Description).is_some());
        let hot = self.is_hot(id);
        let row = Row {
            icon: n.icon(),
            title: &n.text,
            description: n.text_attr(Attr::Description),
            trailing: n.text_attr(Attr::Trailing),
            chevron: if open { Chevron::Up } else { Chevron::Down },
            hover: hot,
            open,
            ..Row::default()
        };
        self.kit.row(c, r, radii, &row);
        let header = Rect::new(r.x, r.y, r.w, head);
        self.hit(header, id, Act::Accordion(id));
        if open {
            self.kit.hline(c, r.x + 1, r.y + head, r.w - 2, white(5));
            let body = Rect::new(r.x + ROW_PAD_X, r.y + head + 1 + 16, r.w - 2 * ROW_PAD_X, 0);
            self.column(c, &kids_all(n), body, 10, Align::Start, false);
        }
    }

    fn item(&mut self, c: &mut Canvas, n: &UiNode, r: Rect, radii: Option<[i32; 4]>) {
        let id = self.id(n);
        let enabled = Self::enabled(n);
        let row = Row {
            icon: n.icon(),
            title: &n.text,
            description: n.text_attr(Attr::Description),
            trailing: n.text_attr(Attr::Trailing),
            chevron: if enabled { Chevron::Right } else { Chevron::None },
            hover: enabled && self.is_hot(id),
            active: n.flag(Attr::Active) == Some(true),
            open: false,
        };
        self.kit.row(c, r, radii.unwrap_or([CARD_RADIUS; 4]), &row);
        if let (true, Some(a)) = (enabled, n.action) {
            self.hit(r, id, Act::Click(a));
        }
    }

    fn switch(&mut self, c: &mut Canvas, n: &UiNode, r: Rect, radii: Option<[i32; 4]>) {
        let id = self.id(n);
        let on = n.value.as_ref().and_then(UiValue::as_bool).unwrap_or(false);
        let enabled = Self::enabled(n);
        let highlight = self.color(n, Attr::Color).unwrap_or_else(|| self.highlight());
        let label = switch_label(n);
        if label.is_empty() && radii.is_none() {
            self.kit.toggle(c, r.x, r.y + (r.h - TOGGLE_H) / 2, on, highlight, !enabled);
        } else {
            let row =
                Row { icon: n.icon(), title: label, description: n.text_attr(Attr::Description), hover: self.is_hot(id), ..Row::default() };
            self.kit.setting(c, r, radii.unwrap_or([CARD_RADIUS; 4]), &row, on, highlight, !enabled);
        }
        if let (true, Some(a)) = (enabled, n.action) {
            self.hit(r, id, Act::Toggle(a, on));
        }
    }

    fn measure_list(&self, n: &UiNode, max: i32) -> (i32, i32) {
        let compact = n.choice(Attr::Style) == Some("compact");
        let gap = fixed(n, Attr::Gap).unwrap_or(if compact { 2 } else { 4 });
        let w = match (fixed(n, Attr::Width), n.flag(Attr::Stretch)) {
            (Some(w), _) => w.min(max),
            (None, Some(false)) => 360.min(max),
            _ => max,
        };
        let children = kids(n);
        let h: i32 = children.iter().map(|ch| self.list_item_height(ch, w)).sum::<i32>() + gap * (children.len() as i32 - 1).max(0);
        (w, h)
    }

    fn list_item_height(&self, ch: &UiNode, w: i32) -> i32 {
        match ch.kind {
            UiKind::Item => self.kit.row_height(ch.attr(Attr::Description).is_some()),
            UiKind::Accordion => self.accordion_height(ch, w),
            UiKind::Switch => self.kit.setting_height(ch.attr(Attr::Description).is_some()),
            _ => self.measure(ch, w - 2 * ROW_PAD_X, false).1 + 2 * ROW_PAD_Y,
        }
    }

    fn list(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let compact = n.choice(Attr::Style) == Some("compact");
        let outer = fixed(n, Attr::Radius).unwrap_or(if compact { COMPACT_RADIUS } else { CARD_RADIUS });
        let inner = (if compact { 4 } else { SEGMENT_RADIUS }).min(outer);
        let gap = fixed(n, Attr::Gap).unwrap_or(if compact { 2 } else { 4 });
        let children = kids(n);
        let count = children.len();
        let mut y = r.y;
        for (i, ch) in children.iter().enumerate() {
            let radii = corners(i, count, outer, inner, false);
            let h = self.list_item_height(ch, r.w);
            let cell = Rect::new(r.x, y, r.w, h);
            match ch.kind {
                UiKind::Item => self.item(c, ch, cell, Some(radii)),
                UiKind::Accordion => self.accordion(c, ch, cell, Some(radii)),
                UiKind::Switch => self.switch(c, ch, cell, Some(radii)),
                _ => {
                    self.kit.pane(c, cell, radii, white_permille(35), white(8));
                    c.sheen_round(cell, radii[0].min(radii[1]), 1, white(6));
                    let inner = Rect::new(cell.x + ROW_PAD_X, cell.y + ROW_PAD_Y, cell.w - 2 * ROW_PAD_X, cell.h - 2 * ROW_PAD_Y);
                    let (w, hh) = self.measure(ch, inner.w, false);
                    self.draw(c, ch, Rect::new(inner.x, inner.y, w, hh), false);
                }
            }
            y += h + gap;
        }
    }

    // --------------------------------------------------------------- fields

    fn input_parts(n: &UiNode) -> (FieldKind, Option<usize>, bool) {
        let search = n.kind == UiKind::Search;
        let digits = if search { None } else { fixed(n, Attr::Digits).map(|d| d.max(1) as usize) };
        let kind = match (search, digits) {
            (true, _) => FieldKind::Search,
            (false, Some(_)) => FieldKind::Code,
            _ => FieldKind::Input,
        };
        (kind, digits, !search && n.flag(Attr::Password) == Some(true))
    }

    fn field_height(&self, n: &UiNode) -> i32 {
        let (kind, _, _) = Self::input_parts(n);
        let lines = if kind == FieldKind::Input { fixed(n, Attr::Lines).unwrap_or(1).max(1) } else { 1 };
        fixed(n, Attr::Height).unwrap_or(self.kit.field_height(kind, lines))
    }

    fn measure_input(&self, n: &UiNode, max: i32, in_row: bool) -> (i32, i32) {
        let (kind, _, _) = Self::input_parts(n);
        let natural = match kind {
            FieldKind::Search => 320,
            FieldKind::Code => 280,
            FieldKind::Input => 240,
        };
        let w = Self::default_width(n, max, in_row, natural);
        let mut h = self.field_height(n);
        if kind != FieldKind::Search {
            if n.text_attr(Attr::Text).is_some() {
                h += self.kit.line(Font::Caps) + 6;
            }
            if let Some(hint) = n.text_attr(Attr::Description) {
                h += 6 + self.kit.paragraph_height(Font::Small, w, hint);
            }
        }
        (w, h)
    }

    fn input(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let id = self.id(n);
        let (kind, digits, password) = Self::input_parts(n);
        let enabled = Self::enabled(n);
        let mut y = r.y;
        if kind != FieldKind::Search {
            if let Some(label) = n.text_attr(Attr::Text) {
                y += self.kit.field_label(c, r.x, y, label) + 6;
            }
        }
        // On a page a field is as tall as the page made room for.
        let fh = if self.on_page { r.h } else { self.field_height(n) };
        let field_rect = Rect::new(r.x, y, r.w, fh);
        let focused = self.focus == Some(id);
        let placeholder: String = match (n.text_attr(Attr::Placeholder), digits) {
            (Some(p), _) => p.to_string(),
            (None, Some(d)) => "0".repeat(d),
            (None, None) => String::new(),
        };
        let f = Field {
            kind,
            text: &n.text,
            placeholder: &placeholder,
            icon: n.icon(),
            password,
            shown: self.shown.get(&id).copied().unwrap_or(false),
            focused,
            hover: enabled && self.is_hot(id),
            disabled: !enabled,
            caret: self.caret && !(focused && self.all),
            selected: self.all,
            lines: fixed(n, Attr::Lines).unwrap_or(1),
            fill: self.color(n, Attr::Fill),
            border: self.color(n, Attr::Border),
        };
        self.kit.field(c, field_rect, &f);
        if let (true, Some(a)) = (enabled, n.action) {
            self.hit(field_rect, id, Act::Field(id));
            let multiline = kind == FieldKind::Input && f.lines > 1;
            self.fields.push(FieldInfo { id, action: a, text: n.text.clone(), digits, multiline });
        }
        if password {
            self.hit(self.kit.eye_rect(field_rect), id | 1, Act::Eye(id));
        }
        if kind != FieldKind::Search {
            if let Some(hint) = n.text_attr(Attr::Description) {
                self.kit.paragraph(c, Font::Small, r.x, y + fh + 6, r.w, hint, muted(), justkit::Align::Start);
            }
        }
    }

    // -------------------------------------------------------------- headers

    fn header_style(n: &UiNode) -> (Font, Font, u32, i32, i32) {
        match n.choice(Attr::Style).unwrap_or("view") {
            "form" => (Font::Title, Font::Body, white(55), 4, 12),
            "hero" => (Font::Title, Font::Text16, white(65), 14, 12),
            _ => (Font::Title, Font::Text16, muted(), 6, 20),
        }
    }

    fn header_actions(&self, n: &UiNode, max: i32) -> (i32, i32, Vec<(i32, i32)>) {
        let sizes: Vec<(i32, i32)> = n.children.iter().map(|ch| self.measure(ch, max, true)).collect();
        let w = sizes.iter().map(|s| s.0).sum::<i32>() + 8 * (sizes.len() as i32 - 1).max(0);
        let h = sizes.iter().map(|s| s.1).max().unwrap_or(0);
        (w, h, sizes)
    }

    fn header_text_width(&self, n: &UiNode, w: i32) -> i32 {
        let back = if n.action.is_some() { 54 } else { 0 };
        let (aw, _, _) = self.header_actions(n, w / 2);
        let actions = if n.children.is_empty() { 0 } else { aw + 14 };
        (w - back - actions).max(80)
    }

    fn measure_header(&self, n: &UiNode, max: i32) -> (i32, i32) {
        let w = fixed(n, Attr::Width).unwrap_or(max).min(max);
        if n.choice(Attr::Style) == Some("profile") {
            let sub = n.text_attr(Attr::Description).map_or(0, |_| 6 + self.kit.line(Font::Text16));
            return (w, 88 + 20 + self.kit.line(Font::Title) + sub + 24);
        }
        let (tf, sf, _, gap, space) = Self::header_style(n);
        let tw = self.header_text_width(n, w);
        let icon_w = if n.icon().is_some() { 26 + 12 } else { 0 };
        let title = self.kit.paragraph_height(tf, tw - icon_w, &n.text).max(self.kit.line(tf));
        let sub = n.text_attr(Attr::Description).map_or(0, |s| gap + self.kit.paragraph_height(sf, tw, s));
        let (_, ah, _) = self.header_actions(n, w / 2);
        let back = if n.action.is_some() { 40 } else { 0 };
        (w, (title + sub).max(ah).max(back) + space)
    }

    fn header(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let id = self.id(n);
        if n.choice(Attr::Style) == Some("profile") {
            let cx = r.x + r.w / 2;
            self.kit.avatar(c, cx, r.y + 44, 44, &n.text, true);
            if n.flag(Attr::Active) != Some(false) {
                self.kit.online_dot(c, cx + 44 - 9, r.y + 88 - 9);
            }
            let mut y = r.y + 88 + 20;
            self.kit.text_center(c, Font::Title, cx, y + self.kit.line(Font::Title) / 2, &n.text, text());
            y += self.kit.line(Font::Title) + 6;
            if let Some(s) = n.text_attr(Attr::Description) {
                self.kit.text_center(c, Font::Text16, cx, y + self.kit.line(Font::Text16) / 2, s, white(60));
            }
            return;
        }
        let (tf, sf, sc, gap, _) = Self::header_style(n);
        let mut x = r.x;
        if let Some(a) = n.action {
            let b = Rect::new(x, r.y, 40, 40);
            self.kit.round_button(c, b, "arrow-left", self.is_hot(id | 3));
            self.hit(b, id | 3, Act::Click(a));
            x += 54;
        }
        let tw = self.header_text_width(n, r.w);
        let mut tx = x;
        let line = self.kit.line(tf);
        if let Some(ch) = n.icon() {
            self.kit.glyph(c, ch, 26, tx, r.y + line / 2 - 13, text());
            tx += 26 + 12;
        }
        let mut y = r.y + self.kit.paragraph(c, tf, tx, r.y, tw - (tx - x), &n.text, text(), justkit::Align::Start).max(line);
        if let Some(s) = n.text_attr(Attr::Description) {
            y += gap;
            self.kit.paragraph(c, sf, x, y, tw, s, sc, justkit::Align::Start);
        }
        if !n.children.is_empty() {
            let (aw, _, sizes) = self.header_actions(n, r.w / 2);
            let mut ax = r.right() - aw;
            for (ch, (w, h)) in n.children.iter().zip(sizes) {
                self.draw(c, ch, Rect::new(ax, r.y, w, h), true);
                ax += w + 8;
            }
        }
    }

    // --------------------------------------------------------------- others

    fn measure_image(&self, n: &UiNode, max: i32) -> (i32, i32) {
        let natural = self.images.get(&n.text).and_then(|i| i.as_ref()).map(|i| (i.w, i.h)).unwrap_or((120, 90));
        let stretch = (n.flag(Attr::Stretch) == Some(true)).then_some(max);
        let aspect = |w: i32| (w as i64 * natural.1 as i64 / natural.0.max(1) as i64) as i32;
        let (w, h) = match (fixed(n, Attr::Width).or(stretch), fixed(n, Attr::Height)) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, aspect(w)),
            (None, Some(h)) => ((h as i64 * natural.0 as i64 / natural.1.max(1) as i64) as i32, h),
            (None, None) => natural,
        };
        if w > max && max > 0 {
            (max, (h as i64 * max as i64 / w.max(1) as i64) as i32)
        } else {
            (w, h)
        }
    }

    /// Reads the pictures a view names, once.
    pub fn load_images(&mut self, nodes: &[UiNode]) {
        for n in nodes {
            for e in n.iter() {
                if e.kind == UiKind::Image && !remote(&e.text) && !self.images.contains_key(&e.text) {
                    let img = (self.loader)(&e.text).and_then(|d| justimage::decode(&d));
                    self.images.insert(e.text.clone(), img);
                }
            }
        }
    }

    /// The next picture on the web to fetch.
    pub fn next_picture(&mut self) -> Option<String> {
        self.wanted.pop_first()
    }

    /// Fetches the picture `name`.
    pub fn load_picture(&mut self, name: String) {
        // A browser left open would keep every picture it has ever shown.
        if self.images.len() >= 200 {
            self.images.clear();
        }
        let img = (self.loader)(&name).and_then(|d| justimage::decode(&d));
        self.images.insert(name, img);
    }

    fn image(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        if remote(&n.text) && !self.images.contains_key(&n.text) {
            self.wanted.insert(n.text.clone());
        }
        let rad = fixed(n, Attr::Radius).unwrap_or(0);
        let tint = self.color(n, Attr::Tint);
        let contain = n.choice(Attr::Fit) == Some("contain");
        match self.images.get(&n.text).and_then(|i| i.as_ref()) {
            Some(img) => {
                let painted = tint.map(|t| tinted(img, t, n.text.ends_with("#mask")));
                let img = painted.as_ref().unwrap_or(img);
                // "contain" keeps the picture's shape, centered in its place.
                let r = if contain && img.w > 0 && img.h > 0 {
                    let w = r.w.min(r.h * img.w / img.h);
                    let h = r.h.min(r.w * img.h / img.w);
                    Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)
                } else {
                    r
                };
                if rad > 0 {
                    let scaled = img.scaled_at(r.w, r.h, c.scale());
                    c.blit_round_from(&scaled, 0, 0, r, rad, 0);
                } else {
                    c.draw_scaled(img, r, 255);
                }
            }
            None => {
                c.fill_round(r, rad.max(8), white(4));
                self.kit.icon_mid(c, "image-off", 24, r.x + r.w / 2, r.y + r.h / 2, muted());
            }
        }
        if let Some(b) = self.color(n, Attr::Border) {
            c.stroke_round(r, rad, fixed(n, Attr::BorderWidth).unwrap_or(1), b);
        }
    }

    // --------------------------------------------------------------- canvas

    /// Each child at its own `x`, `y`, as justScript's desktop renderer does:
    /// a childless `column` is a rectangle, a `label` one line of text.
    /// A page: its children at their `x`, `y`. A page wider than the room it
    /// gets is drawn smaller, so none of it is cut off.
    fn canvas(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let page = fixed(n, Attr::Width).unwrap_or(r.w).max(1);
        let room = r.w.clamp(1, page);
        let at = |v: i32| scaled(v, room, page);
        let old = self.clip_to(c, r);
        if let Some(fill) = self.color(n, Attr::Fill) {
            c.fill(r, fill);
        }
        for ch in &n.children {
            let x = r.x + at(fixed(ch, Attr::X).unwrap_or(0));
            let y = r.y + at(fixed(ch, Attr::Y).unwrap_or(0));
            let w = fixed(ch, Attr::Width).map(at);
            let h = fixed(ch, Attr::Height).map(at);
            // A long page is mostly out of sight.
            let tall = h.unwrap_or_else(|| at(fixed(ch, Attr::Size).unwrap_or(14) * 2));
            if y > self.clip.bottom() || y + tall < self.clip.y {
                continue;
            }
            match ch.kind {
                UiKind::Column if ch.children.is_empty() => {
                    let area = Rect::new(x, y, w.unwrap_or(0), h.unwrap_or(0));
                    let rad = at(fixed(ch, Attr::Radius).unwrap_or(0));
                    if let Some(fill) = self.color(ch, Attr::Fill) {
                        c.fill_round(area, rad, fill);
                    }
                    if let Some(border) = self.color(ch, Attr::Border) {
                        c.stroke_round(area, rad, fixed(ch, Attr::BorderWidth).unwrap_or(1), border);
                    }
                }
                UiKind::Label => {
                    let size = at(fixed(ch, Attr::Size).unwrap_or(14)).max(1);
                    self.page_text(c, ch, x, y, size, w);
                }
                UiKind::Image => {
                    let area = Rect::new(x, y, w.unwrap_or(0), h.unwrap_or(0));
                    self.page_image(c, ch, area);
                }
                // A page's fields and buttons are for a white sheet.
                _ => {
                    let (mw, mh) = self.measure(ch, r.w, true);
                    let (light, before) = (light_chosen(), themed(true));
                    set_light(true);
                    self.on_page = true;
                    self.draw(c, ch, Rect::new(x, y, w.unwrap_or(mw), h.unwrap_or(mh)), true);
                    self.on_page = false;
                    set_light(light);
                    themed(before);
                }
            }
        }
        self.unclip(c, old);
    }

    fn web_fonts(&mut self) -> Option<&'static Fonts> {
        *self.web.get_or_insert_with(web_fonts)
    }

    /// One line of a page's text, `size` high. With a `width`, the words are
    /// placed to fill just it: the program laid the page out with its own
    /// measures.
    fn page_text(&mut self, c: &mut Canvas, n: &UiNode, x: i32, y: i32, size: i32, width: Option<i32>) {
        let color = self.color(n, Attr::Color).unwrap_or(text());
        let Some(fonts) = self.web_fonts() else {
            let (f, _) = Self::label_font(n);
            self.kit.text(c, f, x, y, &n.text, color);
            return;
        };
        let face = page_face(fonts, size, page_style(n));
        let top = y + (size * 5 / 4 - fonts.face_metrics(face).0) / 2;
        let natural = fonts.face_width(face, &n.text);
        let target = width.unwrap_or(natural);
        let slant = n.flag(Attr::Italic) == Some(true);
        let draw = |c: &mut Canvas, x: i32, s: &str| {
            if slant {
                fonts.face_draw_slanted(c, face, x, top, s, color);
            } else {
                fonts.face_draw(c, face, x, top, s, color);
            }
        };
        // The page was laid out at another scale: each letter goes where its
        // share of the line begins, so a line never runs into the next one.
        // Right-to-left letters are ordered over the whole line, and accents
        // go with their letters.
        let joined = n.text.chars().any(|ch| matches!(ch, '\u{300}'..='\u{36F}' | '\u{590}'..='\u{8FF}'));
        if natural <= 0 || target == natural || joined {
            draw(c, x, &n.text);
        } else {
            let mut before = 0;
            let mut one = [0; 4];
            for ch in n.text.chars() {
                let letter: &str = ch.encode_utf8(&mut one);
                let at = x + (before as i64 * target as i64 / natural as i64) as i32;
                draw(c, at, letter);
                before += fonts.face_width(face, letter);
            }
        }
        if let Some(a) = n.action {
            let area = Rect::new(x, y, target, size * 5 / 4);
            let id = self.id(n);
            if self.is_hot(id) {
                // Where a page draws its own underline, so the two never double.
                c.fill(Rect::new(x, y + size * 11 / 10, target, (size / 16).max(1)), color);
            }
            self.hit(area, id, Act::Click(a));
        }
    }

    /// A page's picture in `r`, fitted as `fit` says. One that can't be read
    /// leaves its place empty.
    fn page_image(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        if remote(&n.text) && !self.images.contains_key(&n.text) {
            self.wanted.insert(n.text.clone());
        }
        let old = self.clip_to(c, r);
        self.fit_picture(c, n, r);
        self.unclip(c, old);
    }

    fn fit_picture(&self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let Some(img) = self.images.get(&n.text).and_then(|i| i.as_ref()) else { return };
        if r.w <= 0 || r.h <= 0 || img.w <= 0 || img.h <= 0 {
            return;
        }
        let by_width = (img.h as i64 * r.w as i64 / img.w as i64) as i32;
        let by_height = (img.w as i64 * r.h as i64 / img.h as i64) as i32;
        let contain = n.choice(Attr::Fit) == Some("contain");
        // `contain` shows it whole inside the box, `cover` fills the box.
        let (w, h) = if (by_width <= r.h) == contain { (r.w, by_width) } else { (by_height, r.h) };
        let painted = self.color(n, Attr::Tint).map(|t| tinted(img, t, n.text.ends_with("#mask")));
        c.draw_scaled(painted.as_ref().unwrap_or(img), Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h), 255);
    }

    fn widget(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let id = self.id(n);
        let enabled = Self::enabled(n);
        let inner = self.kit.widget(c, r, n.icon(), &n.text, enabled && self.is_hot(id));
        if let (true, Some(a)) = (enabled, n.action) {
            self.hit(r, id, Act::Click(a));
        }
        let old = self.clip_to(c, r);
        self.column(c, &kids_all(n), inner, 8, Align::Start, false);
        self.unclip(c, old);
    }

    fn fab(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let id = self.id(n);
        let enabled = Self::enabled(n);
        self.kit.fab(c, r, n.icon(), enabled && self.is_hot(id), !enabled);
        if let (true, Some(a)) = (enabled, n.action) {
            self.hit(r, id, Act::Click(a));
        }
    }

    fn toast(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let id = self.id(n);
        let label = n.action.map(|_| n.text_attr(Attr::Trailing).unwrap_or("Annulla"));
        self.kit.toast(c, r, n.icon(), &n.text, label, n.choice(Attr::Tone), self.is_hot(id | 6));
        if let (Some(l), Some(a)) = (label, n.action) {
            let b = self.kit.toast_button(r, l);
            self.hit(b, id | 6, Act::Click(a));
        }
    }

    fn skeleton(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        self.animating = true;
        let rows = skeleton_rows(n);
        let t = justrt::time::uptime_ms();
        for i in 0..rows {
            let cell = Rect::new(r.x, r.y + i * 76, r.w, 72);
            let radii = corners(i as usize, rows as usize, CARD_RADIUS, SEGMENT_RADIUS, false);
            self.kit.pane(c, cell, radii, white_permille(35), white(8));
            // Each row pulses 0.12 s after the one above: a triangle wave of 1.8 s.
            let phase = ((t + 1800 - (i as u64 * 120) % 1800) % 1800) as u32;
            let pulse = if phase < 900 { phase * 255 / 900 } else { (1800 - phase) * 255 / 900 };
            let bar = mix(white(6), white(11), pulse);
            let mid = cell.y + 36;
            c.fill_circle(cell.x + ROW_PAD_X + 19, mid, 19, bar);
            let x = cell.x + ROW_PAD_X + 38 + 14;
            let span = cell.right() - ROW_PAD_X - x;
            let w1 = span * (34 + (i * 13) % 24) / 100;
            let w2 = span * (55 + (i * 17) % 30) / 100;
            c.fill_round(Rect::new(x, mid - 13, w1, 11), 5, bar);
            c.fill_round(Rect::new(x, mid + 4, w2, 9), 4, fade(bar, 70));
        }
    }

    fn tabs(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let tabs: Vec<&UiNode> = n.children.iter().filter(|c| c.kind == UiKind::Button).collect();
        let id = self.id(n);
        let active = tabs.iter().position(|t| t.flag(Attr::Selected) == Some(true));
        let hover = (0..tabs.len()).find(|i| self.is_hot(id | (16 + *i as u64)));
        let list: Vec<(&str, Option<char>)> = tabs.iter().map(|t| (t.text.as_str(), t.icon())).collect();
        self.kit.tab_bar(c, r, &list, active, hover);
        for (i, (piece, t)) in self.kit.tab_rects(r, tabs.len()).into_iter().zip(&tabs).enumerate() {
            if let (true, Some(a)) = (Self::enabled(t), t.action) {
                self.hit(piece, id | (16 + i as u64), Act::Click(a));
            }
        }
    }

    // ------------------------------------------------------------- calendar

    fn calendar_size(&self, n: &UiNode, max: i32, in_row: bool) -> (i32, i32, i32) {
        let w = Self::default_width(n, max, in_row, 360);
        let day = ((w - 18) / 7).clamp(28, 48);
        let grid = 7 * day + 18;
        (day, grid, 46 + 10 + 18 + 10 + 6 * (day + 3) - 3)
    }

    fn calendar(&mut self, c: &mut Canvas, n: &UiNode, r: Rect) {
        let id = self.id(n);
        let enabled = Self::enabled(n);
        let today = today();
        let picked = parse_date(&n.text);
        let (year, month) = picked.map_or((today.0, today.1), |(y, m, _)| (y, m));
        let offset = self.month.get(&id).copied().unwrap_or(0);
        let (y, m) = add_months(year, month, offset);
        let (day, grid_w, _) = self.calendar_size(n, r.w, false);
        let x0 = r.x;
        // Header: the month in bold, the two arrows joined at the right.
        let title = format!("{} {}", MONTHS[m as usize - 1], y);
        self.kit.text_mid(c, Font::Strong20, x0 + 4, r.y + 23, &title, text());
        for (i, (glyph, step, radii)) in
            [("chevron-left", -1, [23, 8, 8, 23]), ("chevron-right", 1, [8, 23, 23, 8])].into_iter().enumerate()
        {
            let piece = Rect::new(x0 + grid_w - 2 * 46 - 3 + i as i32 * 49, r.y, 46, 46);
            let pid = id | (4 + i as u64);
            let fill = if self.is_hot(pid) { rgba(40, 40, 47, 168) } else { rgba(22, 22, 27, 148) };
            c.fill_round_corners(piece, radii, fill);
            self.kit.icon_mid(c, glyph, 20, piece.x + 23, piece.y + 23, text());
            self.hit(piece, pid, Act::Month(id, step));
        }
        // Weekdays, Monday first.
        let wy = r.y + 46 + 10;
        for (i, name) in ["L", "M", "M", "G", "V", "S", "D"].into_iter().enumerate() {
            let cx = x0 + i as i32 * (day + 3) + day / 2;
            self.kit.text_center(c, Font::Strong13, cx, wy + 9, name, white(65));
        }
        let gy = wy + 18 + 10;
        let first = days_from_civil(y, m, 1);
        let start = first - (first + 3).rem_euclid(7);
        let chosen = self.scheme.accent.map_or(rgb(0xF5F5F7), argb);
        let chosen_ink = if self.scheme.accent.is_some() { argb(self.scheme.on_highlight()) } else { rgb(0x0B0C10) };
        for w in 0..6 {
            for d in 0..7 {
                let days = start + w * 7 + d;
                let (cy, cm, cd) = civil_from_days(days);
                let cell = Rect::new(x0 + d * (day + 3), gy + w * (day + 3), day, day);
                let did = id | (32 + (w * 7 + d) as u64);
                let corner = |on: bool| if on { 28.min(day / 2) } else { 6 };
                let radii = [corner(w == 0 && d == 0), corner(w == 0 && d == 6), corner(w == 5 && d == 6), corner(w == 5 && d == 0)];
                let selected = picked == Some((cy, cm, cd));
                let state = Day { outside: cm != m, today: today == (cy, cm, cd), selected, hover: enabled && self.is_hot(did) };
                self.day(c, cell, radii, cd, state, chosen, chosen_ink);
                if let (true, Some(a)) = (enabled, n.action) {
                    self.hit(cell, did, Act::Day(id, a, format!("{cy:04}-{cm:02}-{cd:02}")));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn day(&self, c: &mut Canvas, r: Rect, radii: [i32; 4], label: u32, d: Day, chosen: u32, chosen_ink: u32) {
        let (fill, ink, radii, f) = if d.selected {
            (chosen, chosen_ink, [r.w / 2; 4], Font::Strong15)
        } else if d.outside {
            (white(4), white(45), radii, justkit::font(15, justkit::Weight::Regular))
        } else if d.today {
            (white(22), text(), radii, Font::Strong15)
        } else {
            (if d.hover { white(18) } else { white(10) }, text(), radii, justkit::font(15, justkit::Weight::Regular))
        };
        c.fill_round_corners(r, radii, fill);
        self.kit.text_center(c, f, r.x + r.w / 2, r.y + r.h / 2, &format!("{label}"), ink);
    }
}

// ------------------------------------------------------------------ helpers

/// A number attribute in whole units.
fn fixed(n: &UiNode, attr: Attr) -> Option<i32> {
    n.number(attr).map(|v| if v >= 0.0 { (v + 0.5) as i32 } else { (v - 0.5) as i32 })
}

/// `v` of a page `whole` wide shown `room` wide.
fn scaled(v: i32, room: i32, whole: i32) -> i32 {
    if room >= whole {
        v
    } else {
        ((v as i64 * room as i64 + whole as i64 / 2) / whole as i64) as i32
    }
}

/// Placement of children across a column.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Start,
    Center,
    End,
}

fn align_of(n: &UiNode) -> Align {
    match n.choice(Attr::Align) {
        Some("center") => Align::Center,
        Some("end") => Align::End,
        _ => Align::Start,
    }
}

/// Gives every node an id: its kind and its place among the nodes of that
/// kind, depth first.
fn index(n: &UiNode, counters: &mut [u32; 64], ids: &mut BTreeMap<usize, Id>) {
    let k = (n.kind as usize).min(63);
    counters[k] += 1;
    ids.insert(n as *const UiNode as usize, ((k as u64) << 40 | (counters[k] as u64)) << 8);
    for c in &n.children {
        index(c, counters, ids);
    }
}

/// Finds, for every field in a row, the button Enter presses: the first
/// one with words after it (not a `danger` one), when it is enabled.
fn enter_buttons(n: &UiNode, ids: &BTreeMap<usize, Id>, out: &mut BTreeMap<Id, ActionId>) {
    if n.kind == UiKind::Row {
        for (i, f) in n.children.iter().enumerate().filter(|(_, c)| matches!(c.kind, UiKind::Input | UiKind::Search)) {
            let mut beside = n.children[i + 1..].iter().take_while(|c| !matches!(c.kind, UiKind::Input | UiKind::Search));
            let button = beside.find(|c| c.kind == UiKind::Button && !c.text.is_empty());
            let Some(b) = button.filter(|b| b.flag(Attr::Enabled) != Some(false) && b.choice(Attr::Style) != Some("danger")) else { continue };
            if let (Some(id), Some(a)) = (ids.get(&(f as *const UiNode as usize)), b.action) {
                out.insert(*id, a);
            }
        }
    }
    if n.kind == UiKind::Canvas {
        for (i, f) in n.children.iter().enumerate().filter(|(_, c)| c.kind == UiKind::Input) {
            let button = n.children[i + 1..].iter().find(|c| c.kind == UiKind::Button && c.flag(Attr::Enter) == Some(true));
            if let (Some(id), Some(a)) = (ids.get(&(f as *const UiNode as usize)), button.and_then(|b| b.action)) {
                out.insert(*id, a);
            }
        }
    }
    for c in &n.children {
        enter_buttons(c, ids, out);
    }
}

/// The bytes written in a "data:" address: base64 or percent-encoded text.
pub fn data_bytes(url: &str) -> Option<Vec<u8>> {
    let (head, body) = url.strip_prefix("data:")?.split_once(',')?;
    let mut out = Vec::with_capacity(body.len());
    if head.ends_with(";base64") {
        let (mut bits, mut n) = (0u32, 0);
        for b in body.bytes() {
            let v = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => continue,
            };
            bits = bits << 6 | u32::from(v);
            n += 6;
            if n >= 8 {
                n -= 8;
                out.push((bits >> n) as u8);
            }
        }
    } else {
        let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
        let body = body.as_bytes();
        let mut i = 0;
        while i < body.len() {
            match (body[i], hex(body.get(i + 1)), hex(body.get(i + 2))) {
                (b'%', Some(high), Some(low)) => {
                    out.push((high * 16 + low) as u8);
                    i += 3;
                }
                (b, _, _) => {
                    out.push(b);
                    i += 1;
                }
            }
        }
    }
    Some(out)
}

/// `img` in the color `tint`: its shape filled with it when `mask`,
/// otherwise its colors multiplied by it.
fn tinted(img: &Canvas, tint: u32, mask: bool) -> Canvas {
    let (w, h) = (img.pixel_width(), img.pixel_height());
    let mut out = Canvas::new(w, h, 0);
    let part = |v: u32, shift: u32| (v >> shift) & 0xFF;
    for y in 0..h {
        for x in 0..w {
            let p = img.pixel(x, y);
            let mut q = (part(p, 24) * part(tint, 24) / 255) << 24;
            for shift in [0, 8, 16] {
                let from = if mask { 255 } else { part(p, shift) };
                q |= (from * part(tint, shift) / 255) << shift;
            }
            out.px[(y * w + x) as usize] = q;
        }
    }
    out
}

fn remote(name: &str) -> bool {
    name.starts_with("http://") || name.starts_with("https://")
}

/// The children but bare spacers.
fn kids(n: &UiNode) -> Vec<&UiNode> {
    n.children.iter().filter(|c| c.kind != UiKind::Spacer).collect()
}

fn kids_all(n: &UiNode) -> Vec<&UiNode> {
    n.children.iter().collect()
}

fn skeleton_rows(n: &UiNode) -> i32 {
    n.value.as_ref().and_then(UiValue::as_f64).map_or(5, |v| v.clamp(1.0, 50.0) as i32)
}

/// Whether `n` at the end of a side of a split scrolls by itself, under
/// what is above it: a page, or a `scroll` with no height of its own.
fn moves(n: &UiNode) -> bool {
    n.kind == UiKind::Canvas || (n.kind == UiKind::Scroll && n.attr(Attr::Height).is_none())
}

/// The panel widths of a split `total` wide: a child's `width` is its
/// panel's, the others share the rest.
fn split_widths(children: &[&UiNode], total: i32, gap: i32) -> Vec<i32> {
    let fixed_sum: i32 = children.iter().filter_map(|c| fixed(c, Attr::Width)).sum();
    let flexible = children.iter().filter(|c| c.attr(Attr::Width).is_none()).count().max(1) as i32;
    let share = ((total - fixed_sum - gap * (children.len() as i32 - 1)) / flexible).max(0);
    children.iter().map(|c| fixed(c, Attr::Width).unwrap_or(share)).collect()
}

/// A window's colours: just UI's, with its `accent`.
fn window_scheme(w: &UiNode) -> Scheme {
    let accent = match w.color(Attr::Accent) {
        Some(Color::Rgba([r, g, b, _])) => Some([r, g, b]),
        _ => None,
    };
    Scheme::new(accent)
}

/// `[r, g, b, a]` → `0xAARRGGBB`.
pub fn argb(c: [u8; 4]) -> u32 {
    rgba(c[0], c[1], c[2], c[3])
}

const MONTHS: [&str; 12] =
    ["Gennaio", "Febbraio", "Marzo", "Aprile", "Maggio", "Giugno", "Luglio", "Agosto", "Settembre", "Ottobre", "Novembre", "Dicembre"];

fn today() -> (i32, u32, u32) {
    let d = justrt::time::date(justrt::time::now());
    (d.year as i32, d.month as u32, d.day as u32)
}

/// Days since 1970-01-01 of a date (Howard Hinnant's algorithm).
fn days_from_civil(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i32 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i32) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i32::from(m <= 2);
    (y, m, d)
}

fn parse_date(s: &str) -> Option<(i32, u32, u32)> {
    let mut p = s.trim().split('-');
    let y = p.next()?.parse().ok()?;
    let m = p.next()?.parse().ok().filter(|m| (1..=12).contains(m))?;
    let d = p.next()?.parse().ok().filter(|d| (1..=31).contains(d))?;
    Some((y, m, d))
}

fn add_months(y: i32, m: u32, offset: i32) -> (i32, u32) {
    let total = y * 12 + m as i32 - 1 + offset;
    (total.div_euclid(12), total.rem_euclid(12) as u32 + 1)
}

/// A switch's label (`switch on text: "Notifiche"`): with one, it is a
/// SettingRow; without, the toggle alone.
fn switch_label(n: &UiNode) -> &str {
    n.text_attr(Attr::Text).unwrap_or(&n.text)
}

/// The faces of web pages, read the first time they are asked for and kept
/// for as long as the program runs.
fn web_fonts() -> Option<&'static Fonts> {
    static LOADED: AtomicPtr<Fonts> = AtomicPtr::new(core::ptr::null_mut());
    let loaded = LOADED.load(Ordering::Acquire);
    // SAFETY: the pointer is null or comes from `Box::leak` below.
    if let Some(fonts) = unsafe { loaded.as_ref() } {
        return Some(fonts);
    }
    // Registers who reads the letters of other languages, before the first
    // text is measured: a page is laid out before its window opens.
    let _ = justui::fonts();
    let data = justzip::gunzip(&justrt::fs::read("sys:/system/gui/web.bin.gz").ok()?)?;
    let data: &'static [u8] = Box::leak(data.into_boxed_slice());
    let mut fonts = Fonts::parse(data)?;
    fonts.double_sizes();
    let fonts: &'static mut Fonts = Box::leak(Box::new(fonts));
    LOADED.store(fonts, Ordering::Release);
    Some(fonts)
}

/// The style bits of a face in the atlas of web pages.
const BOLD: i32 = 0x1000;
const MONO: i32 = 0x2000;
const SERIF: i32 = 0x4000;

/// The style a page's label is drawn in.
fn page_style(n: &UiNode) -> i32 {
    if n.flag(Attr::Mono) == Some(true) {
        return MONO;
    }
    let weight = if n.choice(Attr::Weight) == Some("bold") { BOLD } else { 0 };
    if n.flag(Attr::Serif) == Some(true) {
        SERIF | weight
    } else {
        weight
    }
}

/// The face nearest to `size` for a page's text in `style`.
fn page_face(fonts: &Fonts, size: i32, style: i32) -> usize {
    (0..fonts.face_count())
        .filter(|&f| fonts.face_size(f) & 0xF000 == style)
        .min_by_key(|&f| ((fonts.face_size(f) & 0x0FFF) - size).abs())
        .unwrap_or(0)
}

/// How wide `page_text` draws `text` when it is not told a width.
pub fn page_text_width(text: &str, size: i32, weight: &str) -> Option<f64> {
    let style = match weight {
        "bold" => BOLD,
        "mono" => MONO,
        "serif" => SERIF,
        "serif-bold" => SERIF | BOLD,
        _ => 0,
    };
    let fonts = web_fonts()?;
    let face = page_face(fonts, size, style);
    let drawn = fonts.face_size(face) & 0x0FFF;
    Some(fonts.face_width(face, text) as f64 * size as f64 / drawn.max(1) as f64)
}
