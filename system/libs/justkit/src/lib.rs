//! just UI for justOS.
//!
//! just UI (github.com/justapps-it/justUi) is the look of justOS: dark
//! glass, white text, white pills, translucent white surfaces, list rows
//! joined in corner groups, Lucide's line icons, Allo. This
//! library draws it on a [`justgfx::Canvas`] for the system's own apps (in
//! the kernel) and for programs with windows (justScript's views among
//! them), so that everything on screen is made of the same parts:
//!
//! - [`color`]: the palette, as `0xAARRGGBB`;
//! - [`symbols`]: Lucide's icons by name, from the symbols atlas;
//! - [`persian`]: the letters of Persian and Arabic, read when needed;
//! - [`text`]: the system font at just UI's sizes and weights;
//! - [`kit`]: the components (buttons, rows, toggles, fields, alerts...)
//!   and their measures ([`kit::size`]).
//!
//! Like justgfx it uses integer arithmetic only: the kernel has no floating
//! point.

#![no_std]
// Drawing calls take a canvas, a place, a text and a colour.
#![allow(clippy::too_many_arguments)]

extern crate alloc;

pub mod color;
pub mod kit;
pub mod letters;
pub mod symbols;
pub mod text;

pub use kit::{corners, group_corners, Align, Button, Chevron, Day, Field, FieldKind, Kit, Row, Style};
pub use symbols::{icon, Symbols};
pub use text::{font, Weight};
