//! The card itself: its registers (through the map of `mt76_fw::locate`),
//! the DMA rings, the messages to its MCU and the firmware download.
//!
//! The sequences follow the Linux mt76 driver (mt7921/pci.c, pci_mcu.c,
//! mt792x_dma.c, mt792x_core.c, mt76_connac2 firmware loader, dma.c),
//! Copyright (C) 2016-2024 MediaTek Inc. and others, ISC licence; written
//! again in Rust, no code copied.

use alloc::vec::Vec;
use justdrv::{Dma, Mmio};
use mt76_fw::{self as fw, reg, Cmd, Packet, Where};

/// What went wrong, and a number that says more.
#[derive(Debug, Clone, Copy)]
pub struct Fail(pub &'static str, pub u32);

pub type Res<T> = Result<T, Fail>;

/// BAR 0 and the L1 window.
pub struct Regs {
    pub bar: Mmio,
    window: u16,
}

impl Regs {
    pub fn new(bar: Mmio) -> Regs {
        Regs { bar, window: 0xffff }
    }

    fn at(&mut self, addr: u32) -> Option<usize> {
        match fw::locate(addr)? {
            Where::Bar(o) => Some(o as usize),
            Where::Window(base, off) => {
                if self.window != base {
                    let v = self.bar.read32(fw::L1_REMAP as usize);
                    self.bar.write32(fw::L1_REMAP as usize, (v & !0xffff) | base as u32);
                    // Read back so that the write lands before the access.
                    let _ = self.bar.read32(fw::L1_REMAP as usize);
                    self.window = base;
                }
                Some((fw::L1_WINDOW + off as u32) as usize)
            }
        }
    }

    pub fn rr(&mut self, addr: u32) -> u32 {
        match self.at(addr) {
            Some(o) => self.bar.read32(o),
            None => u32::MAX,
        }
    }

    pub fn wr(&mut self, addr: u32, v: u32) {
        if let Some(o) = self.at(addr) {
            self.bar.write32(o, v);
        }
    }

    pub fn rmw(&mut self, addr: u32, mask: u32, v: u32) {
        let old = self.rr(addr);
        self.wr(addr, (old & !mask) | v);
    }

    pub fn set(&mut self, addr: u32, bits: u32) {
        self.rmw(addr, 0, bits);
    }

    pub fn clear(&mut self, addr: u32, bits: u32) {
        self.rmw(addr, bits, 0);
    }

    /// Waits up to `ms` for `(reg & mask) == val`.
    pub fn poll(&mut self, addr: u32, mask: u32, val: u32, ms: u64) -> bool {
        let end = justdrv::time_ms() + ms;
        loop {
            if self.rr(addr) & mask == val {
                return true;
            }
            if justdrv::time_ms() > end {
                return false;
            }
            justdrv::sleep_ms(1);
        }
    }
}

// Ring registers: base, count, CPU index, DMA index.
const R_BASE: u32 = 0;
const R_CNT: u32 = 4;
const R_CPU: u32 = 8;
const R_DMA: u32 = 12;

/// A ring of descriptors, each with its own buffer of `slot` bytes.
pub struct Ring {
    regs: u32,
    desc: Dma,
    pub bufs: Dma,
    pub n: usize,
    pub slot: usize,
    pub head: usize,
    tail: usize,
}

impl Ring {
    fn new(regs: u32, n: usize, slot: usize) -> Res<Ring> {
        let desc = Dma::new(n * 16).ok_or(Fail("DMA memory for a ring", n as u32))?;
        let bufs = Dma::new(n * slot).ok_or(Fail("DMA memory for ring buffers", (n * slot) as u32))?;
        Ok(Ring { regs, desc, bufs, n, slot, head: 0, tail: 0 })
    }

    fn put_desc(&self, i: usize, buf0: u32, ctrl: u32) {
        self.desc.write::<u32>(i * 16, buf0);
        self.desc.write::<u32>(i * 16 + 8, 0);
        self.desc.write::<u32>(i * 16 + 12, 0);
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.desc.write::<u32>(i * 16 + 4, ctrl);
    }

    fn ctrl(&self, i: usize) -> u32 {
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.desc.read::<u32>(i * 16 + 4)
    }

    pub fn buf_phys(&self, i: usize) -> u32 {
        (self.bufs.phys() + (i * self.slot) as u64) as u32
    }

    pub fn buf(&self, i: usize) -> &mut [u8] {
        &mut self.bufs.as_mut_slice()[i * self.slot..(i + 1) * self.slot]
    }

    /// Every descriptor done, the indexes back to 0, the ring told to the
    /// card.
    fn reset(&mut self, r: &mut Regs) {
        for i in 0..self.n {
            self.put_desc(i, 0, fw::DESC_DONE);
        }
        r.wr(self.regs + R_CPU, 0);
        r.wr(self.regs + R_DMA, 0);
        r.wr(self.regs + R_BASE, self.desc.phys() as u32);
        r.wr(self.regs + R_CNT, self.n as u32);
        self.head = r.rr(self.regs + R_DMA) as usize % self.n;
        self.tail = self.head;
    }

    /// Receive ring: buffers on all slots but one.
    fn fill(&mut self, r: &mut Regs) {
        for _ in 0..self.n - 1 {
            self.arm(self.head);
            self.head = (self.head + 1) % self.n;
        }
        r.wr(self.regs + R_CPU, self.head as u32);
    }

    fn arm(&self, i: usize) {
        self.put_desc(i, self.buf_phys(i), ((self.slot as u32) & fw::DESC_LEN0_MASK) << fw::DESC_LEN0_SHIFT);
    }

    /// Receive ring: the next filled buffer, copied out and given back.
    fn take(&mut self, r: &mut Regs) -> Option<Vec<u8>> {
        let t = self.tail;
        let c = self.ctrl(t);
        if c & fw::DESC_DONE == 0 {
            return None;
        }
        let len = (((c >> fw::DESC_LEN0_SHIFT) & fw::DESC_LEN0_MASK) as usize).min(self.slot);
        let whole = c & fw::DESC_LAST_SEC0 != 0;
        let data = if whole { self.buf(t)[..len].to_vec() } else { Vec::new() };
        self.tail = (t + 1) % self.n;
        // The slot that was left empty gets its buffer back; this one is
        // the empty slot now.
        self.arm(self.head);
        self.head = (self.head + 1) % self.n;
        r.wr(self.regs + R_CPU, self.head as u32);
        Some(data)
    }

    /// Transmit ring: slots the card has not taken yet.
    fn pending(&self, r: &mut Regs) -> usize {
        let dma = r.rr(self.regs + R_DMA) as usize % self.n;
        (self.head + self.n - dma) % self.n
    }

    /// Transmit ring: hands slot `head` (already filled with `len` bytes)
    /// to the card.
    fn kick(&mut self, r: &mut Regs, len: usize) {
        let i = self.head;
        self.put_desc(i, self.buf_phys(i), ((len as u32 & fw::DESC_LEN0_MASK) << fw::DESC_LEN0_SHIFT) | fw::DESC_LAST_SEC0);
        self.head = (i + 1) % self.n;
        r.wr(self.regs + R_CPU, self.head as u32);
    }
}

/// Data transmit slots: the transmit descriptor, then the frame.
pub const DATA_SLOT: usize = 2560;
const DATA_RING: usize = 128;

pub struct Dev {
    pub r: Regs,
    pub chip: fw::Chip,
    pub rev: u32,
    tx_data: Ring,
    tx_wm: Ring,
    tx_fwdl: Ring,
    rx_event: Ring,
    rx_wa: Ring,
    rx_data: Ring,
    seq: u8,
    /// Frames (and reports) that came while waiting for a response.
    pub pending: Vec<Vec<u8>>,
    /// When each data slot was sent and whether the card still holds it.
    busy: [u64; DATA_RING],
    pub unsolicited: u32,
}

impl Dev {
    /// Up to the rings running: ownership of the card, its id, a reset of
    /// the Wi-Fi subsystem, the rings, DMA on.
    pub fn new(bar: Mmio) -> Res<Dev> {
        let mut r = Regs::new(bar);
        // Hand the card to the firmware, then take it back (that wakes it).
        for _ in 0..10 {
            r.wr(reg::CONN_ON_LPCTL, 1);
            if r.poll(reg::CONN_ON_LPCTL, 4, 4, 50) {
                break;
            }
        }
        let mut own = false;
        for _ in 0..10 {
            r.wr(reg::CONN_ON_LPCTL, 2);
            if r.poll(reg::CONN_ON_LPCTL, 4, 0, 50) {
                own = true;
                break;
            }
        }
        if !own {
            return Err(Fail("driver own (CONN_ON_LPCTL)", r.rr(reg::CONN_ON_LPCTL)));
        }
        let id = r.rr(reg::HW_CHIPID);
        let bound = r.rr(reg::HW_BOUND);
        let chip = fw::Chip::from_id(id, bound).ok_or(Fail("unknown chip id", id))?;
        let rev = ((id & 0xffff) << 16) | (r.rr(reg::HW_REV) & 0xff);

        // Reset of the Wi-Fi subsystem.
        let rst = chip.wfsys_reset();
        r.clear(rst, 1);
        justdrv::sleep_ms(50);
        r.set(rst, 1);
        if !r.poll(rst, 1 << 4, 1 << 4, 500) {
            return Err(Fail("Wi-Fi subsystem reset", r.rr(rst)));
        }
        r.wr(reg::HOST_INT_ENA, 0);
        r.wr(reg::PCIE_MAC_INT_ENABLE, 0xff);

        let mut d = Dev {
            chip,
            rev,
            tx_data: Ring::new(reg::TX_RING_BASE, DATA_RING, DATA_SLOT)?,
            tx_wm: Ring::new(reg::TX_RING_BASE + 17 * 16, 32, 2048)?,
            tx_fwdl: Ring::new(reg::TX_RING_BASE + 16 * 16, 16, 4096)?,
            rx_event: Ring::new(reg::RX_EVENT_RING, 8, 2048)?,
            rx_wa: Ring::new(reg::RX_WA_RING, 128, 2048)?,
            rx_data: Ring::new(reg::RX_DATA_RING, 256, 2048)?,
            r,
            seq: 0,
            pending: Vec::new(),
            busy: [0; DATA_RING],
            unsolicited: 0,
        };
        d.dma_disable()?;
        for ring in [&mut d.tx_data, &mut d.tx_wm, &mut d.tx_fwdl, &mut d.rx_event, &mut d.rx_wa, &mut d.rx_data] {
            ring.reset(&mut d.r);
        }
        for ring in [&mut d.rx_event, &mut d.rx_wa, &mut d.rx_data] {
            ring.fill(&mut d.r);
        }
        d.dma_enable();
        Ok(d)
    }

    fn dma_disable(&mut self) -> Res<()> {
        let r = &mut self.r;
        r.clear(
            reg::GLO_CFG,
            reg::TX_DMA_EN
                | reg::RX_DMA_EN
                | reg::CSR_DISP_BASE_PTR_CHAIN_EN
                | reg::OMIT_TX_INFO
                | reg::OMIT_RX_INFO
                | reg::OMIT_RX_INFO_PFET2,
        );
        if !r.poll(reg::GLO_CFG, reg::TX_DMA_BUSY | reg::RX_DMA_BUSY, 0, 100) {
            return Err(Fail("DMA does not stop", r.rr(reg::GLO_CFG)));
        }
        r.clear(reg::GLO_CFG_EXT0, 1 << 6);
        r.set(reg::DMASHDL_SW_CONTROL, 1 << 28);
        // Logic and scheduler reset.
        r.clear(reg::RST, (1 << 4) | (1 << 5));
        r.set(reg::RST, (1 << 4) | (1 << 5));
        Ok(())
    }

    fn dma_enable(&mut self) {
        let r = &mut self.r;
        // Where each ring's descriptors are prefetched to (base << 16 | depth).
        let rx = [0x000u32, 0x040, 0x080, 0x0c0, 0x100];
        for (i, b) in rx.iter().enumerate() {
            r.wr(reg::RX_PREFETCH + 4 * i as u32, (b << 16) | 4);
        }
        let tx = [0x140u32, 0x180, 0x1c0, 0x200, 0x240, 0x280, 0x2c0];
        for (i, b) in tx.iter().enumerate() {
            r.wr(reg::TX_PREFETCH + 4 * i as u32, (b << 16) | 4);
        }
        r.wr(reg::TX_PREFETCH + 0x40, (0x340 << 16) | 4);
        r.wr(reg::TX_PREFETCH + 0x44, (0x380 << 16) | 4);
        r.wr(reg::RST_DTX_PTR, !0);
        r.wr(reg::PRI_DLY_INT_CFG0, 0);
        r.set(
            reg::GLO_CFG,
            reg::TX_WB_DDONE
                | reg::FIFO_LITTLE_ENDIAN
                | reg::CLK_GAT_DIS
                | reg::OMIT_TX_INFO
                | reg::DMA_SIZE_3
                | reg::FIFO_DIS_CHECK
                | reg::RX_WB_DDONE
                | reg::CSR_DISP_BASE_PTR_CHAIN_EN
                | reg::OMIT_RX_INFO_PFET2,
        );
        r.set(reg::GLO_CFG, reg::TX_DMA_EN | reg::RX_DMA_EN);
        r.set(reg::WFDMA_DUMMY_CR, 1 << 1);
        r.set(reg::MCU2HOST_SW_INT_ENA, 1);
    }

    pub fn irq_enable(&mut self) {
        self.r.wr(reg::HOST_INT_ENA, reg::INT_ALL);
    }

    /// Reads and clears the interrupt causes.
    pub fn irq_ack(&mut self) -> u32 {
        let s = self.r.rr(reg::HOST_INT_STA);
        if s != 0 && s != u32::MAX {
            self.r.wr(reg::HOST_INT_STA, s);
            if s & reg::INT_MCU_CMD != 0 {
                let c = self.r.rr(reg::MCU_CMD);
                self.r.wr(reg::MCU_CMD, c);
            }
        }
        s
    }

    fn next_seq(&mut self) -> u8 {
        self.seq = (self.seq + 1) & 0xf;
        if self.seq == 0 {
            self.seq = 1;
        }
        self.seq
    }

    /// Everything the receive rings hold, events apart from the rest.
    pub fn poll_rx(&mut self) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
        let mut events = Vec::new();
        let mut other = Vec::new();
        for ring in [&mut self.rx_event, &mut self.rx_wa, &mut self.rx_data] {
            let mut n = 0;
            while let Some(p) = ring.take(&mut self.r) {
                if !p.is_empty() {
                    if fw::packet_kind(&p) == Packet::Event {
                        events.push(p);
                    } else {
                        other.push(p);
                    }
                }
                n += 1;
                if n >= ring.n {
                    break;
                }
            }
        }
        (events, other)
    }

    /// Sends a message on the command ring (or the download ring), and,
    /// if `wait`, returns the event that answers it.
    pub fn mcu(&mut self, c: Cmd, payload: &[u8], wait: bool) -> Res<Vec<u8>> {
        let seq = self.next_seq();
        let msg = fw::mcu_message(c, seq, payload);
        let ring = if c == fw::cmd::FW_SCATTER { &mut self.tx_fwdl } else { &mut self.tx_wm };
        if msg.len() > ring.slot {
            return Err(Fail("command too long", msg.len() as u32));
        }
        let r = &mut self.r;
        let room = justdrv::wait_until(1000, || ring.pending(r) < ring.n - 1);
        if !room {
            return Err(Fail("command ring full", ring.pending(r) as u32));
        }
        let h = ring.head;
        ring.buf(h)[..msg.len()].copy_from_slice(&msg);
        ring.kick(r, msg.len());
        if !wait {
            return Ok(Vec::new());
        }
        let end = justdrv::time_ms() + 3000;
        loop {
            let (events, other) = self.poll_rx();
            self.pending.extend(other);
            let mut answer = None;
            for e in events {
                let Some(h) = fw::event(&e) else { continue };
                if answer.is_none() && h.seq == seq {
                    match fw::response_status(c, &e) {
                        None => {}
                        Some(Ok(())) => answer = Some(Ok(e)),
                        Some(Err(s)) => answer = Some(Err(Fail("the firmware refused a command", s))),
                    }
                } else {
                    self.unsolicited += 1;
                }
            }
            if let Some(a) = answer {
                return a;
            }
            if justdrv::time_ms() > end {
                let id = match c {
                    Cmd::Plain(i) | Cmd::Ce(i, _) => i as u32,
                    Cmd::Ext(i) => 0xed00 | i as u32,
                    Cmd::Uni(i) => 0x10000 | i as u32,
                };
                return Err(Fail("no answer to a command", id));
            }
            justdrv::sleep_ms(1);
        }
    }

    fn download(&mut self, data: &[u8], p: &fw::Piece) -> Res<()> {
        let req = fw::u32s(&[p.addr, p.len as u32, p.mode]);
        self.mcu(fw::download_cmd(p.addr), &req, true)?;
        for chunk in data[p.offset..p.offset + p.len].chunks(4096) {
            self.mcu(fw::cmd::FW_SCATTER, chunk, false)?;
        }
        Ok(())
    }

    /// The ROM patch, then the RAM code; waits for the firmware to run.
    /// Returns the RAM code's version.
    pub fn load_firmware(&mut self, patch: &[u8], ram: &[u8]) -> Res<alloc::string::String> {
        let p = fw::parse_patch(patch).map_err(|e| Fail(e, 0))?;
        let sem = self.mcu(fw::cmd::PATCH_SEM_CONTROL, &fw::SEM_GET.to_le_bytes(), true)?;
        match fw::sem_status(&sem) {
            fw::SEM_ALREADY => justdrv::info!("stage 4: the ROM patch is already in"),
            fw::SEM_TAKEN => {
                for s in &p.sections {
                    self.download(patch, s)?;
                }
                self.mcu(fw::cmd::PATCH_FINISH_REQ, &[0, 0, 0, 0], true)?;
                justdrv::info!("stage 4: ROM patch {} loaded", p.build);
            }
            s => return Err(Fail("patch semaphore", s as u32)),
        }
        let rel = self.mcu(fw::cmd::PATCH_SEM_CONTROL, &fw::SEM_RELEASE.to_le_bytes(), true)?;
        if fw::sem_status(&rel) != fw::SEM_RELEASED {
            return Err(Fail("patch semaphore release", fw::sem_status(&rel) as u32));
        }

        let f = fw::parse_ram(ram).map_err(|e| Fail(e, 0))?;
        for region in &f.regions {
            self.download(ram, region)?;
        }
        let (option, addr) = match f.start {
            Some(a) => (1u32, a),
            None => (0, 0),
        };
        self.mcu(fw::cmd::FW_START_REQ, &fw::u32s(&[option, addr]), true)?;
        if !self.r.poll(reg::CONN_ON_MISC, 3, 3, 1500) {
            return Err(Fail("the firmware does not say it runs", self.r.rr(reg::CONN_ON_MISC)));
        }
        Ok(alloc::format!("{} ({})", f.version, f.build))
    }

    /// The MAC's settings after the firmware runs (Linux mt7921_mac_init
    /// and mt792x_mac_init_band), without receive header translation:
    /// frames come up as 802.11.
    pub fn mac_init(&mut self) {
        let r = &mut self.r;
        r.rmw(reg::MDP_DCR1, 0x1fff << 3, 1536 << 3);
        r.set(reg::MDP_DCR0, 1 << 15);
        r.clear(reg::MDP_DCR0, 1 << 19);
        for i in 0..20u32 {
            r.rmw(reg::WTBL_UPDATE, 0x3ff | (1 << 12), i | (1 << 12));
            r.poll(reg::WTBL_UPDATE, 1 << 31, 0, 50);
        }
        for band in [0u32, 0x10000] {
            r.rmw(reg::DMA_DCR0 + band, 0x1fff << 3, 1536 << 3);
            r.clear(reg::DMA_DCR0 + band, 1 << 23);
            r.rmw(reg::WTBLOFF_RSCR + band, (3 << 30) | (3 << 24), 3 << 24);
        }
    }

    /// Driver ownership through the host power register, and no L0s.
    pub fn driver_own(&mut self) -> Res<()> {
        self.r.wr(reg::TOP_LPCR_HOST_BAND0, 1 << 1);
        if !self.r.poll(reg::TOP_LPCR_HOST_BAND0, 1, 0, 500) {
            return Err(Fail("driver own (LPCR)", self.r.rr(reg::TOP_LPCR_HOST_BAND0)));
        }
        self.r.set(reg::PCIE_MAC_PM, 1 << 8);
        Ok(())
    }

    /// Takes back data slots the card reported done.
    pub fn tx_done(&mut self, tokens: &[u16]) -> usize {
        let mut n = 0;
        for &t in tokens {
            if let Some(b) = self.busy.get_mut(t as usize) {
                if *b != 0 {
                    *b = 0;
                    n += 1;
                }
            }
        }
        n
    }

    /// Queues a frame for sending.
    pub fn tx(&mut self, frame: &[u8], wcid: u16, rate: u16) -> Result<(), &'static str> {
        if frame.len() + fw::TXWI_LEN > DATA_SLOT {
            return Err("frame too long");
        }
        let ring = &mut self.tx_data;
        let i = ring.head;
        let now = justdrv::time_ms();
        // The slot's frame must stay until the card says it is sent (or a
        // second has gone by and the report is lost).
        if self.busy[i] != 0 && now - self.busy[i] < 1000 {
            return Err("queue full");
        }
        if ring.pending(&mut self.r) >= ring.n - 1 {
            return Err("queue full");
        }
        let phys = ring.buf_phys(i);
        let b = ring.buf(i);
        b[fw::TXWI_LEN..fw::TXWI_LEN + frame.len()].copy_from_slice(frame);
        fw::txwi(&mut b[..fw::TXWI_LEN], frame, phys + fw::TXWI_LEN as u32, wcid, rate, i as u16);
        self.busy[i] = now.max(1);
        ring.kick(&mut self.r, fw::TXWI_LEN);
        Ok(())
    }
}
