//! Pure-Rust Intel ICH / PCH SMBus 2.0 host controller register protocol.
//!
//! Written from public Intel ICH8 / PCH datasheets (SMBus I/O registers
//! `0x00..=0x07`, PCI `HOSTC` at `0x40`); zero unsafe code.

#![no_std]
#![forbid(unsafe_code)]

/// PCI configuration register: SMBus Host Configuration (`HOSTC`).
pub const PCI_HOSTC: u16 = 0x40;
/// `HOSTC` bit 0: SMBus Host Controller Enable (`HST_EN`).
pub const HOSTC_HST_EN: u8 = 1 << 0;
/// `HOSTC` bit 1: SMI enable (must be clear for polled/IRQ host mode).
pub const HOSTC_SMI_EN: u8 = 1 << 1;

/// PCI configuration register: SMBus I/O Base Address (BAR4, `0x20`).
pub const PCI_SMB_BASE: u16 = 0x20;
/// Mask for 16-bit I/O base address in BAR4.
pub const SMB_BASE_MASK: u32 = 0x0000_FFE0;

/// SMBus I/O register offsets relative to `SMB_BASE`.
pub const HST_STS: u16 = 0x00;
pub const HST_CNT: u16 = 0x02;
pub const HST_CMD: u16 = 0x03;
pub const XMIT_SLVA: u16 = 0x04;
pub const HST_D0: u16 = 0x05;
pub const HST_D1: u16 = 0x06;
pub const HOST_BLK_DB: u16 = 0x07;

/// `HST_STS` status bits (write-1-to-clear except `HOST_BUSY`).
pub const STS_HOST_BUSY: u8 = 1 << 0;
pub const STS_INTR: u8 = 1 << 1;
pub const STS_DEV_ERR: u8 = 1 << 2;
pub const STS_BUS_ERR: u8 = 1 << 3;
pub const STS_FAILED: u8 = 1 << 4;
pub const STS_INUSE: u8 = 1 << 6;
pub const STS_BYTE_DONE: u8 = 1 << 7;
pub const STS_ERR_MASK: u8 = STS_DEV_ERR | STS_BUS_ERR | STS_FAILED;
pub const STS_CLEAR_ALL: u8 = STS_INTR | STS_ERR_MASK | STS_BYTE_DONE | STS_INUSE;

/// `HST_CNT` command / protocol bits.
pub const CNT_KILL: u8 = 1 << 1;
pub const CNT_START: u8 = 1 << 6;
pub const PROTO_QUICK: u8 = 0x00 << 2;
pub const PROTO_BYTE: u8 = 0x01 << 2;
pub const PROTO_BYTE_DATA: u8 = 0x02 << 2;
pub const PROTO_WORD_DATA: u8 = 0x03 << 2;

/// Maximum poll iterations per transaction (~10 ms at 20 us/step).
const MAX_POLLS: usize = 500;

/// Minimal I/O port abstraction so the SMBus protocol is testable on the host.
pub trait Io {
    fn inb(&self, offset: u16) -> u8;
    fn outb(&self, offset: u16, val: u8);
    fn delay_us(&self, us: u32);
}

/// Errors returned by SMBus transactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Busy,
    Timeout,
    DevErr,
    BusErr,
    Failed,
    Unsupported,
}

/// Intel ICH/PCH SMBus host controller protocol wrapper.
pub struct Smbus<T: Io> {
    io: T,
}

impl<T: Io> Smbus<T> {
    pub const fn new(io: T) -> Self {
        Self { io }
    }

    /// Waits for `HOST_BUSY` to clear and clears any latched status bits.
    fn prepare(&self) -> Result<(), Error> {
        for _ in 0..MAX_POLLS {
            let sts = self.io.inb(HST_STS);
            if sts & STS_HOST_BUSY == 0 {
                self.io.outb(HST_STS, STS_CLEAR_ALL);
                return Ok(());
            }
            self.io.delay_us(20);
        }
        Err(Error::Busy)
    }

    /// Starts a transaction and polls `HST_STS` until completion or error.
    fn run(&self, proto: u8) -> Result<(), Error> {
        self.io.outb(HST_CNT, proto | CNT_START);
        for _ in 0..MAX_POLLS {
            let sts = self.io.inb(HST_STS);
            if sts & STS_HOST_BUSY == 0 && (sts & (STS_INTR | STS_ERR_MASK)) != 0 {
                self.io.outb(HST_STS, STS_CLEAR_ALL);
                if sts & STS_FAILED != 0 {
                    return Err(Error::Failed);
                }
                if sts & STS_BUS_ERR != 0 {
                    return Err(Error::BusErr);
                }
                if sts & STS_DEV_ERR != 0 {
                    return Err(Error::DevErr);
                }
                return Ok(());
            }
            self.io.delay_us(20);
        }
        // Abort hung transaction cleanly.
        self.io.outb(HST_CNT, CNT_KILL);
        self.io.delay_us(50);
        self.io.outb(HST_CNT, 0);
        self.io.outb(HST_STS, STS_CLEAR_ALL);
        Err(Error::Timeout)
    }

    /// Sends a 0-byte SMBus Quick Write probe to detect a slave at 7-bit `addr`.
    pub fn quick_probe(&self, addr: u8) -> bool {
        if self.prepare().is_err() {
            return false;
        }
        self.io.outb(XMIT_SLVA, (addr & 0x7F) << 1);
        self.run(PROTO_QUICK).is_ok()
    }

    /// SMBus Receive Byte (`addr`, no command byte).
    pub fn read_byte(&self, addr: u8) -> Result<u8, Error> {
        self.prepare()?;
        self.io.outb(XMIT_SLVA, ((addr & 0x7F) << 1) | 1);
        self.run(PROTO_BYTE)?;
        Ok(self.io.inb(HST_D0))
    }

    /// SMBus Send Byte (`addr`, single byte).
    pub fn write_byte(&self, addr: u8, val: u8) -> Result<(), Error> {
        self.prepare()?;
        self.io.outb(XMIT_SLVA, (addr & 0x7F) << 1);
        self.io.outb(HST_CMD, val);
        self.run(PROTO_BYTE)
    }

    /// SMBus Read Byte Data (`addr`, register `cmd`).
    pub fn read_byte_data(&self, addr: u8, cmd: u8) -> Result<u8, Error> {
        self.prepare()?;
        self.io.outb(XMIT_SLVA, ((addr & 0x7F) << 1) | 1);
        self.io.outb(HST_CMD, cmd);
        self.run(PROTO_BYTE_DATA)?;
        Ok(self.io.inb(HST_D0))
    }

    /// SMBus Write Byte Data (`addr`, register `cmd`, `val`).
    pub fn write_byte_data(&self, addr: u8, cmd: u8, val: u8) -> Result<(), Error> {
        self.prepare()?;
        self.io.outb(XMIT_SLVA, (addr & 0x7F) << 1);
        self.io.outb(HST_CMD, cmd);
        self.io.outb(HST_D0, val);
        self.run(PROTO_BYTE_DATA)
    }

    /// SMBus Read Word Data (`addr`, register `cmd`, little-endian u16).
    pub fn read_word_data(&self, addr: u8, cmd: u8) -> Result<u16, Error> {
        self.prepare()?;
        self.io.outb(XMIT_SLVA, ((addr & 0x7F) << 1) | 1);
        self.io.outb(HST_CMD, cmd);
        self.run(PROTO_WORD_DATA)?;
        let lo = self.io.inb(HST_D0) as u16;
        let hi = self.io.inb(HST_D1) as u16;
        Ok(lo | (hi << 8))
    }

    /// SMBus Write Word Data (`addr`, register `cmd`, little-endian u16).
    pub fn write_word_data(&self, addr: u8, cmd: u8, val: u16) -> Result<(), Error> {
        self.prepare()?;
        self.io.outb(XMIT_SLVA, (addr & 0x7F) << 1);
        self.io.outb(HST_CMD, cmd);
        self.io.outb(HST_D0, val as u8);
        self.io.outb(HST_D1, (val >> 8) as u8);
        self.run(PROTO_WORD_DATA)
    }

    /// Translates a generic I²C `(write, read)` transfer into SMBus transactions.
    pub fn transfer(&self, addr: u8, write: &[u8], read: &mut [u8]) -> Result<(), Error> {
        match (write.len(), read.len()) {
            (0, 0) => {
                if self.quick_probe(addr) {
                    Ok(())
                } else {
                    Err(Error::DevErr)
                }
            }
            (0, 1) => {
                read[0] = self.read_byte(addr)?;
                Ok(())
            }
            (1, 0) => self.write_byte(addr, write[0]),
            (1, 1) => {
                read[0] = self.read_byte_data(addr, write[0])?;
                Ok(())
            }
            (1, 2) => {
                let w = self.read_word_data(addr, write[0])?;
                read[0] = w as u8;
                read[1] = (w >> 8) as u8;
                Ok(())
            }
            (2, 0) => self.write_byte_data(addr, write[0], write[1]),
            (3, 0) => self.write_word_data(addr, write[0], u16::from_le_bytes([write[1], write[2]])),
            _ => Err(Error::Unsupported),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    struct FakeSmbusIo {
        sts: Cell<u8>,
        cnt: Cell<u8>,
        cmd: Cell<u8>,
        slva: Cell<u8>,
        d0: Cell<u8>,
        d1: Cell<u8>,
        next_sts: Cell<u8>,
    }

    impl FakeSmbusIo {
        fn new(next_sts: u8, d0: u8, d1: u8) -> Self {
            Self {
                sts: Cell::new(0),
                cnt: Cell::new(0),
                cmd: Cell::new(0),
                slva: Cell::new(0),
                d0: Cell::new(d0),
                d1: Cell::new(d1),
                next_sts: Cell::new(next_sts),
            }
        }
    }

    impl Io for FakeSmbusIo {
        fn inb(&self, offset: u16) -> u8 {
            match offset {
                HST_STS => self.sts.get(),
                HST_CNT => self.cnt.get(),
                HST_CMD => self.cmd.get(),
                XMIT_SLVA => self.slva.get(),
                HST_D0 => self.d0.get(),
                HST_D1 => self.d1.get(),
                _ => 0,
            }
        }

        fn outb(&self, offset: u16, val: u8) {
            match offset {
                HST_STS => self.sts.set(self.sts.get() & !val),
                HST_CNT => {
                    self.cnt.set(val);
                    if val & CNT_START != 0 {
                        self.sts.set(self.next_sts.get());
                    }
                }
                HST_CMD => self.cmd.set(val),
                XMIT_SLVA => self.slva.set(val),
                HST_D0 => self.d0.set(val),
                HST_D1 => self.d1.set(val),
                _ => {}
            }
        }

        fn delay_us(&self, _us: u32) {}
    }

    #[test]
    fn read_word_data_should_return_little_endian_word() {
        let smb = Smbus::new(FakeSmbusIo::new(STS_INTR, 0x34, 0x12));
        let word = smb.read_word_data(0x50, 0x02).expect("read_word_data should succeed");
        assert_eq!(word, 0x1234);
        assert_eq!(smb.io.slva.get(), (0x50 << 1) | 1);
        assert_eq!(smb.io.cmd.get(), 0x02);
        assert_eq!(smb.io.cnt.get(), PROTO_WORD_DATA | CNT_START);
    }

    #[test]
    fn dev_err_should_report_nack_and_fail_probe() {
        let smb = Smbus::new(FakeSmbusIo::new(STS_DEV_ERR, 0, 0));
        assert!(!smb.quick_probe(0x55));
        assert_eq!(smb.read_byte_data(0x55, 0x00), Err(Error::DevErr));
    }

    #[test]
    fn transfer_should_dispatch_byte_and_word_operations() {
        let smb = Smbus::new(FakeSmbusIo::new(STS_INTR, 0xAB, 0xCD));
        let mut buf = [0u8; 2];
        smb.transfer(0x50, &[0x05], &mut buf).expect("1-write 2-read should map to read_word_data");
        assert_eq!(buf, [0xAB, 0xCD]);

        smb.transfer(0x50, &[0x01, 0x42], &mut []).expect("2-write should map to write_byte_data");
        assert_eq!(smb.io.cmd.get(), 0x01);
        assert_eq!(smb.io.d0.get(), 0x42);
    }
}
