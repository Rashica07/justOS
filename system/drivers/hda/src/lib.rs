//! The parts of the HD Audio driver that are tested on the build machine:
//! the codecs of the monitors ([`Hdmi`]) and the jacks of the analog codec
//! ([`jack`]).

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod hdmi;
pub mod jack;

pub use hdmi::*;
