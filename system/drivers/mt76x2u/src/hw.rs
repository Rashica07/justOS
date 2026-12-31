//! The chip behind either bus: registers, power, firmware, MAC, channel.
//!
//! The sequences are those of the Linux mt76 driver (mt76x2/usb*.c,
//! mt76x02_usb*.c, mt76x2/pci*.c, mt76x2/phy.c), Copyright (C) 2016 Felix Fietkau,
//! Copyright (C) 2018 Lorenzo Bianconi, BSD-3-Clause-Clear.

use crate::pci::Rings;
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use justdrv::usb::{Setup, UsbInterface, DIR_IN, TYPE_CLASS, TYPE_VENDOR};
use justdrv::{sleep_ms, Status, E_GONE};
use mt76x2u_hw::{self as lib, cal, cmd, rate, reg, Agc, Eeprom, RateChoice, Rx, RxGain, Tx, EEPROM_SIZE, REV_E3};

/// What went wrong, and a number that tells more.
pub struct Fail(pub &'static str, pub u32);

// Vendor requests.
const DEV_MODE: u8 = 0x01;
const MULTI_WRITE: u8 = 0x06;
const MULTI_READ: u8 = 0x07;
const READ_EEPROM: u8 = 0x09;
const WRITE_FCE: u8 = 0x42;
const WRITE_CFG: u8 = 0x46;
const READ_CFG: u8 = 0x47;

/// The dongle's endpoints: packets and answers in, commands and data out.
#[derive(Clone, Copy)]
pub struct Endpoints {
    pub rx: u8,
    pub answers: u8,
    pub commands: u8,
    pub data: u8,
}

/// The packet endpoint, read without holding the device.
#[derive(Clone, Copy)]
pub struct Receiver {
    iface: &'static UsbInterface,
    ep: u8,
}

impl Receiver {
    /// One transfer: the bytes received, or an error.
    pub fn receive(&self, buf: &mut [u8], timeout_ms: u32) -> Status {
        transfer(self.iface, self.ep, buf, timeout_ms)
    }

    /// Clears a stalled endpoint.
    pub fn clear(&self) {
        // SAFETY: the interface lives while the device does.
        unsafe { (self.iface.clear_halt)(self.iface.ctx, self.ep) };
    }
}

fn transfer(iface: &'static UsbInterface, ep: u8, buf: &mut [u8], timeout_ms: u32) -> Status {
    // SAFETY: the interface lives while the device does (afterwards the
    // call fails with E_GONE); `buf` holds `len` bytes.
    unsafe { (iface.transfer)(iface.ctx, ep, buf.as_mut_ptr(), buf.len() as u32, timeout_ms) }
}

/// The way to the chip.
enum Bus {
    Usb(&'static UsbInterface, Endpoints),
    Pci(Box<Rings>),
}

pub struct Dev {
    bus: Bus,
    seq: u8,
    /// Chip number and revision (ASIC_VERSION).
    pub chip: u16,
    pub rev: u16,
    pub eeprom: Eeprom,
    pub channel: u8,
    rx_gain: RxGain,
    rx_filter: u32,
    /// Calibrations done once, and once for each channel.
    first_cal: bool,
    channel_cal: bool,
    tssi: bool,
    tssi_pending: bool,
    dpd: bool,
    agc: Agc,
    /// The access point's 802.11n rates, and its aggregates.
    pub choice: Option<RateChoice>,
    pub agg: Option<(u8, u8)>,
    linked: bool,
    pub signal: i16,
    pub rx_bad: u32,
}

impl Dev {
    // ---- Registers ----

    /// A USB control transfer; `false` on the other bus.
    fn control(&self, rt: u8, req: u8, value: u16, index: u16, data: &mut [u8]) -> bool {
        let Bus::Usb(iface, _) = self.bus else { return false };
        for _ in 0..10 {
            let s = Setup::new(rt, req, value, index, data.len() as u16);
            // SAFETY: the interface lives while the device does; `data`
            // holds as many bytes as the request says.
            let r = unsafe { (iface.control)(iface.ctx, &s, data.as_mut_ptr(), 300) };
            if r >= 0 && r as usize == data.len() {
                return true;
            }
            if r == E_GONE {
                return false;
            }
            sleep_ms(5);
        }
        false
    }

    fn read_with(&self, req: u8, addr: u32) -> Option<u32> {
        let mut b = [0u8; 4];
        self.control(DIR_IN | TYPE_VENDOR, req, (addr >> 16) as u16, addr as u16, &mut b).then(|| u32::from_le_bytes(b))
    }

    /// A register; all ones when the bus fails, as from a missing card.
    pub fn rd(&self, r: u32) -> u32 {
        if let Bus::Pci(p) = &self.bus {
            return p.rd(r);
        }
        let req = if r & reg::CFG != 0 { READ_CFG } else { MULTI_READ };
        self.read_with(req, r & !reg::CFG).unwrap_or(!0)
    }

    pub fn wr(&self, r: u32, v: u32) {
        if let Bus::Pci(p) = &self.bus {
            return p.wr(r, v);
        }
        let req = if r & reg::CFG != 0 { WRITE_CFG } else { MULTI_WRITE };
        let a = r & !reg::CFG;
        self.control(TYPE_VENDOR, req, (a >> 16) as u16, a as u16, &mut v.to_le_bytes());
    }

    /// Clears `mask`, then sets `set`.
    fn rmw(&self, r: u32, mask: u32, set: u32) {
        self.wr(r, self.rd(r) & !mask | set);
    }

    fn set(&self, r: u32, bits: u32) {
        self.rmw(r, 0, bits);
    }

    fn clear(&self, r: u32, bits: u32) {
        self.rmw(r, bits, 0);
    }

    /// A table in the chip's memory, `data` in whole words.
    fn copy(&self, r: u32, data: &[u8]) {
        if let Bus::Pci(p) = &self.bus {
            for (i, part) in data.chunks(4).enumerate() {
                let mut w = [0u8; 4];
                w[..part.len()].copy_from_slice(part);
                p.wr(r + i as u32 * 4, u32::from_le_bytes(w));
            }
            return;
        }
        for (i, part) in data.chunks(64).enumerate() {
            let mut b = part.to_vec();
            self.control(TYPE_VENDOR, MULTI_WRITE, 0, r as u16 + (i * 64) as u16, &mut b);
        }
    }

    /// Waits until `r & mask == want`, trying every millisecond.
    fn wait(&self, r: u32, mask: u32, want: u32, ms: u32) -> bool {
        for _ in 0..ms.max(1) {
            if self.rd(r) & mask == want {
                return true;
            }
            sleep_ms(1);
        }
        false
    }

    // ---- Start ----

    fn blank(bus: Bus) -> Dev {
        Dev {
            bus,
            seq: 0,
            chip: 0,
            rev: 0,
            eeprom: Eeprom([0; EEPROM_SIZE]),
            channel: 0,
            rx_gain: RxGain::default(),
            rx_filter: 0,
            first_cal: false,
            channel_cal: false,
            tssi: false,
            tssi_pending: false,
            dpd: false,
            agc: Agc::default(),
            choice: None,
            agg: None,
            linked: false,
            signal: -75,
            rx_bad: 0,
        }
    }

    fn identify(&mut self) -> Result<(), Fail> {
        let v = self.rd(reg::ASIC_VERSION);
        (self.chip, self.rev) = ((v >> 16) as u16, v as u16);
        if !matches!(self.chip, 0x7612 | 0x7632 | 0x7662 | 0x7602) {
            return Err(Fail("not an MT7612, MT7632 or MT7662", v));
        }
        Ok(())
    }

    /// Stage 2: finds the chip, reads the EEPROM, powers the radio on.
    pub fn new(iface: &'static UsbInterface, ep: Endpoints) -> Result<Dev, Fail> {
        let mut d = Dev::blank(Bus::Usb(iface, ep));
        d.identify()?;
        for i in (0..EEPROM_SIZE).step_by(4) {
            let w = d.read_with(READ_EEPROM, i as u32).ok_or(Fail("the EEPROM does not answer", i as u32))?;
            d.eeprom.0[i..i + 4].copy_from_slice(&w.to_le_bytes());
        }
        d.reset_wlan(true);
        d.power_on();
        d.wait_mac()?;
        Ok(d)
    }

    /// Stage 2 on PCI Express: the same, then the MAC and the rings, that
    /// the firmware's messages need.
    pub fn new_pci(rings: Rings) -> Result<Dev, Fail> {
        let mut d = Dev::blank(Bus::Pci(Box::new(rings)));
        d.reset_wlan(false);
        d.identify()?;
        d.wr(reg::INT_MASK, 0);
        let v = d.rd(reg::WPDMA_GLO_CFG);
        d.wr(reg::WPDMA_GLO_CFG, v & (0x30 | 0x80 | 0xff00) | 0x40);
        d.reset_wlan(true);
        d.power_on();
        d.wait_mac()?;
        d.read_efuse()?;
        if !matches!(d.eeprom.w(0), 0x7612 | 0x7662 | 0x7602) {
            justdrv::warn!("the EEPROM is for chip {:#06x}", d.eeprom.w(0));
        }
        d.mac_reset();
        d.set_address();
        d.no_beacons();
        d.clear_tables();
        d.rx_filter = d.rd(reg::RX_FILTR_CFG);
        let Bus::Pci(p) = &mut d.bus else { return Err(Fail("no rings", 0)) };
        p.attach();
        // The DMA on, then the MAC.
        d.wr(reg::MAC_SYS_CTRL, 4);
        if !d.wait(reg::WPDMA_GLO_CFG, 2 | 8, 0, 1000) {
            return Err(Fail("the DMA stays busy", d.rd(reg::WPDMA_GLO_CFG)));
        }
        d.rmw(reg::WPDMA_GLO_CFG, 0x40, 0x30 | 1 | 4);
        d.wr(reg::RX_FILTR_CFG, d.rx_filter);
        d.wr(reg::MAC_SYS_CTRL, 4 | 8);
        Ok(d)
    }

    /// The EEPROM's contents, burnt into the chip.
    fn read_efuse(&mut self) -> Result<(), Fail> {
        const KICK: u32 = 1 << 30;
        for at in (0..EEPROM_SIZE).step_by(16) {
            self.rmw(reg::EFUSE_CTRL, 0x3ff << 16 | 3 << 6, (at as u32) << 16 | KICK);
            if !self.wait(reg::EFUSE_CTRL, KICK, 0, 1000) {
                return Err(Fail("the EEPROM does not answer", at as u32));
            }
            let empty = self.rd(reg::EFUSE_CTRL) & 0x3f == 0x3f;
            for i in 0..4 {
                let w = if empty { !0 } else { self.rd(reg::EFUSE_DATA + i * 4) };
                let o = at + i as usize * 4;
                self.eeprom.0[o..o + 4].copy_from_slice(&w.to_le_bytes());
            }
        }
        Ok(())
    }

    /// Resets the radio's part; leaves it on or off.
    fn reset_wlan(&self, on: bool) {
        const EN: u32 = 1;
        const CLK: u32 = 2;
        const RESET_RF: u32 = 4;
        let mut v = self.rd(reg::WLAN_FUN_CTRL) & !0x20;
        if v & EN != 0 {
            v |= RESET_RF;
            self.wr(reg::WLAN_FUN_CTRL, v);
            sleep_ms(1);
            v &= !RESET_RF;
        }
        self.wr(reg::WLAN_FUN_CTRL, v);
        sleep_ms(1);
        self.wr(reg::WLAN_FUN_CTRL, if on { v | EN | CLK } else { v & !(EN | CLK) });
        sleep_ms(1);
    }

    fn power_on(&self) {
        const fn cfg(a: u32) -> u32 {
            a | reg::CFG
        }
        self.set(cfg(0x148), 1);
        let up = 0x1000_0000 | 0x2000 | 0x1000;
        self.wait(cfg(0x148), up, up, 1000);
        self.clear(cfg(0x148), 0x7f << 16);
        sleep_ms(1);
        self.clear(cfg(0x148), 0xf << 24);
        sleep_ms(1);
        self.set(cfg(0x148), 0xf << 24);
        self.clear(cfg(0x148), 0xfff);
        // The converters on, the radio on, the baseband out of reset.
        self.clear(cfg(0x1204), 1 << 3);
        self.set(cfg(0x80), 1);
        self.clear(cfg(0x64), 1 << 18);
        // The two radio paths.
        for unit in 0..2 {
            let shift = 8 * unit;
            self.set(cfg(0x130), 1 << shift);
            sleep_ms(1);
            self.set(cfg(0x130), (1 << 1 | 1 << 3 | 1 << 4 | 1 << 5) << shift);
            sleep_ms(1);
            self.clear(cfg(0x130), 1 << 2 << shift);
            sleep_ms(1);
            self.set(cfg(0x130), 1 | 1 << 16);
            sleep_ms(1);
            self.rmw(cfg(0x1c), 0xff, 0x30);
            self.wr(cfg(0x14), 0x484f);
            sleep_ms(1);
            self.set(cfg(0x130), 1 << 17);
            sleep_ms(1);
            self.clear(cfg(0x130), 1 << 16);
            sleep_ms(1);
            self.set(cfg(0x14c), 1 << 19 | 1 << 20);
            self.set(0x530, 0xf);
        }
    }

    fn wait_mac(&self) -> Result<(), Fail> {
        for _ in 0..500 {
            let v = self.rd(reg::MAC_CSR0);
            if v != 0 && v != !0 {
                return Ok(());
            }
            sleep_ms(5);
        }
        Err(Fail("the MAC does not wake up", self.rd(reg::MAC_CSR0)))
    }

    // ---- Firmware ----

    /// Before either part: the chip's processor reset, the way for the
    /// data opened.
    fn load_setup(&self) {
        self.wr(reg::U3DMA_CFG, 0x0040_0000 | 0x0080_0000 | 0x20);
        self.control(TYPE_VENDOR, DEV_MODE, 1, 0, &mut []);
        sleep_ms(10);
        self.wr(reg::FCE_PSE_CTRL, 1);
        self.wr(reg::FCE_CPU_BASE, 0x0040_0230);
        self.wr(reg::FCE_CPU_MAX, 1);
        self.wr(reg::FCE_PDMA, 0x44);
        self.wr(reg::FCE_SKIP_FS, 3);
    }

    fn write_fce(&self, off: u32, v: u32) {
        self.control(TYPE_VENDOR, WRITE_FCE, v as u16, off as u16, &mut []);
        self.control(TYPE_VENDOR, WRITE_FCE, (v >> 16) as u16, off as u16 + 2, &mut []);
    }

    fn load(&self, data: &[u8], payload: usize, to: u32) -> Result<(), Fail> {
        let Bus::Usb(iface, ep) = self.bus else { return Err(Fail("not a USB dongle", 0)) };
        for (i, part) in data.chunks(payload - 8).enumerate() {
            let at = to + (i * (payload - 8)) as u32;
            let mut b = lib::chunk(part);
            self.write_fce(reg::FCE_DMA_ADDR, at);
            self.write_fce(reg::FCE_DMA_LEN, ((part.len() as u32 + 3) & !3) << 16);
            let r = transfer(iface, ep.commands, &mut b, 1000);
            if r < 0 {
                return Err(Fail("a piece of firmware was not taken", at));
            }
            let n = self.rd(reg::FCE_CPU_IDX);
            self.wr(reg::FCE_CPU_IDX, n.wrapping_add(1));
            sleep_ms(5);
        }
        Ok(())
    }

    /// Stage 4, first half: the patch of the ROM. `Ok(false)`: it was
    /// there already.
    pub fn load_patch(&self, file: &[u8]) -> Result<bool, Fail> {
        let body = lib::patch_body(file).ok_or(Fail("the patch file is too short", file.len() as u32))?;
        // The combined chips share the ROM with Bluetooth: a semaphore.
        let shared = self.chip != 0x7612;
        if shared && !self.wait(reg::SEMAPHORE_03, !0, 1, 600) {
            return Err(Fail("the patch semaphore is taken", 0));
        }
        let (r, bit) = if self.rev >= REV_E3 { (reg::MCU_CLOCK_CTL, 1) } else { (reg::COM_REG0, 2) };
        let done = if shared && self.rd(r) & bit != 0 { Ok(false) } else { self.put_patch(body, r, bit).map(|_| true) };
        if shared {
            self.wr(reg::SEMAPHORE_03, 1);
        }
        done
    }

    /// The window at 0x80000 on `page` of the chip's memory, and `data` at
    /// `to` through it.
    fn load_window(&self, page: u32, to: u32, data: &[u8]) {
        self.wr(reg::PCIE_REMAP, page);
        self.copy(to, data);
        self.wr(reg::PCIE_REMAP, 0);
    }

    fn put_patch(&self, body: &[u8], r: u32, bit: u32) -> Result<(), Fail> {
        if let Bus::Pci(_) = self.bus {
            self.load_window(0x80000, 0x90000, body);
            self.wr(reg::INT_LEVEL, 4);
            return match self.wait(r, bit, bit, 2000) {
                true => Ok(()),
                false => Err(Fail("the patch does not start", self.rd(r))),
            };
        }
        self.load_setup();
        self.load(body, 2048, 0x90000)?;
        for mut msg in [vec![0x6f, 0xfc, 0x08, 0x01, 0x20, 0x04, 0, 0, 0, 0x09, 0], vec![0x6f, 0xfc, 0x05, 0x01, 0x07, 0x01, 0, 0x04]] {
            self.control(TYPE_CLASS, DEV_MODE, 0x12, 0, &mut msg);
        }
        sleep_ms(20);
        if self.wait(r, bit, bit, 100) {
            Ok(())
        } else {
            Err(Fail("the patch does not start", self.rd(r)))
        }
    }

    /// Stage 4, second half: the firmware.
    pub fn load_firmware(&self, f: &lib::Firmware<'_>) -> Result<(), Fail> {
        let shift = if self.rev >= REV_E3 { 0x800 } else { 0 };
        if let Bus::Pci(_) = self.bus {
            self.load_window(0x80000, 0x80000, f.ilm);
            self.load_window(0x100000, 0x90000 + shift, f.dlm);
            if self.eeprom.w(0x42) >> 9 & 3 == 1 {
                self.set(reg::COM_REG0, 1 << 30);
            }
            self.wr(reg::INT_LEVEL, 2);
            return match self.wait(reg::COM_REG0, 1, 1, 200) {
                true => Ok(()),
                false => Err(Fail("the firmware does not start", self.rd(reg::COM_REG0))),
            };
        }
        self.load_setup();
        self.load(f.ilm, 0x3900, 0x80000)?;
        self.load(f.dlm, 0x3900, 0x110000 + shift)?;
        // The interrupt vectors, then it runs.
        self.control(TYPE_VENDOR, DEV_MODE, 0x12, 0, &mut []);
        if !self.wait(reg::COM_REG0, 1, 1, 100) {
            return Err(Fail("the firmware does not start", self.rd(reg::COM_REG0)));
        }
        self.set(reg::COM_REG0, 2);
        self.wr(reg::FCE_PSE_CTRL, 1);
        Ok(())
    }

    /// A command; with `wait`, until the firmware says it is done.
    fn command(&mut self, kind: u8, data: &[u8], wait: bool) -> bool {
        let seq = if wait {
            self.seq = self.seq % 15 + 1;
            self.seq
        } else {
            0
        };
        let mut b = lib::command(kind, seq, data);
        let (iface, ep) = match &mut self.bus {
            Bus::Usb(iface, ep) => (*iface, *ep),
            Bus::Pci(p) => {
                let ok = p.command(&b) && (!wait || p.answered(seq));
                if !ok {
                    justdrv::warn!("the firmware does not answer command {kind}");
                }
                return ok;
            }
        };
        if transfer(iface, ep.commands, &mut b, 500) < 0 {
            return false;
        }
        if !wait {
            return true;
        }
        let mut b = [0u8; 1024];
        for _ in 0..5 {
            let n = transfer(iface, ep.answers, &mut b, 300);
            if n == E_GONE {
                return false;
            }
            if let Some(done) = usize::try_from(n).ok().and_then(|n| lib::answer(&b[..n], seq)) {
                return done;
            }
        }
        justdrv::warn!("the firmware does not answer command {kind}");
        false
    }

    fn calibrate(&mut self, what: u32, value: u32) -> bool {
        // On PCI Express the firmware also raises a bit at the end.
        let pci = self.is_pci();
        if pci {
            self.clear(reg::COM_REG0, 1 << 31);
        }
        self.command(cmd::CALIBRATION, &lib::two_words(what, value), true) && (!pci || self.wait(reg::COM_REG0, 1 << 31, 1 << 31, 100))
    }

    fn is_pci(&self) -> bool {
        matches!(self.bus, Bus::Pci(_))
    }

    // ---- MAC ----

    /// Stage 5: the MAC with its tables empty and our address.
    pub fn mac_init(&mut self) -> Result<(), Fail> {
        if self.is_pci() {
            // The MAC is ready since stage 2.
            if !self.command(cmd::FUN_SET, &lib::two_words(1, 1), false) {
                return Err(Fail("the firmware takes no commands", 0));
            }
            self.stop();
            if !self.command(cmd::POWER_SAVING, &lib::two_words(0x31, 0), false) {
                return Err(Fail("the firmware takes no commands", 1));
            }
            return self.load_tables();
        }
        if !self.wait(reg::WPDMA_GLO_CFG, 2 | 8, 0, 100) {
            return Err(Fail("the DMA stays busy", self.rd(reg::WPDMA_GLO_CFG)));
        }
        self.wait_mac()?;
        self.rmw(reg::U3DMA_CFG, 0x0020_0000, 0x0004_0000 | 0x0040_0000 | 0x0080_0000);
        // Commands on their own queue, the radio on.
        let ok = self.command(cmd::FUN_SET, &lib::two_words(1, 1), false) && self.command(cmd::POWER_SAVING, &lib::two_words(0x31, 0), false);
        if !ok {
            return Err(Fail("the firmware takes no commands", 0));
        }
        self.mac_reset();
        self.set_address();
        self.rx_filter = self.rd(reg::RX_FILTR_CFG);
        if !self.wait(reg::MAC_STATUS, 3, 0, 100) {
            return Err(Fail("the MAC stays busy", self.rd(reg::MAC_STATUS)));
        }
        self.clear_tables();
        self.no_beacons();
        self.rmw(reg::US_CYC_CFG, 0xff, 0x1e);
        self.wr(reg::TXOP_CTRL_CFG, 0x583f);
        self.load_tables()?;
        // Two antennas each way.
        self.clear(reg::agc(0), 1 << 4);
        self.rmw(reg::agc(0), 1 << 3, 1 << 3);
        self.set(reg::txbe(5), 3);
        self.stop();
        Ok(())
    }

    /// No stations, no keys.
    fn clear_tables(&self) {
        self.copy(reg::WCID_ATTR, &[0; 1024]);
        self.copy(reg::WCID_ADDR, &[0; 1024]);
        if self.is_pci() {
            // Up to 0x2000, where the baseband's registers begin.
            self.copy(reg::WCID_RATE, &[0; 1024]);
        }
        for bss in 0..16 {
            let mode = if bss & 8 != 0 { reg::SKEY_MODE_1 + (bss & 7) / 2 * 4 } else { reg::SKEY_MODE_0 + bss / 2 * 4 };
            self.wr(mode, 0);
            let key = if bss & 8 != 0 { reg::SKEY_1 + (bss & 7) * 128 } else { reg::SKEY_0 + bss * 128 };
            self.copy(key, &[0; 128]);
        }
        for i in 0..8 {
            self.wr(reg::WCID_DROP + i * 4, 0);
        }
    }

    /// No beacons of ours.
    fn no_beacons(&self) {
        if self.is_pci() {
            self.rmw(reg::INT_TIMER_CFG, 0xffff, 8 << 4);
            self.wr(reg::INT_TIMER_EN, 0);
        }
        self.rmw(reg::BEACON_TIME_CFG, 0x0001_0000 | 0x0008_0000 | 0x0010_0000, 0x0006_0000);
        self.wr(reg::BCN_BYPASS_MASK, 0xffff);
    }

    /// The tables of radio and baseband, from the firmware.
    fn load_tables(&mut self) -> Result<(), Fail> {
        let mut m = [2u8, 0, 0, 0, 0, 0, 0, 0];
        m[4..].copy_from_slice(&self.eeprom.cr_config().to_le_bytes());
        if !self.command(cmd::LOAD_CR, &m, true) {
            return Err(Fail("the radio tables were not loaded", 0));
        }
        Ok(())
    }

    fn mac_reset(&self) {
        let pci = self.is_pci();
        if pci {
            self.rmw(reg::WPDMA_GLO_CFG, 0xf | 0x30, 0x30);
            self.set(reg::PBF_SYS_CTRL, 0x1f);
            self.clear(reg::PBF_SYS_CTRL, 0x1f);
        } else {
            self.wr(reg::WPDMA_GLO_CFG, 0x30);
        }
        self.wr(reg::PBF_TX_MAX_PCNT, 0xefef_3f1f);
        self.wr(reg::PBF_RX_MAX_PCNT, 0xfebf);
        for &(r, v) in lib::MAC_INIT {
            self.wr(r, v);
        }
        self.wr(reg::TX_LINK_CFG, 0x1020);
        self.wr(reg::AUTO_RSP_CFG, 0x13);
        self.wr(reg::MAX_LEN_CFG, 0x2f00);
        self.wr(reg::WMM_AIFSN, 0x2273);
        self.wr(reg::WMM_CWMIN, 0x2344);
        self.wr(reg::WMM_CWMAX, 0x34aa);
        self.clear(reg::MAC_SYS_CTRL, 3);
        if self.chip == 0x7612 {
            self.clear(reg::COEXCFG0, 1);
        }
        self.set(reg::EXT_CCA_CFG, 0xf000);
        self.clear(reg::TX_ALC_CFG_4, 1 << 31);
        // The crystal.
        let (c, xo7) = self.eeprom.crystal();
        self.rmw(reg::XO_CTRL5, 0x7f00, (c as u32) << 8);
        self.set(reg::XO_CTRL6, 0x7f00);
        self.wr(0x504, 0x0600_0000);
        self.wr(0x50c, 0x0880_0000);
        sleep_ms(5);
        self.wr(0x504, 0);
        if pci {
            self.wr(reg::MCU_CLOCK_CTL, 0x1401);
        } else {
            self.rmw(reg::XIFS_TIME_CFG, 0xff00, 0xd << 8);
            self.rmw(reg::BKOFF_SLOT_CFG, 0xf00, 1 << 8);
        }
        self.clear(reg::FCE_L2_STUFF, 0x10);
        if let Some(v) = xo7 {
            self.wr(reg::XO_CTRL7, v);
        }
    }

    fn set_address(&self) {
        let m = self.eeprom.mac();
        let lo = u32::from_le_bytes([m[0], m[1], m[2], m[3]]);
        let hi = u16::from_le_bytes([m[4], m[5]]) as u32;
        self.wr(reg::MAC_ADDR_DW0, lo);
        self.wr(reg::MAC_ADDR_DW1, hi | 0x00ff_0000);
        self.wr(reg::MAC_BSSID_DW0, lo);
        self.wr(reg::MAC_BSSID_DW1, hi | 3 << 16 | 7 << 18 | 1 << 21);
        for i in 0..8 {
            self.wr(reg::APC_BSSID + i * 8, 0);
            self.clear(reg::APC_BSSID + i * 8 + 4, 0xffff);
        }
    }

    fn stop(&self) {
        let rts = self.rd(reg::TX_RTS_CFG);
        self.wr(reg::TX_RTS_CFG, rts & !0xff);
        self.clear(reg::TXOP_CTRL_CFG, 1 << 20);
        self.clear(reg::TXOP_HLDR_ET, 2);
        if self.is_pci() {
            self.wr(reg::MAC_SYS_CTRL, 0);
            for _ in 0..300 {
                if self.rd(reg::MAC_STATUS) & 3 == 0 && self.rd(reg::ibi(12)) == 0 {
                    break;
                }
            }
            self.wr(reg::TX_RTS_CFG, rts);
            return;
        }
        // The frames on their way first.
        self.wait(reg::U3DMA_CFG, 1 << 31, 0, 100);
        for _ in 0..100 {
            if self.rd(0x0438) == 0 && self.rd(0x0a30) & 0xff == 0 && self.rd(0x0a34) & 0xff00_ff00 == 0 {
                break;
            }
            sleep_ms(1);
        }
        self.clear(reg::MAC_SYS_CTRL, 4 | 8);
        let mut quiet = false;
        for _ in 0..200 {
            quiet = self.rd(reg::MAC_STATUS) & 1 == 0 && self.rd(reg::ibi(12)) == 0;
            if quiet {
                break;
            }
        }
        if !quiet {
            for bit in [1 << 1, 1] {
                self.set(reg::core(4), bit);
                self.clear(reg::core(4), bit);
            }
        }
        for _ in 0..100 {
            if self.rd(reg::RXQ_STA) & 0x00ff_0000 == 0 && self.rd(0x0a30) == 0 && self.rd(0x0a34) == 0 {
                break;
            }
            sleep_ms(1);
        }
        self.wait(reg::MAC_STATUS, 2, 0, 100);
        self.wait(reg::U3DMA_CFG, 1 << 30, 0, 100);
        self.wr(reg::TX_RTS_CFG, rts);
    }

    fn resume(&self) {
        self.wr(reg::MAC_SYS_CTRL, 4);
        self.wait(reg::WPDMA_GLO_CFG, 2 | 8, 0, 100);
        self.wr(reg::RX_FILTR_CFG, self.rx_filter);
        self.wr(reg::MAC_SYS_CTRL, 4 | 8);
    }

    /// Clears the counters and switches transmitter and receiver on.
    pub fn start(&self) {
        for i in 0..6 {
            self.rd(reg::RX_STAT_0 + i * 4);
        }
        for i in 0..8 {
            self.rd(reg::TX_AGG_CNT0 + i * 4);
            self.rd(reg::TX_AGG_CNT1 + i * 4);
        }
        for _ in 0..16 {
            self.rd(reg::TX_STAT_FIFO);
        }
        self.resume();
    }

    // ---- Channel ----

    /// Goes to a 20 MHz channel. The long calibration waits for
    /// [`Dev::settle`]: a scan has no use for it.
    pub fn set_channel(&mut self, ch: u8) -> bool {
        self.stop();
        let ok = self.tune(ch);
        self.resume();
        ok
    }

    /// [`Dev::set_channel`] with the MAC stopped.
    pub fn tune(&mut self, ch: u8) -> bool {
        let five = lib::is_5g(ch);
        let ext_pa = self.eeprom.ext_pa(five);
        self.channel = ch;
        self.channel_cal = false;
        self.tssi = false;
        self.rx_gain = self.eeprom.rx_gain(ch);
        for (r, v) in lib::pa_regs(five, ext_pa) {
            self.wr(r, v);
        }
        self.wr(reg::TX_SW_CFG0, if ext_pa { 0x0010_1101 } else { 0x0010_1001 });
        self.wr(reg::TX_SW_CFG1, if ext_pa { 0x0001_1414 } else { 0x0002_1414 });
        if !self.is_pci() {
            self.rmw(reg::XIFS_TIME_CFG, 0xff00, 15 << 8);
        }
        let p = lib::tx_power(&self.eeprom, ch, lib::POWER_LIMIT);
        self.rmw(p[0].0, 0x3f3f, p[0].1);
        for &(r, v) in &p[1..] {
            self.wr(r, v);
        }
        self.rmw(reg::TX_BAND_CFG, 7, if five { 2 } else { 4 });
        // 20 MHz, the lowest place.
        self.clear(reg::core(1), 0x18);
        self.rmw(reg::agc(0), 0x7000 | 0x300, 1 << 12);
        self.clear(reg::txbe(0), 3);
        self.rmw(reg::EXT_CCA_CFG, 0xfff, 1 << 2 | 2 << 4 | 3 << 6 | 1 << 8);
        let mut ok = self.command(cmd::SWITCH_CHANNEL, &lib::switch_channel(ch, 0), true);
        sleep_ms(5);
        ok &= self.command(cmd::SWITCH_CHANNEL, &lib::switch_channel(ch, 0xe0), true);
        ok &= self.command(cmd::INIT_GAIN, &lib::two_words(ch as u32 | 1 << 31, self.rx_gain.mcu_gain), true);
        if self.is_pci() {
            self.antennas();
        }
        if self.rev >= REV_E3 {
            self.set(reg::rxo(13), 1 << 10);
        }
        if !self.first_cal && self.eeprom.b(0x138) != 0xff {
            self.calibrate(cal::R, 0);
        }
        ok &= self.calibrate(cal::RXDCOC, ch as u32);
        if !self.first_cal {
            self.calibrate(cal::RC, 0);
            self.first_cal = true;
        }
        self.wr(reg::agc(61), 0xff64_a4e2);
        self.wr(reg::agc(7), 0x0808_1010);
        self.wr(reg::agc(11), 0x0404);
        self.wr(reg::agc(2), 0x7070);
        self.wr(reg::TXOP_CTRL_CFG, 0x0410_1b3f);
        if !self.is_pci() {
            self.set(reg::txo(4), 1 << 25);
            self.set(reg::rxo(13), 1 << 8);
        }
        ok
    }

    /// Two antennas each way, on PCI Express.
    fn antennas(&self) {
        self.set(reg::ibi(9), 1 << 11);
        self.set(reg::txbe(5), 3);
        self.rmw(reg::TX_PIN_CFG, 0xf, 0xf);
        self.clear(reg::core(32), 3 << 20);
        self.clear(reg::core(33), 0xf << 9);
        self.rmw(reg::agc(0), 1 << 4 | 3, 1 << 3);
    }

    /// The rest of the calibration, on a channel we stay on.
    pub fn settle(&mut self) {
        if self.channel_cal {
            return;
        }
        let five = lib::is_5g(self.channel);
        let f = five as u32;
        // The card measures its power before the rest, the dongle after.
        if self.is_pci() {
            self.start_tssi(five);
        }
        self.stop();
        let mut done = !five || self.calibrate(cal::LC, 0);
        for (what, v) in [(cal::TX_LOFT, f), (cal::TXIQ, f), (cal::RXIQC_FI, f), (cal::TEMP_SENSOR, 0), (cal::TX_SHAPING, 0)] {
            done &= self.calibrate(what, v);
        }
        self.resume();
        if !done {
            justdrv::warn!("channel {}: a calibration did not finish", self.channel);
        }
        // The board's own gains.
        for i in 0..2 {
            let g = self.rx_gain.high_gain[i as usize] as i32;
            let v = self.rd(reg::agc(4 + i));
            let lna = (v >> 16 & 0x3f) as i32 - g / 2;
            self.wr(reg::agc(4 + i), v & !0x003f_0000 | (lna as u32 & 0x3f) << 16);
            let v = self.rd(reg::agc(8 + i));
            let agc = (v >> 8 & 0x7f) as i32 + g;
            self.wr(reg::agc(8 + i), v & !0x7f00 | (agc as u32 & 0x7f) << 8);
        }
        // No energy detection before sending.
        self.set(reg::TX_LINK_CFG, 1 << 12);
        self.clear(reg::TXOP_CTRL_CFG, 1 << 20);
        self.wr(reg::agc(2), 0x7070);
        self.set(reg::TXOP_HLDR_ET, 2);
        self.rd(reg::ED_CCA_TIMER);
        self.channel_cal = true;
        self.agc = Agc::new([0, 1].map(|i| (self.rd(reg::agc(8 + i)) >> 8) as u8 & 0x7f));
        if !self.is_pci() {
            self.start_tssi(five);
        }
    }

    fn start_tssi(&mut self, five: bool) {
        if self.eeprom.tssi() {
            self.rmw(reg::TX_ALC_CFG_1, 0x3f, 0x38);
            self.rmw(reg::TX_ALC_CFG_2, 0x3f, 0x38);
            let flag = five as u32 | (self.eeprom.ext_pa(five) as u32) << 8;
            self.tssi = self.calibrate(cal::TSSI, flag);
            self.tssi_pending = false;
            self.dpd = false;
        }
    }

    /// The transmit power corrected by what the chip measures, in turns:
    /// measure, then correct.
    fn compensate(&mut self) {
        if !self.tssi {
            self.temperature();
            return;
        }
        let mut m = [0u8; 12];
        m[0] = cal::TSSI_COMP as u8;
        if !self.tssi_pending {
            m[5] = 1;
            self.tssi_pending = self.command(cmd::CALIBRATION, &m, true);
            return;
        }
        if self.rd(reg::core(34)) & 1 << 4 != 0 {
            return;
        }
        self.tssi_pending = false;
        let ext = self.eeprom.ext_pa(lib::is_5g(self.channel));
        let ([a, b], _) = self.eeprom.power_info(self.channel);
        m[4..].copy_from_slice(&[ext as u8, 2, 0, 0, a.slope, b.slope, a.offset, b.offset]);
        self.command(cmd::CALIBRATION, &m, true);
        if ext || self.dpd {
            return;
        }
        sleep_ms(10);
        self.dpd = self.calibrate(cal::DPD, self.channel as u32);
    }

    /// The transmit power corrected by the temperature, on cards that do
    /// not measure it.
    fn temperature(&self) {
        if !self.is_pci() {
            return;
        }
        let temp = self.rd(reg::TEMP_SENSOR) as u8 & 0x7f;
        if let Some(v) = self.eeprom.temperature_correction(lib::is_5g(self.channel), temp) {
            self.rmw(reg::TX_ALC_CFG_1, 0x3f, v as u32 & 0x3f);
            self.rmw(reg::TX_ALC_CFG_2, 0x3f, v as u32 & 0x3f);
        }
    }

    /// Once a second while linked: power, receive gain, rate.
    pub fn periodic(&mut self) {
        if !self.linked || !self.channel_cal {
            return;
        }
        self.compensate();
        let five = lib::is_5g(self.channel);
        let false_cca = self.rd(reg::RX_STAT_1) & 0xffff;
        for (r, v) in self.agc.step(self.signal, false_cca, five, self.eeprom.ext_lna(five)).writes {
            self.wr(r, v);
        }
        // Successes below, repetitions above.
        let sent = self.rd(reg::TX_STA_1);
        if let (Some(c), true) = (&mut self.choice, sent != !0) {
            c.sent(sent & 0xffff, sent >> 16);
        }
    }

    // ---- Link and packets ----

    /// The access point in the chip's tables, or none.
    pub fn set_peer(&mut self, bssid: Option<&[u8; 6]>) {
        let m = bssid.copied().unwrap_or([0; 6]);
        self.wr(reg::APC_BSSID, u32::from_le_bytes([m[0], m[1], m[2], m[3]]));
        self.rmw(reg::APC_BSSID + 4, 0xffff, u16::from_le_bytes([m[4], m[5]]) as u32);
        let n = lib::PEER as u32;
        // A client's networks are numbers 8 to 15: ours is 8.
        self.wr(reg::WCID_ATTR + n * 4, if bssid.is_some() { 0x800 } else { 0 });
        let mut a = [0u8; 8];
        a[..6].copy_from_slice(&m);
        self.copy(reg::WCID_ADDR + n * 8, &a);
        self.linked = bssid.is_some();
        (self.choice, self.agg) = (None, None);
        self.signal = -75;
    }

    /// The access point sends aggregates of traffic class `tid`: the chip
    /// answers them as blocks.
    pub fn rx_agreement(&self, tid: u8, on: bool) {
        let bit = 1 << (16 + (tid & 15) as u32);
        let r = reg::WCID_ADDR + lib::PEER as u32 * 8 + 4;
        if on {
            self.set(r, bit);
        } else {
            self.clear(r, bit);
        }
    }

    pub fn send(&mut self, frame: &[u8]) -> Result<(), Status> {
        let data = frame[0] >> 2 & 3 == 2;
        let qos = data && frame[0] & 0x80 != 0;
        let unicast = frame[4] & 1 == 0;
        // Before the first words to an access point, the calibration.
        if frame[0] == 0xb0 {
            self.settle();
        }
        let five = lib::is_5g(self.channel);
        let rate = match self.choice {
            _ if !data && five => rate::OFDM_6M,
            _ if !data => rate::CCK_1M,
            Some(c) if unicast => c.rate(self.signal),
            _ => rate::OFDM_24M,
        };
        let t = Tx {
            rate,
            wcid: if self.linked && unicast { lib::PEER } else { lib::NO_PEER },
            agg: self.agg.filter(|_| qos && unicast && rate >= rate::HT),
            rev: self.rev,
        };
        let mut b = lib::tx_packet(frame, &t);
        match &mut self.bus {
            Bus::Pci(p) => p.send(&b, frame.len()),
            Bus::Usb(iface, ep) => match transfer(iface, ep.data, &mut b, 500) {
                r if r < 0 => Err(r),
                _ => Ok(()),
            },
        }
    }

    pub fn parse(&mut self, buf: &[u8]) -> Option<Rx> {
        let r = lib::rx_packet(buf, &self.rx_gain).ok();
        self.rx_bad += r.is_none() as u32;
        r
    }

    /// The dongle's packet endpoint; `None`: a card, with rings.
    pub fn receiver(&self) -> Option<Receiver> {
        match &self.bus {
            Bus::Usb(iface, ep) => Some(Receiver { iface, ep: ep.rx }),
            Bus::Pci(_) => None,
        }
    }

    pub fn rings(&mut self) -> Option<&mut Rings> {
        match &mut self.bus {
            Bus::Pci(p) => Some(p),
            Bus::Usb(..) => None,
        }
    }

    /// After the start of a card: its link without power saving, that the
    /// chip does not stand (`mt76x2e_probe`).
    pub fn steady_link(&self) {
        self.rmw(0x15a10, 0x1f << 16, 9 << 16);
        self.rmw(0x15a0c, 0xf << 28, 0xf << 28);
        self.rmw(0x15c58, 3 << 6, 3 << 6);
    }

    /// The channels of this board.
    pub fn channels(&self) -> Vec<u8> {
        let (two, five) = self.eeprom.bands();
        let all = (1..=13).filter(|_| two).chain([36, 40, 44, 48, 149, 153, 157, 161, 165].into_iter().filter(|_| five));
        all.collect()
    }
}
