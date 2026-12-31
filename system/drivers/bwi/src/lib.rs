//! Hardware-independent SSB backplane and SPROM logic for Broadcom
//! BCM4311/BCM4312 802.11b/g SoftMAC cards.
//!
//! Written from public SSB/SPROM register specifications; no unsafe code.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod dma;
pub mod fw;
pub mod phy;
pub mod regs;
pub mod sprom;
pub mod ssb;

/// Minimal access to BAR0 and the PCI window selector (`PCI_BAR0_WIN`).
pub trait Io {
    /// Reads a 32-bit value from BAR0 MMIO at byte `offset`.
    fn read32(&self, offset: u32) -> u32;
    /// Reads a 16-bit value from BAR0 MMIO at byte `offset`.
    fn read16(&self, offset: u32) -> u16;
    /// Writes a 32-bit value to BAR0 MMIO at byte `offset`.
    fn write32(&self, offset: u32, val: u32);
    /// Writes a 16-bit value to BAR0 MMIO at byte `offset`.
    fn write16(&self, offset: u32, val: u16);
    /// Writes the SSB core base address into PCI config register `PCI_BAR0_WIN`.
    fn set_window(&self, addr: u32);
    /// Waits for at least `us` microseconds between hardware register steps.
    fn delay_us(&self, us: u32);
}

/// Errors returned during SSB enumeration, SPROM parsing, or firmware loading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// BAR0 returned all-ones (device did not answer).
    NoResponse,
    /// No ChipCommon or 802.11 core was found on the backplane.
    MissingCore(u16),
    /// SPROM size or revision is not supported by this parser.
    UnsupportedSprom(u8),
    /// SPROM CRC-8 verification failed.
    BadSpromCrc { expected: u8, actual: u8 },
    /// Firmware file is truncated, has a bad header, or invalid record size.
    BadFirmware,
}
