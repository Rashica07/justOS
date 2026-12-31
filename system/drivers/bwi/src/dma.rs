//! Broadcom 32-bit DMA descriptor rings and 802.11 TX/RX frame headers.

/// Base MMIO offset of DMA engine `0` (32-bit descriptor mode, 0x200 + 0x20 * engine).
pub const DMA32_BASE: u32 = 0x0200;
/// Stride between consecutive DMA engines.
pub const DMA32_STRIDE: u32 = 0x20;

/// DMA engine register offsets relative to `DMA32_BASE + engine * DMA32_STRIDE`.
pub const DMA32_TXCTL: u32 = 0x00;
pub const DMA32_TXRING: u32 = 0x04;
pub const DMA32_TXINDEX: u32 = 0x08;
pub const DMA32_TXSTATUS: u32 = 0x0C;
pub const DMA32_RXCTL: u32 = 0x10;
pub const DMA32_RXRING: u32 = 0x14;
pub const DMA32_RXINDEX: u32 = 0x18;
pub const DMA32_RXSTATUS: u32 = 0x1C;

/// `DMA32_TXCTL` / `DMA32_RXCTL` enable bit.
pub const DMA_CTL_ENABLE: u32 = 0x0000_0001;
/// `DMA32_TXCTL` / `DMA32_RXCTL` parity-check disable bit.
pub const DMA_CTL_PARITY_DISABLE: u32 = 0x0000_0800;

/// Descriptor `ctl` flags: start of frame, end of frame, end of ring, generate IRQ.
pub const DESC_CTL_SOF: u32 = 1 << 31;
pub const DESC_CTL_EOF: u32 = 1 << 30;
pub const DESC_CTL_IOC: u32 = 1 << 29;
pub const DESC_CTL_EOT: u32 = 1 << 28;
pub const DESC_CTL_LEN_MASK: u32 = 0x0000_1FFF;

/// 32-bit Broadcom SSB DMA descriptor (8 bytes, hardware layout).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DmaDesc32 {
    pub ctl: u32,
    pub addr: u32,
}

impl DmaDesc32 {
    /// Builds a single-fragment TX or RX descriptor.
    pub fn new(phys_addr: u32, len: u16, sof: bool, eof: bool, ioc: bool, eot: bool) -> Self {
        let mut ctl = (len as u32) & DESC_CTL_LEN_MASK;
        if sof {
            ctl |= DESC_CTL_SOF;
        }
        if eof {
            ctl |= DESC_CTL_EOF;
        }
        if ioc {
            ctl |= DESC_CTL_IOC;
        }
        if eot {
            ctl |= DESC_CTL_EOT;
        }
        Self { ctl, addr: phys_addr }
    }

    pub fn byte_len(self) -> usize {
        (self.ctl & DESC_CTL_LEN_MASK) as usize
    }
}

/// Pure-Rust ring index tracker for `N` descriptors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingCursor {
    pub head: usize,
    pub tail: usize,
    pub count: usize,
}

impl RingCursor {
    pub const fn new(count: usize) -> Self {
        Self { head: 0, tail: 0, count }
    }

    pub fn is_empty(&self) -> bool {
        self.head == self.tail
    }

    pub fn is_full(&self) -> bool {
        (self.head + 1) % self.count == self.tail
    }

    /// Advances producer `head` and returns the slot index, or `None` if full.
    pub fn push(&mut self) -> Option<usize> {
        if self.is_full() {
            return None;
        }
        let slot = self.head;
        self.head = (self.head + 1) % self.count;
        Some(slot)
    }

    /// Advances consumer `tail` and returns the completed slot index, or `None` if empty.
    pub fn pop(&mut self) -> Option<usize> {
        if self.is_empty() {
            return None;
        }
        let slot = self.tail;
        self.tail = (self.tail + 1) % self.count;
        Some(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desc32_should_encode_flags_and_length() {
        let d = DmaDesc32::new(0x0123_4000, 1536, true, true, true, false);
        assert_eq!(d.addr, 0x0123_4000);
        assert_eq!(d.byte_len(), 1536);
        assert_ne!(d.ctl & DESC_CTL_SOF, 0);
        assert_ne!(d.ctl & DESC_CTL_EOF, 0);
        assert_ne!(d.ctl & DESC_CTL_IOC, 0);
        assert_eq!(d.ctl & DESC_CTL_EOT, 0);
    }

    #[test]
    fn ring_cursor_should_wrap_and_detect_full_empty() {
        let mut r = RingCursor::new(4);
        assert!(r.is_empty());
        assert_eq!(r.push(), Some(0));
        assert_eq!(r.push(), Some(1));
        assert_eq!(r.push(), Some(2));
        assert!(r.is_full());
        assert_eq!(r.push(), None);
        assert_eq!(r.pop(), Some(0));
        assert!(!r.is_full());
        assert_eq!(r.push(), Some(3));
        assert_eq!(r.pop(), Some(1));
        assert_eq!(r.pop(), Some(2));
        assert_eq!(r.pop(), Some(3));
        assert!(r.is_empty());
    }
}
