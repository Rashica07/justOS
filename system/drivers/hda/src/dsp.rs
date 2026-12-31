//! Intel's audio processor, from Cannon Lake to Raptor Lake: which firmware
//! it wants, how it is turned on and started, and the messages exchanged
//! with the firmware.
//!
//! The steps are those of the SOF project's files (`GPL-2.0-only OR
//! BSD-3-Clause`, used under the latter).

use crate::sof::Firmware;
use alloc::vec::Vec;

/// Control and status of the cores, a bit for each in every byte: held in
/// reset, stalled, power asked for, power there.
const ADSPCS: u32 = 0x04;
const RESET: u32 = 0;
const STALL: u32 = 8;
const POWER: u32 = 16;
const POWERED: u32 = 24;
/// The core that starts first, and that runs all we ask for.
const FIRST_CORE: u32 = 1;

// The registers for messages. From the firmware: its message, and our word
// that we are done. To the firmware: ours, and its word that it is done.
const FROM: u32 = 0xC0;
const FROM_DONE: u32 = 0xC4;
const TO: u32 = 0xD0;
const TO_DONE: u32 = 0xD4;
const BUSY: u32 = 1 << 31;
const DONE: u32 = 1 << 31;

/// To the ROM: forget the firmware there was, take the new one from the
/// stream whose tag, less one, is at bit 9.
const LOAD: u32 = 0x0100_0000 | 0x4000;
const LOAD_TAG: u32 = 9;
/// Where the ROM and then the firmware say how far they are, and the last
/// error.
const STATUS: u32 = 0x8_0000;
const ERROR: u32 = 0x8_0004;
const STATE: u32 = 0xFF_FFFF;
const ROM_READY: u32 = 1;
const FIRMWARE_ENTERED: u32 = 5;
const ATTEMPTS: u32 = 3;

/// The serial ports, 4 KiB each: they must not drive their clocks.
const SSP: u32 = 0x1_0000;
const SSP_STEP: u32 = 0x1000;
const SSC1: u32 = 4;
const CLOCKS_FROM_OUTSIDE: u32 = 3 << 24;

/// The firmware's first message, and what a crash looks like.
const FW_READY: u32 = 0x7000_0000;
const PANIC: u32 = 0x0DEA_D000;
const PANIC_MASK: u32 = 0x0FFF_F000;

/// What differs among the chipsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    /// The firmware's file is `sof-<name>.ri`.
    pub name: &'static str,
    /// The cores that the driver turns on, a bit for each.
    cores: u32,
    ports: u32,
    /// While the firmware loads, a stream must keep the memory awake.
    pub keep_awake: bool,
}

/// The chipset of Intel's controller `device`.
pub fn chip(device: u16) -> Option<Chip> {
    let (name, cores, ports) = match device {
        0x9DC8 => ("cnl", 0xF, 3),
        0xA348 => ("cfl", 0xF, 3),
        0x02C8 | 0x06C8 | 0xA3F0 => ("cml", 0xF, 3),
        0x34C8 | 0x3DC8 => ("icl", 0xF, 6),
        0x38C8 | 0x4DC8 => ("jsl", 0x3, 6),
        0xA0C8 => ("tgl", 1, 3),
        0x43C8 => ("tgl-h", 1, 3),
        0x4B55 | 0x4B58 => ("ehl", 1, 3),
        0x7AD0 => ("adl-s", 1, 3),
        0x7A50 => ("rpl-s", 1, 3),
        0x51C8 | 0x51C9 | 0x51CC | 0x51CD => ("adl", 1, 3),
        0x51CA | 0x51CB | 0x51CE | 0x51CF => ("rpl", 1, 3),
        0x54C8 => ("adl-n", 1, 3),
        _ => return None,
    };
    Some(Chip { name, cores, ports, keep_awake: !matches!(name, "cnl" | "cfl" | "cml") })
}

/// The processor's registers.
pub trait Registers {
    fn read(&self, at: u32) -> u32;
    fn write(&self, at: u32, value: u32);
    /// Waits until `done`, at most `ms`; whether it was.
    fn wait(&self, ms: u64, done: &mut dyn FnMut() -> bool) -> bool;
}

/// What went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A core did not turn on, or did not leave its reset.
    Core,
    /// The ROM did not get ready, or did not start the firmware: its status
    /// and its error.
    Rom(u32, u32),
    /// The firmware did not answer.
    Silent,
    /// It crashed.
    Panic(u32),
    /// It refused a message, with this error.
    Refused(i32),
    /// The message, or its answer, is longer than there is room for.
    Length,
}

/// The processor, with its firmware running or about to.
pub struct Dsp<'a, R> {
    regs: &'a R,
    chip: Chip,
    host_box: u32,
    room: usize,
    dsp_box: u32,
}

impl<'a, R: Registers> Dsp<'a, R> {
    pub fn new(regs: &'a R, chip: Chip, firmware: &Firmware<'_>) -> Self {
        let Firmware { host_box, dsp_box, .. } = firmware;
        Self { regs, chip, host_box: host_box.at, room: host_box.size as usize, dsp_box: dsp_box.at }
    }

    /// Turns the processor on and gives it the firmware, that the output
    /// stream of tag `tag` has ready; `stream` runs and stops it.
    pub fn boot(&self, tag: u32, stream: &mut dyn FnMut(bool)) -> Result<(), Failure> {
        let mut last = Ok(());
        for _ in 0..ATTEMPTS {
            last = self.start_rom(tag);
            if last.is_ok() {
                break;
            }
            self.power_off(self.chip.cores);
        }
        last?;
        stream(true);
        let entered = self.reaches(FIRMWARE_ENTERED, 3000);
        stream(false);
        entered.and_then(|()| self.ready()).inspect_err(|_| self.power_off(self.chip.cores))
    }

    /// Turns the processor off.
    pub fn off(&self) {
        self.power_off(self.chip.cores);
    }

    fn start_rom(&self, tag: u32) -> Result<(), Failure> {
        let (regs, all) = (self.regs, self.chip.cores);
        if regs.read(ADSPCS) & all << POWERED != 0 {
            // Left on by who was here before.
            self.power_off(all);
        }
        self.set(all << POWER, all << POWER);
        self.cores(all << POWERED, all << POWERED)?;
        for port in 0..self.chip.ports {
            let at = SSP + port * SSP_STEP + SSC1;
            regs.write(at, regs.read(at) | CLOCKS_FROM_OUTSIDE);
        }
        regs.write(TO, BUSY | LOAD | (tag - 1) << LOAD_TAG);
        self.set(FIRST_CORE << RESET, 0);
        self.cores(FIRST_CORE << RESET, 0)?;
        self.set(FIRST_CORE << STALL, 0);
        if !regs.wait(500, &mut || regs.read(TO_DONE) & DONE != 0) {
            return Err(self.rom());
        }
        regs.write(TO_DONE, DONE);
        self.power_off(all & !FIRST_CORE);
        self.reaches(ROM_READY, 300)
    }

    /// Waits for the firmware's first message.
    fn ready(&self) -> Result<(), Failure> {
        let mut first = Ok(None);
        self.regs.wait(3000, &mut || {
            first = self.poll();
            first != Ok(None)
        });
        // Anything else before that message is of no use.
        match first? {
            Some(FW_READY) => Ok(()),
            _ => Err(Failure::Silent),
        }
    }

    /// Takes the message that the firmware sent by itself, if there is one:
    /// its command.
    pub fn poll(&self) -> Result<Option<u32>, Failure> {
        let message = self.regs.read(FROM);
        if message & BUSY == 0 {
            return Ok(None);
        }
        let command = self.regs.read(self.dsp_box + 4);
        self.regs.write(FROM, BUSY);
        self.regs.write(FROM_DONE, DONE);
        if message & PANIC_MASK == PANIC {
            return Err(Failure::Panic(message & !BUSY));
        }
        Ok(Some(command))
    }

    /// Sends a message (its length, its command and what follows, in words)
    /// and returns the answer.
    pub fn send(&self, message: &[u32]) -> Result<Vec<u32>, Failure> {
        let regs = self.regs;
        if message.len() * 4 > self.room {
            return Err(Failure::Length);
        }
        for (at, &word) in (self.host_box..).step_by(4).zip(message) {
            regs.write(at, word);
        }
        regs.write(TO, BUSY);
        let mut crash = Ok(None);
        let answered = regs.wait(500, &mut || {
            // It may wait for us to take a message of its own.
            crash = self.poll();
            crash.is_err() || regs.read(TO_DONE) & DONE != 0
        });
        crash?;
        if !answered {
            return Err(Failure::Silent);
        }
        let size = regs.read(self.host_box) as usize;
        let answer = if size <= self.room { (0..size.div_ceil(4) as u32).map(|n| regs.read(self.host_box + n * 4)).collect() } else { Vec::new() };
        regs.write(TO_DONE, DONE);
        match answer.get(2) {
            None => Err(Failure::Length),
            Some(&error) if (error as i32) < 0 => Err(Failure::Refused(error as i32)),
            Some(_) => Ok(answer),
        }
    }

    fn power_off(&self, cores: u32) {
        if cores != 0 {
            self.set(cores << STALL, cores << STALL);
            self.set(cores << RESET, cores << RESET);
            let _ = self.cores(cores << RESET, cores << RESET);
            self.set(cores << POWER, 0);
            let _ = self.cores(cores << POWERED, 0);
        }
    }

    fn set(&self, mask: u32, value: u32) {
        self.regs.write(ADSPCS, self.regs.read(ADSPCS) & !mask | value);
    }

    fn cores(&self, mask: u32, value: u32) -> Result<(), Failure> {
        let done = self.regs.wait(50, &mut || self.regs.read(ADSPCS) & mask == value);
        done.then_some(()).ok_or(Failure::Core)
    }

    fn reaches(&self, state: u32, ms: u64) -> Result<(), Failure> {
        let done = self.regs.wait(ms, &mut || self.regs.read(STATUS) & STATE == state);
        done.then_some(()).ok_or_else(|| self.rom())
    }

    fn rom(&self) -> Failure {
        Failure::Rom(self.regs.read(STATUS), self.regs.read(ERROR))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sof::Region;
    use core::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    const HOST: u32 = 0xA_0000;
    const DSPBOX: u32 = 0x8_1000;

    /// A processor: cores that follow what is asked, a ROM, a firmware that
    /// answers with what it was sent.
    #[derive(Default)]
    struct Fake {
        regs: RefCell<BTreeMap<u32, u32>>,
        /// How many starts of the ROM go wrong.
        bad: Cell<u32>,
        /// What the firmware answers instead of 0.
        error: Cell<i32>,
        /// Messages of its own that wait.
        own: RefCell<Vec<(u32, u32)>>,
        log: RefCell<Vec<String>>,
    }

    impl Fake {
        fn set(&self, at: u32, v: u32) {
            self.regs.borrow_mut().insert(at, v);
        }
        fn get(&self, at: u32) -> u32 {
            self.regs.borrow().get(&at).copied().unwrap_or(0)
        }
        fn speak(&self) {
            if self.get(FROM) & BUSY == 0 && !self.own.borrow().is_empty() {
                let (message, command) = self.own.borrow_mut().remove(0);
                self.set(DSPBOX + 4, command);
                self.set(FROM, BUSY | message);
            }
        }
        fn stream(&self, run: bool) {
            self.log.borrow_mut().push(format!("stream {run}"));
            if run && self.get(STATUS) == ROM_READY {
                self.set(STATUS, 0x0500_0000 | FIRMWARE_ENTERED);
                self.own.borrow_mut().push((0, FW_READY));
            }
        }
    }

    impl Registers for Fake {
        fn read(&self, at: u32) -> u32 {
            self.speak();
            self.get(at)
        }
        fn write(&self, at: u32, v: u32) {
            match at {
                ADSPCS => {
                    let on = v >> POWER & 0xFF;
                    self.log.borrow_mut().push(format!("cores {:06x}", v & 0xFF_FFFF));
                    self.set(at, v & 0xFF_FFFF | on << POWERED);
                    if on & 1 != 0 && v & (FIRST_CORE << RESET | FIRST_CORE << STALL) == 0 && self.get(TO) & BUSY != 0 {
                        if self.bad.get() > 0 {
                            self.bad.set(self.bad.get() - 1);
                            self.set(ERROR, 44);
                        } else {
                            self.set(STATUS, ROM_READY);
                            self.set(TO_DONE, DONE);
                        }
                    }
                }
                // Written with ones to clear them.
                FROM | TO_DONE => self.set(at, self.get(at) & !v),
                TO => {
                    self.set(TO, v);
                    if self.get(STATUS) & STATE == FIRMWARE_ENTERED {
                        self.log.borrow_mut().push(format!("message {:x}", self.get(HOST + 4)));
                        self.set(HOST, 12);
                        self.set(HOST + 8, self.error.get() as u32);
                        self.set(TO_DONE, DONE);
                    }
                }
                _ => self.set(at, v),
            }
        }
        fn wait(&self, _: u64, done: &mut dyn FnMut() -> bool) -> bool {
            (0..4).any(|_| done())
        }
    }

    fn fake() -> Fake {
        let fake = Fake::default();
        fake.set(ADSPCS, 0x0F0F);
        fake
    }

    fn dsp(fake: &Fake) -> Dsp<'_, Fake> {
        let firmware = Firmware { payload: &[], host_box: Region { at: HOST, size: 0x2000 }, dsp_box: Region { at: DSPBOX, size: 0x1000 } };
        Dsp::new(fake, chip(0x02C8).unwrap(), &firmware)
    }

    #[test]
    fn the_firmware_starts() {
        let fake = fake();
        let dsp = dsp(&fake);
        assert_eq!(dsp.boot(3, &mut |run| fake.stream(run)), Ok(()));
        assert_eq!(fake.get(TO), 0x8100_4400);
        assert_eq!(fake.get(SSP + 2 * SSP_STEP + SSC1), CLOCKS_FROM_OUTSIDE);
        // Only the first core stays on.
        assert_eq!(fake.get(ADSPCS), 0x0101_0E0E);
        assert_eq!(fake.log.borrow()[..3], ["cores 0f0f0f", "cores 0f0f0e", "cores 0f0e0e"]);
        assert_eq!(fake.log.borrow()[6..], ["stream true", "stream false"]);
        dsp.off();
        assert_eq!(fake.get(ADSPCS), 0x0F0F);
    }

    #[test]
    fn a_rom_that_fails_is_tried_again() {
        let fake = fake();
        fake.bad.set(2);
        assert_eq!(dsp(&fake).boot(1, &mut |run| fake.stream(run)), Ok(()));
        let fake = self::fake();
        fake.bad.set(3);
        assert_eq!(dsp(&fake).boot(1, &mut |run| fake.stream(run)), Err(Failure::Rom(0, 44)));
        assert_eq!(fake.get(ADSPCS), 0x0F0F);
        assert!(!fake.log.borrow().iter().any(|l| l.starts_with("stream")));
    }

    #[test]
    fn messages_are_answered() {
        let fake = fake();
        let dsp = dsp(&fake);
        dsp.boot(1, &mut |run| fake.stream(run)).unwrap();
        // The firmware speaks first.
        fake.own.borrow_mut().push((0, 0x600A_0000));
        assert_eq!(dsp.send(&[12, 0x3010_0000, 7]), Ok(vec![12, 0x3010_0000, 0]));
        assert_eq!(fake.get(FROM_DONE), DONE);
        fake.error.set(-22);
        assert_eq!(dsp.send(&[8, 0x3010_0000]), Err(Failure::Refused(-22)));
        assert_eq!(dsp.send(&[0; 0x801]), Err(Failure::Length));
        fake.own.borrow_mut().push((PANIC | 5, 0));
        assert_eq!(dsp.send(&[8, 0x3010_0000]), Err(Failure::Panic(PANIC | 5)));
        assert_eq!(dsp.poll(), Ok(None));
    }

    #[test]
    fn every_chip_is_one_of_ours() {
        let known: Vec<_> = crate::skylake::DEVICES.iter().filter_map(|&d| chip(d)).collect();
        assert_eq!(known.len(), 24);
        assert!(chip(0xA0C8).unwrap().keep_awake && !chip(0x02C8).unwrap().keep_awake);
        assert_eq!(chip(0x9D70), None);
    }
}
