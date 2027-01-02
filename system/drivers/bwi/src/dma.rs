//! Broadcom 32-bit DMA descriptor rings and 802.11 TX/RX frame headers.

/// Base MMIO offset of DMA engine `0` (32-bit descriptor mode, 0x200 + 0x20 * engine).
pub const DMA32_BASE: u32 = 0x0200;
/// Client-mode SSB-to-PCI DMA translation window offset (`SSB_PCI_DMA`, 1 GiB).
pub const SSB_PCI_DMA: u32 = 0x4000_0000;

/// Translates a host 32-bit physical address into the SSB PCI DMA window.
pub const fn dma_addr(phys: u32) -> u32 {
    phys | SSB_PCI_DMA
}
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

/// Size of a Broadcom `b43` FW4 RX frame header preceding the 802.11 frame.
pub const RX_HDR_FW4_LEN: usize = 30;
/// Offset of the 802.11 frame inside a `b43` FW4 TX header buffer.
pub const TX_HDR_FW4_LEN: usize = 104;
/// Number of descriptors in the TX and RX rings.
pub const RING_DESC_COUNT: usize = 16;
/// Size of each DMA TX/RX frame buffer in bytes.
pub const FRAME_BUF_SIZE: usize = 2048;

/// `b43_txhdr_fw4` MAC control flags: use 1 Mbps OFDM/CCK auto-fallback and wait for ACK on unicast.
const TX_MAC_CTL_LONG_RETRY: u32 = 0x0000_0008;
const TX_MAC_CTL_ACK: u32 = 0x0000_0001;
/// `b43_txhdr_fw4` PHY control flag: OFDM/CCK G-band modulation.
const TX_PHY_CTL_MOD_CCK: u16 = 0x0000;

/// Builds a minimal `b43_txhdr_fw4` header followed by `frame` inside `out`.
///
/// Returns the total byte count to pass to DMA (`TX_HDR_FW4_LEN + frame.len()`),
/// or `None` if `frame` is empty or `out` is too small.
pub fn build_tx_frame_fw4(out: &mut [u8], frame: &[u8], cookie: u16) -> Option<usize> {
    if frame.is_empty() {
        return None;
    }
    let total = TX_HDR_FW4_LEN.checked_add(frame.len())?;
    let dst = out.get_mut(..total)?;
    dst[..TX_HDR_FW4_LEN].fill(0);

    // Offset 0x00: mac_ctl (u32 LE) — request ACK for non-multicast destination address.
    let is_multicast = frame.get(4).is_some_and(|b| b & 0x01 != 0);
    let mut mac_ctl = TX_MAC_CTL_LONG_RETRY;
    if !is_multicast {
        mac_ctl |= TX_MAC_CTL_ACK;
    }
    dst[0x00..0x04].copy_from_slice(&mac_ctl.to_le_bytes());

    // Offset 0x04: mac_bcnt (u16 LE) — frame length including placeholder FCS.
    let bcnt = (frame.len() as u16).saturating_add(4);
    dst[0x04..0x06].copy_from_slice(&bcnt.to_le_bytes());

    // Offset 0x06: phy_ctl (u16 LE).
    dst[0x06..0x08].copy_from_slice(&TX_PHY_CTL_MOD_CCK.to_le_bytes());

    // Offset 0x10: cookie (u16 LE) identifying the ring slot for TX status matching.
    dst[0x10..0x12].copy_from_slice(&cookie.to_le_bytes());

    dst[TX_HDR_FW4_LEN..total].copy_from_slice(frame);
    Some(total)
}

/// Decodes the hardware's current descriptor slot index from `DMA32_RXSTATUS`.
pub fn current_desc_slot(status: u32, desc_count: usize) -> usize {
    if desc_count == 0 {
        return 0;
    }
    let byte_off = (status & DESC_CTL_LEN_MASK) as usize;
    (byte_off / core::mem::size_of::<DmaDesc32>()) % desc_count
}

/// Decoded metadata from a `b43` FW4 RX frame header (first 30 bytes of an RX buffer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RxHeader {
    pub frame_len: u16,
    pub rssi_dbm: i8,
    pub channel: u8,
}

impl RxHeader {
    /// Parses the leading `RX_HDR_FW4_LEN` bytes of an RX DMA buffer.
    pub fn parse(buf: &[u8]) -> Option<Self> {
        let hdr = buf.get(..RX_HDR_FW4_LEN)?;
        let frame_len = u16::from_le_bytes([hdr[0], hdr[1]]);
        let rssi_raw = hdr[6];
        let rssi_dbm = (rssi_raw as i16 - 95).clamp(-128, 0) as i8;
        let chan_stat = u16::from_le_bytes([hdr[10], hdr[11]]);
        let channel = ((chan_stat >> 3) & 0xFF) as u8;
        Some(Self { frame_len, rssi_dbm, channel })
    }
}

/// Returns the MMIO base offset for 32-bit DMA engine `engine`.
pub const fn engine_base(engine: u32) -> u32 {
    DMA32_BASE + engine * DMA32_STRIDE
}

/// Resets and enables a 32-bit DMA RX engine with ring base physical address `ring_phys`.
pub fn enable_rx<T: crate::Io>(io: &T, engine: u32, ring_phys: u32) {
    let base = engine_base(engine);
    io.write32(base + DMA32_RXCTL, 0);
    io.write32(base + DMA32_RXRING, ring_phys);
    io.write32(base + DMA32_RXCTL, DMA_CTL_ENABLE | DMA_CTL_PARITY_DISABLE);
}

/// Resets and enables a 32-bit DMA TX engine with ring base physical address `ring_phys`.
pub fn enable_tx<T: crate::Io>(io: &T, engine: u32, ring_phys: u32) {
    let base = engine_base(engine);
    io.write32(base + DMA32_TXCTL, 0);
    io.write32(base + DMA32_TXRING, ring_phys);
    io.write32(base + DMA32_TXCTL, DMA_CTL_ENABLE | DMA_CTL_PARITY_DISABLE);
}

/// Updates the TX producer index (byte offset past the last queued descriptor).
pub fn kick_tx<T: crate::Io>(io: &T, engine: u32, byte_offset: u32) {
    io.write32(engine_base(engine) + DMA32_TXINDEX, byte_offset);
}

/// Updates the RX consumer/replenish index (byte offset past the last posted descriptor).
pub fn kick_rx<T: crate::Io>(io: &T, engine: u32, byte_offset: u32) {
    io.write32(engine_base(engine) + DMA32_RXINDEX, byte_offset);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    struct FakeDmaIo {
        rx_ctl: Cell<u32>,
        rx_ring: Cell<u32>,
        rx_idx: Cell<u32>,
        tx_ctl: Cell<u32>,
        tx_ring: Cell<u32>,
        tx_idx: Cell<u32>,
    }

    impl crate::Io for FakeDmaIo {
        fn read32(&self, _offset: u32) -> u32 {
            0
        }
        fn read16(&self, _offset: u32) -> u16 {
            0
        }
        fn write32(&self, offset: u32, val: u32) {
            match offset {
                o if o == DMA32_BASE + DMA32_RXCTL => self.rx_ctl.set(val),
                o if o == DMA32_BASE + DMA32_RXRING => self.rx_ring.set(val),
                o if o == DMA32_BASE + DMA32_RXINDEX => self.rx_idx.set(val),
                o if o == DMA32_BASE + DMA32_TXCTL => self.tx_ctl.set(val),
                o if o == DMA32_BASE + DMA32_TXRING => self.tx_ring.set(val),
                o if o == DMA32_BASE + DMA32_TXINDEX => self.tx_idx.set(val),
                _ => {}
            }
        }
        fn write16(&self, _offset: u32, _val: u16) {}
        fn set_window(&self, _addr: u32) {}
        fn delay_us(&self, _us: u32) {}
    }

    #[test]
    fn rx_header_should_decode_len_rssi_and_channel() {
        let mut buf = [0u8; RX_HDR_FW4_LEN + 24];
        buf[0..2].copy_from_slice(&128u16.to_le_bytes());
        buf[6] = 40; // 40 - 95 = -55 dBm
        buf[10..12].copy_from_slice(&(6u16 << 3).to_le_bytes());

        let hdr = RxHeader::parse(&buf).expect("valid rx header");
        assert_eq!(hdr.frame_len, 128);
        assert_eq!(hdr.rssi_dbm, -55);
        assert_eq!(hdr.channel, 6);
        assert_eq!(RxHeader::parse(&buf[..10]), None);
    }

    #[test]
    fn dma_enable_and_kick_should_program_engine_registers() {
        let io = FakeDmaIo {
            rx_ctl: Cell::new(0),
            rx_ring: Cell::new(0),
            rx_idx: Cell::new(0),
            tx_ctl: Cell::new(0),
            tx_ring: Cell::new(0),
            tx_idx: Cell::new(0),
        };
        enable_rx(&io, 0, 0x0040_0000);
        enable_tx(&io, 0, 0x0041_0000);
        kick_rx(&io, 0, 64);
        kick_tx(&io, 0, 16);

        assert_eq!(io.rx_ring.get(), 0x0040_0000);
        assert_eq!(io.rx_ctl.get(), DMA_CTL_ENABLE | DMA_CTL_PARITY_DISABLE);
        assert_eq!(io.rx_idx.get(), 64);
        assert_eq!(io.tx_ring.get(), 0x0041_0000);
        assert_eq!(io.tx_ctl.get(), DMA_CTL_ENABLE | DMA_CTL_PARITY_DISABLE);
        assert_eq!(io.tx_idx.get(), 16);
    }

    #[test]
    fn build_tx_frame_fw4_should_write_header_and_payload() {
        let mut out = [0xAAu8; TX_HDR_FW4_LEN + 16];
        let frame = [0x80u8, 0x00, 0x00, 0x00, 0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
        let total = build_tx_frame_fw4(&mut out, &frame, 0x0007).expect("valid tx frame");
        assert_eq!(total, TX_HDR_FW4_LEN + frame.len());
        assert_eq!(u32::from_le_bytes(out[0..4].try_into().unwrap()), TX_MAC_CTL_LONG_RETRY | TX_MAC_CTL_ACK);
        assert_eq!(u16::from_le_bytes(out[4..6].try_into().unwrap()), (frame.len() as u16) + 4);
        assert_eq!(u16::from_le_bytes(out[0x10..0x12].try_into().unwrap()), 0x0007);
        assert_eq!(&out[TX_HDR_FW4_LEN..total], &frame);
        assert_eq!(build_tx_frame_fw4(&mut out, &[], 0), None);
    }

    #[test]
    fn current_desc_slot_should_wrap_by_descriptor_size() {
        assert_eq!(current_desc_slot(0, 16), 0);
        assert_eq!(current_desc_slot(24, 16), 3);
        assert_eq!(current_desc_slot(16 * 8 + 16, 16), 2);
    }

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
