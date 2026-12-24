//! The parts of the HD Audio driver that are tested on the build machine:
//! the codecs of the monitors ([`Hdmi`]), the jacks of the analog codec
//! ([`jack`]), what is special in Intel's newer controllers
//! ([`skylake`]), and their digital microphones ([`nhlt`], [`sof`],
//! [`dsp`], [`mics`]).

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod hdmi;
pub mod dsp;
pub mod jack;
pub mod mics;
pub mod nhlt;
pub mod skylake;
pub mod sof;

pub use hdmi::*;
