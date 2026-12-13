//! The first start's logic, kept apart from the drawing so that it can be
//! tested on the host without a screen:
//!
//! - [`manifest`]: the profiles (Base, School Kit, JustOS Dev Kit),
//!   each a `.profile` file in `sys:/system/profiles` with what it turns
//!   on ([`manifest::Feature`]) and what it installs
//!   ([`manifest::Package`]: a program of the store's catalog or a Debian
//!   package);
//! - [`plan`]: what the profiles chosen still have to install, and the
//!   queue that installs it in the background after the setup (kept on
//!   disk, so that it goes on after a restart; the dynamic bar shows it);
//! - [`oobe`]: the setup's steps and what moves between them (checks,
//!   the JustOS Link step, the choices it ends with).
//!
//! The kernel's `gui/setup.rs` draws the steps and does what
//! [`oobe::Effect`] asks; `store.rs` and `gui/apps/debinst.rs` install
//! what [`plan::Queue`] hands out.

#![no_std]

extern crate alloc;

pub mod manifest;
pub mod oobe;
pub mod plan;

#[cfg(test)]
mod tests;
