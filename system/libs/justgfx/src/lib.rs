//! Drawing for justOS, shared by the kernel's interface and by programs with
//! windows: pixel buffers and shapes ([`gfx`]), text from the font atlas
//! ([`font`], from right to left with [`rtl`]) and QOI pictures ([`qoi`]).

#![no_std]

extern crate alloc;

pub mod emoji;
pub mod extra;
pub mod font;
pub mod gfx;
pub mod qoi;
pub mod rtl;

pub use font::{Font, Fonts};
pub use gfx::{blend, mix, Canvas, Rect, over};
