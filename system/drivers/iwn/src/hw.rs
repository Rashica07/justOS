//! Power, ROM, firmware loading, the rings and the state of the radio.

use crate::cmd::{self, Receiver};
use crate::fw::{Firmware, Image};
use crate::rate::Control;
use crate::reg::*;
use crate::{Fail, Io, Mem, Res};
use alloc::vec::Vec;

const QUEUES: u32 = 20;
/// Linux's best effort queue; everything goes through it.
const DATA_QUEUE: u32 = 2;
const CMD_QUEUE: u32 = 4;
/// The hardware FIFO of each of the first queues.
const FIFOS: [u32; 7] = [3, 2, 1, 0, 7, 5, 6];
const CHANNELS: u32 = 8;
const SERVICE_CHANNEL: u32 = 9;
const RING: usize = 256;
const DESC: usize = 128;
const SCHED_ENTRIES: usize = RING + 64;
const SCHED_CONTEXT: u32 = 0x600;
const SCHED_CONTEXT_LEN: u32 = 520;
const RX_LOG: u32 = 6;
const RX_COUNT: usize = 1 << RX_LOG;
pub const BUFFER: usize = 4096;
/// Frames the card may hold at a time.
pub const TX_COUNT: usize = 32;
const TX_TIMEOUT_MS: u32 = 3000;
/// A 5100 stopped (NMI_INTERRUPT_WDG) about 200 ms after the command that
/// resets the noise gains, unless the receiver was set meanwhile. That
/// command is not sent any more; setting the receiver again while no network
/// is joined stays, as the state seen to work.
const IDLE_MS: u32 = 100;

// Bytes of each piece of DMA memory.
pub const RINGS_BYTES: usize = 3 * RING * DESC;
pub const SCHED_BYTES: usize = QUEUES as usize * SCHED_ENTRIES * 2;
pub const RX_RING_BYTES: usize = RX_COUNT * 4;
pub const RX_BYTES: usize = RX_COUNT * BUFFER;
pub const TX_BYTES: usize = TX_COUNT * BUFFER;
pub const FIRMWARE_BYTES: usize = crate::fw::TEXT_MAX;

const UC_READY: u8 = 1;
const TX_DONE: u8 = 28;
const CALIBRATION_RESULT: u8 = 102;
const CALIBRATION_DONE: u8 = 103;
const RX_PHY: u8 = 192;
const MPDU_RX_DONE: u8 = 193;
const RX_DONE: u8 = 195;
const PHY_BYTES: usize = 60;

/// The order in which the kept calibration results go back to the firmware.
const CALIB_CODES: [u8; 4] = [9, 11, 17, 16];

pub struct Memory<M> {
    /// Three rings: commands, data, and an empty one for the other queues.
    pub rings: M,
    pub sched: M,
    pub rx_ring: M,
    pub rx: M,
    pub status: M,
    pub keep_warm: M,
    pub command: M,
    pub tx: M,
    pub firmware: M,
}

#[derive(Debug, Clone, Default)]
pub struct Rom {
    pub mac: [u8; 6],
    pub rf_config: u16,
    pub tx_antennas: u8,
    pub rx_antennas: u8,
    pub crystal: u32,
    /// The 2.4 GHz channels the ROM allows, 1 to 13.
    pub channels: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub frame: Vec<u8>,
    pub rssi: i8,
}

/// An association as the firmware must know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Association {
    pub bssid: [u8; 6],
    pub channel: u8,
    pub aid: u16,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Counters {
    pub received: u32,
    pub damaged: u32,
    pub sent: u32,
    pub unacknowledged: u32,
    /// The firmware's last reason for a frame not sent.
    pub last_failure: u32,
}

pub struct Card<I, M> {
    pub io: I,
    mem: Memory<M>,
    fw: Firmware,
    /// PCIe link power management (bit 0: L0s, bit 1: L1).
    aspm: u8,
    pub rom: Rom,
    calibration: [Vec<u8>; CALIB_CODES.len()],
    calibrated: bool,

    rx_next: usize,
    cmd_next: usize,
    tx_next: usize,
    tx_busy: u32,
    /// Time since the data queue last moved.
    tx_still_ms: u32,
    /// Since the receiver was last set.
    unset_ms: u32,
    phy: Option<[u8; PHY_BYTES]>,
    alive: Option<(u8, u32, bool)>,
    answered: Option<u8>,
    /// The last commands given, newest last.
    history: [u8; 8],
    /// The error log of a start that failed, read before the power went.
    failed_start: Option<[u32; 10]>,
    calibration_done: bool,
    received: Vec<Received>,

    pub running: bool,
    channel: u8,
    bssid: [u8; 6],
    association: Option<Association>,
    /// The association is set up in the firmware now.
    joined: bool,
    /// An association response came in: set it up.
    accepted: Option<u16>,
    /// Time and interval of the last beacon of `bssid`.
    beacon: (u64, u16),
    pub rate: Control,
    pub counters: Counters,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from(u16_at(b, at)) | u32::from(u16_at(b, at + 2)) << 16
}

impl<I: Io, M: Mem> Card<I, M> {
    pub fn new(io: I, mem: Memory<M>, fw: Firmware, aspm: u8) -> Self {
        Card {
            io,
            mem,
            fw,
            aspm,
            rom: Rom::default(),
            calibration: Default::default(),
            calibrated: false,
            rx_next: 0,
            cmd_next: 0,
            tx_next: 0,
            tx_busy: 0,
            tx_still_ms: 0,
            unset_ms: 0,
            phy: None,
            alive: None,
            answered: None,
            history: [0; 8],
            failed_start: None,
            calibration_done: false,
            received: Vec::new(),
            running: false,
            channel: 1,
            bssid: [0; 6],
            association: None,
            joined: false,
            accepted: None,
            beacon: (0, 0),
            rate: Control::default(),
            counters: Counters::default(),
        }
    }

    // ---- registers

    fn set(&self, reg: u32, bits: u32) {
        self.io.write(reg, self.io.read(reg) | bits);
    }

    fn clear(&self, reg: u32, bits: u32) {
        self.io.write(reg, self.io.read(reg) & !bits);
    }

    /// Reads `reg` until its `mask` bits are `value`, `times` times.
    fn poll(&self, reg: u32, mask: u32, value: u32, times: u32, what: &'static str) -> Res<()> {
        for _ in 0..times {
            if self.io.read(reg) & mask == value {
                return Ok(());
            }
            self.io.delay_us(10);
        }
        Err(Fail(what, self.io.read(reg)))
    }

    /// Runs `f` with the card kept awake.
    fn awake<T>(&self, f: impl FnOnce(&Self) -> T) -> Res<T> {
        self.set(GP_CNTRL, ACCESS_REQ);
        let ready = self.poll(GP_CNTRL, CLOCK_READY | SLEEPING, CLOCK_READY, 1000, "the card does not wake");
        let out = ready.map(|()| f(self));
        self.clear(GP_CNTRL, ACCESS_REQ);
        out
    }

    fn prph_read(&self, addr: u32) -> u32 {
        self.io.write(PRPH_RADDR, 3 << 24 | addr);
        self.io.read(PRPH_RDATA)
    }

    fn prph_write(&self, addr: u32, v: u32) {
        self.io.write(PRPH_WADDR, 3 << 24 | addr);
        self.io.write(PRPH_WDATA, v);
    }

    fn mem_write(&self, addr: u32, v: u32) {
        self.io.write(MEM_WADDR, addr);
        self.io.write(MEM_WDATA, v);
    }

    fn mem_read(&self, addr: u32) -> u32 {
        self.io.write(MEM_RADDR, addr);
        self.io.read(MEM_RDATA)
    }

    /// The kill switch lets the radio work.
    pub fn radio_allowed(&self) -> bool {
        self.io.read(GP_CNTRL) & RADIO_ON != 0
    }

    // ---- power and ROM

    fn prepare(&self) -> Res<()> {
        let ready = |c: &Self| {
            c.set(HW_IF_CONFIG, NIC_READY);
            c.poll(HW_IF_CONFIG, NIC_READY, NIC_READY, 5, "the card is not ready")
        };
        if ready(self).is_ok() {
            return Ok(());
        }
        self.set(HW_IF_CONFIG, PREPARE);
        self.poll(HW_IF_CONFIG, PREPARE_DONE, 0, 15000, "the card is held by its management engine")?;
        ready(self)
    }

    fn power_on(&self) -> Res<()> {
        self.set(GIO_CHICKEN, 1 << 29);
        self.set(GIO_CHICKEN, 1 << 23);
        self.set(DBG_HPET_MEM, 0xffff0000);
        self.set(HW_IF_CONFIG, HAP_WAKE_L1A);
        if self.aspm & 2 != 0 {
            self.set(GIO, 1 << 1);
        } else {
            self.clear(GIO, 1 << 1);
        }
        self.set(ANA_PLL, 0x00880300);
        self.set(GP_CNTRL, INIT_DONE);
        self.poll(GP_CNTRL, CLOCK_READY, CLOCK_READY, 2500, "the clock does not start")?;
        self.awake(|c| {
            c.prph_write(APMG_CLK_EN, 1 << 9);
            c.io.delay_us(20);
            c.prph_write(APMG_PCI_STT, c.prph_read(APMG_PCI_STT) | 1 << 11);
        })
    }

    fn power_off(&self) {
        self.set(RESET, STOP_MASTER);
        let _ = self.poll(RESET, MASTER_DISABLED, MASTER_DISABLED, 100, "");
        self.set(RESET, RESET_SW);
        self.io.delay_us(10);
        self.clear(GP_CNTRL, INIT_DONE);
    }

    fn rom_word(&self, addr: u32) -> Res<u16> {
        self.io.write(EEPROM, addr << 2);
        for _ in 0..50 {
            let v = self.io.read(EEPROM);
            if v & 1 != 0 {
                return Ok((v >> 16) as u16);
            }
            self.io.delay_us(5);
        }
        Err(Fail("the ROM does not answer", addr))
    }

    /// Wakes the card, reads its ROM and puts it back to sleep. `is_5100`:
    /// a 5100, whose ROM is wrong about the antennas.
    pub fn read_rom(&mut self, is_5100: bool) -> Res<()> {
        self.prepare()?;
        self.power_on()?;
        let signature = self.io.read(EEPROM_GP);
        if signature & 7 == 0 {
            return Err(Fail("bad ROM signature", signature));
        }
        let mut locked = false;
        for _ in 0..100 {
            self.set(HW_IF_CONFIG, EEPROM_LOCKED);
            if self.poll(HW_IF_CONFIG, EEPROM_LOCKED, EEPROM_LOCKED, 100, "").is_ok() {
                locked = true;
                break;
            }
        }
        if !locked {
            return Err(Fail("the ROM is busy", self.io.read(HW_IF_CONFIG)));
        }
        let rom = self.read_rom_words(is_5100);
        self.power_off();
        self.clear(HW_IF_CONFIG, EEPROM_LOCKED);
        self.rom = rom?;
        Ok(())
    }

    fn read_rom_words(&self, is_5100: bool) -> Res<Rom> {
        let mut rom = Rom::default();
        for i in 0..3 {
            let w = self.rom_word(0x015 + i as u32)?.to_le_bytes();
            rom.mac[i * 2..i * 2 + 2].copy_from_slice(&w);
        }
        if rom.mac == [0; 6] || rom.mac[0] & 1 != 0 {
            return Err(Fail("no MAC address in the ROM", u32::from(rom.mac[0])));
        }
        rom.rf_config = self.rom_word(0x048)?;
        (rom.tx_antennas, rom.rx_antennas) = if is_5100 {
            (0b010, 0b011)
        } else {
            ((rom.rf_config >> 8) as u8 & 7, (rom.rf_config >> 12) as u8 & 7)
        };
        if rom.tx_antennas == 0 || rom.rx_antennas == 0 {
            return Err(Fail("no antennas in the ROM", u32::from(rom.rf_config)));
        }
        let regulatory = u32::from(self.rom_word(0x066)?);
        for i in 0..13u8 {
            // Bit 0: valid. The upper half is the highest power.
            if self.rom_word(regulatory + 0x004 + u32::from(i))? & 1 != 0 {
                rom.channels.push(i + 1);
            }
        }
        if rom.channels.is_empty() {
            return Err(Fail("no 2.4 GHz channel in the ROM", regulatory));
        }
        let calibration = u32::from(self.rom_word(0x067)?);
        rom.crystal = u32::from(self.rom_word(calibration + 0x128)?) | u32::from(self.rom_word(calibration + 0x129)?) << 16;
        Ok(rom)
    }

    fn lowest_antenna(&self) -> u8 {
        self.rom.tx_antennas & self.rom.tx_antennas.wrapping_neg()
    }

    // ---- start and stop

    fn load_section(&self, data: &[u8], dst: u32) -> Res<()> {
        self.mem.firmware.put(0, data);
        let phys = self.mem.firmware.phys();
        self.io.write(INT, INT_FH_TX);
        self.io.write(FH_INT, FH_INT_TX);
        self.awake(|c| {
            let ch = SERVICE_CHANNEL;
            c.io.write(tx_config(ch), 0);
            c.io.write(sram_addr(ch), dst);
            c.io.write(tfbd_ctrl0(ch), phys as u32);
            c.io.write(tfbd_ctrl1(ch), ((phys >> 32) as u32) << 28 | data.len() as u32);
            c.io.write(txbuf_status(ch), TXBUF_ONE_VALID);
            c.io.write(tx_config(ch), DMA_ENA | CIRQ_HOST_ENDTFD);
        })?;
        for _ in 0..5000 {
            if self.io.read(FH_INT) & FH_INT_TX != 0 {
                self.io.write(FH_INT, FH_INT_TX);
                self.io.write(INT, INT_FH_TX);
                return Ok(());
            }
            self.io.delay_us(1000);
        }
        Err(Fail("the firmware is not taken", self.io.read(INT)))
    }

    fn start_image(&mut self, init: bool) -> Res<()> {
        self.io.write(INT, u32::MAX);
        self.power_on()?;
        self.awake(|c| c.prph_write(APMG_PS, c.prph_read(APMG_PS) & !(3 << 24)))?;
        let rf = u32::from(self.rom.rf_config);
        if rf & 3 < 3 {
            self.set(HW_IF_CONFIG, rf & 3 | rf >> 2 & 3 | rf >> 4 & 3);
        }
        self.set(HW_IF_CONFIG, RADIO_SI | MAC_SI);
        self.awake(|c| c.prph_write(APMG_PS, c.prph_read(APMG_PS) | 1 << 22))?;

        self.reset_rings();
        let m = &self.mem;
        for i in 0..RX_COUNT {
            m.rx_ring.put(i * 4, &(((m.rx.phys() + (i * BUFFER) as u64) >> 8) as u32).to_le_bytes());
        }
        self.awake(|c| {
            c.io.write(RX_CONFIG, 0);
            c.io.write(RX_WPTR, 0);
            c.io.write(RX_BASE, (c.mem.rx_ring.phys() >> 8) as u32);
            c.io.write(STATUS_WPTR, (c.mem.status.phys() >> 4) as u32);
            c.io.write(RX_CONFIG, DMA_ENA | RX_IGN_RXF_EMPTY | RX_IRQ_HOST | RX_SINGLE_FRAME | 0x11 << 4 | RX_LOG << 20);
        })?;
        self.io.write(RX_WPTR, (RX_COUNT as u32 - 1) & !7);
        self.awake(|c| {
            c.prph_write(SCHED_TXFACT, 0);
            c.io.write(KW_ADDR, (c.mem.keep_warm.phys() >> 4) as u32);
            for q in 0..QUEUES {
                c.io.write(cbbc_queue(q), ((c.mem.rings.phys() + ring_offset(q) as u64) >> 8) as u32);
            }
        })?;
        for ch in 0..CHANNELS {
            self.io.write(tx_config(ch), DMA_ENA | CREDIT_ENA);
        }
        self.io.write(UCODE_GP1_CLR, GP1_RFKILL);
        self.io.write(UCODE_GP1_CLR, GP1_CMD_BLOCKED);
        self.io.write(INT, u32::MAX);
        self.io.write(INT_COALESCING, 512 / 8);
        self.io.write(INT_MASK, INT_DEFAULT);
        self.io.write(UCODE_GP1_CLR, GP1_RFKILL);
        self.io.write(UCODE_GP1_CLR, GP1_RFKILL);

        let image: &Image = if init { &self.fw.init } else { &self.fw.main };
        self.load_section(&image.text, 0)?;
        self.load_section(&image.data, 0x0080_0000)?;
        self.alive = None;
        self.io.write(RESET, 0);
        self.wait(1000, "the firmware does not start", |c| c.alive.is_some())?;
        match self.alive {
            Some((_, _, true)) => {}
            _ => return Err(Fail("the firmware says it is not valid", self.alive.map_or(0, |a| a.1))),
        }
        self.after_alive()?;
        if init {
            self.calibration_done = false;
            self.command(cmd::CALIB_CONFIG, &cmd::calib_config())?;
            self.wait(2000, "the calibration does not end", |c| c.calibration_done)?;
            self.calibrated = true;
        } else {
            for i in 0..CALIB_CODES.len() {
                let result = core::mem::take(&mut self.calibration[i]);
                let done = if result.is_empty() { Ok(()) } else { self.command(cmd::PHY_CALIB, &result) };
                self.calibration[i] = result;
                done?;
            }
        }
        Ok(())
    }

    /// Sets the transmit scheduler up, which the running firmware shares.
    fn after_alive(&mut self) -> Res<()> {
        self.awake(|c| {
            let base = c.prph_read(SCHED_SRAM_ADDR);
            for at in (0..SCHED_CONTEXT_LEN).step_by(4) {
                c.mem_write(base + SCHED_CONTEXT + at, 0);
            }
            c.prph_write(SCHED_DRAM_ADDR, (c.mem.sched.phys() >> 10) as u32);
            c.prph_write(SCHED_CHAINEXT_EN, 0);
            c.set(TX_CHICKEN, 1 << 1);
            c.prph_write(SCHED_QCHAIN_SEL, 0xfffef);
            c.prph_write(SCHED_AGGR_SEL, 0);
            for q in 0..QUEUES {
                c.prph_write(sched_rdptr(q), 0);
                c.io.write(HBUS_TARG_WRPTR, q << 8);
                c.mem_write(base + SCHED_CONTEXT + q * 8, 0);
                c.mem_write(base + SCHED_CONTEXT + q * 8 + 4, 64 << 16 | 64);
            }
            c.prph_write(SCHED_INTR_MASK, 0xfffff);
            c.prph_write(SCHED_TXFACT, 0xff);
            for (q, fifo) in FIFOS.into_iter().enumerate() {
                c.prph_write(sched_status(q as u32), 0x00ff_0018 | fifo);
            }
        })?;
        self.command(cmd::WIMAX_COEX, &[0; 68])?;
        self.command(cmd::PHY_CALIB, &cmd::crystal(self.rom.crystal))
    }

    fn reset_rings(&mut self) {
        self.mem.rings.clear();
        self.mem.sched.clear();
        self.mem.status.clear();
        self.rx_next = 0;
        self.cmd_next = 0;
        self.tx_next = 0;
        self.tx_busy = 0;
        self.tx_still_ms = 0;
        self.phy = None;
    }

    pub fn stop(&mut self) {
        self.running = false;
        self.joined = false;
        self.io.write(RESET, RESET_NEVO);
        self.io.write(INT_MASK, 0);
        self.io.write(INT, u32::MAX);
        self.io.write(FH_INT, u32::MAX);
        let _ = self.awake(|c| {
            c.prph_write(SCHED_TXFACT, 0);
            for ch in 0..CHANNELS {
                c.io.write(tx_config(ch), 0);
                let idle = 1 << (ch + 16);
                let _ = c.poll(TX_STATUS, idle, idle, 200, "");
            }
            c.io.write(RX_CONFIG, 0);
            let _ = c.poll(RX_STATUS, RX_IDLE, RX_IDLE, 1000, "");
            c.prph_write(APMG_CLK_DIS, 1 << 9);
        });
        self.io.delay_us(5);
        self.power_off();
        self.reset_rings();
    }

    /// Everything from a sleeping card to a radio listening on the last
    /// channel asked for.
    pub fn start(&mut self) -> Res<()> {
        let out = self.try_start();
        if out.is_err() {
            self.failed_start = self.error_log();
            self.stop();
        }
        out
    }

    fn try_start(&mut self) -> Res<()> {
        self.prepare()?;
        if !self.calibrated {
            self.calibration = Default::default();
            self.start_image(true)?;
            self.stop();
            self.prepare()?;
        }
        self.start_image(false)?;
        self.command(cmd::TX_ANT_CONFIG, &u32::from(self.rom.tx_antennas).to_le_bytes())?;
        self.command(cmd::BT_COEX, &cmd::bt_coex())?;
        self.running = true;
        // The association after the rest, as when joining the first time.
        let association = self.association.take();
        let set = self.configure().and_then(|()| self.finish_start());
        self.association = association;
        set?;
        if association.is_some() {
            self.configure()?;
        }
        Ok(())
    }

    fn finish_start(&mut self) -> Res<()> {
        self.command(cmd::EDCA, &cmd::edca())?;
        self.io.write(UCODE_GP1_CLR, GP1_CTEMP_STOP_RF);
        self.command(cmd::SET_CRITICAL_TEMP, &cmd::critical_temperature(110))?;
        self.command(cmd::SET_POWER_MODE, &cmd::power_mode(self.aspm & 1 != 0))?;
        self.command(cmd::SET_SENSITIVITY, &cmd::sensitivity(self.fw.enhanced_sensitivity))
    }

    /// The firmware failed or the radio was switched off: the next start
    /// calibrates again.
    pub fn forget_calibration(&mut self) {
        self.calibrated = false;
    }

    /// The first words of the firmware's error log.
    pub fn error_log(&mut self) -> Option<[u32; 10]> {
        if let Some(log) = self.failed_start.take() {
            return Some(log);
        }
        let at = self.alive?.1;
        if !(0x0080_0000..0x0080_0000 + crate::fw::DATA_MAX as u32).contains(&at) {
            return None;
        }
        self.awake(|c| core::array::from_fn(|i| c.mem_read(at + i as u32 * 4))).ok()
    }

    /// The last commands given, newest last.
    pub fn history(&self) -> [u8; 8] {
        self.history
    }

    // ---- commands

    fn wait(&mut self, ms: u32, what: &'static str, done: impl Fn(&Self) -> bool) -> Res<()> {
        for i in 0..100 + ms {
            self.poll_receive();
            if done(self) {
                return Ok(());
            }
            let int = self.io.read(INT);
            if int & INT_ERRORS != 0 && int != u32::MAX {
                return Err(Fail("the firmware stopped", int));
            }
            self.io.delay_us(if i < 100 { 20 } else { 1000 });
        }
        Err(Fail(what, self.io.read(INT)))
    }

    /// Puts one descriptor in a queue: (address, length) pieces, and the
    /// scheduler's word.
    fn descriptor(&self, queue: u32, index: usize, pieces: &[(u64, usize)], word: u16) {
        let mut d = [0u8; DESC];
        d[3] = pieces.len() as u8;
        for (i, &(phys, len)) in pieces.iter().enumerate() {
            let at = 4 + i * 6;
            d[at..at + 4].copy_from_slice(&(phys as u32).to_le_bytes());
            d[at + 4..at + 6].copy_from_slice(&((phys >> 32) as u16 & 0xf | (len as u16) << 4).to_le_bytes());
        }
        self.mem.rings.put(ring_offset(queue) + index * DESC, &d);
        self.schedule(queue, index, word);
    }

    fn schedule(&self, queue: u32, index: usize, word: u16) {
        let at = (queue as usize * SCHED_ENTRIES + index) * 2;
        self.mem.sched.put(at, &word.to_le_bytes());
        if index < 64 {
            self.mem.sched.put(at + RING * 2, &word.to_le_bytes());
        }
    }

    /// Sends a command and waits for its answer.
    fn command(&mut self, code: u8, data: &[u8]) -> Res<()> {
        let total = 4 + data.len();
        if total >= BUFFER {
            return Err(Fail("command too long", total as u32));
        }
        let index = self.cmd_next;
        self.mem.command.put(4, data);
        self.mem.command.put(0, &[code, 0, index as u8, CMD_QUEUE as u8]);
        self.descriptor(CMD_QUEUE, index, &[(self.mem.command.phys(), total)], 8);
        self.answered = None;
        self.history.rotate_left(1);
        self.history[7] = code;
        self.cmd_next = (index + 1) % RING;
        self.io.write(HBUS_TARG_WRPTR, CMD_QUEUE << 8 | self.cmd_next as u32);
        match self.wait(1000, "a command is not answered", |c| c.answered == Some(index as u8)) {
            Err(Fail("a command is not answered", _)) => Err(Fail("a command is not answered", u32::from(code))),
            other => other,
        }
    }

    // ---- what the card says

    /// Takes in everything the card has written.
    fn poll_receive(&mut self) {
        let mut b = [0u8; 2];
        self.mem.status.get(0, &mut b);
        let closed = usize::from(u16::from_le_bytes(b) & 0xfff);
        if closed >= RX_COUNT || closed == self.rx_next {
            return;
        }
        while self.rx_next != closed {
            let at = self.rx_next * BUFFER;
            let mut head = [0u8; 8];
            self.mem.rx.get(at, &mut head);
            let len = (u32_at(&head, 0) & 0x3fff) as usize;
            // The length counts what follows it.
            let mut body = alloc::vec![0u8; (len + 4).clamp(8, BUFFER) - 8];
            self.mem.rx.get(at + 8, &mut body);
            self.handle(head[4], head[6], head[7], &body);
            self.rx_next = (self.rx_next + 1) % RX_COUNT;
        }
        let last = if closed == 0 { RX_COUNT - 1 } else { closed - 1 };
        self.io.write(RX_WPTR, last as u32 & !7);
    }

    fn handle(&mut self, kind: u8, index: u8, queue: u8, body: &[u8]) {
        if queue & 0x80 == 0 && u32::from(queue) & 0xf == CMD_QUEUE {
            self.answered = Some(index);
        }
        match kind {
            UC_READY if body.len() >= 32 => self.alive = Some((body[13], u32_at(body, 20), u32_at(body, 28) == 1)),
            CALIBRATION_RESULT => {
                if let Some(i) = body.first().and_then(|c| CALIB_CODES.iter().position(|k| k == c)) {
                    self.calibration[i] = body.to_vec();
                }
            }
            CALIBRATION_DONE => self.calibration_done = true,
            TX_DONE if u32::from(queue) == DATA_QUEUE && body.len() >= 36 && body[0] == 1 => {
                self.schedule_done(index);
                let status = u32_at(body, 32) & 0xff;
                let good = status == 1 || status == 2;
                self.counters.sent += 1;
                if !good {
                    self.counters.unacknowledged += 1;
                    self.counters.last_failure = status;
                }
                let busy = 1 << (usize::from(index) % TX_COUNT);
                let to_node = self.tx_to_node(usize::from(index) % TX_COUNT);
                if self.tx_busy & busy != 0 && to_node {
                    self.rate.sent(body[3], good);
                }
                self.tx_busy &= !busy;
                self.tx_still_ms = 0;
            }
            RX_PHY if body.len() >= PHY_BYTES => self.phy = body[..PHY_BYTES].try_into().ok(),
            MPDU_RX_DONE => {
                if let Some(phy) = self.phy {
                    self.frame(&phy, body, 4, usize::from(u16_at(body, 0)));
                }
            }
            RX_DONE if body.len() >= PHY_BYTES => {
                if let Ok(phy) = body[..PHY_BYTES].try_into() {
                    let phy: [u8; PHY_BYTES] = phy;
                    self.frame(&phy, body, PHY_BYTES + usize::from(phy[1]), usize::from(u16_at(&phy, 56)));
                }
            }
            _ => {}
        }
    }

    /// The node a buffer's frame went to, read back from its command.
    fn tx_to_node(&self, slot: usize) -> bool {
        let mut id = [0u8; 1];
        self.mem.tx.get(slot * BUFFER + 4 + 16, &mut id);
        id[0] == cmd::ID_BSS
    }

    fn schedule_done(&self, index: u8) {
        let at = (DATA_QUEUE as usize * SCHED_ENTRIES + usize::from(index)) * 2;
        let mut w = [0u8; 2];
        self.mem.sched.get(at, &mut w);
        self.schedule(DATA_QUEUE, usize::from(index), u16::from_le_bytes(w) & 0xf000 | 1);
    }

    fn frame(&mut self, phy: &[u8; PHY_BYTES], body: &[u8], at: usize, len: usize) {
        let Some(frame) = body.get(at..at + len).filter(|f| f.len() >= 24) else {
            self.counters.damaged += u32::from(len >= 24);
            return;
        };
        // No check sum error and no overflow.
        if phy[1] > 20 || body.len() < at + len + 4 || u32_at(body, at + len) & 3 != 3 {
            self.counters.damaged += 1;
            return;
        }
        // Looking around, the card also hears what is for others.
        if frame[4] & 1 == 0 && frame[4..10] != self.rom.mac {
            return;
        }
        let gain = (u32_at(phy, 24) >> 9 & 0x7f) as i32;
        let loudest = (0..3).filter(|i| self.rom.rx_antennas & 1 << i != 0).map(|i| i32::from(phy[28 + i * 2])).max();
        let rssi = (loudest.unwrap_or(0) - gain - 44).clamp(-127, 0) as i8;
        self.counters.received += 1;
        if self.bssid != [0; 6] && frame[16..22] == self.bssid {
            match frame[0] {
                // A beacon or probe response: time, then interval.
                0x80 | 0x50 if frame.len() >= 34 => {
                    self.beacon = (u64::from(u32_at(frame, 24)) | u64::from(u32_at(frame, 28)) << 32, u16_at(frame, 32));
                }
                // Accepted: capabilities, status, number.
                0x10 | 0x30 if frame.len() >= 30 && u16_at(frame, 26) == 0 => self.accepted = Some(u16_at(frame, 28) & 0x3fff),
                _ => {}
            }
        }
        self.received.push(Received { frame: frame.to_vec(), rssi });
    }

    // ---- the radio's state

    /// Tells the firmware channel, network and association.
    fn configure(&mut self) -> Res<()> {
        self.joined = false;
        self.unset_ms = 0;
        let join = self.association.filter(|a| a.channel == self.channel && a.bssid == self.bssid);
        let mut r = Receiver {
            mac: self.rom.mac,
            bssid: self.bssid,
            channel: self.channel,
            aid: None,
            rx_antennas: self.rom.rx_antennas,
        };
        let antenna = self.lowest_antenna();
        self.command(cmd::RXON, &cmd::rxon(&r))?;
        self.command(cmd::ADD_NODE, &cmd::add_node(cmd::ID_BROADCAST, &[0xff; 6]))?;
        self.command(cmd::LINK_QUALITY, &cmd::link_quality(cmd::ID_BROADCAST, 0, antenna))?;
        self.command(cmd::TXPOWER_DBM, &cmd::tx_power(32))?;
        let Some(a) = join else { return Ok(()) };
        self.command(cmd::TIMING, &cmd::timing(self.beacon.0, self.beacon.1))?;
        r.aid = Some(a.aid);
        self.command(cmd::RXON, &cmd::rxon(&r))?;
        self.command(cmd::TXPOWER_DBM, &cmd::tx_power(32))?;
        self.command(cmd::ADD_NODE, &cmd::add_node(cmd::ID_BSS, &a.bssid))?;
        self.command(cmd::LINK_QUALITY, &cmd::link_quality(cmd::ID_BSS, self.rate.index(), antenna))?;
        self.joined = true;
        Ok(())
    }

    /// Frames still queued go out first: what follows moves the radio.
    fn drain(&mut self) {
        if self.tx_busy != 0 {
            let _ = self.wait(20, "", |c| c.tx_busy == 0);
        }
    }

    pub fn set_channel(&mut self, channel: u8) -> Res<()> {
        let home = self.association.filter(|a| a.channel == channel);
        let bssid = home.map_or([0; 6], |a| a.bssid);
        if self.running && channel == self.channel && bssid == self.bssid && self.joined == home.is_some() {
            return Ok(());
        }
        self.drain();
        self.channel = channel;
        self.bssid = bssid;
        if !self.running {
            return Ok(());
        }
        self.configure()
    }

    /// The kernel's word that the link is up or gone.
    pub fn set_link(&mut self, link: Option<Association>) -> Res<()> {
        if link == self.association && link.is_some() == self.joined {
            return Ok(());
        }
        self.drain();
        if link.map(|l| l.bssid) != self.association.map(|a| a.bssid) {
            self.rate = Control::default();
        }
        self.association = link;
        self.bssid = link.map_or([0; 6], |a| a.bssid);
        self.channel = link.map_or(self.channel, |a| a.channel);
        if !self.running {
            return Ok(());
        }
        self.configure()
    }

    pub fn can_send(&self) -> bool {
        self.tx_busy & 1 << (self.tx_next % TX_COUNT) == 0
    }

    /// Queues a frame of at least a header; the caller checked `can_send`.
    pub fn send(&mut self, frame: &[u8]) -> Res<()> {
        // Authentication: the network the kernel wants to join.
        if frame[0] == 0xb0 {
            let mut bssid = [0u8; 6];
            bssid.copy_from_slice(&frame[16..22]);
            if self.joined || self.bssid != bssid {
                self.drain();
                self.association = None;
                self.rate = Control::default();
                self.bssid = bssid;
                self.beacon = (0, 0);
                self.configure()?;
            }
        }
        // Not joined, `service` sets the receiver again and again, which
        // loses what arrives meanwhile: the answer gets a whole IDLE_MS.
        if !self.joined && self.unset_ms >= IDLE_MS / 4 {
            self.drain();
            self.configure()?;
        }
        let index = self.tx_next;
        let slot = index % TX_COUNT;
        let phys = self.mem.tx.phys() + (slot * BUFFER) as u64;
        let (head, taken, id) = cmd::transmit(frame, self.joined, self.lowest_antenna(), phys);
        let first = 4 + head.len();
        let rest = &frame[taken..];
        if first + rest.len() > BUFFER {
            return Err(Fail("frame too long", frame.len() as u32));
        }
        self.mem.tx.put(slot * BUFFER, &[cmd::TX_DATA, 0, index as u8, DATA_QUEUE as u8]);
        self.mem.tx.put(slot * BUFFER + 4, &head);
        self.mem.tx.put(slot * BUFFER + first, rest);
        let pieces = [(phys, first), (phys + first as u64, rest.len())];
        let pieces = &pieces[..if rest.is_empty() { 1 } else { 2 }];
        self.descriptor(DATA_QUEUE, index, pieces, u16::from(id) << 12 | (frame.len() as u16 + 8));
        if self.tx_busy == 0 {
            self.tx_still_ms = 0;
        }
        self.tx_busy |= 1 << slot;
        self.tx_next = (index + 1) % RING;
        self.io.write(HBUS_TARG_WRPTR, DATA_QUEUE << 8 | self.tx_next as u32);
        Ok(())
    }

    /// The regular work, `elapsed_ms` after the last: acknowledges the
    /// interrupt, takes in frames, follows an accepted association.
    pub fn service(&mut self, elapsed_ms: u32) -> Res<Vec<Received>> {
        let int = self.io.read(INT);
        if int == u32::MAX {
            return Err(Fail("the card is gone", int));
        }
        if int & INT_ERRORS != 0 {
            return Err(Fail("the firmware stopped", int));
        }
        self.io.write(FH_INT, self.io.read(FH_INT));
        self.io.write(INT, int);
        self.poll_receive();
        if let Some(aid) = self.accepted.take() {
            self.association = Some(Association { bssid: self.bssid, channel: self.channel, aid });
            self.configure()?;
        }
        self.tx_still_ms = if self.tx_busy == 0 { 0 } else { self.tx_still_ms + elapsed_ms };
        if self.tx_still_ms > TX_TIMEOUT_MS {
            return Err(Fail("frames are not sent", self.tx_busy));
        }
        self.unset_ms += elapsed_ms;
        if !self.joined && self.unset_ms >= IDLE_MS {
            self.drain();
            self.configure()?;
        }
        self.io.write(INT_MASK, INT_DEFAULT);
        Ok(core::mem::take(&mut self.received))
    }

    /// Adjusts the rate; to be called twice a second.
    pub fn adjust_rate(&mut self) -> Res<()> {
        if self.joined && self.rate.judge() {
            let table = cmd::link_quality(cmd::ID_BSS, self.rate.index(), self.lowest_antenna());
            self.command(cmd::LINK_QUALITY, &table)?;
        }
        Ok(())
    }
}

/// Which of the three rings a queue has.
fn ring_offset(queue: u32) -> usize {
    let ring = match queue {
        CMD_QUEUE => 0,
        DATA_QUEUE => 1,
        _ => 2,
    };
    ring * RING * DESC
}
