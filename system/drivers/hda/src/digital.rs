//! The digital microphones of laptops with Intel's audio processor, from
//! Cannon Lake to Raptor Lake: no codec sees them, only the processor. Its
//! firmware brings their sound to memory through an input stream of the
//! controller, taken away from the codecs' link.
//!
//! Whatever goes wrong here, the analog codec goes on by itself. Never tried
//! on hardware.

use crate::{buffers, flush_cache, setup_stream, Device, Stream, REGISTERS};
use alloc::boxed::Box;
use alloc::format;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use hda_codec::dsp::{self, Chip, Dsp, Failure, Registers};
use hda_codec::mics::{self, Voice};
use hda_codec::sof::Firmware;
use hda_codec::{nhlt, skylake};
use justdrv::pcm::{CaptureRing, Hardware};
use justdrv::{DeviceInfo, Dma, Mmio, Mutex, Pci, RES_MEMORY};

/// The processor's registers and memory: the fifth window.
const WINDOW: usize = 4;
const WINDOW_MAX: u64 = 0x20_0000;

// Which streams go through the processor instead of straight to the link: a
// bit for each, and the bit that lets the processor use them.
const PROCESSING: u32 = 3;
const PPCTL: usize = 4;
const PPCTL_ON: u32 = 1 << 30;
// How much of a stream's buffer may be read: a bit for each stream, and the
// bytes.
const LIMITS: u32 = 4;
const SPBFCCTL: usize = 4;
const SPIB: usize = 8;

// What saves power and would get in the way of the firmware's loading: in
// configuration space the processor's power (a bit to keep it) and clock,
// in the registers the sleep of the way to memory.
const PGCTL: u16 = 0x44;
const PGCTL_KEEP: u32 = 1 << 2;
const CGCTL: u16 = 0x48;
const CGCTL_DSP: u32 = 1 << 1;
const EM2: usize = 0x1030;
const EM2_L1SEN: u32 = 1 << 13;
/// How long memory may take to wake up, in microseconds.
const LTRP: usize = 0x1048;
const LTRP_MASK: u8 = 0x3F;
const LTRP_LOADING: u8 = 95;
/// Where each stream is, as seen from memory.
const DPIB: usize = 0x1084;

/// The code's stream has no sound in it.
const CODE_FORMAT: u16 = 0x40;
/// 20 ms, a whole number of the firmware's turns.
const PERIODS: usize = 8;
const PERIOD_BYTES: usize = 960 * mics::FRAME;

struct Window(Mmio);

impl Registers for Window {
    fn read(&self, at: u32) -> u32 {
        self.0.read32(at as usize)
    }

    fn write(&self, at: u32, value: u32) {
        self.0.write32(at as usize, value);
    }

    fn wait(&self, ms: u64, done: &mut dyn FnMut() -> bool) -> bool {
        justdrv::wait_until(ms, done)
    }
}

/// The input stream the microphones' sound comes from, for its ring.
pub struct Input {
    pub stream: Stream,
    index: usize,
    tag: u32,
    bdl: u64,
    /// The register that says which streams are the processor's.
    ppctl: usize,
    dsp: Dsp<'static, Window>,
    /// The firmware runs and has not failed.
    up: AtomicBool,
}

// SAFETY: registers; the ring serialises the use while the firmware is up,
// and `Digital::asleep` the rest.
unsafe impl Sync for Input {}

impl Input {
    fn set(&self, at: usize, mask: u32, on: bool) {
        set(&self.stream.regs, at, mask, on);
    }

    fn ask(&self, message: &[u32]) -> bool {
        let done = self.dsp.send(message);
        if let Err(e) = &done {
            justdrv::warn!("digital microphones: message {:08x}: {e:x?}", message[1]);
            self.up.store(false, Ordering::Release);
        }
        done.is_ok()
    }

    fn take(&self) {
        self.set(self.ppctl, 1 << self.index, true);
        setup_stream(&self.stream, self.bdl, self.tag, PERIODS * PERIOD_BYTES, PERIODS, mics::STREAM_FORMAT);
    }
}

impl Hardware for Input {
    fn position(&self) -> usize {
        // It wants its messages taken, and this says too if it crashed.
        if self.up.load(Ordering::Acquire) && self.dsp.poll().is_err() {
            self.up.store(false, Ordering::Release);
        }
        self.stream.regs.read32(DPIB + self.index * 0x20) as usize
    }

    fn start(&self) {
        if !self.up.load(Ordering::Acquire) {
            return;
        }
        self.set(EM2, EM2_L1SEN, false);
        self.take();
        if self.ask(&mics::params(self.tag as u8, PERIODS * PERIOD_BYTES, PERIOD_BYTES)) {
            self.stream.start();
            self.ask(&mics::start());
        }
    }

    fn stop(&self) {
        if self.up.load(Ordering::Acquire) && self.ask(&mics::stop()) {
            self.ask(&mics::free());
        }
        self.stream.stop();
        self.set(EM2, EM2_L1SEN, true);
    }

    fn wrote(&self, _: &[u8]) {}
}

pub struct Digital {
    pub ring: CaptureRing<Input>,
    voice: Mutex<(Voice, Vec<u8>)>,
    pci: Pci,
    chip: Chip,
    /// The firmware, kept in memory for after sleep: its descriptors.
    code_bdl: u64,
    code_size: usize,
    /// The output stream that carries it: the last one.
    loader: Stream,
    loader_index: usize,
    loader_tag: u32,
    limits: usize,
    /// The machine is about to sleep; held while the processor is turned on
    /// or off.
    asleep: Mutex<bool>,
}

impl Digital {
    /// What the machine's microphones need, if it has some and all of it.
    fn new(dev: &DeviceInfo, d: &Device, outputs: usize) -> Result<Digital, &'static str> {
        let regs = d.hda.regs;
        let chip = dsp::chip(dev.device).ok_or("unknown processor")?;
        let window = &dev.resources[WINDOW];
        if window.kind != RES_MEMORY || window.base == 0 {
            return Err("the processor is hidden");
        }
        let inputs = d.inputs as usize;
        // The first streams are the codecs' and the monitors'.
        if inputs < 2 || outputs < 3 {
            return Err("no stream left");
        }
        let find = |id| skylake::capability(REGISTERS, |at| regs.read32(at), id);
        let (Some(pp), Some(limits)) = (find(PROCESSING), find(LIMITS)) else { return Err("the controller cannot use the processor") };
        let file = justdrv::firmware(&format!("intel/sof/sof-{}.ri", file(chip.name))).ok_or("no firmware")?;
        let firmware = Firmware::parse(&file).ok_or("the firmware's file is damaged")?;
        let mapped = window.size.min(WINDOW_MAX);
        if [&firmware.host_box, &firmware.dsp_box].iter().any(|b| b.at as u64 + b.size as u64 > mapped) {
            return Err("the processor's window is too small");
        }
        const MEMORY: &str = "no memory";
        let code_bdl = code(firmware.payload).ok_or(MEMORY)?;
        let (buf, bdl) = buffers(PERIODS, PERIOD_BYTES).ok_or(MEMORY)?;
        let window: &'static Window = Box::leak(Box::new(Window(Mmio::map(window.base, mapped as usize).ok_or(MEMORY)?)));
        let stream = |index: usize| Stream { regs, base: 0x80 + index * 0x20, flush: false };
        let (index, loader_index) = (inputs - 1, inputs + outputs - 1);
        // The processor takes a stream's tag, less one, for its number among
        // those of its direction.
        let input = Input {
            stream: stream(index),
            index,
            tag: inputs as u32,
            bdl,
            ppctl: pp + PPCTL,
            dsp: Dsp::new(window, chip, &firmware),
            up: AtomicBool::new(false),
        };
        Ok(Digital {
            ring: CaptureRing::new(input, buf),
            voice: Mutex::new(Default::default()),
            pci: d.pci,
            chip,
            code_size: firmware.payload.len(),
            code_bdl,
            loader: stream(loader_index),
            loader_index,
            loader_tag: outputs as u32,
            limits,
            asleep: Mutex::new(false),
        })
    }

    /// The stream's bit in INTCTL.
    pub fn bit(&self) -> u32 {
        1 << self.ring.hw.index
    }

    pub fn up(&self) -> bool {
        self.ring.hw.up.load(Ordering::Acquire)
    }

    /// Starts the processor and builds the microphones' chain.
    fn boot(&self) -> Result<(), Failure> {
        let input = &self.ring.hw;
        let regs = &input.stream.regs;
        set(regs, input.ppctl, PPCTL_ON, true);
        self.save_power(false);
        let loaded = self.load();
        self.save_power(true);
        let built = loaded.and_then(|()| mics::build().iter().try_for_each(|m| input.dsp.send(m).map(|_| ())));
        match built {
            Ok(()) => input.up.store(true, Ordering::Release),
            Err(_) => input.dsp.off(),
        }
        built
    }

    fn save_power(&self, on: bool) {
        let pci = self.pci;
        let set_pci = |at, bit: u32, on: bool| pci.write32(at, pci.read32(at) & !bit | if on { bit } else { 0 });
        set_pci(CGCTL, CGCTL_DSP, on);
        self.ring.hw.set(EM2, EM2_L1SEN, on);
        set_pci(PGCTL, PGCTL_KEEP, !on);
    }

    fn load(&self) -> Result<(), Failure> {
        let input = &self.ring.hw;
        let regs = &input.stream.regs;
        let latency = regs.read8(LTRP);
        if self.chip.keep_awake {
            // The microphones' stream, still without sound, keeps the
            // memory awake.
            input.take();
            regs.write8(LTRP, latency & !LTRP_MASK | LTRP_LOADING);
            input.stream.start();
        }
        let bit = 1 << self.loader_index;
        input.set(input.ppctl, bit, true);
        setup_stream(&self.loader, self.code_bdl, self.loader_tag, self.code_size, 2, CODE_FORMAT);
        input.set(self.limits + SPBFCCTL, bit, true);
        regs.write32(self.limits + SPIB + self.loader_index * 8, self.code_size as u32);

        let done = input.dsp.boot(self.loader_tag, &mut |on| if on { self.loader.start() } else { self.loader.stop() });

        input.set(self.limits + SPBFCCTL, bit, false);
        regs.write32(self.limits + SPIB + self.loader_index * 8, 0);
        input.set(input.ppctl, bit, false);
        self.loader.set_ctl(0);
        if self.chip.keep_awake {
            input.stream.stop();
            regs.write8(LTRP, latency);
        }
        done
    }

    /// Before sleep.
    pub fn suspend(&self) {
        let mut asleep = self.asleep.lock();
        *asleep = true;
        self.ring.pause();
        if self.ring.hw.up.swap(false, Ordering::AcqRel) {
            self.ring.hw.dsp.off();
        }
    }

    /// Reads up to `to.len() / 2` frames; how many there were.
    pub fn read(&self, to: &mut [i16]) -> usize {
        let mut voice = self.voice.lock();
        let (voice, raw) = &mut *voice;
        raw.resize(to.len() / 2 * mics::FRAME, 0);
        let got = self.ring.read(raw, mics::FRAME, 50);
        voice.convert(&raw[..got], to)
    }
}

/// Whose firmware a chipset runs: some share it.
fn file(chip: &str) -> &str {
    match chip {
        "cfl" | "cml" => "cnl",
        "rpl" => "adl",
        "rpl-s" => "adl-s",
        own => own,
    }
}

fn set(regs: &Mmio, at: usize, mask: u32, on: bool) {
    regs.write32(at, regs.read32(at) & !mask | if on { mask } else { 0 });
}

/// The firmware where the controller reads it, in two pieces: a stream has
/// at least two. Kept for good.
fn code(payload: &[u8]) -> Option<u64> {
    let (code, bdl) = (Dma::new(payload.len())?, Dma::new(4096)?);
    code.as_mut_slice()[..payload.len()].copy_from_slice(payload);
    let half = (payload.len() / 2) & !127;
    for (i, (at, size)) in [(0, half), (half, payload.len() - half)].into_iter().enumerate() {
        bdl.write::<u64>(i * 16, code.phys() + at as u64);
        bdl.write::<u32>(i * 16 + 8, size as u32);
        bdl.write::<u32>(i * 16 + 12, 0);
    }
    flush_cache(code.as_slice());
    flush_cache(bdl.as_slice());
    let phys = bdl.phys();
    core::mem::forget((code, bdl));
    Some(phys)
}

/// Looks for digital microphones and gets them ready, away from the
/// driver's start: the firmware takes its time.
pub fn find(dev: &DeviceInfo, d: &'static Device, outputs: u16) {
    if dev.vendor != 0x8086 || dsp::chip(dev.device).is_none() {
        return;
    }
    let count = justdrv::acpi_table(b"NHLT").map_or(0, nhlt::microphones);
    if count == 0 {
        return;
    }
    match Digital::new(dev, d, outputs as usize) {
        Ok(digital) => {
            justdrv::info!("{count} digital microphones, firmware sof-{}", digital.chip.name);
            // Until the processor runs.
            digital.ring.pause();
            d.digital.store(Box::leak(Box::new(digital)), Ordering::Release);
            wake(d);
        }
        Err(e) => justdrv::warn!("{count} digital microphones, not usable: {e}"),
    }
}

/// Starts the processor, at the driver's start and after sleep.
pub fn wake(d: &'static Device) {
    if let Some(digital) = d.digital() {
        *digital.asleep.lock() = false;
        justdrv::spawn("hda-mics", start, d as *const Device as *mut c_void);
    }
}

unsafe extern "C" fn start(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Device.
    let d: &'static Device = unsafe { &*(ctx as *const Device) };
    let Some(digital) = d.digital() else { return };
    let asleep = digital.asleep.lock();
    if *asleep || digital.up() {
        return;
    }
    let booted = digital.boot();
    digital.ring.unpause();
    drop(asleep);
    match booted {
        Ok(()) => {
            d.interrupts();
            justdrv::info!("digital microphones ready");
            d.record("digital microphones");
        }
        Err(e) => justdrv::warn!("digital microphones: the processor does not start: {e:x?}"),
    }
}
