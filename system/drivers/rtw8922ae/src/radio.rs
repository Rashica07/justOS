//! Stages 14-18: the station and the running radio. A worker thread looks
//! at the receive and release queues every 10 ms (no interrupts): 802.11
//! frames go to the kernel's station through [`justdrv::wifi_receive`], the
//! firmware's messages are counted. Management frames leave on B0MG, data
//! frames on ACH0; the kernel encrypts and decrypts.
//!
//! The sequences follow the Linux v6.18 rtw89 driver (core.c, mac.c, fw.c),
//! see ../README.md; the shape is that of rtw8852be. Nothing here was tried
//! on a card.

use crate::pci::Rings;
use crate::{Chip, Fail};
use alloc::boxed::Box;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use justdrv::{DeviceInfo, Event, Mutex, Status, WifiAgreement, WifiDesc, WifiLink};
use justdrv::{E_BUSY, E_INVAL, E_IO, OK, WIFI_RX_AGG, WIFI_TX_AGG};
use rtw8922a::channel::{BbGain, Chan};
use rtw8922a::desc::{self, TxDesc};
use rtw8922a::h2c::{self, Cmd};
use rtw8922a::regs::*;
use rtw8922a::rfk::{self, PathTssi};

/// The station's MAC id and port (rtw89 gives the first interface 0/0).
const MAC_ID: u8 = 0;
const PORT: u8 = 0;

/// 2.4 GHz 1-13 and the 5 GHz channels without radar detection rules.
static CHANNELS: [u8; 22] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 36, 40, 44, 48, 149, 153, 157, 161, 165];

/// What the bring-up leaves for the radio.
pub struct Up {
    pub seq: h2c::Seq,
    pub gain: BbGain,
    pub rfe: u8,
    pub tssi: [PathTssi; 2],
    pub mac: [u8; 6],
}

struct State {
    rings: Rings,
    seq: h2c::Seq,
    rssi: i8,
    rx_frames: u32,
    rx_c2h: u32,
    tx_frames: u32,
    /// Joined to an 802.11n access point; what it said of aggregates
    /// (`WifiLink::ht_ampdu`), and whether to send them.
    ht: bool,
    ht_ampdu: u8,
    agg: Option<(u8, u8)>,
}

pub struct Radio {
    chip: Chip,
    state: Mutex<State>,
    /// Never signalled: the worker's 10 ms sleep.
    wake: Event,
    gain: BbGain,
    rfe: u8,
    tssi: [PathTssi; 2],
    mac: [u8; 6],
    radio: AtomicU32,
    channel: AtomicU8,
    /// The band the power loop was last set for: no value before the first.
    five_ghz: AtomicU8,
    /// The state the last calibration report gave (0: none yet).
    rfk: AtomicU8,
}

impl State {
    fn h2c(&mut self, chip: &Chip, c: &Cmd) -> bool {
        match self.rings.send(chip, &self.seq.next(c), false) {
            Ok(()) => true,
            Err(Fail(w, v)) => {
                justdrv::warn!("H2C {}/{}/{}: {w} ({v:#010x})", c.cat, c.class, c.func);
                false
            }
        }
    }
}

impl Chip {
    /// Port 0 as a station (rtw89_mac_port_update; beacons are never sent).
    fn port0(&self, linked: bool) {
        let cfg = R_BE_PORT_CFG_P0;
        // rtw89_mac_port_cfg_func_sw: a running port stops for a beacon's
        // time before it changes.
        if self.r32(cfg) & B_BE_PORT_FUNC_EN_P0 != 0 {
            justdrv::sleep_ms(101);
            self.clr32(cfg, B_BE_PORT_FUNC_EN_P0 | B_BE_BRK_SETUP_P0);
            self.set32(cfg, B_BE_TSFTR_RST_P0);
            self.w32(R_BE_BCN_CNT_TMR_P0, 0);
        }
        self.clr32(cfg, B_BE_TXBCN_RPT_EN_P0 | B_BE_RXBCN_RPT_EN_P0 | B_BE_BCNTX_EN_P0);
        // Infrastructure, or no link.
        self.mask32(cfg, B_BE_NET_TYPE_P0_MASK, if linked { 2 } else { 0 });
        let bits = B_BE_TBTT_PROHIB_EN_P0 | B_BE_BRK_SETUP_P0 | B_BE_RX_BSSID_FIT_EN_P0 | B_BE_TSF_UDT_EN_P0;
        if linked {
            self.set32(cfg, bits);
        } else {
            self.clr32(cfg, bits);
        }
        self.mask32(R_BE_BCN_SPACE_CFG_P0, B_BE_BCN_SPACE_P0_MASK, 100);
        self.w8(R_BE_P0MB_HGQ_WINDOW_CFG_0, 0);
        self.set8(R_BE_WMTX_MOREDATA_TSFT_STMP_CTL, B_BE_UPD_HGQMD | B_BE_UPD_TIMIE);
        self.mask16(R_BE_DTIM_CTRL_P0, B_BE_DTIM_NUM_P0_MASK, 1);
        self.clr32(R_BE_MBSSID_DROP_0, 1 << 16 | 1);
        self.mask32(R_BE_TBTT_PROHIB_P0, B_BE_TBTT_SETUP_P0_MASK, 2);
        self.mask32(R_BE_TBTT_PROHIB_P0, B_BE_TBTT_HOLD_P0_MASK, 200);
        self.mask32(R_BE_BCN_AREA_P0, B_AX_BCN_MSK_AREA_MASK, 0);
        self.mask16(R_BE_TBTTERLYINT_CFG_P0, B_BE_TBTTERLY_P0_MASK, 5);
        self.mask32(R_BE_PTCL_BSS_COLOR_0, B_BE_BSS_COLOB_BE_PORT_0_MASK, 0);
        self.clr32(R_BE_MBSSID_CTRL, B_AX_P0MB_ALL_MASK);
        self.set32(cfg, B_BE_PORT_FUNC_EN_P0);
        justdrv::sleep_ms(1);
        self.mask16(R_BE_BCNERLYINT_CFG_P0, B_BE_BCNERLY_P0_MASK, 160);
        self.mask32(R_BE_BCN_PSR_RPT_P0, B_BE_BCAID_P0_MASK, 0);
    }

    /// The receive filter rtw89 uses while it scans, kept for good: beacons
    /// of every network, frames for others too (the kernel drops them).
    fn open_filter(&self) {
        let v = B_BE_A_MC | B_BE_A_UC_CAM_MATCH | B_BE_A_BC_CAM_MATCH | B_BE_A_FTM_REQ | 15 << B_BE_UID_FILTER_MASK.trailing_zeros();
        self.w32(R_BE_RX_FLTR_OPT, self.r32(R_BE_RX_FLTR_OPT) & B_BE_RX_MPDU_MAX_LEN_MASK | v);
    }

    /// rtw89_mac_cfg_phy_rpt_be: eight bytes with the signal's strength in
    /// front of every frame.
    fn phy_report(&self, mac: u32) {
        let reg = self.idx(R_BE_RCR, mac);
        self.mask32(reg, B_BE_PHY_RPT_SZ_MASK, 1);
        self.mask32(reg, B_BE_HDR_CNV_SZ_MASK, 0);
        self.set32(self.idx(R_BE_DRV_INFO_OPTION, mac), B_BE_DRV_INFO_PHYRPT_EN);
    }
}

impl Chip {
    /// _wait_rx_mode: both radios out of transmission.
    fn leave_transmit(&self) {
        const RR_MOD: u32 = 0;
        const RR_MOD_MASK: u32 = 0xF_0000;
        const TX: u32 = 2 << 16;
        for path in 0..2 {
            let busy = |_: &u32| self.rf_read(path, RR_MOD).is_ok_and(|v| v & RR_MOD_MASK == TX);
            if (0..5).take_while(busy).inspect(|_| justdrv::sleep_ms(1)).count() == 5 {
                justdrv::warn!("radio {path} still transmits before its calibration");
            }
        }
    }
}

impl Radio {
    pub fn new(chip: Chip, rings: Rings, up: Up) -> Radio {
        Radio {
            chip,
            state: Mutex::new(State {
                rings,
                seq: up.seq,
                rssi: -100,
                rx_frames: 0,
                rx_c2h: 0,
                tx_frames: 0,
                ht: false,
                ht_ampdu: 0,
                agg: None,
            }),
            wake: Event::new(),
            gain: up.gain,
            rfe: up.rfe,
            tssi: up.tssi,
            mac: up.mac,
            radio: AtomicU32::new(u32::MAX),
            channel: AtomicU8::new(1),
            five_ghz: AtomicU8::new(u8::MAX),
            rfk: AtomicU8::new(0),
        }
    }

    /// The card, to switch it off when `prepare` fails.
    pub fn chip(&self) -> &Chip {
        &self.chip
    }

    /// Empties the receive and release queues once.
    fn service(&self) {
        let radio = self.radio.load(Ordering::Relaxed);
        let ch = self.channel.load(Ordering::Relaxed);
        let mut guard = self.state.lock();
        let State { rings, rssi, rx_frames, rx_c2h, .. } = &mut *guard;
        rings.receive(&self.chip, |p, b| match p.kind {
            // The MAC leaves the four bytes of the checksum at the end.
            desc::RX_WIFI if !p.crc_err && !p.icv_err && b.len() >= 10 + 4 => {
                *rx_frames += 1;
                if let Some(r) = p.rssi {
                    *rssi = r;
                }
                if radio != u32::MAX {
                    justdrv::wifi_receive(radio, &b[..b.len() - 4], ch, *rssi);
                }
            }
            desc::RX_C2H => {
                *rx_c2h += 1;
                if let Some(s) = rfk::report(b) {
                    self.rfk.store(s, Ordering::Relaxed);
                }
            }
            _ => {}
        });
    }

    fn service_for(&self, ms: u64) {
        let start = justdrv::time_ms();
        while justdrv::time_ms() - start < ms {
            self.service();
            justdrv::sleep_ms(5);
        }
    }

    fn send(&self, frame: &[u8]) -> Status {
        if frame.len() < 24 {
            return E_INVAL;
        }
        let ch = self.channel.load(Ordering::Relaxed);
        let lowest = if ch > 14 { desc::RATE_OFDM6 } else { desc::RATE_CCK1 };
        let seq = (u16::from_le_bytes([frame[22], frame[23]]) >> 4) as u32;
        let bmc = frame[4] & 1 != 0;
        let mut st = self.state.lock();
        let d = if (frame[0] >> 2) & 0x3 != 2 {
            TxDesc::mgmt(lowest, seq, bmc)
        } else if st.ht && !bmc && frame[0] & 0x40 == 0 {
            // The firmware picks the rate.
            TxDesc { agg: st.agg, ..TxDesc::data(lowest, seq, bmc) }
        } else {
            TxDesc { fixed: true, ..TxDesc::data(desc::RATE_OFDM12, seq, bmc) }
        };
        let d = TxDesc { mac_id: MAC_ID as u32, ..d };
        if !st.rings.send_frame(&self.chip, &d, frame) {
            return E_BUSY;
        }
        st.tx_frames += 1;
        OK
    }

    fn tune(&self, ch: u8) -> Status {
        let Some(c) = CHANNELS.contains(&ch).then(|| Chan::new(ch)).flatten() else { return E_INVAL };
        {
            let _st = self.state.lock();
            if let Err(Fail(w, v)) = self.chip.set_channel(c, &self.gain).and_then(|()| self.chip.set_txpwr(c, self.rfe)) {
                justdrv::warn!("channel {ch}: {w} ({v:#010x})");
                return E_IO;
            }
        }
        self.channel.store(ch, Ordering::Relaxed);
        if self.five_ghz.swap(c.five_ghz as u8, Ordering::Relaxed) != c.five_ghz as u8 {
            // rtw8922a_rfk_band_changed.
            self.power_loop(c, true, 6);
        }
        OK
    }

    /// Asks the firmware for one calibration and waits for its report, `ms`
    /// at most. One that fails is only told, as in rtw89.
    fn calibrate(&self, name: &str, cmd: &Cmd, ms: u64) -> bool {
        self.rfk.store(0, Ordering::Relaxed);
        if !self.state.lock().h2c(&self.chip, cmd) {
            return false;
        }
        let start = justdrv::time_ms();
        loop {
            justdrv::sleep_ms(1);
            // Without the lock between two looks: the worker may read the
            // report as well.
            self.service();
            match self.rfk.load(Ordering::Relaxed) {
                rfk::STATE_OK => return true,
                0 if justdrv::time_ms() - start <= ms => {}
                0 => {
                    justdrv::warn!("calibration {name}: no answer in {ms} ms");
                    return false;
                }
                s => {
                    justdrv::warn!("calibration {name}: state {s}");
                    return false;
                }
            }
        }
    }

    fn power_loop(&self, c: Chan, scan: bool, ms: u64) -> bool {
        match rfk::tssi(crate::fwdl::FIRMWARE, c, self.chip.cv, self.rfe, &self.tssi, scan) {
            Some(cmd) => self.calibrate("TSSI", &cmd, ms),
            None => {
                justdrv::warn!("calibration TSSI: no temperature table in the firmware file");
                false
            }
        }
    }

    /// rtw8922a_rfk_channel: the calibrations of the channel the station
    /// joins on, with the transmit queues stopped.
    fn calibrate_channel(&self, c: Chan) {
        let (chip, cv) = (&self.chip, self.chip.cv);
        let en = chip.stop_tx(0);
        chip.leave_transmit();
        let good = [
            self.calibrate("notice", &rfk::pre_notify(0, Some(c)), 5),
            self.calibrate("TXGAPK", &rfk::txgapk(c, cv), 54),
            self.calibrate("IQK", &rfk::iqk(c, cv), 84),
            self.power_loop(c, false, 20),
            self.calibrate("DPK", &rfk::dpk(c), 34),
            self.calibrate("RX DCK", &rfk::rxdck(0, c, true), 32),
        ];
        chip.resume_tx(0, en);
        let good = good.iter().filter(|&&g| g).count();
        justdrv::info!("channel {}: {good} of 6 calibration steps went well", c.num);
    }

    fn link(&self, link: Option<&WifiLink>) -> Status {
        let chip = &self.chip;
        let bssid = link.map_or([0; 6], |l| l.bssid);
        let linked = link.is_some();
        if let Some(l) = link {
            let r = self.tune(l.channel);
            if r != OK {
                return r;
            }
            if let Some(c) = Chan::new(l.channel) {
                self.calibrate_channel(c);
            }
        }
        let mut st = self.state.lock();
        chip.port0(linked);
        if st.ht {
            // The agreements ended with the link.
            for tid in [0, 5] {
                st.h2c(chip, &h2c::ba_cam(MAC_ID, tid, None));
            }
        }
        (st.ht, st.agg) = (false, None);
        let ok =
            st.h2c(chip, &h2c::addr_cam(&self.mac, &bssid, linked, MAC_ID, PORT)) && st.h2c(chip, &h2c::join_info(MAC_ID, PORT, linked));
        if let Some(l) = link.filter(|l| ok && l.ht != 0) {
            let rssi = st.rssi;
            st.ht_ampdu = l.ht_ampdu;
            st.ht = st.h2c(chip, &h2c::assoc_cmac_tbl(MAC_ID, PORT, l.aid, l.channel))
                && st.h2c(chip, &h2c::ra_ht(MAC_ID, l.ht_mcs, l.ht_info, l.channel, rssi));
        }
        justdrv::info!(
            "link: {}{}, firmware told: {}",
            if linked { "joined" } else { "left" },
            if st.ht { ", 802.11n" } else { "" },
            if ok { "yes" } else { "no" }
        );
        if ok {
            OK
        } else {
            E_IO
        }
    }

    fn agree(&self, a: &WifiAgreement) -> Status {
        let mut st = self.state.lock();
        let cmd = if a.tx != 0 {
            // As many frames as the access point takes at a time.
            let on = a.on != 0 && a.size >= 2;
            let frames = a.size.min(64) as u8;
            st.agg = on.then(|| (frames - 1, st.ht_ampdu >> 2 & 7));
            if !on {
                return OK;
            }
            h2c::ampdu_cmac_tbl(MAC_ID, frames as u16)
        } else {
            h2c::ba_cam(MAC_ID, a.tid, (a.on != 0).then_some(a.ssn))
        };
        if st.h2c(&self.chip, &cmd) {
            OK
        } else {
            E_IO
        }
    }

    /// Stages 14 and 15: the station's role (rtw89_mac_vif_init), then a
    /// short listen. False when the firmware takes no commands.
    pub fn prepare(&self) -> bool {
        let chip = &self.chip;
        for mac in 0..2 {
            chip.phy_report(mac);
        }
        chip.port0(false);
        let cmds = [
            h2c::macid_pause(MAC_ID, false),
            h2c::role_maintain(MAC_ID, PORT),
            h2c::join_info(MAC_ID, PORT, false),
            h2c::addr_cam(&self.mac, &[0; 6], false, MAC_ID, PORT),
            h2c::default_cmac_tbl(MAC_ID),
            h2c::default_dmac_tbl(MAC_ID),
        ];
        {
            let mut st = self.state.lock();
            if !cmds.iter().all(|c| st.h2c(chip, c)) {
                return false;
            }
            if let Err(Fail(w, v)) = st.rings.flush(chip) {
                justdrv::warn!("stage 14 failed: {w} ({v:#010x})");
                return false;
            }
        }
        self.service_for(100);
        justdrv::info!("stage 14: station role created, {} messages from the firmware", self.state.lock().rx_c2h);

        chip.open_filter();
        let mut heard = [0; 3];
        for (n, ch) in heard.iter_mut().zip([1, 6, 11]) {
            let before = self.state.lock().rx_frames;
            if self.tune(ch) == OK {
                self.service_for(200);
            }
            *n = self.state.lock().rx_frames - before;
        }
        let st = self.state.lock();
        justdrv::info!("stage 15: frames heard on channels 1, 6 and 11 in 200 ms each: {heard:?}, last signal {} dBm", st.rssi);
        if st.rings.bad_tags > 0 {
            justdrv::warn!("{} receive buffers with an unexpected tag", st.rings.bad_tags);
        }
        true
    }

    /// Stages 16-18: the worker, then the radio for the kernel. From here
    /// on the radio lives for ever.
    pub fn start(self, dev: &DeviceInfo) -> Status {
        let r: &'static Radio = Box::leak(Box::new(self));
        let ctx = r as *const Radio as *mut c_void;
        if justdrv::spawn("rtw8922ae", c_worker, ctx) < 0 {
            justdrv::warn!("stage 16 failed: no worker thread");
            return E_IO;
        }
        justdrv::info!("stage 16: receive worker running (10 ms poll, no interrupts)");
        justdrv::info!("stage 17: the firmware calibrates each channel the station joins on (never tried on a card)");
        let desc: &'static WifiDesc = Box::leak(Box::new(WifiDesc {
            ctx,
            mac: r.mac,
            _pad: [0; 2],
            channels: CHANNELS.as_ptr(),
            channel_count: CHANNELS.len() as u32,
            flags: WIFI_RX_AGG | WIFI_TX_AGG,
            set_key: None,
            set_agreement: Some(c_set_agreement),
            send: c_send,
            set_channel: c_set_channel,
            set_link: c_set_link,
        }));
        let n = justdrv::wifi_register(dev.id, desc);
        if n < 0 {
            justdrv::warn!("stage 18 failed: wifi_register said {n}");
            return n;
        }
        r.radio.store(n as u32, Ordering::Relaxed);
        justdrv::info!("stage 18: Wi-Fi radio {n} registered, {} channels", CHANNELS.len());
        OK
    }
}

unsafe extern "C" fn c_set_agreement(ctx: *mut c_void, a: *const WifiAgreement) -> Status {
    // SAFETY: ctx is the leaked Radio; a is null or valid for the call.
    let r = unsafe { &*(ctx as *const Radio) };
    unsafe { a.as_ref() }.map_or(E_INVAL, |a| r.agree(a))
}

unsafe extern "C" fn c_send(ctx: *mut c_void, frame: *const u8, len: usize) -> Status {
    // SAFETY: ctx is the leaked Radio; the kernel passes a valid buffer.
    let r = unsafe { &*(ctx as *const Radio) };
    if frame.is_null() {
        return E_INVAL;
    }
    r.send(unsafe { core::slice::from_raw_parts(frame, len) })
}

unsafe extern "C" fn c_set_channel(ctx: *mut c_void, ch: u32) -> Status {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { &*(ctx as *const Radio) };
    u8::try_from(ch).map_or(E_INVAL, |ch| r.tune(ch))
}

unsafe extern "C" fn c_set_link(ctx: *mut c_void, link: *const WifiLink) -> Status {
    // SAFETY: ctx is the leaked Radio; link is null or valid for the call.
    let r = unsafe { &*(ctx as *const Radio) };
    r.link(unsafe { link.as_ref() })
}

unsafe extern "C" fn c_worker(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { &*(ctx as *const Radio) };
    let mut last_log = justdrv::time_ms();
    loop {
        r.wake.wait(10);
        r.service();
        let now = justdrv::time_ms();
        if now - last_log >= 60_000 {
            last_log = now;
            let st = r.state.lock();
            justdrv::info!(
                "radio: {} frames received, {} sent, {} messages, last signal {} dBm, channel {}",
                st.rx_frames,
                st.tx_frames,
                st.rx_c2h,
                st.rssi,
                r.channel.load(Ordering::Relaxed)
            );
        }
    }
}
