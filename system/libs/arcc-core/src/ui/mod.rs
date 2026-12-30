//! The declarative UI vocabulary: elements, their arguments, events and
//! attributes, attribute value types, colors and icons.
//!
//! This module is the single source of truth shared by the parser and the
//! compiler (static checks), the VM (runtime checks), the renderers and the
//! IDE (highlighting and documentation).
//!
//! Every element is a component of just UI (github.com/justapps-it/justUi),
//! the design of justOS and of the just apps: dark glass, white text, white
//! pills and joined panels. `button` is its Button, `group` its ButtonGroup
//! and CornerGroup, `card` its ModularPanel and GlassPanel, `split` its
//! Sidebar and MainContent, `item` its ListItem, `switch` its SettingRow,
//! `pill` its StatusPill, `alert` its Alert and Notice, and so on: see each
//! element's summary. Layout (`window`, `column`, `row`, `grid`, `scroll`,
//! `spacer`), text and images place them.
//!
//! ```arcscript
//! card padding: 20
//!     section "Account"
//!     item "Ticly Drive" icon: "cloud", trailing: "2 TB" -> open()
//!     switch dark text: "Tema scuro"
//!     button "Salva" icon: "save", style: "primary" -> save()
//! ```

#[allow(unused_imports)]
use crate::prelude::*;
mod color;
mod icons;

pub use color::{Color, ColorToken};

use crate::suggest::best_match;

// ---------------------------------------------------------------- elements

/// A declarative UI element. The discriminant is the bytecode encoding: new
/// elements are added at the end, and retired ones keep their number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum UiKind {
    Window = 0,
    Column = 1,
    Row = 2,
    Label = 3,
    Button = 4,
    Card = 5,
    Grid = 6,
    Scroll = 7,
    Image = 8,
    Input = 9,
    /// Retired: not a component of just UI.
    Checkbox = 10,
    Switch = 11,
    /// Retired: not a component of just UI.
    Slider = 12,
    Progress = 13,
    Spacer = 14,
    Divider = 15,
    Group = 16,
    Split = 17,
    Accordion = 18,
    Pill = 19,
    Item = 20,
    Section = 21,
    Search = 22,
    Panel = 23,
    Alert = 24,
    Spinner = 25,
    Metric = 26,
    Detail = 27,
    Tag = 28,
    Price = 29,
    Check = 30,
    Header = 31,
    User = 32,
    Empty = 33,
    Feature = 34,
    List = 35,
    Widget = 36,
    Fab = 37,
    Skeleton = 38,
    Toast = 39,
    Tabs = 40,
    Calendar = 41,
    Canvas = 42,
}

/// Type of an element's positional argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgType {
    /// Any value, shown with its display form.
    Text,
    /// A string (asset paths, input contents).
    Str,
    Bool,
    /// An `int` or a `float`.
    Number,
}

impl ArgType {
    pub fn describe(self) -> &'static str {
        match self {
            ArgType::Text => "a value",
            ArgType::Str => "a string",
            ArgType::Bool => "a bool",
            ArgType::Number => "a number",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    None,
    Optional(ArgType),
    Required(ArgType),
}

/// What the `-> handler` of an element reacts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The element takes no handler.
    None,
    /// Called with the bound arguments when clicked.
    Click,
    /// Like `Click`, but the handler is optional: without one the element
    /// is static (a list row that only shows information).
    Press,
    /// Called with the bound arguments followed by the new value. Without a
    /// handler the element is two-way bound to its argument, which must then
    /// be a global variable or an indexed element.
    Change,
}

#[derive(Debug)]
pub struct KindSpec {
    pub kind: UiKind,
    pub name: &'static str,
    pub container: bool,
    pub arg: Arg,
    pub event: Event,
    pub summary: &'static str,
    /// A retired element: what to use instead. Programs that use it do not
    /// compile, and older programs stop with this message when they show it.
    pub retired: Option<&'static str>,
}

const fn kind(kind: UiKind, name: &'static str, container: bool, arg: Arg, event: Event, summary: &'static str) -> KindSpec {
    KindSpec { kind, name, container, arg, event, summary, retired: None }
}

const fn retired(kind: UiKind, name: &'static str, arg: Arg, event: Event, instead: &'static str) -> KindSpec {
    KindSpec { kind, name, container: false, arg, event, summary: instead, retired: Some(instead) }
}

use Arg::{None as NoArg, Optional, Required};

/// Indexed by `UiKind as usize`.
pub const KINDS: [KindSpec; 43] = [
    kind(UiKind::Window, "window", true, Optional(ArgType::Text), Event::Press, "the app's window (just UI AppWindow): the content on a glass panel; its handler runs every `every` milliseconds"),
    kind(UiKind::Column, "column", true, NoArg, Event::None, "stacks children vertically"),
    kind(UiKind::Row, "row", true, NoArg, Event::None, "places children side by side"),
    kind(UiKind::Label, "label", false, Required(ArgType::Text), Event::Press, "a piece of text"),
    kind(
        UiKind::Button,
        "button",
        false,
        Required(ArgType::Text),
        Event::Click,
        "a pill button (just UI Button): `primary` white, `secondary` glass (the default), `danger` red; with an icon and no text, an IconButton",
    ),
    kind(UiKind::Card, "card", true, NoArg, Event::None, "a panel that groups related content (just UI ModularPanel, or GlassPanel with `style: \"glass\"`)"),
    kind(UiKind::Grid, "grid", true, NoArg, Event::None, "places children in a grid of `columns` columns"),
    kind(UiKind::Scroll, "scroll", true, NoArg, Event::None, "a vertically scrollable area"),
    kind(UiKind::Image, "image", false, Required(ArgType::Str), Event::None, "a PNG or JPEG image from the package assets"),
    kind(
        UiKind::Input,
        "input",
        false,
        Required(ArgType::Str),
        Event::Change,
        "a text field (just UI Input; PasswordInput with `password`, CodeInput with `digits`, in a Field with `text`)",
    ),
    retired(UiKind::Checkbox, "checkbox", Required(ArgType::Bool), Event::Change, "use `switch` (just UI SettingRow)"),
    kind(
        UiKind::Switch,
        "switch",
        false,
        Required(ArgType::Bool),
        Event::Change,
        "an on/off toggle; with `text`, a settings row with the toggle at its end (just UI SettingRow)",
    ),
    retired(UiKind::Slider, "slider", Required(ArgType::Number), Event::Change, "use a `group` of buttons or an `input`"),
    kind(
        UiKind::Progress,
        "progress",
        false,
        Required(ArgType::Number),
        Event::None,
        "a bar from 0.0 to 1.0 (just UI HealthBar); with `text`, a caption and the percentage above it (TokenBox)",
    ),
    kind(
        UiKind::Spacer,
        "spacer",
        false,
        Optional(ArgType::Number),
        Event::None,
        "`spacer 16` is a fixed gap; a bare `spacer` pushes the following elements to the end of a row (or of a column with a fixed height)",
    ),
    kind(UiKind::Divider, "divider", false, Optional(ArgType::Text), Event::None, "a thin separating line, with an optional label in the middle (just UI Divider)"),
    kind(
        UiKind::Group,
        "group",
        true,
        NoArg,
        Event::None,
        "joined buttons or panels with large outer and small inner corners; the selected button becomes a pill (just UI ButtonGroup, CornerGroup)",
    ),
    kind(
        UiKind::Split,
        "split",
        true,
        NoArg,
        Event::None,
        "places children side by side as joined glass panels: the first is the sidebar, the others the content (just UI Sidebar and MainContent); a child's `width` fixes its panel",
    ),
    kind(UiKind::Accordion, "accordion", true, Required(ArgType::Text), Event::None, "a list row that shows or hides its children when clicked (just UI ListItem)"),
    kind(UiKind::Pill, "pill", false, Required(ArgType::Text), Event::None, "a small status label, green when `active` (just UI StatusPill)"),
    kind(
        UiKind::Item,
        "item",
        false,
        Required(ArgType::Text),
        Event::Press,
        "a list row with icon, title, description and trailing text; clickable with `-> handler` (just UI ListItem)",
    ),
    kind(UiKind::Section, "section", false, Required(ArgType::Text), Event::None, "an uppercase section title (just UI DrawerSectionTitle)"),
    kind(UiKind::Search, "search", false, Required(ArgType::Str), Event::Change, "a search field with a magnifier (just UI SearchBar)"),
    kind(
        UiKind::Panel,
        "panel",
        true,
        Required(ArgType::Text),
        Event::Click,
        "a side panel to view or edit content: docked at the right of the `window`, a bottom sheet on narrow windows; the handler closes it (just UI SidePanel)",
    ),
    kind(
        UiKind::Alert,
        "alert",
        false,
        Required(ArgType::Text),
        Event::None,
        "a message in a box with an icon: red by default (just UI Alert), or with the `tone` \"success\", \"warning\", \"info\" (Notice)",
    ),
    kind(UiKind::Spinner, "spinner", false, Optional(ArgType::Text), Event::None, "a turning ring while something loads, with an optional caption (just UI Spinner)"),
    kind(
        UiKind::Metric,
        "metric",
        false,
        Required(ArgType::Text),
        Event::None,
        "a large value with its caption `text` above and `description` below (just UI Metric)",
    ),
    kind(UiKind::Detail, "detail", false, Required(ArgType::Text), Event::None, "a label and its value (`trailing`) on a line (just UI DetailRow)"),
    kind(UiKind::Tag, "tag", false, Required(ArgType::Text), Event::None, "a small label next to a title, in a `tone` (just UI Tag)"),
    kind(UiKind::Price, "price", false, Required(ArgType::Text), Event::None, "a price in large type, with the period as `description` (just UI Price)"),
    kind(UiKind::Check, "check", false, Required(ArgType::Text), Event::None, "a line with a check mark, for lists of features (just UI CheckList)"),
    kind(
        UiKind::Header,
        "header",
        true,
        Required(ArgType::Text),
        Event::Press,
        "the title of a view with its `description`; children are its actions at the right; a handler adds a back button (just UI ViewHeader; FormHeader, PanelHero, ProfileHero with `style`)",
    ),
    kind(
        UiKind::User,
        "user",
        false,
        Required(ArgType::Text),
        Event::Press,
        "a person with the initial as avatar, the name and `description` (just UI SidebarUser, AccountChip); a handler adds the `trailing` button",
    ),
    kind(UiKind::Empty, "empty", false, Required(ArgType::Text), Event::None, "what an empty list shows: icon, title and `description` (just UI ListEmpty, OverviewEmptyState)"),
    kind(UiKind::Feature, "feature", false, Required(ArgType::Text), Event::None, "an icon in a tile, a title and a `description` (just UI FeatureRow)"),
    kind(
        UiKind::List,
        "list",
        true,
        NoArg,
        Event::None,
        "items and accordions joined in a stack with large outer and small inner corners (just UI List; `style: \"compact\"` for search results)",
    ),
    kind(UiKind::Widget, "widget", true, Optional(ArgType::Text), Event::Press, "a rounded square tile with a title and content (just UI WidgetTile)"),
    kind(UiKind::Fab, "fab", false, Optional(ArgType::Text), Event::Click, "the round action button at the bottom right of the window (just UI Fab)"),
    kind(UiKind::Skeleton, "skeleton", false, Optional(ArgType::Number), Event::None, "placeholder rows while data arrives, 5 or the number given (just UI SkeletonList)"),
    kind(
        UiKind::Toast,
        "toast",
        false,
        Required(ArgType::Text),
        Event::Press,
        "a short message floating at the bottom of the window while shown; a handler adds the `trailing` action (just UI toast, UndoToast)",
    ),
    kind(UiKind::Tabs, "tabs", true, NoArg, Event::None, "a bar of tabs: its buttons, with icon and text; the selected one is open (just UI TabBar)"),
    kind(
        UiKind::Calendar,
        "calendar",
        false,
        Required(ArgType::Str),
        Event::Change,
        "a month to pick a day from: the value is the day, \"2026-12-07\" (just UI CalendarHeader and MonthGrid)",
    ),
    kind(UiKind::Canvas, "canvas", true, NoArg, Event::None, "a surface where each child is placed at its own `x`, `y` (a `column` with `fill` is a rectangle)"),
];

impl UiKind {
    pub const ALL: [UiKind; 43] = {
        let mut all = [UiKind::Window; 43];
        let mut i = 0;
        while i < KINDS.len() {
            all[i] = KINDS[i].kind;
            i += 1;
        }
        all
    };

    #[inline]
    pub fn spec(self) -> &'static KindSpec {
        &KINDS[self as usize]
    }

    pub fn from_u8(v: u8) -> Option<UiKind> {
        KINDS.get(v as usize).map(|s| s.kind)
    }

    /// The element of this name, retired ones included (the compiler
    /// explains what replaces them).
    pub fn from_name(name: &str) -> Option<UiKind> {
        KINDS.iter().find(|s| s.name == name).map(|s| s.kind)
    }

    #[inline]
    pub fn name(self) -> &'static str {
        self.spec().name
    }

    #[inline]
    pub fn is_container(self) -> bool {
        self.spec().container
    }

    #[inline]
    pub fn arg(self) -> Arg {
        self.spec().arg
    }

    #[inline]
    pub fn event(self) -> Event {
        self.spec().event
    }

    /// What replaces a retired element.
    #[inline]
    pub fn retired(self) -> Option<&'static str> {
        self.spec().retired
    }

    /// Error message for a retired element.
    pub fn retired_message(self) -> Option<String> {
        self.retired().map(|instead| format!("`{}` is not a component of just UI: {instead}", self.name()))
    }

    /// The elements a program can use.
    pub fn available() -> impl Iterator<Item = UiKind> {
        UiKind::ALL.into_iter().filter(|k| k.retired().is_none())
    }

    /// Attributes accepted by this element.
    pub fn attrs(self) -> impl Iterator<Item = Attr> {
        Attr::ALL.into_iter().filter(move |a| a.applies_to(self))
    }

    /// The containers that existed in format version 1 (`UiOpen` operand).
    pub fn is_legacy_container(self) -> bool {
        matches!(self, UiKind::Window | UiKind::Column | UiKind::Row)
    }
}

// -------------------------------------------------------------- attributes

/// An element attribute such as `padding: 16`. The discriminant is the
/// bytecode encoding: new attributes are added at the end, and retired ones
/// keep their number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Attr {
    Width = 0,
    Height = 1,
    Padding = 2,
    Gap = 3,
    Align = 4,
    Fill = 5,
    Radius = 6,
    Border = 7,
    BorderWidth = 8,
    /// Retired: just UI gives every component its own shadow.
    Elevation = 9,
    Style = 10,
    Size = 11,
    Color = 12,
    Weight = 13,
    Italic = 14,
    Mono = 15,
    Wrap = 16,
    Icon = 17,
    Selected = 18,
    Enabled = 19,
    Tooltip = 20,
    Placeholder = 21,
    Password = 22,
    Lines = 23,
    /// Retired with `slider`.
    Min = 24,
    /// Retired with `slider`.
    Max = 25,
    /// Retired with `slider`.
    Step = 26,
    Text = 27,
    Columns = 28,
    /// Retired: just UI has one look, the dark glass.
    Theme = 29,
    Accent = 30,
    Tint = 31,
    Stretch = 32,
    Open = 33,
    Description = 34,
    Trailing = 35,
    Active = 36,
    Direction = 37,
    Tone = 38,
    Digits = 39,
    Every = 40,
    Enter = 41,
    X = 42,
    Y = 43,
    Fit = 44,
    Serif = 45,
}

/// Value type of an attribute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AttrType {
    /// A finite number in `min..=max`.
    Number {
        min: f64,
        max: f64,
    },
    /// An `int` in `min..=max`.
    Integer {
        min: i64,
        max: i64,
    },
    Bool,
    /// A color string: `#rrggbb`, `#rrggbbaa` or a color of just UI.
    Color,
    /// Any value, shown with its display form.
    Text,
    /// One of a fixed set of strings.
    Choice(&'static [&'static str]),
    /// The name of a Lucide icon, such as `"house"`.
    Icon,
}

#[derive(Debug)]
pub struct AttrSpec {
    pub attr: Attr,
    pub name: &'static str,
    pub ty: AttrType,
    /// Bit `k` is set when the attribute applies to `UiKind` `k`.
    kinds: u64,
    pub summary: &'static str,
    /// A retired attribute: why. Programs that use it do not compile, and
    /// older programs stop with this message when they set it.
    pub retired: Option<&'static str>,
}

const fn kinds(list: &[UiKind]) -> u64 {
    let mut bits = 0;
    let mut i = 0;
    while i < list.len() {
        bits |= 1 << list[i] as u64;
        i += 1;
    }
    bits
}

const fn attr(attr: Attr, name: &'static str, ty: AttrType, kinds: u64, summary: &'static str) -> AttrSpec {
    AttrSpec { attr, name, ty, kinds, summary, retired: None }
}

const fn retired_attr(attr: Attr, name: &'static str, ty: AttrType, why: &'static str) -> AttrSpec {
    AttrSpec { attr, name, ty, kinds: 0, summary: why, retired: Some(why) }
}

use UiKind as K;

const CONTAINERS: u64 = kinds(&[
    K::Canvas,
    K::Window,
    K::Column,
    K::Row,
    K::Card,
    K::Grid,
    K::Scroll,
    K::Group,
    K::Split,
    K::Accordion,
    K::Panel,
    K::Header,
    K::List,
    K::Widget,
    K::Tabs,
]);
/// Elements that are a box of their own, which a `width` sizes.
const BOXES: u64 = kinds(&[
    K::Label,
    K::Button,
    K::Image,
    K::Input,
    K::Progress,
    K::Search,
    K::Item,
    K::Alert,
    K::Detail,
    K::User,
    K::Empty,
    K::Feature,
    K::Calendar,
    K::Skeleton,
]);
const LENGTH: AttrType = AttrType::Number { min: 0.0, max: 100_000.0 };
const SPACING: AttrType = AttrType::Number { min: 0.0, max: 1_000.0 };
const ANY_NUMBER: AttrType = AttrType::Number { min: f64::MIN, max: f64::MAX };

/// Button variants of just UI: `primary` (white pill), `secondary` (glass,
/// the default) and `danger`.
pub const STYLES: &[&str] = &["primary", "secondary", "danger"];
/// Card variants: `modular` (ModularPanel, the default) and `glass` (GlassPanel).
pub const CARD_STYLES: &[&str] = &["modular", "glass"];
/// Header variants: `view` (ViewHeader, the default), `form` (FormHeader),
/// `hero` (PanelHero) and `profile` (ProfileHero).
pub const HEADER_STYLES: &[&str] = &["view", "form", "hero", "profile"];
/// List variants: `stack` (the default) and `compact` (search results).
pub const LIST_STYLES: &[&str] = &["stack", "compact"];
/// Tones of alerts, tags and toasts.
pub const TONES: &[&str] = &["neutral", "info", "success", "warning", "danger"];
pub const DIRECTIONS: &[&str] = &["column", "row"];
pub const ALIGNMENTS: &[&str] = &["start", "center", "end"];
pub const WEIGHTS: &[&str] = &["regular", "medium", "bold"];

/// The `style` choices of an element.
pub fn styles_of(kind: UiKind) -> &'static [&'static str] {
    match kind {
        UiKind::Card => CARD_STYLES,
        UiKind::Header => HEADER_STYLES,
        UiKind::List => LIST_STYLES,
        _ => STYLES,
    }
}

/// Indexed by `Attr as usize`.
pub const ATTRS: [AttrSpec; 46] = [
    attr(Attr::Width, "width", LENGTH, CONTAINERS | BOXES, "fixed width in points (initial width for `window`)"),
    attr(
        Attr::Height,
        "height",
        LENGTH,
        kinds(&[
            K::Window,
            K::Canvas,
            K::Column,
            K::Row,
            K::Card,
            K::Scroll,
            K::Button,
            K::Image,
            K::Input,
            K::Progress,
            K::Split,
            K::Widget,
        ]),
        "fixed height in points (maximum height for `scroll`, initial height for `window`)",
    ),
    attr(Attr::Padding, "padding", SPACING, CONTAINERS | kinds(&[K::Button]), "space between the border and the content"),
    attr(Attr::Gap, "gap", SPACING, CONTAINERS, "space between children"),
    attr(
        Attr::Align,
        "align",
        AttrType::Choice(ALIGNMENTS),
        kinds(&[K::Window, K::Column, K::Row, K::Card, K::Scroll, K::Accordion, K::Widget]),
        "cross-axis alignment of the children",
    ),
    attr(Attr::Fill, "fill", AttrType::Color, CONTAINERS | kinds(&[K::Button, K::Input]), "background color"),
    attr(
        Attr::Radius,
        "radius",
        SPACING,
        kinds(&[K::Column, K::Row, K::Card, K::Button, K::Image, K::Input, K::Progress, K::Group, K::Split, K::List]),
        "corner radius (outer corners for `group`, `list` and `split`)",
    ),
    attr(
        Attr::Border,
        "border",
        AttrType::Color,
        kinds(&[K::Column, K::Row, K::Card, K::Button, K::Input, K::Image, K::Group, K::Split]),
        "border color",
    ),
    attr(
        Attr::BorderWidth,
        "border_width",
        AttrType::Number { min: 0.0, max: 100.0 },
        kinds(&[K::Column, K::Row, K::Card, K::Button, K::Input, K::Image, K::Group, K::Split]),
        "border thickness (1 by default)",
    ),
    retired_attr(Attr::Elevation, "elevation", AttrType::Integer { min: 0, max: 5 }, "just UI gives every component its own shadow"),
    attr(Attr::Style, "style", AttrType::Choice(STYLES), kinds(&[K::Button, K::Card, K::Header, K::List]), "visual variant"),
    attr(Attr::Size, "size", AttrType::Number { min: 4.0, max: 512.0 }, kinds(&[K::Label, K::Button, K::Input, K::Search]), "font size"),
    attr(
        Attr::Color,
        "color",
        AttrType::Color,
        kinds(&[K::Label, K::Button, K::Input, K::Switch, K::Progress, K::Divider, K::Section, K::Metric]),
        "foreground color",
    ),
    attr(Attr::Weight, "weight", AttrType::Choice(WEIGHTS), kinds(&[K::Label, K::Button]), "font weight"),
    attr(Attr::Italic, "italic", AttrType::Bool, kinds(&[K::Label]), "italic text"),
    attr(Attr::Mono, "mono", AttrType::Bool, kinds(&[K::Label, K::Input]), "monospaced font"),
    attr(
        Attr::Wrap,
        "wrap",
        AttrType::Bool,
        kinds(&[K::Row, K::Label]),
        "wrap long text (on by default on a label); on a row, continue on the next line (off by default)",
    ),
    attr(
        Attr::Icon,
        "icon",
        AttrType::Icon,
        kinds(&[
            K::Label,
            K::Button,
            K::Input,
            K::Accordion,
            K::Item,
            K::Pill,
            K::Panel,
            K::Search,
            K::Alert,
            K::Header,
            K::Empty,
            K::Feature,
            K::Widget,
            K::Fab,
            K::Toast,
            K::Tag,
            K::Progress,
        ]),
        "Lucide icon shown before the text",
    ),
    attr(
        Attr::Selected,
        "selected",
        AttrType::Bool,
        kinds(&[K::Button]),
        "highlights the button: in a `group` or `tabs` it becomes the active one",
    ),
    attr(
        Attr::Enabled,
        "enabled",
        AttrType::Bool,
        kinds(&[K::Button, K::Input, K::Switch, K::Search, K::Item, K::User, K::Fab, K::Calendar, K::Widget]),
        "false greys the element out and ignores input",
    ),
    attr(
        Attr::Tooltip,
        "tooltip",
        AttrType::Text,
        kinds(&[K::Label, K::Button, K::Image, K::Input, K::Switch, K::Progress, K::Search, K::Item, K::Pill, K::Tag, K::Fab, K::User]),
        "text shown when hovering",
    ),
    attr(Attr::Placeholder, "placeholder", AttrType::Text, kinds(&[K::Input, K::Search]), "hint shown while the field is empty"),
    attr(
        Attr::Password,
        "password",
        AttrType::Bool,
        kinds(&[K::Input]),
        "hide the typed characters, with an eye to show them (just UI PasswordInput)",
    ),
    attr(Attr::Lines, "lines", AttrType::Integer { min: 1, max: 1_000 }, kinds(&[K::Input]), "visible lines; more than 1 allows newlines"),
    retired_attr(Attr::Min, "min", ANY_NUMBER, "it belonged to `slider`, which is not a component of just UI"),
    retired_attr(Attr::Max, "max", ANY_NUMBER, "it belonged to `slider`, which is not a component of just UI"),
    retired_attr(
        Attr::Step,
        "step",
        AttrType::Number { min: 0.0, max: f64::MAX },
        "it belonged to `slider`, which is not a component of just UI",
    ),
    attr(
        Attr::Text,
        "text",
        AttrType::Text,
        kinds(&[K::Switch, K::Progress, K::Metric, K::Input]),
        "caption: the title of a `switch` row, above a `progress` or a `metric`, the label of an `input` (just UI Field)",
    ),
    attr(Attr::Columns, "columns", AttrType::Integer { min: 1, max: 64 }, kinds(&[K::Grid]), "number of columns (2 by default)"),
    retired_attr(Attr::Theme, "theme", AttrType::Choice(&["just"]), "just UI has one look, the dark glass"),
    attr(Attr::Accent, "accent", AttrType::Color, kinds(&[K::Window]), "accent color of the window: toggles, bars and the selected day"),
    attr(Attr::Tint, "tint", AttrType::Color, kinds(&[K::Image]), "multiplies the image colors"),
    attr(
        Attr::Stretch,
        "stretch",
        AttrType::Bool,
        kinds(&[
            K::Canvas,
            K::Column,
            K::Row,
            K::Card,
            K::Scroll,
            K::Button,
            K::Image,
            K::Input,
            K::Progress,
            K::Group,
            K::Split,
            K::Search,
            K::List,
            K::Tabs,
        ]),
        "fill the available width (a `canvas`: at least the visible height)",
    ),
    attr(
        Attr::Open,
        "open",
        AttrType::Bool,
        kinds(&[K::Accordion, K::Panel]),
        "whether the accordion starts open (false by default); whether the panel is shown",
    ),
    attr(
        Attr::Description,
        "description",
        AttrType::Text,
        kinds(&[K::Item, K::Panel, K::Alert, K::Metric, K::Price, K::Header, K::User, K::Empty, K::Feature, K::Input, K::Switch]),
        "second line under the title (the period of a `price`, the hint under an `input`, the subtitle of a `switch` row)",
    ),
    attr(
        Attr::Trailing,
        "trailing",
        AttrType::Text,
        kinds(&[K::Item, K::Accordion, K::Section, K::Detail, K::User, K::Toast]),
        "short text at the right end of the row (the value of a `detail`, the button of a `user` or `toast`)",
    ),
    attr(
        Attr::Active,
        "active",
        AttrType::Bool,
        kinds(&[K::Pill, K::Item, K::Check, K::Header]),
        "green status pill; highlighted list row; a check that is not ticked with false; the online dot of a profile",
    ),
    attr(
        Attr::Direction,
        "direction",
        AttrType::Choice(DIRECTIONS),
        kinds(&[K::Group]),
        "\"column\" (default) stacks the segments, \"row\" places them side by side",
    ),
    attr(
        Attr::Tone,
        "tone",
        AttrType::Choice(TONES),
        kinds(&[K::Alert, K::Tag, K::Toast]),
        "\"neutral\", \"info\", \"success\", \"warning\" or \"danger\" (an alert is \"danger\" by default, a tag \"neutral\")",
    ),
    attr(
        Attr::Digits,
        "digits",
        AttrType::Integer { min: 4, max: 8 },
        kinds(&[K::Input]),
        "a code of this many digits in boxes (just UI CodeInput)",
    ),
    attr(
        Attr::Every,
        "every",
        AttrType::Number { min: 0.0, max: 3_600_000.0 },
        kinds(&[K::Window]),
        "calls the window's `->` handler every this many milliseconds (0: never): a clock, a metronome, a timer",
    ),
    attr(
        Attr::Enter,
        "enter",
        AttrType::Bool,
        kinds(&[K::Button]),
        "pressing Enter in a field of the same row, or of the nearest container around both, clicks this button",
    ),
    attr(Attr::X, "x", LENGTH, kinds(&[K::Label, K::Column, K::Image, K::Button, K::Input]), "distance from the left of the `canvas`"),
    attr(Attr::Y, "y", LENGTH, kinds(&[K::Label, K::Column, K::Image, K::Button, K::Input]), "distance from the top of the `canvas`"),
    attr(
        Attr::Fit,
        "fit",
        AttrType::Choice(&["cover", "contain"]),
        kinds(&[K::Image]),
        "with width and height: crop to fill the box (default) or show the whole picture inside it",
    ),
    attr(Attr::Serif, "serif", AttrType::Bool, kinds(&[K::Label]), "serif font, regular or bold"),
];

/// A value about to be assigned to an attribute, independent of the VM's
/// value representation (also used for compile-time literal checks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RawValue<'a> {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(&'a str),
    /// A value of another type; carries the type name for messages.
    Other(&'static str),
}

impl RawValue<'_> {
    fn type_name(&self) -> &'static str {
        match self {
            RawValue::Int(_) => "int",
            RawValue::Float(_) => "float",
            RawValue::Bool(_) => "bool",
            RawValue::Str(_) => "string",
            RawValue::Other(t) => t,
        }
    }
}

/// A checked attribute value.
#[derive(Clone, Debug, PartialEq)]
pub enum AttrValue {
    Number(f64),
    Bool(bool),
    Color(Color),
    Text(String),
    Choice(&'static str),
    Icon(char),
}

impl Attr {
    pub const ALL: [Attr; 46] = {
        let mut all = [Attr::Width; 46];
        let mut i = 0;
        while i < ATTRS.len() {
            all[i] = ATTRS[i].attr;
            i += 1;
        }
        all
    };

    #[inline]
    pub fn spec(self) -> &'static AttrSpec {
        &ATTRS[self as usize]
    }

    pub fn from_u8(v: u8) -> Option<Attr> {
        ATTRS.get(v as usize).map(|s| s.attr)
    }

    pub fn from_name(name: &str) -> Option<Attr> {
        ATTRS.iter().find(|s| s.name == name).map(|s| s.attr)
    }

    #[inline]
    pub fn name(self) -> &'static str {
        self.spec().name
    }

    #[inline]
    pub fn applies_to(self, kind: UiKind) -> bool {
        self.spec().kinds & (1 << kind as u64) != 0
    }

    /// Why a retired attribute is gone.
    #[inline]
    pub fn retired(self) -> Option<&'static str> {
        self.spec().retired
    }

    /// Error message for a retired attribute.
    pub fn retired_message(self) -> Option<String> {
        self.retired().map(|why| format!("`{}` is no longer available: {why}", self.name()))
    }

    /// Closest attribute name, for "did you mean" hints.
    pub fn suggest(name: &str) -> Option<&'static str> {
        best_match(name, ATTRS.iter().filter(|s| s.retired.is_none()).map(|s| s.name))
    }

    /// Error message for an attribute that `kind` does not accept.
    pub fn not_applicable(self, kind: UiKind) -> String {
        format!("`{}` has no attribute `{}`", kind.name(), self.name())
    }

    /// Type-check `value` for this attribute on `kind`.
    pub fn coerce(self, kind: UiKind, value: RawValue<'_>) -> Result<AttrValue, String> {
        let name = self.name();
        let mismatch = |expected: &str| format!("`{name}` expects {expected}, found {}", value.type_name());
        match self.spec().ty {
            AttrType::Number { min, max } => {
                let v = match value {
                    RawValue::Int(i) => i as f64,
                    RawValue::Float(f) => f,
                    _ => return Err(mismatch("a number")),
                };
                if !v.is_finite() {
                    return Err(format!("`{name}` must be a finite number, found {v}"));
                }
                if v < min || v > max {
                    return Err(format!("`{name}` must be between {} and {}, found {v}", fmt_bound(min), fmt_bound(max)));
                }
                Ok(AttrValue::Number(v))
            }
            AttrType::Integer { min, max } => match value {
                RawValue::Int(i) if (min..=max).contains(&i) => Ok(AttrValue::Number(i as f64)),
                RawValue::Int(i) => Err(format!("`{name}` must be between {min} and {max}, found {i}")),
                _ => Err(mismatch("an int")),
            },
            AttrType::Bool => match value {
                RawValue::Bool(b) => Ok(AttrValue::Bool(b)),
                _ => Err(mismatch("a bool")),
            },
            AttrType::Color => {
                let RawValue::Str(s) = value else { return Err(mismatch("a color string such as \"#8652ff\" or \"accent\"")) };
                let color = Color::parse(s).map_err(|e| format!("`{name}`: {e}"))?;
                if self == Attr::Accent && !matches!(color, Color::Rgba(_)) {
                    return Err(format!("`{name}` must be a literal color such as \"#8652ff\", not a color of just UI"));
                }
                Ok(AttrValue::Color(color))
            }
            AttrType::Text => Ok(AttrValue::Text(match value {
                RawValue::Int(i) => i.to_string(),
                RawValue::Float(f) => f.to_string(),
                RawValue::Bool(b) => b.to_string(),
                RawValue::Str(s) => s.to_owned(),
                RawValue::Other(t) => return Err(format!("`{name}` cannot display a value of type {t}")),
            })),
            AttrType::Choice(choices) => {
                let choices = if self == Attr::Style { styles_of(kind) } else { choices };
                let RawValue::Str(s) = value else { return Err(mismatch(&format!("one of {}", quoted_list(choices)))) };
                match choices.iter().find(|c| **c == s) {
                    Some(c) => Ok(AttrValue::Choice(c)),
                    None => Err(format!("invalid `{name}` {s:?} for `{}`: expected one of {}", kind.name(), quoted_list(choices))),
                }
            }
            AttrType::Icon => {
                let RawValue::Str(s) = value else { return Err(mismatch("an icon name such as \"house\"")) };
                icon(s).map(AttrValue::Icon).ok_or_else(|| {
                    let mut msg = format!("unknown icon {s:?}");
                    if let Some(similar) = suggest_icon(s) {
                        msg.push_str(&format!(" (did you mean {similar:?}?)"));
                    }
                    msg
                })
            }
        }
    }
}

fn fmt_bound(v: f64) -> String {
    if v % 1.0 == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        v.to_string()
    }
}

fn quoted_list(items: &[&str]) -> String {
    items.iter().map(|s| format!("{s:?}")).collect::<Vec<_>>().join(", ")
}

// ------------------------------------------------------------------- icons

/// Codepoint of a Lucide icon in the bundled icon font. Names are Lucide's,
/// such as `"house"` or `"chevron-right"`; `_` may stand for `-`.
pub fn icon(name: &str) -> Option<char> {
    let find = |name: &str| icons::ICONS.binary_search_by(|(n, _)| (*n).cmp(name)).ok().map(|i| icons::ICONS[i].1);
    if name.contains('_') {
        find(&name.replace('_', "-"))
    } else {
        find(name)
    }
}

/// All icon names, sorted.
pub fn icon_names() -> impl Iterator<Item = &'static str> {
    icons::ICONS.iter().map(|(n, _)| *n)
}

fn suggest_icon(name: &str) -> Option<&'static str> {
    best_match(&name.replace('_', "-"), icon_names())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_indexed_by_discriminant() {
        for (i, s) in KINDS.iter().enumerate() {
            assert_eq!(s.kind as usize, i, "{}", s.name);
            assert_eq!(UiKind::from_name(s.name), Some(s.kind));
        }
        for (i, s) in ATTRS.iter().enumerate() {
            assert_eq!(s.attr as usize, i, "{}", s.name);
            assert_eq!(Attr::from_name(s.name), Some(s.attr));
            assert_eq!(s.kinds == 0, s.retired.is_some(), "`{}`: only retired attributes apply to nothing", s.name);
            assert!(s.kinds & UiKind::ALL.iter().filter(|k| k.retired().is_some()).fold(0, |m, k| m | 1 << *k as u64) == 0);
        }
        // An element name never doubles as an attribute name: `name:` at the
        // start of a line is always an attribute.
        for s in &KINDS {
            assert!(Attr::from_name(s.name).is_none(), "{}", s.name);
        }
        assert!(UiKind::from_u8(KINDS.len() as u8).is_none() && Attr::from_u8(ATTRS.len() as u8).is_none());
        assert_eq!(UiKind::available().count(), KINDS.len() - 2);
    }

    #[test]
    fn retired_vocabulary_explains_itself() {
        assert_eq!(
            UiKind::Checkbox.retired_message().unwrap(),
            "`checkbox` is not a component of just UI: use `switch` (just UI SettingRow)"
        );
        assert!(UiKind::Slider.retired().is_some() && UiKind::Button.retired().is_none());
        assert!(Attr::Theme.retired_message().unwrap().contains("dark glass"));
        assert!(Attr::Elevation.retired().is_some() && Attr::Min.retired().is_some());
        assert!(UiKind::Card.attrs().all(|a| a.retired().is_none()));
        assert_eq!(Attr::suggest("elevatio"), None);
    }

    #[test]
    fn icons_are_lucide() {
        assert!(icons::ICONS.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(icon("house"), Some('\u{e0f5}'));
        // Aliases of renamed icons, and `_` for `-`.
        assert_eq!(icon("home"), icon("house"));
        assert_eq!(icon("chevron_right"), icon("chevron-right"));
        assert_eq!(icon("no_such_icon"), None);
        // The icons the renderers draw on their own.
        for name in [
            "search",
            "lock",
            "eye",
            "eye-off",
            "arrow-left",
            "plus",
            "minus",
            "check",
            "image-off",
            "chevron-left",
            "chevron-right",
            "circle-alert",
            "circle-check",
            "triangle-alert",
            "info",
        ] {
            assert!(icon(name).is_some(), "{name}");
        }
        let err = Attr::Icon.coerce(UiKind::Button, RawValue::Str("hous")).unwrap_err();
        assert!(err.contains("did you mean"), "{err}");
    }

    #[test]
    fn coercion_checks_types_and_ranges() {
        let b = UiKind::Button;
        assert_eq!(Attr::Padding.coerce(b, RawValue::Int(8)), Ok(AttrValue::Number(8.0)));
        assert!(Attr::Padding.coerce(b, RawValue::Int(-1)).unwrap_err().contains("between 0 and 1000"));
        assert!(Attr::Padding.coerce(b, RawValue::Str("8")).unwrap_err().contains("expects a number, found string"));
        assert!(Attr::Digits.coerce(UiKind::Input, RawValue::Float(1.5)).unwrap_err().contains("expects an int"));
        assert_eq!(Attr::Style.coerce(b, RawValue::Str("danger")), Ok(AttrValue::Choice("danger")));
        // Material's variants are gone.
        assert!(Attr::Style.coerce(b, RawValue::Str("tonal")).unwrap_err().contains("\"primary\", \"secondary\", \"danger\""));
        assert!(Attr::Style.coerce(UiKind::Card, RawValue::Str("outlined")).is_err());
        assert_eq!(Attr::Style.coerce(UiKind::Header, RawValue::Str("profile")), Ok(AttrValue::Choice("profile")));
        assert_eq!(Attr::Style.coerce(UiKind::List, RawValue::Str("compact")), Ok(AttrValue::Choice("compact")));
        assert_eq!(Attr::Tone.coerce(UiKind::Alert, RawValue::Str("success")), Ok(AttrValue::Choice("success")));
        assert_eq!(Attr::Tooltip.coerce(b, RawValue::Int(3)), Ok(AttrValue::Text("3".into())));
        assert!(Attr::Accent.coerce(UiKind::Window, RawValue::Str("accent")).is_err());
        assert!(Attr::Accent.coerce(UiKind::Window, RawValue::Str("#8652ff")).is_ok());
        assert!(Attr::Fill.coerce(b, RawValue::Str("primary")).is_err());
        assert!(Attr::Fill.coerce(b, RawValue::Str("sucess")).unwrap_err().contains("success"));
        assert!(Attr::Width.coerce(b, RawValue::Float(f64::NAN)).is_err());
    }

    #[test]
    fn applicability() {
        assert!(Attr::Placeholder.applies_to(UiKind::Input));
        assert!(!Attr::Placeholder.applies_to(UiKind::Label));
        assert!(Attr::Tone.applies_to(UiKind::Toast) && Attr::Width.applies_to(UiKind::Calendar));
        assert!(UiKind::Card.attrs().any(|a| a == Attr::Padding));
        assert_eq!(Attr::suggest("paddin"), Some("padding"));
    }
}
