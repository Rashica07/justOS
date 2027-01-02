//! The touchpads of laptops: the I²C controller they sit behind, the
//! protocol they speak (HID over I²C) and what their fingers mean.
//!
//! * [`dw`] — the Synopsys DesignWare I²C controller of Intel (LPSS) and
//!   AMD chipsets, driven by polling.
//! * [`edid`] — the size of a monitor, and the mode that suits it.
//! * [`hid`] — HID over I²C (Microsoft's protocol, ACPI id `PNP0C50`):
//!   descriptors, reset, power, reports.
//! * [`touch`] — fingers to pointer motion, clicks and scrolling, the way
//!   Windows does it with a precision touchpad: tap to click, two fingers
//!   to scroll and for the right button, the corner of a clickpad.
//!
//! Everything here reaches the hardware through small traits, so the
//! tests run it against simulated controllers and touchpads; the drivers
//! (`i2cdw`, `i2chid`) give it the real registers.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod ddcci;
pub mod dw;
pub mod edid;
pub mod hid;
pub mod touch;

/// Why an I²C transaction failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nobody acknowledged the address (no such device, or asleep).
    NoAck,
    /// The controller gave up (lost arbitration, a byte not acknowledged).
    Aborted(u32),
    Timeout,
    /// The device's answer makes no sense.
    Protocol,
}

/// Time for code that waits on hardware.
pub trait Clock {
    fn now_ms(&self) -> u64;
    /// Called while waiting: lets other threads run.
    fn relax(&self) {}
    fn sleep_ms(&self, ms: u64) {
        let end = self.now_ms() + ms;
        while self.now_ms() < end {
            self.relax();
        }
    }
}
