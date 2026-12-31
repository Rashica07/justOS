//! Films and their sound, for the pages of Point: MP4 files ([`mp4`]),
//! H.264 pictures ([`h264`]) and AAC sound ([`aac`]).
//!
//! Files come from anywhere: a damaged one plays as far as it can be read,
//! or not at all, and nothing here panics on it.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod aac;
mod bits;
mod fft;
pub mod h264;
pub mod mp4;
pub mod play;
mod show;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Of a kind that is not known here.
    Unsupported,
    Damaged,
}

pub type Result<T> = core::result::Result<T, Error>;
