//! Stages 8 and 9: the running radio.
//!
//! The chip sends what the kernel's station gives it (management frames
//! at the lowest rate, data at 24 Mbit/s, or with an 802.11n access point
//! aggregated and at a rate chosen from the signal) and a thread hands
//! every received frame to the kernel ([`justdrv::wifi_receive`]).

use crate::hw::{Dev, Receiver};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use justdrv::{DeviceInfo, Event, Mmio, Mutex, Status, WifiAgreement, WifiDesc, WifiLink, E_GONE, E_INVAL, E_IO, E_NOMEM, E_TIMEOUT, OK, WIFI_RX_AGG, WIFI_TX_AGG};
use mt76x2u_hw::{RateChoice, Rx};

struct State {
    d: Dev,
    rx_frames: u32,
    tx_frames: u32,
    rssi: i8,
    /// The access point, its A-MPDU parameters, and its signal: an average
    /// in eighths of a dB.
    bssid: Option<[u8; 6]>,
    ampdu: u8,
    signal: Option<i32>,
}

impl State {
    fn count(&mut self, f: &Rx) {
        if self.bssid.is_some() && f.data.get(10..16) == self.bssid.as_ref().map(|b| &b[..]) {
            let now = f.rssi as i32 * 8;
            let s = self.signal.map_or(now, |s| s + (now - s) / 8);
            self.signal = Some(s);
            self.d.signal = (s / 8) as i16;
        }
        self.rx_frames += 1;
        self.rssi = f.rssi;
    }
}

struct Radio {
    state: Mutex<State>,
    mac: [u8; 6],
    radio: AtomicU32,
    channel: AtomicU8,
    channels: Vec<u8>,
    /// Of a card: its registers for the interrupt handler, and what this
    /// wakes.
    irq: Option<Mmio>,
    wake: Event,
}

impl Radio {
    /// One received transfer or ring entry, up to the kernel.
    fn receive(&self, buf: &[u8]) {
        let frame = {
            let mut st = self.state.lock();
            let f = st.d.parse(buf);
            f.inspect(|f| st.count(f))
        };
        let (radio, ch) = (self.radio.load(Ordering::Relaxed), self.channel.load(Ordering::Relaxed));
        if let (Some(f), true) = (frame, radio != u32::MAX) {
            justdrv::wifi_receive(radio, &f.data, ch, f.rssi);
        }
    }

    /// The thread of a card: woken by the interrupt, or every 10 ms.
    fn run_card(&self) {
        let mut last = (0, justdrv::time_ms());
        loop {
            self.wake.wait(10);
            // Armed before the ring is emptied: a frame that comes
            // meanwhile interrupts again.
            if let Some(p) = self.state.lock().d.rings() {
                p.rearm();
            }
            // A bounded number, so that the upkeep has its turn.
            for _ in 0..256 {
                let next = self.state.lock().d.rings().and_then(|p| p.receive());
                let Some(buf) = next else { break };
                self.receive(&buf);
            }
            self.periodic(&mut last);
        }
    }

    /// The thread of a dongle: the endpoint is read outside the lock, so
    /// that sending goes on meanwhile.
    fn run_dongle(&self, rx: Receiver) {
        let mut buf = alloc::vec![0u8; 16384];
        let mut last = (0, justdrv::time_ms());
        loop {
            let n = rx.receive(&mut buf, 100);
            if n > 0 {
                self.receive(&buf[..n as usize]);
            } else if n == E_GONE {
                justdrv::warn!("radio: the dongle is gone");
                return;
            } else if n != 0 && n != E_TIMEOUT {
                rx.clear();
                justdrv::sleep_ms(50);
            }
            self.periodic(&mut last);
        }
    }

    fn log(&self) {
        let st = self.state.lock();
        justdrv::info!(
            "radio: {} frames received ({} bad), {} sent, last signal {} dBm, channel {}",
            st.rx_frames,
            st.d.rx_bad,
            st.tx_frames,
            st.rssi,
            st.d.channel
        );
    }

    fn send(&self, frame: &[u8]) -> Status {
        if frame.len() < 24 || frame.len() > 2304 {
            return E_INVAL;
        }
        let mut st = self.state.lock();
        match st.d.send(frame) {
            Ok(()) => {
                st.tx_frames += 1;
                OK
            }
            Err(e) => e,
        }
    }

    fn tune(&self, ch: u8) -> Status {
        if !self.channels.contains(&ch) {
            return E_INVAL;
        }
        if self.channel.load(Ordering::Relaxed) == ch {
            return OK;
        }
        if !self.state.lock().d.set_channel(ch) {
            // Tried again at the next request.
            self.channel.store(0, Ordering::Relaxed);
            justdrv::warn!("channel {ch}: the firmware did not follow");
            return E_IO;
        }
        self.channel.store(ch, Ordering::Relaxed);
        OK
    }

    fn link(&self, link: Option<&WifiLink>) -> Status {
        let Some(l) = link else {
            let mut st = self.state.lock();
            st.d.set_peer(None);
            st.bssid = None;
            justdrv::info!("link: left");
            return OK;
        };
        let s = self.tune(l.channel);
        if s != OK {
            return s;
        }
        let mut st = self.state.lock();
        st.d.settle();
        st.d.set_peer(Some(&l.bssid));
        (st.bssid, st.signal, st.ampdu) = (Some(l.bssid), None, l.ht_ampdu);
        st.d.choice = (l.ht != 0).then(|| RateChoice::new(l.ht_mcs, l.ht_info));
        let rates = match (l.ht, l.ht_mcs[1]) {
            (0, _) => "24 Mbit/s",
            (_, 0) => "802.11n, one stream",
            _ => "802.11n, two streams",
        };
        justdrv::info!("link: joined {} on channel {}, AID {}, {rates}", crate::mac_text(&l.bssid), l.channel, l.aid);
        OK
    }

    fn agree(&self, a: &WifiAgreement) -> Status {
        let mut st = self.state.lock();
        if a.tx != 0 {
            // At most what the receiver takes: 8 KiB of 1 KiB frames and
            // up, and half its window.
            let most = (4u16 << (st.ampdu & 3)) - 1;
            st.d.agg = (a.on != 0 && a.size >= 2).then(|| (most.min(a.size / 2) as u8, st.ampdu >> 2 & 7));
        } else {
            st.d.rx_agreement(a.tid, a.on != 0);
        }
        OK
    }

    /// Every second the chip's upkeep, every minute the log.
    fn periodic(&self, last: &mut (u64, u64)) {
        let now = justdrv::time_ms();
        if now - last.0 >= 1000 {
            last.0 = now;
            self.state.lock().d.periodic();
        }
        if now - last.1 >= 60_000 {
            last.1 = now;
            self.log();
        }
    }
}

unsafe extern "C" fn c_send(ctx: *mut c_void, frame: *const u8, len: usize) -> Status {
    // SAFETY: ctx is the leaked Radio; the kernel passes a valid buffer.
    let r = unsafe { &*(ctx as *const Radio) };
    if frame.is_null() {
        return E_INVAL;
    }
    // SAFETY: as above.
    r.send(unsafe { core::slice::from_raw_parts(frame, len) })
}

unsafe extern "C" fn c_set_channel(ctx: *mut c_void, ch: u32) -> Status {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { &*(ctx as *const Radio) };
    u8::try_from(ch).map_or(E_INVAL, |ch| r.tune(ch))
}

unsafe extern "C" fn c_set_link(ctx: *mut c_void, link: *const WifiLink) -> Status {
    // SAFETY: ctx is the leaked Radio; link is null or valid for the call.
    let (r, link) = unsafe { (&*(ctx as *const Radio), link.as_ref()) };
    r.link(link)
}

unsafe extern "C" fn c_set_agreement(ctx: *mut c_void, a: *const WifiAgreement) -> Status {
    // SAFETY: ctx is the leaked Radio; a is null or valid for the call.
    let (r, a) = unsafe { (&*(ctx as *const Radio), a.as_ref()) };
    a.map_or(E_INVAL, |a| r.agree(a))
}

unsafe extern "C" fn c_irq(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { &*(ctx as *const Radio) };
    // The line may be shared.
    if r.irq.as_ref().is_some_and(crate::pci::interrupted) {
        r.wake.signal();
    }
}

unsafe extern "C" fn c_worker(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { &*(ctx as *const Radio) };
    let rx = r.state.lock().d.receiver();
    match rx {
        Some(rx) => r.run_dongle(rx),
        None => r.run_card(),
    }
}

/// Returns the radio number.
pub(crate) fn start(dev: &DeviceInfo, mut d: Dev, mac: [u8; 6], channels: Vec<u8>) -> Status {
    let channel = d.channel;
    let card = d.rings().is_some();
    let irq = if card { Mmio::map(dev.resources[0].base, crate::pci::BAR_SIZE) } else { None };
    if card && irq.is_none() {
        return E_NOMEM;
    }
    let st = State { d, rx_frames: 0, tx_frames: 0, rssi: -100, bssid: None, ampdu: 0, signal: None };
    let r: &'static Radio = Box::leak(Box::new(Radio {
        state: Mutex::new(st),
        mac,
        radio: AtomicU32::new(u32::MAX),
        channel: AtomicU8::new(channel),
        channels,
        irq,
        wake: Event::new(),
    }));
    let ctx = r as *const Radio as *mut c_void;
    let interrupt = card && justdrv::irq_attach_any(dev, c_irq, ctx);
    if justdrv::spawn("mt76x2u", c_worker, ctx) < 0 {
        justdrv::warn!("stage 8 failed: no worker thread");
        return E_IO;
    }
    let how = match (card, interrupt) {
        (false, _) => "",
        (true, true) => " (interrupt and 10 ms poll)",
        (true, false) => " (10 ms poll, no interrupt)",
    };
    justdrv::info!("stage 8: receive worker running{how}");
    let desc: &'static WifiDesc = Box::leak(Box::new(WifiDesc {
        ctx,
        mac: r.mac,
        _pad: [0; 2],
        channels: r.channels.as_ptr(),
        channel_count: r.channels.len() as u32,
        flags: WIFI_RX_AGG | WIFI_TX_AGG,
        set_key: None,
        set_agreement: Some(c_set_agreement),
        send: c_send,
        set_channel: c_set_channel,
        set_link: c_set_link,
    }));
    let n = justdrv::wifi_register(dev.id, desc);
    if n < 0 {
        justdrv::warn!("stage 9 failed: wifi_register said {n}");
        return n;
    }
    r.radio.store(n as u32, Ordering::Relaxed);
    justdrv::info!("stage 9: Wi-Fi radio {n} registered, MAC {}, {} channels", crate::mac_text(&mac), r.channels.len());
    n
}
