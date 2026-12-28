//! The radio as the kernel sees it, and the worker that serves it.

use crate::{mac_text, Regs, BAR};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{fence, AtomicU32, Ordering};
use iwn_hw::fw::Firmware;
use iwn_hw::hw::{self, Association, Card, Memory};
use iwn_hw::reg::{INT, INT_MASK};
use iwn_hw::{Fail, Io, Mem};
use justdrv::{
    DeviceInfo, Dma, Event, Mmio, Mutex, Pci, Status, WifiDesc, WifiLink, E_BUSY, E_INVAL, E_IO, E_NODEV, E_NOMEM, IRQ_NONE, OK,
    WIFI_ONE_STREAM,
};

/// Starts tried after a failure before giving up; a minute of work without
/// one makes them available again.
const RESTARTS: u32 = 5;

struct Buffer(Dma);

impl Mem for Buffer {
    fn phys(&self) -> u64 {
        self.0.phys()
    }
    fn get(&self, off: usize, out: &mut [u8]) {
        // What the card wrote before the index just read.
        fence(Ordering::Acquire);
        out.copy_from_slice(&self.0.as_slice()[off..off + out.len()]);
    }
    fn put(&self, off: usize, data: &[u8]) {
        self.0.as_mut_slice()[off..off + data.len()].copy_from_slice(data);
        // Before the register write that hands it over.
        fence(Ordering::Release);
    }
    fn clear(&self) {
        self.0.as_mut_slice().fill(0);
        fence(Ordering::Release);
    }
}

struct State {
    card: Card<Regs, Buffer>,
    /// Failures left before giving up.
    left: u32,
    /// Not before this time (ms) is a start tried again.
    retry_at: u64,
    kill_switch: bool,
    /// The computer sleeps: the card stays off.
    asleep: bool,
    /// The last network and channel the kernel asked for.
    channel: u8,
}

impl State {
    /// Notes a failure and stops the card; the worker starts it again.
    fn failed(&mut self, e: Fail) {
        justdrv::warn!("{} ({:#010x}), last commands {:?}", e.0, e.1, self.card.history());
        if let Some(log) = self.card.error_log() {
            justdrv::warn!("firmware error log: {log:08x?}");
        }
        self.card.stop();
        self.card.forget_calibration();
        self.left = self.left.saturating_sub(1);
        self.retry_at = justdrv::time_ms() + 1000;
        if self.left == 0 {
            justdrv::warn!("too many failures: the radio stays off");
        }
    }

    fn bring_up(&mut self) {
        match self.card.start() {
            Ok(()) => justdrv::info!("the firmware runs, the radio listens on channel {}", self.channel),
            Err(e) => self.failed(e),
        }
    }

    fn done(&mut self, r: Result<(), Fail>) -> Status {
        match r {
            Ok(()) => OK,
            Err(e) => {
                self.failed(e);
                E_IO
            }
        }
    }
}

struct Radio {
    state: Mutex<State>,
    irq: Regs,
    wake: Event,
    number: AtomicU32,
    pci: Pci,
}

impl Radio {
    fn run(&self) {
        let mut last = justdrv::time_ms();
        let (mut half, mut second, mut minute) = (last, last, last);
        loop {
            self.wake.wait(10);
            let mut st = self.state.lock();
            if st.asleep {
                continue;
            }
            let now = justdrv::time_ms();
            let elapsed = (now - last) as u32;
            last = now;
            if now - second >= 1000 {
                second = now;
                let off = !st.card.radio_allowed();
                if off != st.kill_switch {
                    st.kill_switch = off;
                    justdrv::info!("Wi-Fi switch: {}", if off { "off" } else { "on" });
                    if off {
                        st.card.stop();
                        st.card.forget_calibration();
                    }
                }
            }
            if !st.card.running {
                if !st.kill_switch && st.left > 0 && now >= st.retry_at {
                    st.bring_up();
                    last = justdrv::time_ms();
                    minute = last;
                }
                continue;
            }
            let mut frames = Vec::new();
            match st.card.service(elapsed) {
                Ok(f) => frames = f,
                Err(e) => st.failed(e),
            }
            if st.card.running && now - half >= 500 {
                half = now;
                if let Err(e) = st.card.adjust_rate() {
                    st.failed(e);
                }
            }
            if st.card.running && now - minute >= 60_000 {
                minute = now;
                st.left = RESTARTS;
                let c = st.card.counters;
                justdrv::info!(
                    "received {}, damaged {}, sent {}, not acknowledged {} (last status {:#x}), rate step {}",
                    c.received, c.damaged, c.sent, c.unacknowledged, c.last_failure, st.card.rate.index()
                );
            }
            let channel = st.channel;
            drop(st);
            let number = self.number.load(Ordering::Relaxed);
            if number != u32::MAX {
                for f in frames {
                    justdrv::wifi_receive(number, &f.frame, channel, f.rssi);
                }
            }
        }
    }
}

/// # Safety
/// `ctx` is the pointer `start` gave the kernel, to the leaked `Radio`.
unsafe fn radio<'a>(ctx: *mut c_void) -> &'a Radio {
    // SAFETY: the caller's promise; the Radio is never freed.
    unsafe { &*(ctx as *const Radio) }
}

unsafe extern "C" fn c_send(ctx: *mut c_void, frame: *const u8, len: usize) -> Status {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { radio(ctx) };
    if frame.is_null() || !(24..=2304).contains(&len) {
        return E_INVAL;
    }
    // SAFETY: the kernel passes a buffer of `len` bytes, valid for the call.
    let frame = unsafe { core::slice::from_raw_parts(frame, len) };
    let mut st = r.state.lock();
    if !st.card.running {
        return E_IO;
    }
    if !st.card.can_send() {
        return E_BUSY;
    }
    let out = st.card.send(frame);
    st.done(out)
}

unsafe extern "C" fn c_set_channel(ctx: *mut c_void, channel: u32) -> Status {
    // SAFETY: ctx is the leaked Radio.
    let mut st = unsafe { radio(ctx) }.state.lock();
    let Some(channel) = u8::try_from(channel).ok().filter(|c| st.card.rom.channels.contains(c)) else {
        return E_INVAL;
    };
    st.channel = channel;
    // Someone looks for networks: a radio that was given up gets a try.
    if st.left == 0 && justdrv::time_ms() > st.retry_at + 5000 {
        st.left = 1;
    }
    let out = st.card.set_channel(channel);
    match st.done(out) {
        OK if st.kill_switch => E_NODEV,
        OK if !st.card.running => E_IO,
        s => s,
    }
}

unsafe extern "C" fn c_set_link(ctx: *mut c_void, link: *const WifiLink) -> Status {
    // SAFETY: null, or valid for the call.
    let link = unsafe { link.as_ref() }.map(|l| Association { bssid: l.bssid, channel: l.channel, aid: l.aid & 0x3fff });
    // SAFETY: ctx is the leaked Radio.
    let mut st = unsafe { radio(ctx) }.state.lock();
    if let Some(l) = link {
        st.channel = l.channel;
    }
    let out = st.card.set_link(link);
    st.done(out)
}

unsafe extern "C" fn c_irq(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { radio(ctx) };
    let pending = r.irq.read(INT);
    if pending != 0 && pending != u32::MAX {
        r.irq.write(INT_MASK, 0);
        r.wake.signal();
    }
}

unsafe extern "C" fn c_suspend(ctx: *mut c_void) -> Status {
    // SAFETY: ctx is the leaked Radio.
    let mut st = unsafe { radio(ctx) }.state.lock();
    st.asleep = true;
    st.card.stop();
    OK
}

/// The worker starts the card again and the kernel, that hears no beacons,
/// connects again.
unsafe extern "C" fn c_resume(ctx: *mut c_void) -> Status {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { radio(ctx) };
    crate::no_retry_timeout(&r.pci);
    let mut st = r.state.lock();
    st.asleep = false;
    st.card.forget_calibration();
    st.left = RESTARTS;
    st.retry_at = 0;
    OK
}

unsafe extern "C" fn c_worker(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Radio.
    unsafe { radio(ctx) }.run();
}

fn memory() -> Option<Memory<Buffer>> {
    let new = |bytes| Dma::new(bytes).map(Buffer);
    Some(Memory {
        rings: new(hw::RINGS_BYTES)?,
        sched: new(hw::SCHED_BYTES)?,
        rx_ring: new(hw::RX_RING_BYTES)?,
        rx: new(hw::RX_BYTES)?,
        status: new(4096)?,
        keep_warm: new(4096)?,
        command: new(hw::BUFFER)?,
        tx: new(hw::TX_BYTES)?,
        firmware: new(hw::FIRMWARE_BYTES)?,
    })
}

pub fn start(dev: &DeviceInfo, regs: Regs, fw: Firmware, aspm: u8, is_5100: bool) -> Status {
    let Some(mem) = memory() else {
        justdrv::warn!("no memory for the rings");
        return E_NOMEM;
    };
    let mut card = Card::new(regs, mem, fw, aspm);
    if let Err(e) = card.read_rom(is_5100) {
        justdrv::warn!("{} ({:#010x})", e.0, e.1);
        return E_IO;
    }
    let rom = card.rom.clone();
    justdrv::info!(
        "stage 3: MAC {}, antennas tx {:#x} rx {:#x}, radio {:#06x}, channels {:?}",
        mac_text(&rom.mac), rom.tx_antennas, rom.rx_antennas, rom.rf_config, rom.channels
    );
    let kill_switch = !card.radio_allowed();
    if kill_switch {
        justdrv::warn!("the Wi-Fi switch is off: turn it on (key or switch of the computer) to use the radio");
    }
    let Some(irq) = Mmio::map(dev.resources[0].base, BAR) else { return E_NOMEM };
    let mut state = State { card, left: RESTARTS, retry_at: 0, kill_switch, asleep: false, channel: 1 };
    if !kill_switch {
        state.bring_up();
    }
    let r: &'static Radio = Box::leak(Box::new(Radio {
        state: Mutex::new(state),
        irq: Regs(irq),
        wake: Event::new(),
        number: AtomicU32::new(u32::MAX),
        pci: Pci(dev.id),
    }));
    let ctx = r as *const Radio as *mut c_void;
    let irq = dev.irq != IRQ_NONE && justdrv::irq_attach(dev.id, dev.irq, c_irq, ctx) == OK;
    if justdrv::spawn("iwn", c_worker, ctx) < 0 {
        justdrv::warn!("no worker");
        let mut st = r.state.lock();
        st.left = 0;
        st.card.stop();
        return E_IO;
    }
    justdrv::info!("stage 4: worker running ({})", if irq { "interrupt and 10 ms poll" } else { "10 ms poll, no interrupt" });
    let channels: &'static [u8] = Box::leak(rom.channels.into_boxed_slice());
    let desc: &'static WifiDesc = Box::leak(Box::new(WifiDesc {
        ctx,
        mac: rom.mac,
        _pad: [0; 2],
        channels: channels.as_ptr(),
        channel_count: channels.len() as _,
        flags: WIFI_ONE_STREAM,
        set_key: None,
        set_agreement: None,
        send: c_send,
        set_channel: c_set_channel,
        set_link: c_set_link,
    }));
    let n = justdrv::wifi_register(dev.id, desc);
    if n < 0 {
        justdrv::warn!("the kernel does not take the radio ({n})");
        let mut st = r.state.lock();
        st.left = 0;
        st.card.stop();
        return n;
    }
    r.number.store(n as u32, Ordering::Relaxed);
    justdrv::power_hooks(dev.id, ctx, Some(c_suspend), c_resume);
    justdrv::info!("stage 5: Wi-Fi radio {n} registered, MAC {}, {} channels", mac_text(&rom.mac), channels.len());
    n
}
