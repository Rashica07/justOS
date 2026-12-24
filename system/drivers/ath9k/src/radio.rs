//! The running radio: the DMA rings, the worker thread and what the kernel's
//! station asks of the card.
//!
//! One transmit queue carries everything, one frame in the hardware at a
//! time; its status feeds the rate control. A worker thread, woken by the
//! interrupt or every 10 ms, hands received frames to the kernel, takes back
//! the sent ones and runs the periodic calibration.

use crate::{mac_text, Regs};
use alloc::boxed::Box;
use alloc::vec::Vec;
use ath9k_hw::hw::{frequency, Ath};
use ath9k_hw::mac::{self, Desc, Series, DESC_WORDS, FCS};
use ath9k_hw::rate::Control;
use core::ffi::c_void;
use core::sync::atomic::{fence, AtomicU32, Ordering};
use justdrv::{
    DeviceInfo, Dma, Event, Mmio, Mutex, Status, WifiAgreement, WifiDesc, WifiLink, E_BUSY, E_INVAL, E_IO, E_NOMEM, IRQ_NONE, OK,
    WIFI_ONE_STREAM, WIFI_RX_AGG,
};

/// The 2.4 GHz channels; the AR9285 and AR9287 have no other band.
static CHANNELS: [u8; 13] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];

const RX_COUNT: usize = 64;
/// Bytes each receive descriptor offers (a 3839-byte A-MSDU fits).
const RX_SIZE: usize = 3840;
const BUFFER: usize = 4096;
const TX_COUNT: usize = 32;
const DESC_BYTES: usize = DESC_WORDS * 4;
/// ath9k's default noise floor (dBm), to which the reported RSSI is added.
const NOISE_FLOOR: i32 = -95;
/// A frame the hardware has not finished after this is given up.
const TX_TIMEOUT_MS: u64 = 500;

/// Descriptors and buffers, both reachable by 32-bit DMA.
struct Ring {
    desc: Dma,
    buf: Dma,
}

impl Ring {
    fn new(count: usize) -> Option<Ring> {
        let ring = Ring { desc: Dma::new(count * DESC_BYTES)?, buf: Dma::new(count * BUFFER)? };
        let below_4g = |d: &Dma| d.phys() + d.len() as u64 <= 1 << 32;
        (below_4g(&ring.desc) && below_4g(&ring.buf)).then_some(ring)
    }

    fn desc_phys(&self, i: usize) -> u32 {
        (self.desc.phys() as usize + i * DESC_BYTES) as u32
    }

    fn buf_phys(&self, i: usize) -> u32 {
        (self.buf.phys() as usize + i * BUFFER) as u32
    }

    fn put(&self, i: usize, d: &Desc) {
        for (w, &v) in d.iter().enumerate() {
            self.desc.write(i * DESC_BYTES + w * 4, v);
        }
    }

    fn word(&self, i: usize, w: usize) -> u32 {
        self.desc.read(i * DESC_BYTES + w * 4)
    }

    fn get(&self, i: usize) -> Desc {
        core::array::from_fn(|w| self.word(i, w))
    }
}

/// The receive descriptors form a chain that ends in a zero link. The last
/// one processed stays out of the chain until the next is done, so that the
/// hardware never reads a descriptor being rewritten.
struct Rx {
    ring: Ring,
    head: usize,
    tail: usize,
    held: Option<usize>,
    /// Inside a frame spread over several buffers, which are dropped.
    spilling: bool,
}

impl Rx {
    fn empty(&self, i: usize) {
        self.ring.put(i, &mac::rx_descriptor(self.ring.buf_phys(i), RX_SIZE));
    }

    /// The whole chain, free.
    fn fill(&mut self) {
        for i in 0..RX_COUNT {
            self.empty(i);
            if i + 1 < RX_COUNT {
                self.ring.desc.write(i * DESC_BYTES + mac::DS_LINK * 4, self.ring.desc_phys(i + 1));
            }
        }
        (self.head, self.tail, self.held, self.spilling) = (0, RX_COUNT - 1, None, false);
        fence(Ordering::SeqCst);
    }

    /// The next received frame, without its FCS and padding, and its signal.
    fn next(&mut self) -> Option<Option<(Vec<u8>, i8)>> {
        let i = self.head;
        // The status word with the done bit is the last one written.
        if self.ring.word(i, 12) & ath9k_hw::regs::AR_RxDone == 0 {
            return None;
        }
        fence(Ordering::SeqCst);
        let status = mac::rx_status(&self.ring.get(i))?;
        let mut frame = None;
        let spilled = self.spilling;
        self.spilling = status.more;
        if status.good && !status.more && !spilled && status.len > FCS + 10 && status.len <= RX_SIZE {
            let at = i * BUFFER;
            let mut f = self.ring.buf.as_slice()[at..at + status.len - FCS].to_vec();
            let header = mac::header_len(u16::from_le_bytes([f[0], f[1]]));
            let pad = mac::padding(header);
            if pad != 0 && f.len() >= header + pad {
                f.drain(header..header + pad);
            }
            let rssi = (NOISE_FLOOR + status.rssi as i32).clamp(-127, 0) as i8;
            frame = Some((f, rssi));
        }
        // Put the previous one back at the end of the chain.
        if let Some(h) = self.held {
            self.empty(h);
            fence(Ordering::SeqCst);
            self.ring.desc.write(self.tail * DESC_BYTES + mac::DS_LINK * 4, self.ring.desc_phys(h));
            self.tail = h;
        }
        self.held = Some(i);
        self.head = (i + 1) % RX_COUNT;
        Some(frame)
    }
}

struct Tx {
    ring: Ring,
    /// What each queued slot was sent with, and whether the rate control
    /// should learn from it.
    slots: [Option<([Series; 4], bool)>; TX_COUNT],
    /// The slot in the hardware (or next to go) and the next free one.
    first: usize,
    next: usize,
    queued: usize,
    /// When the frame in the hardware was handed over.
    since: Option<u64>,
}

impl Tx {
    fn clear(&mut self) {
        self.slots = [None; TX_COUNT];
        (self.first, self.next, self.queued, self.since) = (0, 0, 0, None);
    }
}

#[derive(Default)]
struct Counters {
    received: u32,
    sent: u32,
    delivered: u32,
    failed: u32,
    resets: u32,
}

struct State {
    ath: Ath<Regs>,
    rx: Rx,
    tx: Tx,
    rate: Control,
    channel: u8,
    bssid: Option<[u8; 6]>,
    rssi: i8,
    killed: bool,
    /// Set after a reset failed: nothing more is done with the card.
    dead: bool,
    stats: Counters,
}

impl State {
    fn start_receive(&mut self) {
        self.rx.fill();
        mac::start_rx(&self.ath.io, self.rx.ring.desc_phys(0));
        mac::start_pcu(&self.ath.io, self.ath.rx_filter);
        mac::enable_interrupts(&self.ath.io);
    }

    /// Stops both directions and forgets what was queued.
    fn stop(&mut self) {
        mac::disable_interrupts(&self.ath.io);
        if !mac::stop_tx(&self.ath.io) {
            justdrv::warn!("radio: the transmit queue did not stop");
        }
        if !mac::stop_rx(&self.ath.io) {
            justdrv::warn!("radio: receive DMA did not stop");
        }
        self.tx.clear();
    }

    /// A full reset on the current channel.
    fn reset(&mut self, why: &str) -> bool {
        justdrv::warn!("radio: reset ({why})");
        self.stats.resets += 1;
        self.stop();
        let Some(freq) = frequency(self.channel) else { return false };
        match self.ath.reset(freq) {
            Ok(()) => {
                self.start_receive();
                true
            }
            Err(f) => {
                justdrv::warn!("radio: reset failed: {} ({:#x}); the card is left off", f.0, f.1);
                self.dead = true;
                false
            }
        }
    }

    /// Takes back the finished frames and starts the next one.
    fn reap(&mut self) {
        while self.queued_in_hardware() {
            let i = self.tx.first;
            if self.tx.ring.word(i, 23) & ath9k_hw::regs::AR_TxDone == 0 {
                return;
            }
            fence(Ordering::SeqCst);
            let Some(status) = mac::tx_status(&self.tx.ring.get(i)) else { return };
            if let Some((series, learn)) = self.tx.slots[i].take() {
                if learn {
                    self.rate.done(&series, status);
                }
            }
            if status.acked {
                self.stats.delivered += 1;
            } else {
                self.stats.failed += 1;
            }
            self.tx.first = (i + 1) % TX_COUNT;
            self.tx.queued -= 1;
            self.tx.since = None;
            self.kick();
        }
    }

    fn queued_in_hardware(&self) -> bool {
        self.tx.since.is_some()
    }

    /// Hands the oldest queued frame to the idle queue.
    fn kick(&mut self) {
        if self.tx.since.is_none() && self.tx.queued > 0 {
            fence(Ordering::SeqCst);
            mac::start_tx(&self.ath.io, self.tx.ring.desc_phys(self.tx.first));
            self.tx.since = Some(justdrv::time_ms());
        }
    }

    fn send(&mut self, frame: &[u8]) -> Status {
        if self.dead || self.killed {
            return E_IO;
        }
        self.reap();
        if self.tx.queued >= TX_COUNT {
            return E_BUSY;
        }
        let fc = u16::from_le_bytes([frame[0], frame[1]]);
        let header = mac::header_len(fc);
        if frame.len() < header {
            return E_INVAL;
        }
        let pad = mac::padding(header);
        let i = self.tx.next;
        let buf = &mut self.tx.ring.buf.as_mut_slice()[i * BUFFER..(i + 1) * BUFFER];
        buf[..header].copy_from_slice(&frame[..header]);
        buf[header..header + pad].fill(0);
        buf[header + pad..frame.len() + pad].copy_from_slice(&frame[header..]);
        let group = frame[4] & 1 != 0;
        let data = (fc >> 2) & 3 == 2;
        let series = if data && !group { self.rate.choose() } else { self.rate.slow() };
        let chains = self.ath.tx_chainmask;
        let d = mac::tx_descriptor(self.tx.ring.buf_phys(i), frame.len(), frame.len() + pad, &series, group, chains);
        self.tx.ring.put(i, &d);
        self.tx.slots[i] = Some((series, data && !group));
        self.tx.next = (i + 1) % TX_COUNT;
        self.tx.queued += 1;
        self.stats.sent += 1;
        self.kick();
        OK
    }

    /// Receives, reaps and recovers; returns the frames for the kernel.
    fn service(&mut self) -> Vec<(Vec<u8>, i8)> {
        let mut frames = Vec::new();
        if self.dead {
            return frames;
        }
        if mac::acknowledge(&self.ath.io) {
            self.reset("the bus reported an error");
            return frames;
        }
        // At most one turn of the ring at a time.
        for _ in 0..RX_COUNT {
            let Some(frame) = self.rx.next() else { break };
            if let Some((f, rssi)) = frame {
                self.stats.received += 1;
                if self.bssid.is_some() && f.get(10..16) == self.bssid.as_ref().map(|b| &b[..]) {
                    self.rssi = rssi;
                }
                frames.push((f, rssi));
            }
        }
        if !mac::rx_running(&self.ath.io) {
            // The chain ran out: go on from the first one not yet done.
            fence(Ordering::SeqCst);
            mac::start_rx(&self.ath.io, self.rx.ring.desc_phys(self.rx.head));
        }
        self.reap();
        if self.tx.since.is_some_and(|t| justdrv::time_ms().saturating_sub(t) > TX_TIMEOUT_MS) {
            self.reset("a frame was not sent");
        }
        mac::enable_interrupts(&self.ath.io);
        frames
    }

    fn tune(&mut self, channel: u8) -> Status {
        let Some(freq) = frequency(channel) else { return E_INVAL };
        if self.dead {
            return E_IO;
        }
        if channel == self.channel {
            return OK;
        }
        // Let what is queued leave on the old channel.
        justdrv::wait_until(50, || {
            self.reap();
            self.tx.queued == 0
        });
        self.stop();
        self.channel = channel;
        match self.ath.change_channel(freq) {
            Ok(()) => {
                self.start_receive();
                OK
            }
            Err(f) => {
                justdrv::warn!("channel {channel}: {} ({:#x})", f.0, f.1);
                if self.reset("channel change failed") {
                    OK
                } else {
                    E_IO
                }
            }
        }
    }

    fn link(&mut self, link: Option<&WifiLink>) -> Status {
        let chains = self.ath.tx_chainmask.count_ones();
        let Some(l) = link else {
            self.bssid = None;
            self.ath.set_bssid([0; 6], 0);
            self.rate = Control::new(None, chains);
            justdrv::info!("link: left");
            return OK;
        };
        let s = self.tune(l.channel);
        if s != OK {
            return s;
        }
        self.bssid = Some(l.bssid);
        self.ath.set_bssid(l.bssid, l.aid);
        let mcs = (l.ht != 0).then(|| [l.ht_mcs[0], l.ht_mcs[1]]);
        self.rate = Control::new(mcs, chains);
        justdrv::info!(
            "link: joined {} on channel {}, AID {}, {}",
            mac_text(&l.bssid),
            l.channel,
            l.aid,
            if mcs.is_some() { "802.11n" } else { "802.11b/g" }
        );
        OK
    }
}

struct Radio {
    state: Mutex<State>,
    /// The registers, reached without the lock by the interrupt handler.
    irq: Regs,
    wake: Event,
    number: AtomicU32,
}

impl Radio {
    fn run(&self) {
        let (mut second, mut long, mut report) = (justdrv::time_ms(), justdrv::time_ms(), justdrv::time_ms());
        loop {
            self.wake.wait(10);
            let (frames, channel) = {
                let mut st = self.state.lock();
                let now = justdrv::time_ms();
                let frames = st.service();
                if now - second >= 1000 && !st.dead {
                    second = now;
                    let killed = st.ath.killed();
                    if killed != st.killed {
                        justdrv::info!("radio: kill switch {}", if killed { "on" } else { "off" });
                        st.killed = killed;
                    }
                    let full = now - long >= 30_000;
                    if full {
                        long = now;
                    }
                    // An I/Q measurement with each long calibration.
                    if let Err(f) = st.ath.periodic(full, full) {
                        justdrv::warn!("calibration: {} ({:#x})", f.0, f.1);
                        st.reset("calibration failed");
                    }
                }
                if now - report >= 60_000 {
                    report = now;
                    let s = &st.stats;
                    justdrv::info!(
                        "radio: {} received, {} sent ({} acknowledged, {} not), {} resets, {} dBm, channel {}",
                        s.received,
                        s.sent,
                        s.delivered,
                        s.failed,
                        s.resets,
                        st.rssi,
                        st.channel
                    );
                }
                (frames, st.channel)
            };
            // The kernel's station may send from inside this call.
            let number = self.number.load(Ordering::Relaxed);
            if number != u32::MAX {
                for (f, rssi) in frames {
                    justdrv::wifi_receive(number, &f, channel, rssi);
                }
            }
        }
    }
}

/// # Safety
/// `ctx` is the leaked [`Radio`].
unsafe fn radio<'a>(ctx: *mut c_void) -> &'a Radio {
    // SAFETY: see above.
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
    r.state.lock().send(frame)
}

unsafe extern "C" fn c_set_channel(ctx: *mut c_void, channel: u32) -> Status {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { radio(ctx) };
    let Ok(channel) = u8::try_from(channel) else { return E_INVAL };
    r.state.lock().tune(channel)
}

unsafe extern "C" fn c_set_link(ctx: *mut c_void, link: *const WifiLink) -> Status {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { radio(ctx) };
    // SAFETY: link is null or valid for the call.
    let link = unsafe { link.as_ref() };
    r.state.lock().link(link)
}

/// Received aggregates need nothing: the MAC acknowledges them by itself.
/// Sent ones are never made (no TX aggregation).
unsafe extern "C" fn c_set_agreement(_ctx: *mut c_void, _a: *const WifiAgreement) -> Status {
    OK
}

unsafe extern "C" fn c_irq(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { radio(ctx) };
    // The line may be shared.
    if mac::interrupt_pending(&r.irq) {
        mac::disable_interrupts(&r.irq);
        r.wake.signal();
    }
}

unsafe extern "C" fn c_worker(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Radio.
    unsafe { radio(ctx) }.run();
}

/// Stages 4 and 5. Returns the radio number.
pub(crate) fn start(dev: &DeviceInfo, ath: Ath<Regs>) -> Status {
    let (Some(rx), Some(tx)) = (Ring::new(RX_COUNT), Ring::new(TX_COUNT)) else {
        justdrv::warn!("stage 4 failed: no DMA memory below 4 GiB");
        return E_NOMEM;
    };
    let mac_address = ath.mac;
    let flags = WIFI_RX_AGG | if ath.tx_chainmask.count_ones() < 2 { WIFI_ONE_STREAM } else { 0 };
    let Some(irq) = Mmio::map(dev.resources[0].base, crate::BAR_SIZE) else { return E_NOMEM };
    let rate = Control::new(None, ath.tx_chainmask.count_ones());
    let state = State {
        ath,
        rx: Rx { ring: rx, head: 0, tail: 0, held: None, spilling: false },
        tx: Tx { ring: tx, slots: [None; TX_COUNT], first: 0, next: 0, queued: 0, since: None },
        rate,
        channel: 1,
        bssid: None,
        rssi: -100,
        killed: false,
        dead: false,
        stats: Counters::default(),
    };
    let r: &'static Radio =
        Box::leak(Box::new(Radio { state: Mutex::new(state), irq: Regs(irq), wake: Event::new(), number: AtomicU32::new(u32::MAX) }));
    let ctx = r as *const Radio as *mut c_void;
    // The legacy line: ath9k uses MSI only on the AR9003 chips.
    let attached = dev.irq != IRQ_NONE && justdrv::irq_attach(dev.id, dev.irq, c_irq, ctx) == OK;
    r.state.lock().start_receive();
    if justdrv::spawn("ath9k", c_worker, ctx) < 0 {
        justdrv::warn!("stage 4 failed: no worker thread");
        r.state.lock().stop();
        return E_IO;
    }
    justdrv::info!(
        "stage 4: rings and worker running ({})",
        if attached { "interrupt and 10 ms poll" } else { "10 ms poll, no interrupt" }
    );

    let desc: &'static WifiDesc = Box::leak(Box::new(WifiDesc {
        ctx,
        mac: mac_address,
        _pad: [0; 2],
        channels: CHANNELS.as_ptr(),
        channel_count: CHANNELS.len() as u32,
        flags,
        set_key: None,
        set_agreement: Some(c_set_agreement),
        send: c_send,
        set_channel: c_set_channel,
        set_link: c_set_link,
    }));
    let n = justdrv::wifi_register(dev.id, desc);
    if n < 0 {
        justdrv::warn!("stage 5 failed: wifi_register said {n}");
        let mut st = r.state.lock();
        st.dead = true;
        st.stop();
        return n;
    }
    r.number.store(n as u32, Ordering::Relaxed);
    justdrv::info!("stage 5: Wi-Fi radio {n} registered, MAC {}, {} channels", mac_text(&mac_address), CHANNELS.len());
    n
}
