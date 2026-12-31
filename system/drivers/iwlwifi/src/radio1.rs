//! Stages 8-10 on the 9000 family (9260, 9560) and the older 8000 and
//! 7000 ones: the INIT image's calibration, the RT image's set-up for a
//! station, and the running radio. The older two read their MAC address
//! from the NVM in the INIT image and report each frame's channel and
//! signal in a notification of its own (REPLY_RX_PHY_CMD) before it.
//!
//! INIT: antennas, PHY_CONFIGURATION, and the calibration results it sends
//! back (kept in a [`legacy::PhyDb`]) until INIT_COMPLETE. RT: its paging
//! memory, antennas, the calibration results given back, PHY_CONFIGURATION,
//! Bluetooth coexistence, DQA, the auxiliary station (id 1, queue 1, for
//! the scan's broadcast probe requests), always-awake power, the
//! regulatory domain, then one MAC context, one PHY context and their
//! binding. The access point's station (id 0) and its queues (5,
//! management; 10, data) come with the first frame sent to it; a time
//! event keeps the radio on its channel until the link is up.
//!
//! The sequences follow the Linux iwlwifi driver (mvm/fw.c, mvm/mac-ctxt.c,
//! mvm/phy-ctxt.c, mvm/binding.c, mvm/sta.c, mvm/time-event.c, mvm/tx.c,
//! mvm/rxmq.c, fw/paging.c), Copyright(C) 2012-2024 Intel Corporation, used
//! under BSD-3-Clause; written again in Rust, no code copied.

use crate::radio::Features;
use crate::trans::{Fail, Irq, Pkt};
use crate::trans1::{Trans1, AUX_QUEUE, DATA_QUEUE, MGMT_QUEUE, VOICE_QUEUE};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use iwl_fw::cmd::{self, Id};
use iwl_fw::legacy::{self, Mac, Sta, TxParams};
use iwl_fw::rate::{Rates, LQ_CMD};
use iwl_fw::{rx, tx, Old, Ucode};
use justdrv::{Event, Mutex, Status, WifiAgreement, WifiDesc, WifiLink, E_BUSY, E_INVAL, E_IO, OK, WIFI_ONE_STREAM, WIFI_RX_AGG, WIFI_TX_AGG};

/// The channels tuned to here: 2.4 GHz 1-13 and the 5 GHz channels
/// without radar detection rules (DFS is not written yet).
static CHANNELS: [u8; 22] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 36, 40, 44, 48, 149, 153, 157, 161, 165];

const MAC_ID: u32 = 0;
const PHY_ID: u32 = 0;
const STA_PEER: u8 = 0;
/// The TID of the kernel's QoS data, and of its handshake frames.
const TID_DATA: u8 = 0;
const TID_VOICE: u8 = 7;
const STA_AUX: u8 = 1;
/// The access point's queues, a bit each.
const QUEUES: u32 = 1 << MGMT_QUEUE | 1 << DATA_QUEUE;
/// How long the firmware stays on the channel for an association (TU).
const TE_TU: u32 = 900;
/// The 9560 integrated in some SoCs (device 0x31DC) wants this flag in
/// PHY_CONFIGURATION (FW_PHY_CFG_SHARED_CLK).
const PHY_CFG_SHARED_CLK: u32 = 1 << 31;

/// What the INIT and RT images need besides the transport.
pub(crate) struct Gen1Fw {
    pub phy_config: u32,
    pub calib: [(u32, u32); 2],
    pub paging_size: u32,
    pub sta_type: bool,
    pub old: Old,
    /// The 3160, 3165 and 3168 have one antenna, whatever the firmware says.
    pub one_antenna: bool,
}

impl Gen1Fw {
    pub(crate) fn of(uc: &Ucode<'_>, device: u16, old: Old) -> Gen1Fw {
        let shared = if device == 0x31DC { PHY_CFG_SHARED_CLK } else { 0 };
        Gen1Fw { phy_config: uc.phy_config | shared, calib: uc.calib, paging_size: uc.paging_size, sta_type: uc.has_api(legacy::API_STA_TYPE), old, one_antenna: matches!(device, 0x08B3 | 0x08B4 | 0x3165 | 0x3166 | 0x24FB) }
    }
}

/// The MAC address in the NVM of the 7000 family (the hardware section)
/// or the 8000 one (its override section, often absent).
fn nvm_mac(t: &mut Trans1, old: Old) -> Option<[u8; 6]> {
    let (section, len) = match old {
        Old::No => return None,
        Old::F8000 => (legacy::NVM_MAC_OVERRIDE, 8),
        Old::F7000 { .. } => (legacy::NVM_HW_7000, 0x30),
    };
    let r = match send0(t, legacy::NVM_ACCESS, &legacy::nvm_read(section, 0, len)) {
        Ok(r) => r,
        Err(Fail(w, v)) => {
            justdrv::warn!("NVM section {section}: {w} ({v:#010x})");
            return None;
        }
    };
    let data = legacy::nvm_data(&r)?;
    match old {
        Old::F8000 => legacy::nvm_mac_override(data),
        _ => legacy::nvm_mac_7000(data),
    }
}

/// The antennas the card really has, and whether it may use two streams.
fn nvm_antennas(t: &mut Trans1, fw: &Gen1Fw, mut f: Features) -> (Features, bool) {
    let old = matches!(fw.old, Old::F7000 { .. });
    let section = if old { legacy::NVM_SW } else { legacy::NVM_PHY_SKU };
    let mut two = !fw.one_antenna;
    if fw.one_antenna {
        (f.tx_ant, f.rx_ant) = (1, 1);
    }
    let said = match send0(t, legacy::NVM_ACCESS, &legacy::nvm_read(section, 0, 8)) {
        Ok(r) => legacy::nvm_data(&r).and_then(|d| legacy::nvm_antennas(d, old)),
        Err(Fail(w, v)) => {
            justdrv::warn!("NVM section {section}: {w} ({v:#010x})");
            None
        }
    };
    match said {
        Some((tx, rx, mimo)) => {
            if f.tx_ant & tx != 0 && f.rx_ant & rx != 0 {
                f.tx_ant &= tx;
                f.rx_ant &= rx;
            }
            two &= mimo;
        }
        None => justdrv::warn!("antennas not said by the NVM: the firmware's"),
    }
    two &= f.tx_ant & 3 == 3 && f.rx_ant & 3 == 3;
    justdrv::info!("antennas: transmit {:#x}, receive {:#x}, {} stream(s)", f.tx_ant, f.rx_ant, 1 + two as u8);
    (f, two)
}

fn send(t: &mut Trans1, id: Id, payload: &[u8]) -> Result<Vec<u8>, Fail> {
    t.send_cmd(id.0, id.1, id.2, payload)
}
fn send0(t: &mut Trans1, cmd: u8, payload: &[u8]) -> Result<Vec<u8>, Fail> {
    t.send_cmd(0, cmd, 0, payload)
}

/// Logs a failed command; true if it went through.
fn ok(what: &str, r: Result<Vec<u8>, Fail>) -> bool {
    match r {
        Ok(_) => true,
        Err(Fail(w, v)) => {
            justdrv::warn!("{what}: {w} ({v:#010x})");
            false
        }
    }
}

/// The INIT image's calibration: the results to give the RT image, the MAC
/// address, the antennas and whether two streams fit.
pub(crate) fn calibrate(t: &mut Trans1, uc: &Ucode<'_>, fw: &Gen1Fw, f: Features) -> Result<(legacy::PhyDb, Option<[u8; 6]>, Features, bool), Fail> {
    t.start_fw(&uc.init_sections, fw.phy_config)?;
    justdrv::info!("stage 5: INIT image alive");
    if let Old::F7000 { .. } = fw.old {
        // The 7000 family wants Bluetooth coexistence before the NVM.
        send(t, cmd::BT_CONFIG, &cmd::bt_config())?;
    }
    let mac = nvm_mac(t, fw.old);
    let (f, two) = nvm_antennas(t, fw, f);
    send(t, cmd::TX_ANT_CONFIG, &cmd::tx_ant(f.tx_ant))?;
    send0(t, legacy::PHY_CONFIGURATION, &legacy::phy_configuration(fw.phy_config, fw.calib[1]))?;
    let mut db = legacy::PhyDb::default();
    let start = justdrv::time_ms();
    loop {
        let Some(p) = t.next() else {
            if justdrv::time_ms() - start >= 2000 {
                return Err(Fail("INIT_COMPLETE (calibration results so far)", db.len() as u32));
            }
            justdrv::yield_now();
            continue;
        };
        match p.id() {
            (0, legacy::CALIB_RES_NOTIF_PHY_DB) => {
                if let Some((kind, data)) = legacy::phy_db_entry(&p.data) {
                    db.add(kind, data);
                }
            }
            rx::INIT_COMPLETE => break,
            rx::FW_ERROR => return Err(Fail("the INIT image failed", fw_code(&p))),
            _ => {}
        }
    }
    justdrv::info!("stage 5: calibration done ({} results)", db.len());
    Ok((db, mac, f, two))
}

fn fw_code(p: &Pkt) -> u32 {
    p.data.get(..4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).unwrap_or(0)
}

/// The RT image up to ALIVE, with its paging memory.
pub(crate) fn run(t: &mut Trans1, uc: &Ucode<'_>, fw: &Gen1Fw) -> Result<legacy::Alive, Fail> {
    let alive = t.start_fw(&uc.sections, fw.phy_config)?;
    let img = legacy::split(&uc.sections).map_err(|e| Fail(e, 0))?;
    if !img.paging.is_empty() {
        let c = t.paging(&img, fw.paging_size)?;
        t.send_cmd(legacy::PAGING_GROUP, legacy::PAGING, 0, &c)?;
    }
    Ok(alive)
}

/// The access point's station while it exists.
struct Peer {
    bssid: [u8; 6],
    aid: u16,
    ht: Option<Ht>,
}

/// An 802.11n link: the rate, and the data queue, whose places are the
/// frames' sequence numbers (the scheduler wants them to agree). The
/// kernel's own numbers skip those of the frames refused here, so the data
/// frames are numbered again.
struct Ht {
    rates: Rates,
    /// The next frame's number.
    next: u16,
    /// The queue must start again from here, once empty.
    jump: Option<u16>,
    /// Frames per aggregate; 0 without the access point's agreement.
    agg: u8,
    /// The rate of the aggregate whose BA notification is awaited.
    agg_rate: u32,
}

pub(crate) struct State {
    t: Trans1,
    peer: Option<Peer>,
    aux: bool,
    assoc: bool,
    /// The running time event's id.
    te: Option<u32>,
    sta_type: bool,
    /// The older single-queue receive format and the last PHY report.
    old_rx: bool,
    last_phy: (u8, i8),
    rx_frames: u32,
    rx_other: u32,
    tx_frames: u32,
    tx_failed: u32,
    rssi: i8,
}

pub(crate) struct Radio {
    state: Mutex<State>,
    irq: Irq,
    wake: Event,
    mac: [u8; 6],
    feats: Features,
    /// Two streams.
    two: bool,
    radio: AtomicU32,
    channel: AtomicU8,
}

impl State {
    fn sta(&mut self, s: &Sta<'_>, modify: bool, mask: u8) -> Result<(), Fail> {
        self.add_sta(&legacy::add_sta(s, modify, mask, self.sta_type))
    }

    fn add_sta(&mut self, c: &[u8]) -> Result<(), Fail> {
        let r = send0(&mut self.t, legacy::ADD_STA, c)?;
        if !legacy::add_sta_ok(&r) {
            return Err(Fail("ADD_STA refused (status)", r.first().copied().unwrap_or(0) as u32));
        }
        Ok(())
    }

    fn queue(&mut self, q: u16, sta: u8, tid: u8, fifo: u8, enable: bool) -> Result<(), Fail> {
        if enable {
            self.t.enable_queue(q, 0)?;
        }
        send0(&mut self.t, legacy::SCD_QUEUE_CFG, &legacy::scd_queue_cfg(q as u8, sta, tid, fifo, enable, 0)).map(|_| ())
    }

    /// The data queue of an 802.11n link, whose next frame is `ssn`.
    fn data_queue(&mut self, ssn: u16) -> Result<(), Fail> {
        self.queue(DATA_QUEUE, STA_PEER, TID_DATA, legacy::FIFO_BE, false)?;
        self.t.enable_queue(DATA_QUEUE, ssn)?;
        let c = legacy::scd_queue_agg(DATA_QUEUE as u8, STA_PEER, TID_DATA, legacy::FIFO_BE, 64, ssn);
        send0(&mut self.t, legacy::SCD_QUEUE_CFG, &c).map(|_| ())
    }

    /// Gives the firmware the rates of the moment.
    fn send_rates(&mut self, tx_ant: u8) -> bool {
        let Some(h) = self.peer.as_ref().and_then(|p| p.ht.as_ref()) else { return false };
        let c = h.rates.command(STA_PEER, tx_ant, h.agg);
        ok("LQ_CMD", send0(&mut self.t, LQ_CMD, &c))
    }

    /// The 802.11n part of a new link; without it the link goes on at the
    /// old rates.
    fn join_ht(&mut self, l: &WifiLink, two: bool, tx_ant: u8) -> bool {
        let mcs = [l.ht_mcs[0], if two { l.ht_mcs[1] } else { 0 }];
        let Some(rates) = Rates::new(tx_ant, l.ht_info, mcs) else { return false };
        let queues = QUEUES | 1 << VOICE_QUEUE;
        let s = Sta { id: STA_PEER, mac: MAC_ID, addr: &l.bssid, kind: legacy::STA_LINK, queues, aid: l.aid };
        let c = legacy::add_sta_ht(&s, mcs[1] != 0, l.ht_ampdu, self.sta_type);
        let r = self
            .add_sta(&c)
            .and_then(|()| self.queue(VOICE_QUEUE, STA_PEER, TID_VOICE, legacy::FIFO_VO, true))
            .and_then(|()| self.sta(&s, true, legacy::STA_MODIFY_QUEUES))
            .and_then(|()| self.data_queue(1));
        if !ok("802.11n link", r.map(|()| Vec::new())) {
            return false;
        }
        if let Some(p) = &mut self.peer {
            p.ht = Some(Ht { rates, next: 1, jump: None, agg: 0, agg_rate: 0 });
        }
        self.send_rates(tx_ant)
    }

    /// Where the frame of `tid` goes on an 802.11n link and its number;
    /// None while the data queue must drain.
    fn place(&mut self, tid: u8) -> Option<(u16, Option<u16>)> {
        let Some(h) = self.peer.as_mut().and_then(|p| p.ht.as_mut()) else { return Some((DATA_QUEUE, None)) };
        if tid != TID_DATA {
            return Some((VOICE_QUEUE, None));
        }
        if let Some(ssn) = h.jump {
            if self.t.used(DATA_QUEUE) != 0 {
                return None;
            }
            if !ok("data queue", self.data_queue(ssn).map(|()| Vec::new())) {
                return None;
            }
            if let Some(h) = self.peer.as_mut().and_then(|p| p.ht.as_mut()) {
                (h.next, h.jump) = (ssn, None);
            }
            return Some((DATA_QUEUE, Some(ssn)));
        }
        Some((DATA_QUEUE, Some(h.next)))
    }

    /// A frame of the aggregates was given up: the access point must not
    /// wait for it.
    fn skip_lost(&mut self, mac: &[u8; 6], rate: u32) {
        let used = self.t.used(DATA_QUEUE) as u16;
        let Some(p) = &self.peer else { return };
        let Some(h) = p.ht.as_ref().filter(|h| h.agg != 0) else { return };
        let bar = legacy::block_ack_request(&p.bssid, mac, TID_DATA, h.next.wrapping_sub(used) & 0xFFF);
        let p = TxParams { rate, sta: STA_PEER, tid: TID_DATA, data: false, assoc: false, unicast: true, scratch: 0 };
        // With the queue full, the next lost frame asks again.
        let _ = self.t.tx(MGMT_QUEUE, &bar, p);
    }

    fn te_stop(&mut self) {
        if let Some(id) = self.te.take() {
            ok("TIME_EVENT (remove)", send0(&mut self.t, legacy::TIME_EVENT, &legacy::time_event_remove(MAC_ID, id)));
        }
    }

    fn te_start(&mut self) {
        self.te_stop();
        let now = self.t.device_time();
        match send0(&mut self.t, legacy::TIME_EVENT, &legacy::time_event_add(MAC_ID, now, TE_TU)) {
            Ok(r) => match legacy::time_event_response(&r) {
                Some((0, id)) => self.te = Some(id),
                Some((s, _)) => justdrv::warn!("TIME_EVENT refused (status {s})"),
                None => justdrv::warn!("TIME_EVENT: short response"),
            },
            Err(Fail(w, v)) => justdrv::warn!("TIME_EVENT: {w} ({v:#010x})"),
        }
    }

    fn mac_ctx(&mut self, mac: &[u8; 6], bssid: &[u8; 6], ch: u8, action: u32, aid: u16, ht: bool) -> Result<(), Fail> {
        let m = Mac { id: MAC_ID, addr: mac, bssid, channel: ch, assoc: aid != 0, aid, ht, beacon_int: 100 };
        send0(&mut self.t, legacy::MAC_CONTEXT, &legacy::mac_context(&m, action)).map(|_| ())
    }

    fn add_peer(&mut self, mac: &[u8; 6], bssid: [u8; 6], ch: u8) -> Result<(), Fail> {
        self.mac_ctx(mac, &bssid, ch, legacy::MODIFY, 0, false)?;
        let s = Sta { id: STA_PEER, mac: MAC_ID, addr: &bssid, kind: legacy::STA_LINK, queues: 0, aid: 0 };
        self.sta(&s, false, 0)?;
        self.peer = Some(Peer { bssid, aid: 0, ht: None });
        self.queue(MGMT_QUEUE, STA_PEER, legacy::TID_NON_QOS, legacy::FIFO_VO, true)?;
        self.queue(DATA_QUEUE, STA_PEER, 0, legacy::FIFO_BE, true)?;
        let s = Sta { queues: QUEUES, ..s };
        self.sta(&s, true, legacy::STA_MODIFY_QUEUES)?;
        self.te_start();
        justdrv::info!("peer {}: station {STA_PEER}, queues {MGMT_QUEUE} and {DATA_QUEUE}", crate::mac_text(&bssid));
        Ok(())
    }

    fn remove_peer(&mut self, mac: &[u8; 6], ch: u8) {
        let Some(p) = self.peer.take() else { return };
        self.te_stop();
        self.assoc = false;
        ok("queue removal", self.queue(MGMT_QUEUE, STA_PEER, legacy::TID_NON_QOS, legacy::FIFO_VO, false).map(|()| Vec::new()));
        ok("queue removal", self.queue(DATA_QUEUE, STA_PEER, 0, legacy::FIFO_BE, false).map(|()| Vec::new()));
        if p.ht.is_some() {
            ok("queue removal", self.queue(VOICE_QUEUE, STA_PEER, TID_VOICE, legacy::FIFO_VO, false).map(|()| Vec::new()));
        }
        ok("REMOVE_STA", send0(&mut self.t, legacy::REMOVE_STA, &legacy::remove_sta(STA_PEER)));
        ok("MAC_CONTEXT", self.mac_ctx(mac, &[0; 6], ch, legacy::MODIFY, 0, false).map(|()| Vec::new()));
    }
}

/// Stage 8: the RT image's init commands.
fn init(t: &mut Trans1, fw: &Gen1Fw, db: &legacy::PhyDb, f: &Features) -> Result<(), Fail> {
    send(t, cmd::TX_ANT_CONFIG, &cmd::tx_ant(f.tx_ant))?;
    for c in db.commands() {
        send0(t, legacy::PHY_DB, &c)?;
    }
    send0(t, legacy::PHY_CONFIGURATION, &legacy::phy_configuration(fw.phy_config, fw.calib[0]))?;
    send(t, cmd::BT_CONFIG, &cmd::bt_config())?;
    send(t, cmd::DQA_ENABLE, &cmd::dqa_enable())?;
    Ok(())
}

/// Stage 9: the auxiliary station, power, the regulatory domain, the
/// contexts.
fn contexts(st: &mut State, mac: &[u8; 6], f: &Features) -> Result<(), Fail> {
    let zero = [0u8; 6];
    let aux = st.queue(AUX_QUEUE, STA_AUX, legacy::TID_NON_QOS, legacy::FIFO_MCAST, true).and_then(|()| {
        let s = Sta { id: STA_AUX, mac: legacy::MAC_INDEX_AUX, addr: &zero, kind: legacy::STA_AUX, queues: 1 << AUX_QUEUE, aid: 0 };
        st.sta(&s, false, 0)
    });
    match aux {
        Ok(()) => {
            st.aux = true;
            justdrv::info!("stage 9: auxiliary station {STA_AUX}, queue {AUX_QUEUE} (probe requests)");
        }
        Err(Fail(w, v)) => justdrv::warn!("stage 9: no auxiliary station ({w}, {v:#010x}): scanning will only listen"),
    }
    send(&mut st.t, cmd::POWER_TABLE, &cmd::power_cam())?;
    match send(&mut st.t, cmd::MCC_UPDATE, &cmd::mcc_get_current()) {
        Ok(r) => match cmd::mcc_response(&r) {
            Some((status, cc)) => justdrv::info!("stage 9: regulatory domain {}{} (status {status})", cc[0] as char, cc[1] as char),
            None => justdrv::info!("stage 9: regulatory domain not said"),
        },
        Err(Fail(w, v)) => justdrv::warn!("stage 9: MCC_UPDATE: {w} ({v:#010x}); going on"),
    }
    st.mac_ctx(mac, &zero, 1, legacy::ADD, 0, false)?;
    send0(&mut st.t, legacy::PHY_CONTEXT, &legacy::phy_context(PHY_ID, legacy::ADD, 1, f.tx_ant, f.rx_ant, f.wide_channel))?;
    send0(&mut st.t, legacy::BINDING, &legacy::binding(PHY_ID, legacy::ADD, MAC_ID))?;
    Ok(())
}

impl Radio {
    /// Empties the receive ring once.
    fn service(&self) {
        let radio = self.radio.load(Ordering::Relaxed);
        let ch = self.channel.load(Ordering::Relaxed);
        let mut frames = Vec::new();
        {
            let mut st = self.state.lock();
            st.t.rx_poll();
            let now = justdrv::time_ms();
            let mut new_rate = false;
            while let Some(p) = st.t.next() {
                match p.id() {
                    legacy::RX_PHY if st.old_rx => {
                        if let Some(phy) = legacy::rx_phy(&p.data) {
                            st.last_phy = phy;
                        }
                    }
                    legacy::RX_MPDU_OLD if st.old_rx => {
                        if let Some(data) = legacy::rx_mpdu_old(&p.data) {
                            let (channel, rssi) = st.last_phy;
                            st.rx_frames += 1;
                            st.rssi = rssi;
                            frames.push(rx::Frame { data: data.to_vec(), rssi, channel });
                        }
                    }
                    rx::RX_MPDU => {
                        if let Some(f) = rx::mpdu(&p.data, false) {
                            st.rx_frames += 1;
                            st.rssi = f.rssi;
                            frames.push(f);
                        }
                    }
                    rx::TX_RESPONSE => {
                        if let Some((good, ssn)) = legacy::tx_response(&p.data) {
                            if !good {
                                st.tx_failed += 1;
                            }
                            let q = (p.seq >> 8) & 0x1F;
                            st.t.reclaim(q, ssn);
                            if q == DATA_QUEUE {
                                if let (Some(h), Some((rate, n, lost))) = (st.peer.as_mut().and_then(|p| p.ht.as_mut()), legacy::tx_tries(&p.data)) {
                                    if n > 1 {
                                        h.agg_rate = rate;
                                    } else {
                                        new_rate |= h.rates.report(rate, lost as u32 + 1, good as u32, now);
                                    }
                                }
                                if !good && ssn != u16::MAX {
                                    st.skip_lost(&self.mac, self.slow_rate(ch));
                                }
                            }
                        }
                    }
                    rx::BA_NOTIF => {
                        if let Some((q, ssn, sent, acked)) = legacy::ba_notif(&p.data) {
                            st.t.reclaim(q, ssn);
                            if let Some(h) = st.peer.as_mut().and_then(|p| p.ht.as_mut()) {
                                new_rate |= h.rates.report(h.agg_rate, sent as u32, acked as u32, now);
                            }
                        }
                    }
                    rx::FW_ERROR => {
                        st.t.fw_errors += 1;
                        justdrv::warn!("firmware error {:#010x}", fw_code(&p));
                    }
                    id => {
                        st.rx_other += 1;
                        if st.rx_other <= 16 || st.rx_other.is_multiple_of(256) {
                            justdrv::info!("notification #{}: group {:#x} command {:#04x} ({} bytes)", st.rx_other, id.0, id.1, p.data.len());
                        }
                    }
                }
            }
            if new_rate {
                st.send_rates(self.feats.tx_ant);
            }
        }
        if radio != u32::MAX {
            for f in frames {
                let c = if f.channel != 0 { f.channel } else { ch };
                justdrv::wifi_receive(radio, &f.data, c, f.rssi);
            }
        }
    }

    /// The rate of the frames that must arrive everywhere.
    fn slow_rate(&self, ch: u8) -> u32 {
        let ant = tx::first_antenna(self.feats.tx_ant);
        if ch > 14 { legacy::rate_ofdm(0, ant) } else { legacy::rate_cck(0, ant) }
    }

    /// An agreement on aggregates began or ended: the firmware answers for
    /// those received, the queue makes those sent.
    fn agree(&self, a: &WifiAgreement) -> Status {
        let mut st = self.state.lock();
        let st = &mut *st;
        let Some(p) = st.peer.as_mut() else { return if a.on != 0 { E_BUSY } else { OK } };
        let (bssid, aid) = (p.bssid, p.aid);
        let queues = QUEUES | if p.ht.is_some() { 1 << VOICE_QUEUE } else { 0 };
        let s = Sta { id: STA_PEER, mac: MAC_ID, addr: &bssid, kind: legacy::STA_LINK, queues, aid };
        if a.tx == 0 {
            let on = (a.on != 0).then_some((a.ssn, a.size));
            let r = st.add_sta(&legacy::add_sta_rx_agg(&s, a.tid, on, st.sta_type));
            return if ok("ADD_STA (aggregates received)", r.map(|()| Vec::new())) { OK } else { E_IO };
        }
        let Some(h) = p.ht.as_mut().filter(|_| a.tid == TID_DATA) else { return E_INVAL };
        h.agg = if a.on != 0 { a.size.clamp(1, 64) as u8 } else { 0 };
        // The agreement begins at the kernel's number.
        if a.on != 0 && a.ssn & 0xFFF != h.next {
            h.jump = Some(a.ssn & 0xFFF);
        }
        let r = st.add_sta(&legacy::add_sta_tx_agg(&s, a.tid, a.on != 0, st.sta_type));
        if ok("ADD_STA (aggregates sent)", r.map(|()| Vec::new())) && st.send_rates(self.feats.tx_ant) {
            return OK;
        }
        if let Some(h) = st.peer.as_mut().and_then(|p| p.ht.as_mut()) {
            h.agg = 0;
        }
        E_IO
    }

    fn send(&self, frame: &[u8]) -> Status {
        if frame.len() < 24 || frame.len() > 2304 {
            return E_INVAL;
        }
        let ch = self.channel.load(Ordering::Relaxed);
        let ftype = (frame[0] >> 2) & 3;
        let mut addr1 = [0u8; 6];
        addr1.copy_from_slice(&frame[4..10]);
        let group = addr1[0] & 1 != 0;
        let mut st = self.state.lock();
        if st.t.dead {
            return E_IO;
        }
        // QoS data (subtype bit 3) carries its TID.
        let qos = ftype == 2 && frame[0] & 0x80 != 0;
        let hdr = tx::hdr_len(frame);
        let tid = if qos && hdr >= 26 { frame[hdr - 2] & 0xF } else { legacy::TID_NON_QOS };
        let mut number = None;
        let (q, sta) = if ftype == 2 {
            if st.peer.is_none() {
                return E_BUSY;
            }
            let Some((q, n)) = st.place(tid) else { return E_BUSY };
            number = n;
            (q, STA_PEER)
        } else if group {
            if !st.aux {
                return E_BUSY;
            }
            (AUX_QUEUE, STA_AUX)
        } else {
            // The first frame to an access point (authentication): its
            // station and queues first.
            if !st.peer.as_ref().is_some_and(|p| p.bssid == addr1) {
                st.remove_peer(&self.mac, ch);
                if let Err(Fail(w, v)) = st.add_peer(&self.mac, addr1, ch) {
                    justdrv::warn!("peer {}: {w} ({v:#010x})", crate::mac_text(&addr1));
                    st.remove_peer(&self.mac, ch);
                    return E_IO;
                }
            }
            (MGMT_QUEUE, STA_PEER)
        };
        let mut numbered = Vec::new();
        let frame = match number {
            Some(n) => {
                numbered.extend_from_slice(frame);
                legacy::set_sequence(&mut numbered, n);
                &numbered[..]
            }
            None => frame,
        };
        let rate = match (ftype, number) {
            (2, Some(_)) => 0,
            (2, None) => legacy::rate_ofdm(2, tx::first_antenna(self.feats.tx_ant)),
            _ => self.slow_rate(ch),
        };
        let p = TxParams { rate, sta, tid, data: ftype == 2, assoc: frame[0] == 0x00, unicast: !group, scratch: 0 };
        match st.t.tx(q, frame, p) {
            Ok(()) => {
                st.tx_frames += 1;
                if let (Some(_), Some(h)) = (number, st.peer.as_mut().and_then(|p| p.ht.as_mut())) {
                    h.next = (h.next + 1) & 0xFFF;
                }
                OK
            }
            Err("queue full") => E_BUSY,
            Err(e) => {
                justdrv::warn!("send: {e}");
                E_INVAL
            }
        }
    }

    fn tune(&self, ch: u8) -> Status {
        if !CHANNELS.contains(&ch) {
            return E_INVAL;
        }
        if self.channel.load(Ordering::Relaxed) == ch {
            return OK;
        }
        let mut st = self.state.lock();
        let f = self.feats;
        let r = send0(&mut st.t, legacy::PHY_CONTEXT, &legacy::phy_context(PHY_ID, legacy::MODIFY, ch, f.tx_ant, f.rx_ant, f.wide_channel));
        match r {
            Ok(_) => {
                self.channel.store(ch, Ordering::Relaxed);
                if st.peer.is_some() && !st.assoc {
                    st.te_start();
                }
                OK
            }
            Err(Fail(w, v)) => {
                justdrv::warn!("channel {ch}: {w} ({v:#010x})");
                E_IO
            }
        }
    }

    fn link(&self, link: Option<&WifiLink>) -> Status {
        let Some(l) = link else {
            let ch = self.channel.load(Ordering::Relaxed);
            self.state.lock().remove_peer(&self.mac, ch);
            justdrv::info!("link: left");
            return OK;
        };
        let s = self.tune(l.channel);
        if s != OK {
            return s;
        }
        let ch = l.channel;
        let mut st = self.state.lock();
        if !st.peer.as_ref().is_some_and(|p| p.bssid == l.bssid) {
            st.remove_peer(&self.mac, ch);
            if let Err(Fail(w, v)) = st.add_peer(&self.mac, l.bssid, ch) {
                justdrv::warn!("link: {w} ({v:#010x})");
                st.remove_peer(&self.mac, ch);
                return E_IO;
            }
        }
        let mac_ok = ok("MAC_CONTEXT (associated)", st.mac_ctx(&self.mac, &l.bssid, ch, legacy::MODIFY, l.aid, l.ht != 0).map(|()| Vec::new()));
        let s = Sta { id: STA_PEER, mac: MAC_ID, addr: &l.bssid, kind: legacy::STA_LINK, queues: QUEUES, aid: l.aid };
        let sta_ok = ok("ADD_STA (associated)", st.sta(&s, true, 0).map(|()| Vec::new()));
        st.assoc = true;
        st.te_stop();
        let ht = l.ht != 0 && mac_ok && sta_ok && st.join_ht(l, self.two, self.feats.tx_ant);
        if let Some(p) = &mut st.peer {
            p.aid = l.aid;
        }
        justdrv::info!("link: joined {} on channel {ch}, AID {}, 802.11n: {ht}, firmware told: {}", crate::mac_text(&l.bssid), l.aid, mac_ok && sta_ok);
        if mac_ok && sta_ok {
            OK
        } else {
            E_IO
        }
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
    if ch > 255 {
        return E_INVAL;
    }
    r.tune(ch as u8)
}

unsafe extern "C" fn c_set_link(ctx: *mut c_void, link: *const WifiLink) -> Status {
    // SAFETY: ctx is the leaked Radio; link is null or valid for the call.
    let r = unsafe { &*(ctx as *const Radio) };
    r.link(unsafe { link.as_ref() })
}

unsafe extern "C" fn c_irq(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { &*(ctx as *const Radio) };
    r.irq.irq_mask();
    r.wake.signal();
}

unsafe extern "C" fn c_worker(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Radio.
    let r = unsafe { &*(ctx as *const Radio) };
    let mut last_log = justdrv::time_ms();
    loop {
        r.wake.wait(10);
        let causes = r.irq.irq_ack();
        if causes != 0 && r.irq.fatal(causes) {
            let mut st = r.state.lock();
            if !st.t.dead {
                st.t.dead = true;
                justdrv::warn!("interrupt causes {causes:#010x}: the firmware or the card failed; the radio is off until the computer restarts");
            }
        }
        r.service();
        r.irq.irq_unmask();
        let now = justdrv::time_ms();
        if now - last_log >= 60_000 {
            last_log = now;
            let st = r.state.lock();
            justdrv::info!(
                "radio: {} frames received, {} sent ({} reported failed), {} other notifications, {} firmware errors, \
                 last signal {} dBm, channel {}",
                st.rx_frames,
                st.tx_frames,
                st.tx_failed,
                st.rx_other,
                st.t.fw_errors,
                st.rssi,
                r.channel.load(Ordering::Relaxed)
            );
        }
    }
}

/// Stages 8-10 on a running RT image. Returns the radio number.
pub(crate) fn start(dev: &justdrv::DeviceInfo, mut t: Trans1, mac: [u8; 6], feats: Features, two: bool, fw: &Gen1Fw, db: &legacy::PhyDb) -> Status {
    if let Err(Fail(w, v)) = init(&mut t, fw, db, &feats) {
        justdrv::warn!("stage 8 failed: {w} ({v:#010x})");
        return E_IO;
    }
    justdrv::info!("stage 8: firmware initialised (antennas {:#x}, {} calibration results)", feats.tx_ant, db.len());
    let mut st = State {
        t,
        peer: None,
        aux: false,
        assoc: false,
        te: None,
        sta_type: fw.sta_type,
        old_rx: fw.old != Old::No,
        last_phy: (0, -100),
        rx_frames: 0,
        rx_other: 0,
        tx_frames: 0,
        tx_failed: 0,
        rssi: -100,
    };
    if let Err(Fail(w, v)) = contexts(&mut st, &mac, &feats) {
        justdrv::warn!("stage 9 failed: {w} ({v:#010x})");
        return E_IO;
    }
    justdrv::info!("stage 9: MAC and PHY contexts bound, channel 1");

    let irq = st.t.irq();
    let r: &'static Radio = Box::leak(Box::new(Radio {
        state: Mutex::new(st),
        irq,
        wake: Event::new(),
        mac,
        feats,
        two,
        radio: AtomicU32::new(u32::MAX),
        channel: AtomicU8::new(1),
    }));
    let ctx = r as *const Radio as *mut c_void;
    let irq = justdrv::irq_attach_any(dev, c_irq, ctx);
    r.irq.enable_interrupts();
    if justdrv::spawn("iwlwifi", c_worker, ctx) < 0 {
        justdrv::warn!("stage 10 failed: no worker thread");
        return E_IO;
    }
    justdrv::info!("stage 10: receive worker running ({})", if irq { "interrupt and 10 ms poll" } else { "10 ms poll, no interrupt" });
    let desc: &'static WifiDesc = Box::leak(Box::new(WifiDesc {
        ctx,
        mac,
        _pad: [0; 2],
        channels: CHANNELS.as_ptr(),
        channel_count: CHANNELS.len() as u32,
        flags: WIFI_RX_AGG | WIFI_TX_AGG | if two { 0 } else { WIFI_ONE_STREAM },
        set_key: None,
        set_agreement: Some(c_set_agreement),
        send: c_send,
        set_channel: c_set_channel,
        set_link: c_set_link,
    }));
    let n = justdrv::wifi_register(dev.id, desc);
    if n < 0 {
        justdrv::warn!("stage 10 failed: wifi_register said {n}");
        return n;
    }
    r.radio.store(n as u32, Ordering::Relaxed);
    justdrv::info!("stage 10: Wi-Fi radio {n} registered, MAC {}, {} channels", crate::mac_text(&mac), CHANNELS.len());
    n
}
