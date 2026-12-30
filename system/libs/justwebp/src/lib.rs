//! WebP decoding for justOS: image-webp 0.2.5 (MIT or Apache-2.0, see the
//! LICENSE files), without its encoder and without the standard library.

#![forbid(unsafe_code)]
// Kept as upstream wrote it; the encoder that used these parts is gone.
#![allow(dead_code, clippy::all)]
#![no_std]
#![recursion_limit = "256"]

extern crate alloc;

pub use decoder::{DecodingError, LoopCount, UpsamplingMethod, WebPDecodeOptions, WebPDecoder};
pub use io::Cursor;

pub mod io;
mod alpha_blending;
mod decoder;
mod extended;
mod lossless;
mod lossy;

