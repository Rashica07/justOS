//! The computed style of an element, and how declarations change it.

use crate::css::{Atom, Atoms, Decl};
use crate::value::{self, color, len, num, split, words, Len, Units, CLEAR, CURRENT, ZERO};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

macro_rules! props {
    ($($id:ident $name:literal $(, $also:literal)*;)*) => {
        /// One step of a `filter`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fx {
    Blur(f32),
    Bright(f32),
    Contrast(f32),
    Saturate(f32),
    Sepia(f32),
    Invert(f32),
    Hue(f32),
    Opacity(f32),
    Shadow(Shadow),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Prop { Custom, $($id,)* }
        impl Prop {
            pub fn name(self) -> &'static str {
                match self { Prop::Custom => "", $(Prop::$id => $name,)* }
            }
        }
        static BY_NAME: &[(&str, Prop)] = &[$(($name, Prop::$id), $(($also, Prop::$id),)*)*];
    };
}

props! {
    All "all";
    Color "color"; FontSize "font-size"; FontWeight "font-weight"; FontStyle "font-style"; FontFamily "font-family"; Font "font"; FontVariations "font-variation-settings";
    LineHeight "line-height"; TextAlign "text-align"; TextIndent "text-indent"; TextTransform "text-transform";
    WhiteSpace "white-space"; TextWrap "text-wrap", "text-wrap-mode", "text-wrap-style"; LetterSpacing "letter-spacing"; WordSpacing "word-spacing";
    OverflowWrap "overflow-wrap", "word-wrap"; WordBreak "word-break"; Hyphens "hyphens", "line-break"; ListStyle "list-style"; ListStyleType "list-style-type"; ListStylePosition "list-style-position";
    Visibility "visibility"; Cursor "cursor"; TextShadow "text-shadow"; BorderCollapse "border-collapse"; BorderSpacing "border-spacing";
    Direction "direction"; PointerEvents "pointer-events"; TextDecoration "text-decoration"; TextDecorationLine "text-decoration-line";
    TextDecorationColor "text-decoration-color"; TextDecorationStyle "text-decoration-style"; TextFillColor "-webkit-text-fill-color";
    Display "display"; Position "position"; Float "float"; Clear "clear"; BoxSizing "box-sizing", "-webkit-box-sizing", "-moz-box-sizing";
    Width "width", "inline-size"; Height "height", "block-size"; MinWidth "min-width", "min-inline-size"; MinHeight "min-height", "min-block-size";
    MaxWidth "max-width", "max-inline-size"; MaxHeight "max-height", "max-block-size";
    Margin "margin"; MarginTop "margin-top", "margin-block-start"; MarginRight "margin-right", "margin-inline-end"; MarginBottom "margin-bottom", "margin-block-end"; MarginLeft "margin-left", "margin-inline-start";
    MarginInline "margin-inline"; MarginBlock "margin-block";
    Padding "padding"; PaddingTop "padding-top", "padding-block-start"; PaddingRight "padding-right", "padding-inline-end"; PaddingBottom "padding-bottom", "padding-block-end"; PaddingLeft "padding-left", "padding-inline-start";
    PaddingInline "padding-inline"; PaddingBlock "padding-block";
    Inset "inset"; Top "top", "inset-block-start"; Right "right", "inset-inline-end"; Bottom "bottom", "inset-block-end"; Left "left", "inset-inline-start"; InsetInline "inset-inline"; InsetBlock "inset-block";
    Border "border"; BorderTop "border-top", "border-block-start"; BorderRight "border-right", "border-inline-end"; BorderBottom "border-bottom", "border-block-end"; BorderLeft "border-left", "border-inline-start";
    BorderInline "border-inline"; BorderBlock "border-block";
    BorderWidth "border-width"; BorderStyle "border-style"; BorderColor "border-color";
    BorderTopWidth "border-top-width", "border-block-start-width"; BorderRightWidth "border-right-width", "border-inline-end-width"; BorderBottomWidth "border-bottom-width", "border-block-end-width"; BorderLeftWidth "border-left-width", "border-inline-start-width";
    BorderTopStyle "border-top-style", "border-block-start-style"; BorderRightStyle "border-right-style", "border-inline-end-style"; BorderBottomStyle "border-bottom-style", "border-block-end-style"; BorderLeftStyle "border-left-style", "border-inline-start-style";
    BorderTopColor "border-top-color", "border-block-start-color"; BorderRightColor "border-right-color", "border-inline-end-color"; BorderBottomColor "border-bottom-color", "border-block-end-color"; BorderLeftColor "border-left-color", "border-inline-start-color";
    BorderInlineWidth "border-inline-width"; BorderBlockWidth "border-block-width"; BorderInlineStyle "border-inline-style"; BorderBlockStyle "border-block-style"; BorderInlineColor "border-inline-color"; BorderBlockColor "border-block-color";
    BorderRadius "border-radius", "-webkit-border-radius"; RadiusTopLeft "border-top-left-radius", "border-start-start-radius"; RadiusTopRight "border-top-right-radius", "border-start-end-radius";
    RadiusBottomRight "border-bottom-right-radius", "border-end-end-radius"; RadiusBottomLeft "border-bottom-left-radius", "border-end-start-radius";
    Outline "outline"; OutlineWidth "outline-width"; OutlineStyle "outline-style"; OutlineColor "outline-color"; OutlineOffset "outline-offset";
    Overflow "overflow"; OverflowX "overflow-x", "overflow-inline"; OverflowY "overflow-y", "overflow-block"; ZIndex "z-index"; Opacity "opacity"; Contain "contain"; ContentVisibility "content-visibility";
    Background "background"; BackgroundColor "background-color"; BackgroundImage "background-image"; BackgroundPosition "background-position"; BackgroundPositionX "background-position-x"; BackgroundPositionY "background-position-y";
    BackgroundSize "background-size"; BackgroundRepeat "background-repeat"; BackgroundClip "background-clip", "-webkit-background-clip"; BackgroundOther "background-attachment", "background-origin", "background-blend-mode";
    MaskImage "mask-image", "-webkit-mask-image"; Mask "mask", "-webkit-mask"; MaskSize "mask-size", "-webkit-mask-size"; MaskOther "mask-repeat", "-webkit-mask-repeat", "mask-composite"; MaskPosition "mask-position", "-webkit-mask-position";
    BoxShadow "box-shadow", "-webkit-box-shadow"; Transform "transform", "-webkit-transform"; TransformOrigin "transform-origin"; Translate "translate"; Scale "scale"; Rotate "rotate";
    Flex "flex", "-webkit-flex"; FlexGrow "flex-grow"; FlexShrink "flex-shrink"; FlexBasis "flex-basis"; FlexDirection "flex-direction", "-webkit-box-orient"; FlexWrap "flex-wrap"; FlexFlow "flex-flow"; Order "order";
    JustifyContent "justify-content"; AlignItems "align-items"; AlignContent "align-content"; AlignSelf "align-self"; JustifyItems "justify-items"; JustifySelf "justify-self";
    PlaceContent "place-content"; PlaceItems "place-items"; PlaceSelf "place-self";
    Gap "gap", "grid-gap"; RowGap "row-gap", "grid-row-gap"; ColumnGap "column-gap", "grid-column-gap";
    GridTemplate "grid-template"; GridTemplateColumns "grid-template-columns"; GridTemplateRows "grid-template-rows"; GridTemplateAreas "grid-template-areas"; Grid "grid";
    GridAutoColumns "grid-auto-columns"; GridAutoRows "grid-auto-rows"; GridAutoFlow "grid-auto-flow"; GridArea "grid-area"; GridColumn "grid-column"; GridRow "grid-row";
    GridColumnStart "grid-column-start"; GridColumnEnd "grid-column-end"; GridRowStart "grid-row-start"; GridRowEnd "grid-row-end";
    ObjectFit "object-fit"; ObjectPosition "object-position"; AspectRatio "aspect-ratio"; VerticalAlign "vertical-align"; TextOverflow "text-overflow";
    LineClamp "-webkit-line-clamp", "line-clamp"; Content "content"; TableLayout "table-layout"; Fill "fill"; Stroke "stroke"; Filter "filter", "-webkit-filter"; BackdropFilter "backdrop-filter", "-webkit-backdrop-filter"; ScrollbarWidth "scrollbar-width"; Clip "clip"; ClipPath "clip-path"; Container "container"; ContainerType "container-type"; ContainerName "container-name";
    Animation "animation", "-webkit-animation"; AnimationName "animation-name", "-webkit-animation-name"; AnimationFill "animation-fill-mode", "-webkit-animation-fill-mode";
    AnimationDuration "animation-duration", "-webkit-animation-duration"; AnimationDelay "animation-delay", "-webkit-animation-delay"; AnimationEase "animation-timing-function", "-webkit-animation-timing-function";
    AnimationCount "animation-iteration-count", "-webkit-animation-iteration-count"; AnimationWay "animation-direction", "-webkit-animation-direction"; AnimationState "animation-play-state", "-webkit-animation-play-state";
    Transition "transition", "-webkit-transition"; TransitionProperty "transition-property", "-webkit-transition-property"; TransitionDuration "transition-duration", "-webkit-transition-duration";
    TransitionDelay "transition-delay", "-webkit-transition-delay"; TransitionEase "transition-timing-function", "-webkit-transition-timing-function";
    ColumnCount "column-count"; Columns "columns"; Appearance "appearance", "-webkit-appearance"; CaptionSide "caption-side"; CounterReset "counter-reset"; CounterIncrement "counter-increment";
    AccentColor "accent-color"; Ignored "-webkit-font-smoothing", "user-select", "resize", "will-change", "scroll-behavior", "tab-size", "isolation", "mix-blend-mode", "touch-action";
}

impl Prop {
    pub fn named(name: &str) -> Option<Prop> {
        // Two hundred names: found by length and text.
        let low;
        let name = if name.bytes().any(|b| b.is_ascii_uppercase()) {
            low = name.to_ascii_lowercase();
            low.as_str()
        } else {
            name
        };
        BY_NAME.iter().find(|(n, _)| n.len() == name.len() && *n == name).map(|p| p.1).filter(|p| *p != Prop::Ignored)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Display {
    None,
    Block,
    Inline,
    InlineBlock,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
    Table,
    InlineTable,
    RowGroup,
    HeadGroup,
    FootGroup,
    Row,
    Cell,
    Caption,
    Column,
    ListItem,
    FlowRoot,
    Contents,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pos {
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    None,
    Left,
    Right,
    Both,
}

/// How things line up, in text, flex and grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Auto,
    Normal,
    Start,
    End,
    Center,
    Stretch,
    Baseline,
    Between,
    Around,
    Evenly,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flow {
    Visible,
    Hidden,
    Scroll,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Space {
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    Normal,
    Px(f32),
    By(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum VAlign {
    Base,
    Middle,
    Top,
    Bottom,
    TextTop,
    TextBottom,
    Sub,
    Super,
    Up(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Family {
    Sans,
    Mono,
    Serif,
    /// A font whose letters are pictures: its text is not shown.
    Icons,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Img {
    None,
    Url(Rc<str>),
    /// Degrees clockwise from up, or towards a corner; the stops.
    Linear(f32, Option<(i8, i8)>, Rc<Vec<Stop>>, bool),
    /// Whether it is a circle, where its middle is, the stops.
    Radial(bool, (Len, Len), Rc<Vec<Stop>>, Option<f32>),
    Conic(f32, (Len, Len), Rc<Vec<Stop>>),
}

/// A color and where it is, when the page says it.
pub type Stop = (u32, Option<Len>);

#[derive(Clone, Debug, PartialEq)]
pub enum Fit {
    Cover,
    Contain,
    Size(Len, Len),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: u32,
    pub inset: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Move {
    By(Len, Len),
    /// Degrees.
    Turn(f32),
    Matrix([f32; 4]),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Track {
    Size(Len),
    Fr(f32),
    /// `minmax()`: the least, then the most (or a share of what is left).
    Range(Len, Len, f32),
    FitTo(Len),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    One(Track),
    Name(String),
    /// `repeat(auto-fill | auto-fit, …)`; true to fit.
    Fill(bool, Vec<Track>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Auto,
    Line(i32),
    Span(i32),
    Named(String),
}

/// What only a grid container has.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Grid {
    pub cols: Vec<Item>,
    pub rows: Vec<Item>,
    pub auto_cols: Vec<Track>,
    pub auto_rows: Vec<Track>,
    pub areas: Vec<Vec<String>>,
    pub by_column: bool,
    pub dense: bool,
}

/// Custom properties, each element's over its parent's.
#[derive(Debug, Default)]
pub struct Vars {
    own: Vec<(Atom, Rc<str>)>,
    parent: Option<Rc<Vars>>,
}

impl Vars {
    fn get(&self, name: Atom) -> Option<&Rc<str>> {
        let mut at = self;
        loop {
            if let Ok(i) = at.own.binary_search_by_key(&name, |v| v.0) {
                return Some(&at.own[i].1);
            }
            at = at.parent.as_ref()?;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scope(pub Option<Rc<Vars>>);

impl PartialEq for Scope {
    fn eq(&self, _: &Scope) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(String),
    Attr(String),
    Counter(String),
    Url(Rc<str>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    // Inherited.
    pub color: u32,
    pub size: f32,
    pub bold: bool,
    pub weight: u16,
    pub italic: bool,
    pub family: Family,
    /// The names of its typefaces, as the page says them.
    pub fonts: Rc<str>,
    /// Whether its size, or that it follows, was given in pixels.
    pub absolute: bool,
    pub variations: Rc<str>,
    /// Its lines should be about as long as each other.
    pub balance: bool,
    pub line: Line,
    pub text_align: Align,
    pub indent: Len,
    pub transform_text: u8,
    pub space: Space,
    pub letter: f32,
    pub word: f32,
    pub break_any: bool,
    pub list: u8,
    pub list_inside: bool,
    pub visible: bool,
    pub pointer: bool,
    pub text_shadow: Option<Shadow>,
    pub collapse: bool,
    pub spacing: (f32, f32),
    pub rtl: bool,
    pub untouchable: bool,
    /// Underline 1, over 2, through 4.
    pub lines: u8,
    pub line_color: u32,
    pub fill: Option<u32>,
    pub stroke: Option<u32>,
    pub vars: Scope,
    // Its own.
    pub display: Display,
    pub pos: Pos,
    pub float: Side,
    pub clear: Side,
    pub border_box: bool,
    pub w: Len,
    pub h: Len,
    pub min_w: Len,
    pub min_h: Len,
    pub max_w: Len,
    pub max_h: Len,
    pub margin: [Len; 4],
    pub padding: [Len; 4],
    pub inset: [Len; 4],
    pub border: [f32; 4],
    pub border_on: [bool; 4],
    pub border_color: [u32; 4],
    /// Its children hang from a part of its own, that the page's rules do
    /// not reach (`details`).
    pub slotted: bool,
    /// How each border is drawn: `line_kind`.
    pub lines_of: [u8; 4],
    pub radius: [Len; 4],
    pub outline: f32,
    pub outline_on: bool,
    pub outline_color: u32,
    pub outline_offset: f32,
    pub flow: [Flow; 2],
    pub z: Option<i32>,
    pub opacity: f32,
    pub bg: u32,
    pub bg_images: Vec<Img>,
    pub bg_pos: Vec<(Len, Len)>,
    pub bg_size: Vec<Fit>,
    pub bg_repeat: Vec<(bool, bool)>,
    pub bg_text: bool,
    pub mask: Img,
    pub mask_size: Fit,
    pub mask_pos: (Len, Len),
    pub filter: Vec<Fx>,
    /// What is behind it is blurred.
    pub behind: f32,
    pub no_bars: bool,
    pub shadows: Vec<Shadow>,
    pub moves: Vec<Move>,
    pub translate: Option<(Len, Len)>,
    pub scale: Option<(f32, f32)>,
    pub rotate: f32,
    pub origin: (Len, Len),
    pub grow: f32,
    pub shrink: f32,
    pub basis: Len,
    pub column: bool,
    pub reverse: bool,
    pub wrap: bool,
    pub wrap_reverse: bool,
    pub order: i32,
    pub justify: Align,
    pub align_items: Align,
    pub align_content: Align,
    pub align_self: Align,
    pub justify_items: Align,
    pub justify_self: Align,
    pub row_gap: Len,
    pub col_gap: Len,
    pub grid: Option<Rc<Grid>>,
    /// Row start, column start, row end, column end.
    pub place: [Place; 4],
    pub fit: Align,
    pub cover: bool,
    pub object_pos: (Len, Len),
    pub aspect: Option<f32>,
    pub valign: VAlign,
    pub ellipsis: bool,
    pub clamp: u32,
    pub content: Option<Vec<Piece>>,
    pub fixed_table: bool,
    pub hidden_clip: bool,
    pub cut: Option<Rc<crate::clip::Shape>>,
    /// Whether what is inside may ask how large it is: 1 for the width alone.
    pub holds: u8,
    pub holds_name: Option<Rc<str>>,
    /// The size of the container it is in, and of the one its children are
    /// in: zero for the window.
    pub held: (f32, f32),
    pub hold: (f32, f32),
    pub motion: Option<Rc<crate::motion::Motion>>,
    /// It is on its way to another look.
    pub moving: bool,
    pub columns: u32,
    pub plain: bool,
    pub caption_below: bool,
    pub counter_reset: Vec<(String, i32)>,
    pub counter_add: Vec<(String, i32)>,
    pub accent: Option<u32>,
}

const CORNER: (Len, Len) = (ZERO, ZERO);
const MIDDLE: (Len, Len) = (Len::Lin(0.0, 50.0), Len::Lin(0.0, 50.0));

impl Default for Style {
    fn default() -> Style {
        const AUTO: Len = Len::Auto;
        Style {
            color: 0xFF00_0000,
            size: 16.0,
            bold: false,
            weight: 400,
            italic: false,
            family: Family::Serif,
            fonts: Rc::default(),
            absolute: false,
            variations: Rc::default(),
            balance: false,
            line: Line::Normal,
            text_align: Align::Start,
            indent: ZERO,
            transform_text: 0,
            space: Space::Normal,
            letter: 0.0,
            word: 0.0,
            break_any: false,
            list: 1,
            list_inside: false,
            visible: true,
            pointer: false,
            text_shadow: None,
            collapse: false,
            spacing: (0.0, 0.0),
            rtl: false,
            untouchable: false,
            lines: 0,
            line_color: CURRENT,
            fill: None,
            stroke: None,
            vars: Scope(None),
            display: Display::Inline,
            pos: Pos::Static,
            float: Side::None,
            clear: Side::None,
            border_box: false,
            w: AUTO,
            h: AUTO,
            min_w: AUTO,
            min_h: AUTO,
            max_w: AUTO,
            max_h: AUTO,
            margin: [ZERO; 4],
            padding: [ZERO; 4],
            inset: [AUTO; 4],
            border: [3.0; 4],
            border_on: [false; 4],
            border_color: [CURRENT; 4],
            lines_of: [0; 4],
            slotted: false,
            radius: [ZERO; 4],
            outline: 3.0,
            outline_on: false,
            outline_color: CURRENT,
            outline_offset: 0.0,
            flow: [Flow::Visible; 2],
            z: None,
            opacity: 1.0,
            bg: CLEAR,
            bg_images: Vec::new(),
            bg_pos: Vec::new(),
            bg_size: Vec::new(),
            bg_repeat: Vec::new(),
            bg_text: false,
            mask: Img::None,
            mask_size: Fit::Size(AUTO, AUTO),
            mask_pos: CORNER,
            filter: Vec::new(),
            behind: 0.0,
            no_bars: false,
            shadows: Vec::new(),
            moves: Vec::new(),
            translate: None,
            scale: None,
            rotate: 0.0,
            origin: MIDDLE,
            grow: 0.0,
            shrink: 1.0,
            basis: AUTO,
            column: false,
            reverse: false,
            wrap: false,
            wrap_reverse: false,
            order: 0,
            justify: Align::Normal,
            align_items: Align::Normal,
            align_content: Align::Normal,
            align_self: Align::Auto,
            justify_items: Align::Normal,
            justify_self: Align::Auto,
            row_gap: ZERO,
            col_gap: ZERO,
            grid: None,
            place: [Place::Auto, Place::Auto, Place::Auto, Place::Auto],
            fit: Align::Stretch,
            cover: false,
            object_pos: MIDDLE,
            aspect: None,
            valign: VAlign::Base,
            ellipsis: false,
            clamp: 0,
            content: None,
            fixed_table: false,
            hidden_clip: false,
            cut: None,
            holds: 0,
            holds_name: None,
            held: (0.0, 0.0),
            hold: (0.0, 0.0),
            motion: None,
            moving: false,
            columns: 0,
            plain: false,
            caption_below: false,
            counter_reset: Vec::new(),
            counter_add: Vec::new(),
            accent: None,
        }
    }
}

/// What declarations are resolved against.
pub struct Ctx<'a> {
    pub parent: &'a Style,
    /// The style before the page's own rules, for `revert`.
    pub ua: &'a Style,
    pub root: f32,
    pub vw: f32,
    pub vh: f32,
    pub px: f32,
}

impl Style {
    /// The style of a child that says nothing: what is inherited.
    pub fn child(&self) -> Style {
        let mut s = Style::default();
        s.inherit(self);
        s
    }

    fn inherit(&mut self, p: &Style) {
        self.color = p.color;
        self.size = p.size;
        self.bold = p.bold;
        self.weight = p.weight;
        self.italic = p.italic;
        self.family = p.family;
        self.fonts = p.fonts.clone();
        self.absolute = p.absolute;
        self.variations = p.variations.clone();
        self.balance = p.balance;
        self.line = p.line;
        self.text_align = p.text_align;
        self.indent = p.indent.clone();
        self.transform_text = p.transform_text;
        self.space = p.space;
        self.letter = p.letter;
        self.word = p.word;
        self.break_any = p.break_any;
        self.list = p.list;
        self.list_inside = p.list_inside;
        self.visible = p.visible;
        self.pointer = p.pointer;
        self.text_shadow = p.text_shadow;
        self.collapse = p.collapse;
        self.spacing = p.spacing;
        self.rtl = p.rtl;
        self.untouchable = p.untouchable;
        self.lines = p.lines;
        self.line_color = p.line_color;
        self.fill = p.fill;
        self.stroke = p.stroke;
        self.vars = p.vars.clone();
        self.accent = p.accent;
        self.held = p.hold;
        self.hold = p.hold;
    }

    /// Whether what is inside an element looks the same with either.
    pub fn same_for_kids(&self, o: &Style) -> bool {
        self.child() == o.child()
    }

    /// Whether both take the same room, whatever their colors.
    pub fn same_shape(&self, o: &Style) -> bool {
        let mut a = self.clone();
        a.color = o.color;
        a.line_color = o.line_color;
        a.lines = o.lines;
        a.border_color = o.border_color;
        a.outline_color = o.outline_color;
        a.outline_on = o.outline_on;
        a.outline = o.outline;
        a.outline_offset = o.outline_offset;
        a.opacity = o.opacity;
        a.filter = o.filter.clone();
        a.behind = o.behind;
        a.bg = o.bg;
        a.bg_images = o.bg_images.clone();
        a.bg_pos = o.bg_pos.clone();
        a.bg_size = o.bg_size.clone();
        a.shadows = o.shadows.clone();
        a.text_shadow = o.text_shadow;
        a.moves = o.moves.clone();
        a.translate = o.translate.clone();
        a.scale = o.scale;
        a.rotate = o.rotate;
        a.fill = o.fill;
        a.stroke = o.stroke;
        a.pointer = o.pointer;
        a.visible = o.visible;
        a.radius = o.radius.clone();
        a.untouchable = o.untouchable;
        a.accent = o.accent;
        a.motion = o.motion.clone();
        a.moving = o.moving;
        a.cut = o.cut.clone();
        a == *o
    }

    pub fn units(&self, cx: &Ctx<'_>) -> Units {
        let part = |v: f32, or: f32| if v > 0.0 { v / 100.0 } else { or };
        Units { em: self.size, rem: cx.root, vw: cx.vw, vh: cx.vh, px: cx.px, cw: part(self.held.0, cx.vw), ch: part(self.held.1, cx.vh) }
    }

    pub fn out_of_flow(&self) -> bool {
        matches!(self.pos, Pos::Absolute | Pos::Fixed)
    }

    pub fn clips(&self) -> bool {
        self.flow[0] != Flow::Visible || self.flow[1] != Flow::Visible
    }

    /// `c`, or the text's color.
    pub fn shade(&self, c: u32) -> u32 {
        value::settle(c, self.color)
    }

    /// The width of the border on side `i`.
    pub fn edge(&self, i: usize) -> f32 {
        if self.border_on[i] { self.border[i] } else { 0.0 }
    }

    pub fn moved(&self) -> bool {
        !self.moves.is_empty() || self.translate.is_some() || self.scale.is_some() || self.rotate != 0.0
    }

    /// What is transformed is painted apart, and holds what is out of the flow.
    pub fn lift(&mut self) {
        if self.pos == Pos::Static && self.moved() {
            self.pos = Pos::Relative;
            self.inset = Style::default().inset;
        }
    }

    /// The transform for a box `w` by `h`: a matrix and a shift.
    pub fn transform(&self, w: f32, h: f32) -> ([f32; 4], f32, f32) {
        let mut m = [1.0, 0.0, 0.0, 1.0];
        let (mut x, mut y) = (0.0, 0.0);
        let mut times = |k: [f32; 4], dx: f32, dy: f32| {
            x += m[0] * dx + m[2] * dy;
            y += m[1] * dx + m[3] * dy;
            m = [m[0] * k[0] + m[2] * k[1], m[1] * k[0] + m[3] * k[1], m[0] * k[2] + m[2] * k[3], m[1] * k[2] + m[3] * k[3]];
        };
        const SAME: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
        if let Some((dx, dy)) = &self.translate {
            times(SAME, dx.px(w), dy.px(h));
        }
        if self.rotate != 0.0 {
            times(turned(self.rotate), 0.0, 0.0);
        }
        if let Some((a, b)) = self.scale {
            times([a, 0.0, 0.0, b], 0.0, 0.0);
        }
        for t in &self.moves {
            match t {
                Move::By(dx, dy) => times(SAME, dx.px(w), dy.px(h)),
                Move::Turn(d) => times(turned(*d), 0.0, 0.0),
                Move::Matrix(k) => times(*k, 0.0, 0.0),
            }
        }
        (m, x, y)
    }

    // ------------------------------------------------------- declarations

    /// Applies `prop: v`; what can't be read changes nothing.
    pub fn apply(&mut self, prop: Prop, v: &str, cx: &Ctx<'_>) {
        let from = match v {
            "inherit" => Some(cx.parent),
            "initial" | "unset" | "revert" | "revert-layer" => {
                if prop == Prop::All {
                    let vars = self.vars.clone();
                    *self = if v == "initial" { Style::default() } else { cx.parent.child() };
                    if v.starts_with("revert") {
                        *self = cx.ua.clone();
                    }
                    self.vars = vars;
                    return;
                }
                let initial;
                let s = if v.starts_with("revert") {
                    cx.ua
                } else if v == "unset" {
                    initial = cx.parent.child();
                    &initial
                } else {
                    initial = Style::default();
                    &initial
                };
                self.copy(prop, s);
                return;
            }
            _ => None,
        };
        if let Some(from) = from {
            self.copy(prop, from);
            return;
        }
        self.set(prop, v, &self.units(cx), cx);
    }

    pub(crate) fn copy(&mut self, prop: Prop, s: &Style) {
        use Prop as P;
        macro_rules! take { ($($f:ident),*) => {{ $(self.$f = s.$f.clone();)* }}; }
        macro_rules! side { ($f:ident, $($i:expr),*) => {{ $(self.$f[$i] = s.$f[$i].clone();)* }}; }
        match prop {
            P::Color | P::TextFillColor => take!(color),
            P::FontSize => take!(size, absolute),
            P::FontWeight => take!(bold, weight),
            P::FontStyle => take!(italic),
            P::FontFamily => take!(family, fonts),
            P::FontVariations => take!(variations),
            P::Font => take!(size, absolute, bold, weight, italic, family, fonts, line),
            P::LineHeight => take!(line),
            P::TextAlign => take!(text_align),
            P::TextIndent => take!(indent),
            P::TextTransform => take!(transform_text),
            P::WhiteSpace | P::TextWrap => take!(space, balance),
            P::LetterSpacing => take!(letter),
            P::ListStyle | P::ListStyleType => take!(list, list_inside),
            P::Visibility => take!(visible),
            P::Cursor => take!(pointer),
            P::TextShadow => take!(text_shadow),
            P::BorderCollapse => take!(collapse),
            P::PointerEvents => take!(untouchable),
            P::TextDecoration | P::TextDecorationLine => take!(lines, line_color),
            P::Display => take!(display),
            P::Position => take!(pos),
            P::Float => take!(float),
            P::Clear => take!(clear),
            P::BoxSizing => self.border_box = s.border_box && !s.slotted,
            P::Width => take!(w),
            P::Height => take!(h),
            P::MinWidth => take!(min_w),
            P::MinHeight => take!(min_h),
            P::MaxWidth => take!(max_w),
            P::MaxHeight => take!(max_h),
            P::Margin => take!(margin),
            P::MarginTop => side!(margin, 0),
            P::MarginRight => side!(margin, 1),
            P::MarginBottom => side!(margin, 2),
            P::MarginLeft => side!(margin, 3),
            P::MarginBlock => side!(margin, 0, 2),
            P::MarginInline => side!(margin, 1, 3),
            P::Padding => take!(padding),
            P::PaddingTop => side!(padding, 0),
            P::PaddingRight => side!(padding, 1),
            P::PaddingBottom => side!(padding, 2),
            P::PaddingLeft => side!(padding, 3),
            P::PaddingBlock => side!(padding, 0, 2),
            P::PaddingInline => side!(padding, 1, 3),
            P::Inset => take!(inset),
            P::Top => side!(inset, 0),
            P::Right => side!(inset, 1),
            P::Bottom => side!(inset, 2),
            P::Left => side!(inset, 3),
            P::Border => take!(border, border_on, lines_of, border_color),
            P::BorderColor => take!(border_color),
            P::BorderStyle => take!(border_on, lines_of),
            P::BorderWidth => take!(border),
            P::BorderRadius => take!(radius),
            P::Outline => take!(outline, outline_on, outline_color),
            P::Overflow => take!(flow),
            P::OverflowX => side!(flow, 0),
            P::OverflowY => side!(flow, 1),
            P::ZIndex => take!(z),
            P::Opacity => take!(opacity),
            P::Filter => take!(filter),
            P::BackdropFilter => take!(behind),
            P::Background => take!(bg, bg_images, bg_pos, bg_size, bg_repeat, bg_text),
            P::BackgroundColor => take!(bg),
            P::BackgroundImage => take!(bg_images),
            P::BoxShadow => take!(shadows),
            P::Transform => take!(moves),
            P::Flex => take!(grow, shrink, basis),
            P::JustifyContent => take!(justify),
            P::AlignItems => take!(align_items),
            P::AlignSelf => take!(align_self),
            P::Gap => take!(row_gap, col_gap),
            P::GridTemplate | P::GridTemplateColumns | P::GridTemplateRows | P::GridTemplateAreas | P::Grid => take!(grid),
            P::GridColumn => side!(place, 1, 3),
            P::GridRow => side!(place, 0, 2),
            P::GridArea => take!(place),
            P::Content => take!(content),
            P::VerticalAlign => take!(valign),
            P::Fill => take!(fill),
            P::Animation | P::AnimationName | P::Transition => take!(motion),
            P::Clip | P::ClipPath => take!(hidden_clip, cut),
            P::Container | P::ContainerType | P::ContainerName => take!(holds, holds_name),
            _ => {}
        }
    }

    fn set(&mut self, prop: Prop, v: &str, u: &Units, cx: &Ctx<'_>) {
        use Prop as P;
        macro_rules! len { ($f:expr) => {{ if let Some(l) = len(v, u) { $f = l; } }}; }
        macro_rules! color { ($f:expr) => {{ if let Some(c) = color(v) { $f = c; } }}; }
        macro_rules! limit { ($f:expr) => {{ if v == "none" { $f = Len::Auto } else if let Some(l) = len(v, u) { $f = l; } }}; }
        match prop {
            P::Custom | P::Ignored | P::All => {}
            P::Color => {
                if let Some(c) = color(v) {
                    self.color = value::settle(c, cx.parent.color);
                }
            }
            P::TextFillColor => {
                if let Some(c) = color(v) {
                    self.color = value::settle(c, self.color);
                }
            }
            P::FontSize => self.font_size(v, cx),
            P::FontWeight => {
                if let Some(w) = self.weight_of(v) {
                    self.heavy(w);
                }
            }
            P::FontStyle => self.italic = v.starts_with("italic") || v.starts_with("oblique"),
            P::FontFamily => self.named(v),
            P::FontVariations => self.variations = if v == "normal" { Rc::default() } else { Rc::from(v) },
            P::Font => self.font(v, cx),
            P::LineHeight => {
                if v == "normal" {
                    self.line = Line::Normal;
                } else if let Some(n) = num(v).filter(|n| !v.ends_with('%') && *n >= 0.0) {
                    self.line = Line::By(n);
                } else if let Some(l) = len(v, u).filter(|l| !l.auto()) {
                    self.line = Line::Px(l.px(self.size));
                }
            }
            P::TextAlign => self.text_align = align(v).unwrap_or(self.text_align),
            P::TextIndent => len!(self.indent),
            P::TextTransform => {
                self.transform_text = match v {
                    "uppercase" => 1,
                    "lowercase" => 2,
                    "capitalize" => 3,
                    _ => 0,
                }
            }
            P::WhiteSpace => {
                self.space = match v {
                    "nowrap" => Space::NoWrap,
                    "pre" => Space::Pre,
                    "pre-wrap" | "break-spaces" => Space::PreWrap,
                    "pre-line" => Space::PreLine,
                    _ => Space::Normal,
                }
            }
            P::TextWrap => {
                self.balance = v == "balance";
                self.space = match (v, self.space) {
                    ("nowrap", Space::Normal) => Space::NoWrap,
                    ("nowrap", s) => s,
                    (_, Space::NoWrap) => Space::Normal,
                    (_, s) => s,
                }
            }
            P::LetterSpacing => self.letter = len(v, u).map_or(0.0, |l| l.px(self.size)),
            P::WordSpacing => self.word = len(v, u).map_or(0.0, |l| l.px(self.size)),
            P::OverflowWrap => self.break_any = v != "normal",
            P::WordBreak => self.break_any = v == "break-all" || v == "break-word" || (self.break_any && v == "normal"),
            P::Hyphens => {}
            P::ListStyle => {
                for w in words(v) {
                    match w {
                        "inside" => self.list_inside = true,
                        "outside" => self.list_inside = false,
                        w => self.list = list(w).unwrap_or(self.list),
                    }
                }
            }
            P::ListStyleType => self.list = list(v).unwrap_or(0),
            P::ListStylePosition => self.list_inside = v == "inside",
            P::Visibility => self.visible = v == "visible",
            P::Cursor => self.pointer = v.ends_with("pointer"),
            P::TextShadow => self.text_shadow = shadows(v, u).first().copied(),
            P::BorderCollapse => self.collapse = v == "collapse",
            P::BorderSpacing => {
                let w = words(v);
                let one = |i: usize| w.get(i).and_then(|s| len(s, u)).map(|l| l.px(0.0));
                if let Some(x) = one(0) {
                    self.spacing = (x, one(1).unwrap_or(x));
                }
            }
            P::Direction => self.rtl = v == "rtl",
            P::PointerEvents => self.untouchable = v == "none",
            P::TextDecoration | P::TextDecorationLine => {
                let mut lines = 0;
                for w in words(v) {
                    match w {
                        "underline" => lines |= 1,
                        "overline" => lines |= 2,
                        "line-through" => lines |= 4,
                        w => {
                            if let Some(c) = color(w).filter(|_| prop == P::TextDecoration) {
                                self.line_color = c;
                            }
                        }
                    }
                }
                self.lines = lines;
            }
            P::TextDecorationColor => color!(self.line_color),
            P::TextDecorationStyle | P::Contain | P::BackgroundOther | P::MaskOther => {}
            P::Display => self.display = display(v).unwrap_or(self.display),
            P::ContentVisibility => {}
            P::Position => {
                self.pos = match v {
                    "relative" => Pos::Relative,
                    "absolute" => Pos::Absolute,
                    "fixed" => Pos::Fixed,
                    "sticky" | "-webkit-sticky" => Pos::Sticky,
                    _ => Pos::Static,
                }
            }
            P::Float => self.float = side(v),
            P::Clear => self.clear = side(v),
            P::BoxSizing => self.border_box = v == "border-box",
            P::Width => len!(self.w),
            P::Height => len!(self.h),
            P::MinWidth => len!(self.min_w),
            P::MinHeight => len!(self.min_h),
            P::MaxWidth => limit!(self.max_w),
            P::MaxHeight => limit!(self.max_h),
            P::Margin => sides(&mut self.margin, v, u),
            P::MarginTop => len!(self.margin[0]),
            P::MarginRight => len!(self.margin[1]),
            P::MarginBottom => len!(self.margin[2]),
            P::MarginLeft => len!(self.margin[3]),
            P::MarginBlock => pair(&mut self.margin, 0, v, u),
            P::MarginInline => pair(&mut self.margin, 1, v, u),
            P::Padding => sides(&mut self.padding, v, u),
            P::PaddingTop => len!(self.padding[0]),
            P::PaddingRight => len!(self.padding[1]),
            P::PaddingBottom => len!(self.padding[2]),
            P::PaddingLeft => len!(self.padding[3]),
            P::PaddingBlock => pair(&mut self.padding, 0, v, u),
            P::PaddingInline => pair(&mut self.padding, 1, v, u),
            P::Inset => sides(&mut self.inset, v, u),
            P::Top => len!(self.inset[0]),
            P::Right => len!(self.inset[1]),
            P::Bottom => len!(self.inset[2]),
            P::Left => len!(self.inset[3]),
            P::InsetBlock => pair(&mut self.inset, 0, v, u),
            P::InsetInline => pair(&mut self.inset, 1, v, u),
            P::Border => self.border_sides(&[0, 1, 2, 3], v, u),
            P::BorderTop => self.border_sides(&[0], v, u),
            P::BorderRight => self.border_sides(&[1], v, u),
            P::BorderBottom => self.border_sides(&[2], v, u),
            P::BorderLeft => self.border_sides(&[3], v, u),
            P::BorderBlock => self.border_sides(&[0, 2], v, u),
            P::BorderInline => self.border_sides(&[1, 3], v, u),
            P::BorderWidth => four(v, |i, w| {
                if let Some(x) = width(w, u) {
                    self.border[i] = x;
                }
            }),
            P::BorderStyle => {
                four(v, |i, w| (self.border_on[i], self.lines_of[i]) = (line_style(w), line_kind(w)));
            }
            P::BorderColor => four(v, |i, w| {
                if let Some(c) = color(w) {
                    self.border_color[i] = c;
                }
            }),
            P::BorderTopWidth | P::BorderRightWidth | P::BorderBottomWidth | P::BorderLeftWidth => {
                if let Some(x) = width(v, u) {
                    self.border[one_of(prop, P::BorderTopWidth)] = x;
                }
            }
            P::BorderTopStyle | P::BorderRightStyle | P::BorderBottomStyle | P::BorderLeftStyle => {
                let i = one_of(prop, P::BorderTopStyle);
                (self.border_on[i], self.lines_of[i]) = (line_style(v), line_kind(v));
            }
            P::BorderTopColor | P::BorderRightColor | P::BorderBottomColor | P::BorderLeftColor => color!(self.border_color[one_of(prop, P::BorderTopColor)]),
            P::BorderInlineWidth | P::BorderBlockWidth => {
                if let Some(x) = width(v, u) {
                    let i = usize::from(prop == P::BorderInlineWidth);
                    self.border[i] = x;
                    self.border[i + 2] = x;
                }
            }
            P::BorderInlineStyle | P::BorderBlockStyle => {
                let i = usize::from(prop == P::BorderInlineStyle);
                for i in [i, i + 2] {
                    (self.border_on[i], self.lines_of[i]) = (line_style(v), line_kind(v));
                }
            }
            P::BorderInlineColor | P::BorderBlockColor => {
                let i = usize::from(prop == P::BorderInlineColor);
                color!(self.border_color[i]);
                color!(self.border_color[i + 2]);
            }
            // The two radii of an ellipse: only the first is used.
            P::BorderRadius => sides_to(&mut self.radius, v.split('/').next().unwrap_or(v), u, &[0, 1, 2, 3]),
            P::RadiusTopLeft | P::RadiusTopRight | P::RadiusBottomRight | P::RadiusBottomLeft => {
                if let Some(l) = words(v).first().and_then(|w| len(w, u)) {
                    self.radius[one_of(prop, P::RadiusTopLeft)] = l;
                }
            }
            P::Outline => {
                self.outline_on = false;
                for w in words(v) {
                    if let Some(x) = width(w, u) {
                        self.outline = x;
                    } else if let Some(c) = color(w) {
                        self.outline_color = c;
                    } else {
                        self.outline_on = line_style(w);
                    }
                }
            }
            P::OutlineWidth => self.outline = width(v, u).unwrap_or(self.outline),
            P::OutlineStyle => self.outline_on = line_style(v),
            P::OutlineColor => color!(self.outline_color),
            P::OutlineOffset => self.outline_offset = len(v, u).map_or(0.0, |l| l.px(0.0)),
            P::Overflow => {
                let w = words(v);
                let x = w.first().map_or(Flow::Visible, |w| flow(w));
                self.flow = [x, w.get(1).map_or(x, |w| flow(w))];
            }
            P::OverflowX => self.flow[0] = flow(v),
            P::OverflowY => self.flow[1] = flow(v),
            P::ZIndex => self.z = num(v).map(|n| n as i32),
            P::Opacity => self.opacity = num(v).unwrap_or(1.0).clamp(0.0, 1.0),
            P::Background => self.background(v, u),
            P::BackgroundColor => color!(self.bg),
            P::BackgroundImage => self.bg_images = split(v, b',').into_iter().map(|p| image(p, u)).collect(),
            P::BackgroundPosition => self.bg_pos = split(v, b',').into_iter().map(|p| position(p, u)).collect(),
            P::BackgroundPositionX | P::BackgroundPositionY => {
                let p = position(v, u);
                if self.bg_pos.is_empty() {
                    self.bg_pos.push(CORNER);
                }
                if prop == P::BackgroundPositionX { self.bg_pos[0].0 = p.0 } else { self.bg_pos[0].1 = len(v, u).unwrap_or(position(v, u).1) }
            }
            P::BackgroundSize => self.bg_size = split(v, b',').into_iter().map(|p| fit(p, u)).collect(),
            P::BackgroundRepeat => self.bg_repeat = split(v, b',').into_iter().map(repeat).collect(),
            P::BackgroundClip => self.bg_text = v == "text",
            P::MaskImage | P::Mask => {
                // The first alone, read as a background.
                let mut m = Style::default();
                m.background(split(v, b',').first().copied().unwrap_or(""), u);
                self.mask = m.bg_images.pop().unwrap_or(Img::None);
                if prop == P::Mask {
                    self.mask_size = m.bg_size.pop().unwrap_or(Fit::Size(Len::Auto, Len::Auto));
                    self.mask_pos = m.bg_pos.pop().unwrap_or(CORNER);
                }
            }
            P::MaskPosition => self.mask_pos = position(v, u),
            P::Filter => self.filter = filters(v, u),
            P::BackdropFilter => self.behind = filters(v, u).iter().map(|f| if let Fx::Blur(r) = f { *r } else { 0.0 }).sum(),
            P::ScrollbarWidth => self.no_bars = v == "none",
            P::MaskSize => self.mask_size = fit(v, u),
            P::BoxShadow => self.shadows = shadows(v, u),
            P::Transform => self.moves = moves(v, u),
            P::TransformOrigin => self.origin = position(v, u),
            P::Translate => {
                let w = words(v);
                let one = |i: usize| w.get(i).and_then(|s| len(s, u)).unwrap_or(ZERO);
                self.translate = (v != "none").then(|| (one(0), one(1)));
            }
            P::Scale => {
                let w = words(v);
                self.scale = w.first().and_then(|a| num(a)).map(|a| (a, w.get(1).and_then(|b| num(b)).unwrap_or(a)));
            }
            P::Rotate => self.rotate = value::degrees(words(v).last().unwrap_or(&"")).unwrap_or(0.0),
            P::Flex => self.flex(v, u),
            P::FlexGrow => self.grow = num(v).unwrap_or(self.grow).max(0.0),
            P::FlexShrink => self.shrink = num(v).unwrap_or(self.shrink).max(0.0),
            P::FlexBasis => self.basis = if v == "content" { Len::Max } else { len(v, u).unwrap_or(Len::Auto) },
            P::FlexDirection => self.direction(v),
            P::FlexWrap => self.wrapping(v),
            P::FlexFlow => {
                for w in words(v) {
                    if w.contains("wrap") { self.wrapping(w) } else { self.direction(w) }
                }
            }
            P::Order => self.order = num(v).unwrap_or(0.0) as i32,
            P::JustifyContent => self.justify = align(v).unwrap_or(Align::Normal),
            P::AlignItems => self.align_items = align(v).unwrap_or(Align::Normal),
            P::AlignContent => self.align_content = align(v).unwrap_or(Align::Normal),
            P::AlignSelf => self.align_self = align(v).unwrap_or(Align::Auto),
            P::JustifyItems => self.justify_items = align(v).unwrap_or(Align::Normal),
            P::JustifySelf => self.justify_self = align(v).unwrap_or(Align::Auto),
            P::PlaceContent => (self.align_content, self.justify) = two(v),
            P::PlaceItems => (self.align_items, self.justify_items) = two(v),
            P::PlaceSelf => (self.align_self, self.justify_self) = two(v),
            P::Gap => {
                let w = words(v);
                let one = |i: usize| w.get(i).and_then(|s| len(s, u));
                self.row_gap = one(0).unwrap_or(ZERO);
                self.col_gap = one(1).unwrap_or_else(|| self.row_gap.clone());
            }
            P::RowGap => self.row_gap = len(v, u).unwrap_or(ZERO),
            P::ColumnGap => self.col_gap = len(v, u).unwrap_or(ZERO),
            P::GridTemplateColumns => self.gridded(|g| g.cols = tracks(v, u)),
            P::GridTemplateRows => self.gridded(|g| g.rows = tracks(v, u)),
            P::GridTemplateAreas => self.gridded(|g| g.areas = areas(v)),
            P::GridTemplate | P::Grid => self.gridded(|g| {
                let parts = split(v, b'/');
                let first = parts.first().copied().unwrap_or("");
                if first.contains(['"', '\'']) {
                    g.areas = areas(first);
                    let sizes: Vec<&str> = words(first).into_iter().filter(|w| !w.starts_with(['"', '\''])).collect();
                    g.rows = tracks(&sizes.join(" "), u);
                } else {
                    g.rows = tracks(first, u);
                }
                g.cols = parts.get(1).map_or(Vec::new(), |c| tracks(c, u));
            }),
            P::GridAutoColumns => self.gridded(|g| g.auto_cols = plain(tracks(v, u))),
            P::GridAutoRows => self.gridded(|g| g.auto_rows = plain(tracks(v, u))),
            P::GridAutoFlow => self.gridded(|g| {
                g.by_column = v.contains("column");
                g.dense = v.contains("dense");
            }),
            P::GridArea => {
                let p: Vec<Place> = split(v, b'/').into_iter().map(place).collect();
                for i in 0..4 {
                    self.place[i] = match p.get(i) {
                        Some(x) => x.clone(),
                        // A name stands for all four sides.
                        None => match p.get(if i == 3 { 1 } else { 0 }).or(p.first()) {
                            Some(Place::Named(n)) => Place::Named(n.clone()),
                            _ => Place::Auto,
                        },
                    };
                }
            }
            P::GridColumn => self.placed(1, v),
            P::GridRow => self.placed(0, v),
            P::GridColumnStart => self.place[1] = place(v),
            P::GridColumnEnd => self.place[3] = place(v),
            P::GridRowStart => self.place[0] = place(v),
            P::GridRowEnd => self.place[2] = place(v),
            P::ObjectFit => {
                self.cover = v == "cover";
                self.fit = match v {
                    "contain" | "scale-down" => Align::Center,
                    "none" => Align::Start,
                    _ => Align::Stretch,
                }
            }
            P::ObjectPosition => self.object_pos = position(v, u),
            P::AspectRatio => {
                let v = v.trim_start_matches("auto").trim();
                self.aspect = match v.split_once('/') {
                    Some((a, b)) => num(a).zip(num(b)).filter(|(_, b)| *b > 0.0).map(|(a, b)| a / b),
                    None => num(v),
                }
                .filter(|a| *a > 0.0);
            }
            P::VerticalAlign => {
                self.valign = match v {
                    "baseline" => VAlign::Base,
                    "middle" => VAlign::Middle,
                    "top" => VAlign::Top,
                    "bottom" => VAlign::Bottom,
                    "text-top" => VAlign::TextTop,
                    "text-bottom" => VAlign::TextBottom,
                    "sub" => VAlign::Sub,
                    "super" => VAlign::Super,
                    v => len(v, u).map_or(VAlign::Base, |l| VAlign::Up(l.px(self.size * 1.2))),
                }
            }
            P::TextOverflow => self.ellipsis = v.contains("ellipsis"),
            P::LineClamp => self.clamp = num(v).unwrap_or(0.0) as u32,
            P::Content => self.content = content(v),
            P::TableLayout => self.fixed_table = v == "fixed",
            P::Fill => self.fill = if v == "none" { Some(CLEAR) } else { color(v) },
            P::Stroke => self.stroke = if v == "none" { Some(CLEAR) } else { color(v) },
            P::Clip => self.hidden_clip = v.replace("px", "").replace([',', ' '], "").starts_with("rect(0000") || v.replace("px", "").replace([',', ' '], "").starts_with("rect(1111"),
            P::ClipPath => {
                self.hidden_clip = matches!(v, "inset(50%)" | "inset(100%)" | "circle(0)" | "polygon(0 0,0 0,0 0,0 0)");
                self.cut = crate::clip::shape(v, u).map(Rc::new);
            }
            P::Container => {
                let (name, kind) = v.split_once('/').unwrap_or((v, ""));
                self.set(P::ContainerName, name.trim(), u, cx);
                self.set(P::ContainerType, kind.trim(), u, cx);
            }
            P::ContainerName => self.holds_name = (v != "none").then(|| Rc::from(v)),
            P::ContainerType => {
                self.holds = match words(v).into_iter().find(|w| matches!(*w, "size" | "inline-size")) {
                    Some("size") => 2,
                    Some(_) => 1,
                    None => 0,
                }
            }
            P::Animation | P::AnimationName | P::AnimationFill | P::AnimationDuration | P::AnimationDelay | P::AnimationEase | P::AnimationCount | P::AnimationWay | P::AnimationState | P::Transition | P::TransitionProperty | P::TransitionDuration | P::TransitionDelay | P::TransitionEase => {
                Rc::make_mut(self.motion.get_or_insert_with(Default::default)).set(prop, v);
            }
            P::ColumnCount | P::Columns => self.columns = words(v).into_iter().find_map(num).unwrap_or(0.0) as u32,
            P::Appearance => self.plain = v == "none",
            P::CaptionSide => self.caption_below = v == "bottom",
            P::CounterReset => self.counter_reset = counters(v, 0),
            P::CounterIncrement => self.counter_add = counters(v, 1),
            P::AccentColor => self.accent = color(v),
        }
    }

    fn font_size(&mut self, v: &str, cx: &Ctx<'_>) {
        let p = cx.parent.size;
        let size = match v {
            "xx-small" => 9.0 * cx.px,
            "x-small" => 10.0 * cx.px,
            "small" => 13.0 * cx.px,
            "medium" => 16.0 * cx.px,
            "large" => 18.0 * cx.px,
            "x-large" => 24.0 * cx.px,
            "xx-large" => 32.0 * cx.px,
            "xxx-large" => 48.0 * cx.px,
            "smaller" => p / 1.2,
            "larger" => p * 1.2,
            v => match len(v, &Units { em: p, ..self.units(cx) }) {
                Some(l) => l.at(p).unwrap_or(p),
                None => return,
            },
        };
        self.size = size.clamp(0.0, 500.0);
        let v = v.trim_end();
        if v.ends_with(|c: char| c.is_ascii_alphabetic()) && v.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            let own = ["em", "ex", "ch"].iter().any(|u| v.ends_with(u));
            self.absolute = !own || cx.parent.absolute;
        } else if v.starts_with(|c: char| c.is_ascii_alphabetic()) && !v.contains('(') && !v.starts_with("smaller") && !v.starts_with("larger") {
            self.absolute = false;
        }
    }

    /// Letters of `monospace` and nothing else are smaller, unless their size
    /// is in pixels: `was` tells whether they were when the size was found.
    pub fn fit_mono(&mut self, was: bool) {
        if self.fixed() != was && !self.absolute {
            self.size *= if was { 16.0 / 13.0 } else { 13.0 / 16.0 };
        }
    }

    pub fn fixed(&self) -> bool {
        &*self.fonts == "monospace"
    }

    fn heavy(&mut self, weight: u16) {
        self.weight = weight;
        self.bold = weight >= 600;
    }

    fn weight_of(&self, v: &str) -> Option<u16> {
        Some(match v {
            "bold" => 700,
            "normal" => 400,
            "bolder" => match self.weight {
                0..=349 => 400,
                350..=549 => 700,
                _ => 900,
            },
            "lighter" => match self.weight {
                0..=549 => 100,
                550..=749 => 400,
                _ => 700,
            },
            v => num(v).filter(|n| (1.0..=1000.0).contains(n))? as u16,
        })
    }

    fn named(&mut self, v: &str) {
        self.family = family(v);
        if *self.fonts != *v {
            self.fonts = Rc::from(v);
        }
    }

    fn font(&mut self, v: &str, cx: &Ctx<'_>) {
        self.heavy(400);
        self.italic = false;
        self.line = Line::Normal;
        let all = words(v);
        for (i, w) in all.iter().enumerate() {
            let (size, line) = w.split_once('/').map_or((*w, None), |(a, b)| (a, Some(b)));
            let is_size = !num(size).is_some_and(|n| n >= 1.0 && size.len() == 3)
                && (len(size, &Units { em: 1.0, rem: 1.0, vw: 1.0, vh: 1.0, px: 1.0, cw: 1.0, ch: 1.0 }).is_some_and(|l| !l.auto()) || matches!(size, "medium" | "small" | "large" | "smaller" | "larger" | "x-large" | "xx-large" | "x-small" | "xx-small"));
            if is_size {
                self.font_size(size, cx);
                let mut rest = i + 1;
                let mut line = line;
                if all.get(rest) == Some(&"/") {
                    line = all.get(rest + 1).copied();
                    rest += 2;
                }
                let u = self.units(cx);
                if let Some(l) = line {
                    self.set(Prop::LineHeight, l, &u, cx);
                }
                self.named(&all.get(rest..).unwrap_or(&[]).join(" "));
                return;
            }
            match *w {
                "italic" | "oblique" => self.italic = true,
                w => {
                    if let Some(w) = self.weight_of(w) {
                        self.heavy(w);
                    }
                }
            }
        }
    }

    fn border_sides(&mut self, which: &[usize], v: &str, u: &Units) {
        for &i in which {
            self.border[i] = 3.0;
            self.border_on[i] = false;
            self.border_color[i] = CURRENT;
            for w in words(v) {
                if let Some(x) = width(w, u) {
                    self.border[i] = x;
                } else if let Some(c) = color(w) {
                    self.border_color[i] = c;
                } else {
                    (self.border_on[i], self.lines_of[i]) = (line_style(w), line_kind(w));
                }
            }
        }
    }

    fn background(&mut self, v: &str, u: &Units) {
        self.bg = CLEAR;
        self.bg_images.clear();
        self.bg_pos.clear();
        self.bg_size.clear();
        self.bg_repeat.clear();
        self.bg_text = false;
        for layer in split(v, b',') {
            let (mut img, mut rep) = (Img::None, (true, true));
            let (mut pos, mut size): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
            let mut sizing = false;
            let spaced = if layer.contains('/') { spread(layer) } else { String::from(layer) };
            for w in words(&spaced) {
                match w {
                    "/" => sizing = true,
                    "none" | "scroll" | "fixed" | "local" | "border-box" | "padding-box" | "content-box" => {}
                    "repeat" | "no-repeat" | "repeat-x" | "repeat-y" | "round" | "space" => rep = repeat(w),
                    "text" => self.bg_text = true,
                    "left" | "right" | "top" | "bottom" | "center" => pos.push(w),
                    "cover" | "contain" | "auto" => size.push(w),
                    w => {
                        if let Some(c) = color(w) {
                            self.bg = c;
                        } else if len(w, u).is_some() {
                            if sizing { size.push(w) } else { pos.push(w) }
                        } else {
                            let i = image(w, u);
                            if i != Img::None {
                                img = i;
                            }
                        }
                    }
                }
            }
            self.bg_images.push(img);
            self.bg_pos.push(if pos.is_empty() { CORNER } else { position(&pos.join(" "), u) });
            self.bg_size.push(fit(&size.join(" "), u));
            self.bg_repeat.push(rep);
        }
    }

    fn flex(&mut self, v: &str, u: &Units) {
        (self.grow, self.shrink, self.basis) = match v {
            "none" => (0.0, 0.0, Len::Auto),
            "auto" => (1.0, 1.0, Len::Auto),
            _ => (1.0, 1.0, ZERO),
        };
        let mut first = true;
        if matches!(v, "none" | "auto") {
            return;
        }
        let w = words(v);
        if num(w.first().unwrap_or(&"")).is_none() || w[0].ends_with('%') {
            self.basis = Len::Auto;
        }
        for w in w {
            match num(w).filter(|_| !w.ends_with('%')) {
                Some(n) if first => {
                    self.grow = n;
                    first = false;
                }
                Some(n) => self.shrink = n,
                None => self.basis = if w == "content" { Len::Max } else { len(w, u).unwrap_or(Len::Auto) },
            }
        }
    }

    fn direction(&mut self, v: &str) {
        self.column = v.starts_with("column") || matches!(v, "vertical" | "block-axis");
        self.reverse = v.ends_with("reverse");
    }

    fn wrapping(&mut self, v: &str) {
        self.wrap = v != "nowrap";
        self.wrap_reverse = v == "wrap-reverse";
    }

    fn gridded(&mut self, f: impl FnOnce(&mut Grid)) {
        f(Rc::make_mut(self.grid.get_or_insert_with(Rc::default)));
    }

    fn placed(&mut self, start: usize, v: &str) {
        let parts = split(v, b'/');
        let a = parts.first().map_or(Place::Auto, |p| place(p));
        let b = parts.get(1).map_or_else(|| if matches!(a, Place::Named(_)) { a.clone() } else { Place::Auto }, |p| place(p));
        (self.place[start], self.place[start + 2]) = (a, b);
    }
}

fn turned(degrees: f32) -> [f32; 4] {
    let r = degrees.to_radians() as f64;
    let (s, c) = (justmath::sin(r) as f32, justmath::cos(r) as f32);
    [c, s, -s, c]
}

/// The four sides follow the first of them in [`Prop`].
fn one_of(p: Prop, first: Prop) -> usize {
    p as usize - first as usize
}

/// A layer of a background with spaces round the slashes outside functions.
fn spread(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut deep = 0;
    for c in s.chars() {
        match c {
            '(' => deep += 1,
            ')' => deep -= 1,
            '/' if deep == 0 => {
                out.push_str(" / ");
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    out
}

fn four(v: &str, mut f: impl FnMut(usize, &str)) {
    let w = words(v);
    if w.is_empty() || w.len() > 4 {
        return;
    }
    for i in 0..4 {
        let j = match (w.len(), i) {
            (1, _) => 0,
            (2, _) => i % 2,
            (3, 3) => 1,
            _ => i,
        };
        f(i, w[j]);
    }
}

fn sides(to: &mut [Len; 4], v: &str, u: &Units) {
    sides_to(to, v, u, &[0, 1, 2, 3]);
}

fn sides_to(to: &mut [Len; 4], v: &str, u: &Units, at: &[usize; 4]) {
    let mut out = [const { None }; 4];
    four(v, |i, w| out[i] = len(w, u));
    for (i, l) in out.into_iter().enumerate() {
        if let Some(l) = l {
            to[at[i]] = l;
        }
    }
}

fn pair(to: &mut [Len; 4], start: usize, v: &str, u: &Units) {
    let w = words(v);
    // Of a pair of the line's direction, the start is the left.
    let (a, b) = if start == 0 { (0, 2) } else { (3, 1) };
    if let Some(x) = w.first().and_then(|w| len(w, u)) {
        to[b] = w.get(1).and_then(|w| len(w, u)).unwrap_or_else(|| x.clone());
        to[a] = x;
    }
}

fn width(v: &str, u: &Units) -> Option<f32> {
    match v {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => len(v, u).and_then(|l| l.at(0.0)).map(|x| if x > 0.0 && x < 1.0 { 1.0 } else { value::floor(x) }),
    }
}

fn line_style(v: &str) -> bool {
    !matches!(v, "none" | "hidden")
}

/// The ways a border is drawn, the plain one first.
pub const LINES: [&str; 8] = ["solid", "dashed", "dotted", "double", "groove", "ridge", "inset", "outset"];

fn line_kind(v: &str) -> u8 {
    LINES.iter().position(|l| l.eq_ignore_ascii_case(v)).unwrap_or(0) as u8
}

fn flow(v: &str) -> Flow {
    match v {
        "hidden" | "clip" => Flow::Hidden,
        "scroll" | "auto" | "overlay" => Flow::Scroll,
        _ => Flow::Visible,
    }
}

fn side(v: &str) -> Side {
    match v {
        "left" | "inline-start" => Side::Left,
        "right" | "inline-end" => Side::Right,
        "both" => Side::Both,
        _ => Side::None,
    }
}

fn two(v: &str) -> (Align, Align) {
    let w: Vec<Align> = words(v).into_iter().filter_map(align).collect();
    let a = w.first().copied().unwrap_or(Align::Normal);
    (a, w.get(1).copied().unwrap_or(a))
}

fn align(v: &str) -> Option<Align> {
    let v = v.trim_start_matches("safe ").trim_start_matches("unsafe ").trim_start_matches("first ").trim_start_matches("last ");
    Some(match v {
        "auto" => Align::Auto,
        "normal" => Align::Normal,
        "start" | "flex-start" | "left" | "self-start" | "-webkit-left" => Align::Start,
        "end" | "flex-end" | "right" | "self-end" | "-webkit-right" => Align::End,
        "center" | "-webkit-center" | "-moz-center" => Align::Center,
        "stretch" => Align::Stretch,
        "baseline" => Align::Baseline,
        "space-between" => Align::Between,
        "space-around" => Align::Around,
        "space-evenly" => Align::Evenly,
        "justify" => Align::Justify,
        _ => return None,
    })
}

fn display(v: &str) -> Option<Display> {
    Some(match v {
        "none" => Display::None,
        "block" | "block flow" => Display::Block,
        "inline" => Display::Inline,
        "inline-block" => Display::InlineBlock,
        "flex" | "-webkit-flex" | "-webkit-box" | "-ms-flexbox" | "block flex" => Display::Flex,
        "inline-flex" | "-webkit-inline-flex" | "-webkit-inline-box" => Display::InlineFlex,
        "grid" => Display::Grid,
        "inline-grid" => Display::InlineGrid,
        "table" => Display::Table,
        "inline-table" => Display::InlineTable,
        "table-row-group" => Display::RowGroup,
        "table-header-group" => Display::HeadGroup,
        "table-footer-group" => Display::FootGroup,
        "table-row" => Display::Row,
        "table-cell" => Display::Cell,
        "table-caption" => Display::Caption,
        "table-column" | "table-column-group" => Display::Column,
        "list-item" => Display::ListItem,
        "flow-root" => Display::FlowRoot,
        "contents" => Display::Contents,
        _ => return None,
    })
}

fn list(v: &str) -> Option<u8> {
    Some(match v {
        "none" => 0,
        "disc" => 1,
        "circle" => 2,
        "square" => 3,
        "decimal" | "decimal-leading-zero" => 4,
        "lower-alpha" | "lower-latin" => 5,
        "upper-alpha" | "upper-latin" => 6,
        "lower-roman" => 7,
        "upper-roman" => 8,
        _ => return None,
    })
}

fn family(v: &str) -> Family {
    for name in split(v, b',') {
        let n = value::unquote(name).to_ascii_lowercase();
        if n.starts_with("material icons") || n.starts_with("material symbols") || n.contains("awesome") || n.contains("icomoon") || n.ends_with("icons") || n.ends_with("-icon") {
            return Family::Icons;
        }
        if n.contains("mono") || n.contains("courier") || n.contains("consolas") || n.contains("menlo") || n.contains("monaco") {
            return Family::Mono;
        }
        let sans = ["sans", "arial", "helvetica", "verdana", "tahoma", "roboto", "inter", "segoe", "system-ui", "-apple-system", "open sans", "lato", "ubuntu", "trebuchet", "noto"];
        if sans.iter().any(|s| n.contains(s)) && !n.contains("serif") || n == "sans-serif" || n.starts_with("ui-sans") {
            return Family::Sans;
        }
        let serif = ["serif", "georgia", "times", "garamond", "cambria", "palatino", "baskerville", "playfair", "merriweather", "lora", "charter", "tiempos"];
        if serif.iter().any(|s| n.contains(s)) {
            return Family::Serif;
        }
    }
    Family::Sans
}

fn repeat(v: &str) -> (bool, bool) {
    match v {
        "no-repeat" | "no-repeat no-repeat" => (false, false),
        "repeat-x" | "repeat no-repeat" => (true, false),
        "repeat-y" | "no-repeat repeat" => (false, true),
        _ => (true, true),
    }
}

fn fit(v: &str, u: &Units) -> Fit {
    match v {
        "cover" => Fit::Cover,
        "contain" => Fit::Contain,
        _ => {
            let w = words(v);
            let one = |i: usize| w.get(i).and_then(|s| len(s, u)).unwrap_or(Len::Auto);
            Fit::Size(one(0), one(1))
        }
    }
}

/// A position: both ways a length or a share of the room left.
pub fn position(v: &str, u: &Units) -> (Len, Len) {
    let (mut x, mut y) = (None, None);
    let w = words(v);
    let mut i = 0;
    while i < w.len() {
        // `right 10px`: that far from the side.
        let off = w.get(i + 1).and_then(|s| len(s, u)).filter(|l| !l.auto() && w.len() > 2);
        let from = |end: bool| match (&off, end) {
            (Some(l), false) => l.clone(),
            (Some(Len::Lin(px, pct)), true) => Len::Lin(-px, 100.0 - pct),
            (_, true) => Len::Lin(0.0, 100.0),
            _ => ZERO,
        };
        match w[i] {
            "left" => x = Some(from(false)),
            "right" => x = Some(from(true)),
            "top" => y = Some(from(false)),
            "bottom" => y = Some(from(true)),
            "center" => {
                let half = Some(Len::Lin(0.0, 50.0));
                if x.is_none() && !(i == 0 && matches!(w.get(1), Some(&("left" | "right")))) { x = half } else { y = half }
                i += 1;
                continue;
            }
            s => {
                if let Some(l) = len(s, u) {
                    if x.is_none() { x = Some(l) } else { y = Some(l) }
                }
                i += 1;
                continue;
            }
        }
        i += 1 + usize::from(off.is_some());
    }
    let half = || Len::Lin(0.0, 50.0);
    if x.is_none() && y.is_none() {
        return CORNER;
    }
    (x.unwrap_or_else(half), y.unwrap_or_else(half))
}

pub fn shadows(v: &str, u: &Units) -> Vec<Shadow> {
    if v == "none" {
        return Vec::new();
    }
    let mut out = Vec::new();
    for s in split(v, b',') {
        let mut n = [0.0; 4];
        let mut i = 0;
        let (mut c, mut inset) = (CURRENT, false);
        for w in words(s) {
            if w == "inset" {
                inset = true;
            } else if let Some(l) = len(w, u) {
                if i < 4 {
                    n[i] = l.px(0.0);
                    i += 1;
                }
            } else if let Some(x) = color(w) {
                c = x;
            }
        }
        if i >= 2 && c != CLEAR {
            out.push(Shadow { x: n[0], y: n[1], blur: n[2], spread: n[3], color: c, inset });
        }
    }
    out
}

fn filters(v: &str, u: &Units) -> Vec<Fx> {
    let mut out = Vec::new();
    for f in words(v) {
        let Some((name, args)) = value::call(f) else { continue };
        let n = match args.trim().strip_suffix('%') {
            Some(p) => num(p).unwrap_or(100.0) / 100.0,
            None => num(args).unwrap_or(1.0),
        };
        out.push(match name {
            "blur" => Fx::Blur(len(args, u).map_or(0.0, |l| l.px(0.0))),
            "brightness" => Fx::Bright(n),
            "contrast" => Fx::Contrast(n),
            "grayscale" => Fx::Saturate(1.0 - n.min(1.0)),
            "saturate" => Fx::Saturate(n),
            "sepia" => Fx::Sepia(n.min(1.0)),
            "invert" => Fx::Invert(n.min(1.0)),
            "opacity" => Fx::Opacity(n.min(1.0)),
            "hue-rotate" => Fx::Hue(value::degrees(args).unwrap_or(0.0)),
            "drop-shadow" => match shadows(args, u).first() {
                Some(s) => Fx::Shadow(*s),
                None => continue,
            },
            _ => continue,
        });
    }
    out
}

fn moves(v: &str, u: &Units) -> Vec<Move> {
    let mut out = Vec::new();
    if v == "none" {
        return out;
    }
    for f in words(&v.replace(")", ") ")) {
        let Some((name, args)) = value::call(f) else { continue };
        let a: Vec<&str> = split(args, b',');
        let l = |i: usize| a.get(i).and_then(|s| len(s, u)).unwrap_or(ZERO);
        let n = |i: usize| a.get(i).and_then(|s| num(s));
        let deg = |i: usize| a.get(i).and_then(|s| value::degrees(s)).unwrap_or(0.0);
        let tan = |d: f32| justmath::tan(d.to_radians() as f64) as f32;
        let one = match name {
            "translate" | "translate3d" => Move::By(l(0), l(1)),
            "translateX" | "translatex" => Move::By(l(0), ZERO),
            "translateY" | "translatey" => Move::By(ZERO, l(0)),
            "scale" | "scale3d" => Move::Matrix([n(0).unwrap_or(1.0), 0.0, 0.0, n(1).or(n(0)).unwrap_or(1.0)]),
            "scaleX" | "scalex" => Move::Matrix([n(0).unwrap_or(1.0), 0.0, 0.0, 1.0]),
            "scaleY" | "scaley" => Move::Matrix([1.0, 0.0, 0.0, n(0).unwrap_or(1.0)]),
            "rotate" | "rotateZ" => Move::Turn(deg(0)),
            "rotateX" => Move::Matrix([1.0, 0.0, 0.0, justmath::cos(deg(0).to_radians() as f64) as f32]),
            "rotateY" => Move::Matrix([justmath::cos(deg(0).to_radians() as f64) as f32, 0.0, 0.0, 1.0]),
            "skewX" | "skew" => Move::Matrix([1.0, tan(deg(1)), tan(deg(0)), 1.0]),
            "skewY" => Move::Matrix([1.0, tan(deg(0)), 0.0, 1.0]),
            "matrix" => {
                out.push(Move::By(Len::Lin(n(4).unwrap_or(0.0), 0.0), Len::Lin(n(5).unwrap_or(0.0), 0.0)));
                Move::Matrix([n(0).unwrap_or(1.0), n(1).unwrap_or(0.0), n(2).unwrap_or(0.0), n(3).unwrap_or(1.0)])
            }
            _ => continue,
        };
        out.push(one);
    }
    out
}

fn image(v: &str, u: &Units) -> Img {
    let Some((name, args)) = value::call(v) else { return Img::None };
    let name = name.trim_start_matches("-webkit-").trim_start_matches("-moz-").trim_start_matches("-o-");
    let old = v.starts_with('-');
    match name {
        "url" => {
            let s = value::unquote(args);
            if s.is_empty() { Img::None } else { Img::Url(Rc::from(s.as_str())) }
        }
        "image-set" => split(args, b',').first().and_then(|s| words(s).first().map(|w| if w.starts_with("url") { image(w, u) } else { Img::Url(Rc::from(value::unquote(w).as_str())) })).unwrap_or(Img::None),
        "linear-gradient" | "repeating-linear-gradient" => {
            let mut parts = split(args, b',');
            let mut angle = 180.0;
            let mut corner = None;
            let first = parts.first().copied().unwrap_or("");
            if let Some(d) = value::degrees(first).filter(|_| first.ends_with(|c: char| c.is_ascii_alphabetic()) || first == "0") {
                angle = if old { 90.0 - d } else { d };
                parts.remove(0);
            } else if first.starts_with("to ") || old && matches!(words(first).first(), Some(&("top" | "left" | "right" | "bottom"))) {
                let k = if old { -1 } else { 1 };
                let has = |s: &str| i8::from(words(first).contains(&s));
                let (x, y) = (k * (has("right") - has("left")), k * (has("bottom") - has("top")));
                angle = match (x, y) {
                    (0, -1) => 0.0,
                    (1, 0) => 90.0,
                    (-1, 0) => 270.0,
                    _ => 180.0,
                };
                corner = (x != 0 && y != 0).then_some((x, y));
                parts.remove(0);
            } else if first.starts_with("in ") {
                parts.remove(0);
            }
            Img::Linear(angle, corner, Rc::new(stops(&parts, u)), name.starts_with("rep"))
        }
        "radial-gradient" | "repeating-radial-gradient" | "conic-gradient" | "repeating-conic-gradient" => {
            let mut parts = split(args, b',');
            let first = parts.first().copied().unwrap_or("");
            let head = first.contains(" at ") || first.starts_with("at ") || first.contains("circle") || first.contains("ellipse") || first.contains("closest") || first.contains("farthest") || first.starts_with("from ") || first.starts_with("in ") || (color(words(first).first().unwrap_or(&"")).is_none());
            let mut center = MIDDLE;
            let (mut circle, mut size, mut from) = (false, None, 0.0);
            if head {
                if let Some((_, at)) = first.split_once("at ") {
                    center = position(at, u);
                }
                circle = first.contains("circle");
                size = words(first.split("at ").next().unwrap_or("")).into_iter().find_map(|w| len(w, u)).and_then(|l| l.at_opt(None));
                from = first.strip_prefix("from ").and_then(|f| words(f).first().and_then(|w| value::degrees(w))).unwrap_or(0.0);
                parts.remove(0);
            }
            if name.ends_with("conic-gradient") {
                Img::Conic(from, center, Rc::new(stops(&parts, u)))
            } else {
                Img::Radial(circle || size.is_some(), center, Rc::new(stops(&parts, u)), size)
            }
        }
        _ => Img::None,
    }
}

fn stops(parts: &[&str], u: &Units) -> Vec<Stop> {
    let mut out: Vec<Stop> = Vec::new();
    for p in parts {
        let w = words(p);
        let Some(c) = w.iter().find_map(|w| color(w)) else { continue };
        let at: Vec<Len> = w.iter().filter_map(|w| len(w, u).or_else(|| value::degrees(w).filter(|_| w.ends_with(|c: char| c.is_ascii_alphabetic())).map(|d| Len::Lin(0.0, d / 3.6)))).collect();
        if at.is_empty() {
            out.push((c, None));
        }
        for l in at {
            out.push((c, Some(l)));
        }
    }
    out
}

fn track(v: &str, u: &Units) -> Option<Track> {
    if let Some(n) = v.strip_suffix("fr").and_then(num) {
        return Some(Track::Fr(n));
    }
    if let Some(a) = v.strip_prefix("minmax(").and_then(|a| a.strip_suffix(')')) {
        let (a, b) = a.split_at(value::split(a, b',').first()?.len());
        let (a, b) = (a.trim(), b.trim_start_matches([',', ' ']).trim());
        let least = len(a, u).unwrap_or(Len::Auto);
        return Some(match b.strip_suffix("fr").and_then(num) {
            Some(f) => Track::Range(least, Len::Auto, f),
            None => Track::Range(least, len(b, u).unwrap_or(Len::Auto), 0.0),
        });
    }
    if let Some(a) = v.strip_prefix("fit-content(").and_then(|a| a.strip_suffix(')')) {
        return len(a, u).map(Track::FitTo);
    }
    len(v, u).map(Track::Size)
}

fn tracks(v: &str, u: &Units) -> Vec<Item> {
    let mut out = Vec::new();
    for w in words(&v.replace(']', "] ")) {
        if let Some(names) = w.strip_prefix('[') {
            for n in names.trim_end_matches(']').split_ascii_whitespace() {
                out.push(Item::Name(n.to_string()));
            }
        } else if let Some(a) = w.strip_prefix("repeat(").and_then(|a| a.strip_suffix(')')) {
            let parts = split(a, b',');
            let Some(times) = parts.first() else { continue };
            let body = a[a.find(',').map_or(a.len(), |i| i + 1)..].trim();
            let inside = tracks(body, u);
            match *times {
                "auto-fill" => out.push(Item::Fill(false, plain(inside))),
                "auto-fit" => out.push(Item::Fill(true, plain(inside))),
                n => {
                    for _ in 0..(num(n).unwrap_or(1.0) as usize).min(200) {
                        out.extend(inside.iter().cloned());
                    }
                }
            }
        } else if let Some(t) = track(w, u) {
            out.push(Item::One(t));
        }
    }
    out
}

fn plain(items: Vec<Item>) -> Vec<Track> {
    items.into_iter().filter_map(|i| if let Item::One(t) = i { Some(t) } else { None }).collect()
}

fn areas(v: &str) -> Vec<Vec<String>> {
    if v == "none" {
        return Vec::new();
    }
    words(v).into_iter().filter(|w| w.starts_with(['"', '\''])).map(|w| value::unquote(w).split_ascii_whitespace().map(String::from).collect()).collect()
}

fn place(v: &str) -> Place {
    let v = v.trim();
    if v == "auto" || v.is_empty() {
        return Place::Auto;
    }
    if let Some(s) = v.strip_prefix("span ") {
        return Place::Span(num(s).unwrap_or(1.0).max(1.0) as i32);
    }
    match num(v) {
        Some(n) => Place::Line(n as i32),
        None => Place::Named(String::from(v)),
    }
}

fn content(v: &str) -> Option<Vec<Piece>> {
    if v == "none" || v == "normal" {
        return None;
    }
    let mut out = Vec::new();
    for w in words(split(v, b'/').first().unwrap_or(&v)) {
        if w.starts_with(['"', '\'']) {
            out.push(Piece::Text(value::unquote(w)));
        } else if let Some((name, a)) = value::call(w) {
            match name {
                "attr" => out.push(Piece::Attr(String::from(words(a).first().copied().unwrap_or("")))),
                "counter" | "counters" => out.push(Piece::Counter(String::from(split(a, b',').first().copied().unwrap_or("")))),
                "url" => out.push(Piece::Url(Rc::from(value::unquote(a).as_str()))),
                _ => {}
            }
        } else if w == "open-quote" {
            out.push(Piece::Text(String::from("\u{201C}")));
        } else if w == "close-quote" {
            out.push(Piece::Text(String::from("\u{201D}")));
        }
    }
    Some(out)
}

fn counters(v: &str, by: i32) -> Vec<(String, i32)> {
    let mut out: Vec<(String, i32)> = Vec::new();
    for w in words(v) {
        match (num(w), out.last_mut()) {
            (Some(n), Some(l)) => l.1 = n as i32,
            (None, _) if w != "none" => out.push((String::from(w), by)),
            _ => {}
        }
    }
    out
}

// ---------------------------------------------------------------- variables

/// `v` with every `var()` replaced; `None` when one has no value.
pub fn resolve(v: &str, vars: Option<&Vars>, initial: &BTreeMap<Atom, Rc<str>>, atoms: &Atoms, deep: u32) -> Option<String> {
    if deep > 24 || v.len() > 100_000 {
        return None;
    }
    let mut out = String::with_capacity(v.len() + 16);
    let mut rest = v;
    while let Some(i) = [rest.find("var("), rest.find("env(")].into_iter().flatten().min() {
        out.push_str(&rest[..i]);
        let body = &rest[i + 4..];
        let mut open = 1;
        let end = body.bytes().position(|b| {
            open += i32::from(b == b'(') - i32::from(b == b')');
            open == 0
        })?;
        let (name, fallback) = match body[..end].split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (body[..end].trim(), None),
        };
        let known = if rest[i..].starts_with("var(") { vars.and_then(|s| s.get(atoms.find(name))).filter(|k| &***k != NONE).or_else(|| initial.get(&atoms.find(name))) } else { None };
        match known {
            Some(k) if k.contains("var(") => out.push_str(&resolve(k, vars, initial, atoms, deep + 1)?),
            Some(k) => out.push_str(k),
            None => match fallback {
                Some(f) => out.push_str(&resolve(f, vars, initial, atoms, deep + 1)?),
                None if rest[i..].starts_with("env(") => out.push_str("0px"),
                None => return None,
            },
        }
        rest = &body[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// The value of a custom property that has none: not the same as an empty
/// one, which is a value.
pub const NONE: &str = "\0";

/// Gives `s` the custom properties among `all`.
pub fn define(s: &mut Style, all: &[&Decl], initial: &BTreeMap<Atom, Rc<str>>, lone: &[Atom], atoms: &Atoms) {
    let mut own: Vec<(Atom, Rc<str>)> = Vec::new();
    for d in all.iter().filter(|d| d.prop == Prop::Custom) {
        match own.binary_search_by_key(&d.var, |v| v.0) {
            Ok(i) => own[i].1 = d.value.clone(),
            Err(i) => own.insert(i, (d.var, d.value.clone())),
        }
    }
    own.retain(|(n, v)| &**v != "inherit" && (&**v != "unset" || lone.binary_search(n).is_ok()));
    // What the parent has and does not hand down.
    if !lone.is_empty() {
        if let Some(p) = &s.vars.0 {
            for (n, _) in p.own.iter().filter(|(n, v)| &**v != NONE && lone.binary_search(n).is_ok()) {
                if let Err(i) = own.binary_search_by_key(n, |v| v.0) {
                    if !all.iter().any(|d| d.prop == Prop::Custom && d.var == *n) {
                        own.insert(i, (*n, Rc::from(NONE)));
                    }
                }
            }
        }
    }
    if own.is_empty() {
        return;
    }
    for (_, v) in own.iter_mut().filter(|(_, v)| matches!(&**v, "initial" | "unset")) {
        *v = Rc::from(NONE);
    }
    let parent = s.vars.0.clone();
    // The same rule on every element: one set for all of them.
    if parent.as_ref().is_some_and(|p| p.own.len() == own.len() && p.own.iter().zip(&own).all(|(a, b)| a.0 == b.0 && (Rc::ptr_eq(&a.1, &b.1) || a.1 == b.1))) {
        return;
    }
    // Those that use others are resolved here, where they are defined.
    if own.iter().any(|(_, v)| v.contains("var(")) {
        let raw = Vars { own: own.clone(), parent: parent.clone() };
        for (name, v) in &mut own {
            if v.contains("var(") {
                // One that names itself means the parent's.
                let me = v.contains(atoms.name(*name)) && v.split("var(").skip(1).any(|p| p.trim_start().starts_with(atoms.name(*name)) && !p.trim_start()[atoms.name(*name).len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
                let from = if me { parent.as_deref() } else { Some(&raw) };
                *v = Rc::from(resolve(v, from, initial, atoms, 0).as_deref().unwrap_or(NONE));
            }
        }
    }
    s.vars = Scope(Some(Rc::new(Vars { own, parent })));
}

// ------------------------------------------------------------ how tags look

/// What `tag` looks like before any rule of the page.
impl Style {
    /// Of an element that takes the whole window.
    pub fn over_all(&mut self) {
        let all = Len::Lin(0.0, 100.0);
        self.display = if self.display == Display::Flex { Display::Flex } else { Display::Block };
        self.pos = Pos::Fixed;
        self.border_box = true;
        (self.w, self.h, self.min_w, self.min_h) = (all.clone(), all.clone(), all.clone(), all);
        (self.max_w, self.max_h) = (Len::Auto, Len::Auto);
        self.margin = [const { ZERO }; 4];
        self.inset = [const { ZERO }; 4];
        self.radius = [const { ZERO }; 4];
        self.border = [0.0; 4];
        self.border_on = [false; 4];
        self.z = Some(i32::MAX);
        if self.bg >> 24 == 0 {
            self.bg = 0xFF00_0000;
        }
        self.fit = Align::Center;
    }
}

pub fn ua(tag: &str, s: &mut Style) {
    let px = |v: f32| Len::Lin(v, 0.0);
    let em = |s: &Style, v: f32| Len::Lin(s.size * v, 0.0);
    match tag {
        "head" | "script" | "style" | "template" | "noscript" | "title" | "meta" | "link" | "base" | "param" | "source" | "track" | "datalist" | "area" | "option" | "optgroup" | "dialog" => {
            s.display = Display::None;
            if tag == "dialog" {
                s.pos = Pos::Absolute;
                s.margin = [const { Len::Auto }; 4];
                s.inset = [Len::Auto, ZERO, Len::Auto, ZERO];
                s.w = Len::Fit;
                s.border = [1.0; 4];
                s.border_on = [true; 4];
                s.padding = [em(s, 1.0), em(s, 1.0), em(s, 1.0), em(s, 1.0)];
                s.bg = 0xFFFF_FFFF;
            }
        }
        "html" => s.display = Display::Block,
        "body" => {
            s.display = Display::Block;
            s.margin = [px(8.0), px(8.0), px(8.0), px(8.0)];
        }
        "div" | "section" | "article" | "main" | "header" | "footer" | "nav" | "aside" | "address" | "form" | "hgroup" | "search" | "details" | "legend" | "frameset" => {
            s.slotted = tag == "details";
            s.display = Display::Block;
            if tag == "address" {
                s.italic = true;
            }
        }
        "summary" => {
            s.display = Display::ListItem;
            s.list = 9;
            s.list_inside = true;
            s.pointer = true;
        }
        "fieldset" => {
            s.display = Display::Block;
            s.border = [2.0; 4];
            s.border_on = [true; 4];
            s.border_color = [0xFFC0_C0C0; 4];
            s.margin[1] = px(2.0);
            s.margin[3] = px(2.0);
            s.padding = [em(s, 0.35), em(s, 0.75), em(s, 0.625), em(s, 0.75)];
        }
        "p" | "dl" | "blockquote" | "figure" | "pre" | "ul" | "ol" | "menu" | "dir" => {
            s.display = Display::Block;
            if tag == "pre" {
                mono(s);
                s.space = Space::Pre;
            }
            s.margin[0] = em(s, 1.0);
            s.margin[2] = em(s, 1.0);
            match tag {
                "blockquote" | "figure" => {
                    s.margin[1] = px(40.0);
                    s.margin[3] = px(40.0);
                }
                "ul" | "ol" | "menu" | "dir" => {
                    s.padding[3] = px(40.0);
                    s.list = 4;
                }
                _ => {}
            }
        }
        "li" => s.display = Display::ListItem,
        "dt" | "figcaption" => s.display = Display::Block,
        "dd" => {
            s.display = Display::Block;
            s.margin[3] = px(40.0);
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let (k, m) = match tag {
                "h1" => (2.0, 0.67),
                "h2" => (1.5, 0.83),
                "h3" => (1.17, 1.0),
                "h4" => (1.0, 1.33),
                "h5" => (0.83, 1.67),
                _ => (0.67, 2.33),
            };
            s.display = Display::Block;
            s.size *= k;
            s.heavy(700);
            s.margin[0] = em(s, m);
            s.margin[2] = em(s, m);
        }
        "hr" => {
            s.display = Display::Block;
            s.border = [1.0; 4];
            s.border_on = [true; 4];
            s.border_color = [0xFF80_8080; 4];
            s.margin = [em(s, 0.5), Len::Auto, em(s, 0.5), Len::Auto];
        }
        "center" => {
            s.display = Display::Block;
            s.text_align = Align::Center;
        }
        "b" | "strong" => s.heavy(700),
        "i" | "em" | "cite" | "var" | "dfn" => s.italic = true,
        "u" | "ins" => s.lines |= 1,
        "s" | "del" | "strike" => s.lines |= 4,
        "code" | "kbd" | "samp" | "tt" => {
            mono(s);
        }
        "small" => s.size /= 1.2,
        "big" => s.size *= 1.2,
        "sub" | "sup" => {
            s.size /= 1.2;
            s.valign = if tag == "sub" { VAlign::Sub } else { VAlign::Super };
        }
        "mark" => {
            s.bg = 0xFFFF_FF00;
            s.color = 0xFF00_0000;
        }
        "nobr" => s.space = Space::NoWrap,
        "table" => {
            s.display = Display::Table;
            s.spacing = (2.0, 2.0);
            s.border_box = true;
            s.text_align = Align::Start;
            s.indent = ZERO;
        }
        "caption" => {
            s.display = Display::Caption;
            s.text_align = Align::Center;
        }
        "tbody" => s.display = Display::RowGroup,
        "thead" => s.display = Display::HeadGroup,
        "tfoot" => s.display = Display::FootGroup,
        "tr" => s.display = Display::Row,
        "col" | "colgroup" => s.display = Display::Column,
        "td" | "th" => {
            s.display = Display::Cell;
            s.padding = [px(1.0), px(1.0), px(1.0), px(1.0)];
            s.valign = VAlign::Middle;
            if tag == "th" {
                s.heavy(700);
                s.text_align = Align::Center;
            }
        }
        "slot" => s.display = Display::Contents,
        "input" | "select" | "textarea" | "button" => {
            s.display = Display::InlineBlock;
            s.border_box = true;
            s.size = 13.333;
            s.family = Family::Sans;
            s.heavy(400);
            s.italic = false;
            s.line = Line::Normal;
            s.color = 0xFF00_0000;
            s.letter = 0.0;
            s.transform_text = 0;
            s.indent = ZERO;
            s.text_align = if tag == "button" { Align::Center } else { Align::Start };
            s.border_on = [true; 4];
            s.border = [1.0; 4];
            s.border_color = [0xFF8F_8F9D; 4];
            s.radius = [px(3.0), px(3.0), px(3.0), px(3.0)];
            s.bg = if tag == "button" { 0xFFE9_E9ED } else { 0xFFFF_FFFF };
            s.space = if tag == "textarea" { Space::PreWrap } else { Space::Normal };
            let (y, x) = if tag == "button" { (2.0, 8.0) } else { (2.0, 4.0) };
            s.padding = [px(y), px(x), px(y), px(x)];
        }
        "checkbox" | "radio" | "range" => {
            s.display = Display::InlineBlock;
            s.border_box = true;
            s.size = 13.333;
            s.margin = match tag {
                "checkbox" => [px(3.0), px(3.0), px(3.0), px(4.0)],
                "radio" => [px(3.0), px(3.0), px(0.0), px(5.0)],
                _ => core::array::from_fn(|_| px(2.0)),
            };
        }
        "img" | "video" | "canvas" | "iframe" | "embed" | "object" | "svg" | "audio" | "progress" | "meter" => {
            if tag == "iframe" {
                s.border = [2.0; 4];
                s.border_on = [true; 4];
                s.border_color = [0xFFC0_C0C0; 4];
            }
        }
        _ => {}
    }
}

fn mono(s: &mut Style) {
    let was = s.fixed();
    s.family = Family::Mono;
    s.fonts = Rc::from("monospace");
    s.fit_mono(was);
}
