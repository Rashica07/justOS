//! The hardware side of the ath9k driver for the AR9002 family (AR9285,
//! AR9287), over a register interface ([`Io`]) so that it runs against a
//! mock on the build machine.
//!
//! The registers, tables and sequences come from the Linux v6.12 ath9k
//! driver (hw.c, ar9002_hw.c, ar9002_phy.c, ar5008_phy.c, ar9002_calib.c,
//! calib.c, eeprom.c, eeprom_4k.c, eeprom_9287.c, mac.c, ar9002_mac.c,
//! xmit.c, recv.c, key.c),
//! Copyright (c) 2008-2011 Atheros Communications Inc., ISC licence:
//!
//! Permission to use, copy, modify, and/or distribute this software for any
//! purpose with or without fee is hereby granted, provided that the above
//! copyright notice and this permission notice appear in all copies.
//!
//! THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
//! WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
//! MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
//! ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
//! WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
//! ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
//! OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod ar9003;
pub mod calib;
pub mod eeprom;
pub mod hw;
pub mod mac;
pub mod rate;
pub mod regs;
pub mod tables;

#[cfg(test)]
mod tests;

pub(crate) use regs as r;

/// The card's registers and a busy wait.
pub trait Io {
    fn read(&self, reg: u32) -> u32;
    fn write(&self, reg: u32, value: u32);
    fn delay_us(&self, us: u32);
}

/// What went wrong, and a number that says more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fail(pub &'static str, pub u32);

pub type Res<T> = Result<T, Fail>;

/// The value of a field: ath9k's `SM(value, FIELD)` (the shift of a field is
/// the position of the lowest bit of its mask; `gen.py` checks it).
pub const fn sm(value: u32, field: u32) -> u32 {
    (value << field.trailing_zeros()) & field
}

/// ath9k's `MS(register, FIELD)`.
pub const fn ms(register: u32, field: u32) -> u32 {
    (register & field) >> field.trailing_zeros()
}

/// `REG_RMW(reg, set, clr)`.
pub(crate) fn rmw(io: &impl Io, reg: u32, set: u32, clr: u32) {
    let v = io.read(reg);
    io.write(reg, (v & !clr) | set);
}

pub(crate) fn set_bit(io: &impl Io, reg: u32, bits: u32) {
    rmw(io, reg, bits, 0);
}

pub(crate) fn clr_bit(io: &impl Io, reg: u32, bits: u32) {
    rmw(io, reg, 0, bits);
}

/// `REG_RMW_FIELD`.
pub(crate) fn field(io: &impl Io, reg: u32, mask: u32, value: u32) {
    rmw(io, reg, sm(value, mask), mask);
}

/// `ath9k_hw_wait`: up to 100 ms for `reg & mask == value`.
pub(crate) fn wait(io: &impl Io, reg: u32, mask: u32, value: u32) -> bool {
    for _ in 0..r::AH_WAIT_TIMEOUT / r::AH_TIME_QUANTUM {
        if io.read(reg) & mask == value {
            return true;
        }
        io.delay_us(r::AH_TIME_QUANTUM);
    }
    false
}

/// The chips the driver handles. The AR9003 ones are not among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    Ar9285,
    Ar9287,
}

impl Chip {
    pub fn from_pci(vendor: u16, device: u16) -> Option<Chip> {
        match (vendor, device) {
            (0x168c, 0x002b) => Some(Chip::Ar9285),
            (0x168c, 0x002e) => Some(Chip::Ar9287),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Chip::Ar9285 => "AR9285",
            Chip::Ar9287 => "AR9287",
        }
    }
}

/// The MAC version and revision in the AR_SREV register
/// (`ath9k_hw_read_revisions`).
pub fn revisions(srev: u32) -> (u32, u32) {
    if srev & r::AR_SREV_ID == 0xff {
        ((srev & r::AR_SREV_VERSION2) >> r::AR_SREV_TYPE2_S, ms(srev, r::AR_SREV_REVISION2))
    } else {
        (ms(srev, r::AR_SREV_VERSION), srev & r::AR_SREV_REVISION)
    }
}

/// The chip and revision, if the driver handles them: AR9285 1.2 (the only
/// one ath9k has tables for), AR9287 1.1 and later.
pub fn supported(srev: u32) -> Option<(Chip, u32)> {
    if srev == u32::MAX {
        return None;
    }
    match revisions(srev) {
        (r::AR_SREV_VERSION_9285, rev) if rev >= r::AR_SREV_REVISION_9285_12 => Some((Chip::Ar9285, rev)),
        (r::AR_SREV_VERSION_9287, rev) if rev >= r::AR_SREV_REVISION_9287_11 => Some((Chip::Ar9287, rev)),
        _ => None,
    }
}
