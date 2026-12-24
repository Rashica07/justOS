//! The parts of the HD Audio driver that are tested on the build machine:
//! the codecs of the monitors ([`Hdmi`]), the jacks of the analog codec
//! ([`jack`]), and what is special in Intel's newer controllers
//! ([`skylake`]).

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod hdmi;
pub mod jack;
pub mod skylake;

pub use hdmi::*;
