//! HFP (Hands-Free Profile 1.8), the audio gateway side: the microphone of
//! a Bluetooth headset, in narrowband (CVSD) or wideband (mSBC) speech.
//!
//! The headset (the hands-free unit) and we talk AT commands over one
//! RFCOMM channel. RFCOMM (TS 07.10 as Bluetooth adapts it) runs on an
//! L2CAP channel to PSM 3: a multiplexer session on DLCI 0, then one data
//! channel, with credit-based flow control when both sides agree (PN). Once
//! the headset has asked our features (+BRSF), the indicators (+CIND) and
//! turned event reporting on (+CMER), the service level connection is up:
//! its microphone becomes a sound input ([`capture`]).
//!
//! The sound goes over a SCO link, opened only while something records from
//! that input, set up with Setup Synchronous Connection. CVSD: 8 kHz, 16-bit
//! samples, the controller encodes the air format. mSBC: 16 kHz, encoded
//! here (`justsbc::msbc`) and carried as transparent data over eSCO. It is
//! used when the controller can do that, and the headset negotiates codecs
//! (+BRSF) and lists it (AT+BAC): before the link we propose it (+BCS) and
//! wait for the headset to agree (AT+BCS). If any of this fails, CVSD.
//! What the headset hears meanwhile is what the system plays (the A2DP
//! stream, taken down to the link's rate, mono), since a headset plays only
//! one of the two at a time.
//!
//! The feature bits are those of HFP 1.8 as PipeWire's `defs.h` names them,
//! the link's parameters those of Linux's `hci_conn.c` (T2, then T1).
//!
//! Either side opens RFCOMM: headsets usually do on their own; else we look
//! up its hands-free channel with SDP and open it a moment after A2DP.

use super::l2cap::{self, PSM_RFCOMM};
use super::{sdp, ST};
use crate::dev::capture;
use crate::sync::{IrqLock, Mutex};
use crate::task::{Event, WaitQueue};
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use justdk::{CaptureDesc, Status, OK};
use justsbc::msbc::Receiver;

/// The RFCOMM channel of our audio gateway (in our SDP record).
pub const AG_CHANNEL: u8 = 3;

// Frame types (control field, P/F bit apart).
const SABM: u8 = 0x2F;
const UA: u8 = 0x63;
const DM: u8 = 0x0F;
const DISC: u8 = 0x43;
const UIH: u8 = 0xEF;
const PF: u8 = 0x10;

// Multiplexer commands on DLCI 0 (type with its C/R and EA bits cleared).
const MCC_PN: u8 = 0x80;
const MCC_MSC: u8 = 0xE0;
const MCC_RPN: u8 = 0x90;
const MCC_RLS: u8 = 0x50;
const MCC_TEST: u8 = 0x20;
const MCC_NSC: u8 = 0x10;

/// Credits we give the headset at a time.
const CREDITS: u8 = 7;
/// Our largest RFCOMM frame.
const MTU: u16 = 127;

/// CVSD, 16-bit linear samples, two's complement: the voice setting.
const VOICE_SETTING: u16 = 0x0060;
/// Transparent data: the voice setting for mSBC.
const VOICE_TRANSPARENT: u16 = 0x0003;
/// SCO data per packet: 3 ms at 8 kHz (as USB adapters carry it, in three
/// 17-byte isochronous packets with the header).
const SCO_LEN: usize = 48;
const RATE: u32 = 8000;
/// The air mode of Synchronous Connection Complete for transparent data.
const AIR_TRANSPARENT: u8 = 0x03;

/// The codecs' numbers in AT+BAC, +BCS and AT+BCS.
const CODEC_CVSD: u8 = 1;
const CODEC_MSBC: u8 = 2;
/// The headset negotiates codecs (AT+BRSF).
const HF_CODEC_NEGOTIATION: u32 = 1 << 7;
/// We do (+BRSF): the only optional feature we have (no calls to handle).
const AG_CODEC_NEGOTIATION: u32 = 1 << 9;
/// Wideband speech, in the SDP record's supported features.
const SDP_WIDEBAND: u16 = 1 << 5;

/// Parameters of a synchronous link: maximum latency (ms), voice setting,
/// retransmission effort and packet types (bits 6 to 9 forbid EDR ones).
struct Link {
    latency: u16,
    voice: u16,
    retransmission: u8,
    packets: u16,
}

/// Any latency, HV1-HV3 allowed; no EDR packets.
const LINK_CVSD: Link = Link { latency: 0xFFFF, voice: VOICE_SETTING, retransmission: 0xFF, packets: 0x03C7 };
/// mSBC: T2 (2-EV3), then T1 (EV3) for a headset without EDR.
const LINK_T2: Link = Link { latency: 0x000D, voice: VOICE_TRANSPARENT, retransmission: 2, packets: 0x0380 };
const LINK_T1: Link = Link { latency: 0x0008, voice: VOICE_TRANSPARENT, retransmission: 2, packets: 0x03C8 };

/// The controller has eSCO and carries transparent data.
static WIDEBAND: AtomicBool = AtomicBool::new(false);

/// What the controller says it can do (Read Local Supported Features): bit 3
/// of the third byte is transparent SCO data, bit 7 of the fourth eSCO.
pub fn controller_features(features: &[u8]) {
    let can = features.len() >= 4 && features[2] & 0x08 != 0 && features[3] & 0x80 != 0;
    WIDEBAND.store(can, Ordering::Release);
}

/// The supported features of our SDP record.
pub fn sdp_features() -> u16 {
    if WIDEBAND.load(Ordering::Acquire) { SDP_WIDEBAND } else { 0 }
}

fn ag_features() -> u32 {
    if WIDEBAND.load(Ordering::Acquire) { AG_CODEC_NEGOTIATION } else { 0 }
}

struct Session {
    handle: u16,
    chan: u16,
    /// We opened the multiplexer: the C/R bit of our commands.
    initiator: bool,
    /// The data channel, once there (0 before).
    dlci: u8,
    open: bool,
    /// Credit-based flow control agreed (PN).
    credits: bool,
    tx_credits: u32,
    /// Frames the headset sent since we last gave credits back.
    rx_used: u32,
    /// Data waiting for credits.
    pending: VecDeque<Vec<u8>>,
    /// AT text so far (a command ends with CR).
    line: String,
    slc: bool,
    /// Both sides negotiate codecs.
    negotiation: bool,
    /// The headset listed mSBC.
    msbc: bool,
    /// The codec agreed for the next link.
    codec: u8,
    /// The codec proposed with +BCS and not answered yet.
    proposed: Option<u8>,
    /// Replies from the multiplexer for a waiting `connect`: frame type
    /// and DLCI, or the PN answer.
    events: VecDeque<(u8, u8)>,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static WAKE: WaitQueue = WaitQueue::new();

// ----------------------------------------------------------------------------
// RFCOMM frames

/// The frame check sequence: CRC-8 (x^8 + x^2 + x + 1, reflected) over
/// `b`, inverted.
fn fcs(b: &[u8]) -> u8 {
    let mut crc: u8 = 0xFF;
    for &x in b {
        crc ^= x;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xE0 } else { crc >> 1 };
        }
    }
    0xFF - crc
}

fn frame(addr: u8, control: u8, credits: Option<u8>, data: &[u8]) -> Vec<u8> {
    let mut f = alloc::vec![addr, control];
    if data.len() < 128 {
        f.push((data.len() as u8) << 1 | 1);
    } else {
        f.push((data.len() as u8) << 1);
        f.push((data.len() >> 7) as u8);
    }
    if let Some(c) = credits {
        f.push(c);
    }
    f.extend_from_slice(data);
    // UIH frames check only the address and control; the others also the
    // length.
    let n = if control & !PF == UIH { 2 } else { 2 + if data.len() < 128 { 1 } else { 2 } };
    f.push(fcs(&f[..n]));
    f
}

fn addr(cr: bool, dlci: u8) -> u8 {
    dlci << 2 | (cr as u8) << 1 | 1
}

fn send_raw(handle: u16, chan: u16, f: &[u8]) {
    let _ = l2cap::chan_send(handle, chan, f);
}

/// A command frame (SABM, DISC) to `dlci`.
fn command_frame(s: &Session, control: u8, dlci: u8) -> Vec<u8> {
    frame(addr(s.initiator, dlci), control | PF, None, &[])
}

/// A response frame (UA, DM) to `dlci`.
fn response_frame(s: &Session, control: u8, dlci: u8) -> Vec<u8> {
    frame(addr(!s.initiator, dlci), control | PF, None, &[])
}

/// A multiplexer command or response on DLCI 0.
fn mcc(s: &Session, kind: u8, command: bool, values: &[u8]) -> Vec<u8> {
    let mut d = alloc::vec![kind | (command as u8) << 1 | 1, (values.len() as u8) << 1 | 1];
    d.extend_from_slice(values);
    frame(addr(s.initiator, 0), UIH, None, &d)
}

/// Data on the open channel, when credits allow; with the credits we owe.
fn data(s: &mut Session, payload: &[u8]) -> Option<Vec<u8>> {
    if s.credits && s.tx_credits == 0 {
        s.pending.push_back(payload.to_vec());
        return None;
    }
    if s.credits {
        s.tx_credits -= 1;
    }
    let give = s.credits.then(|| core::mem::take(&mut s.rx_used) as u8);
    let control = if give.is_some_and(|g| g > 0) { UIH | PF } else { UIH };
    Some(frame(addr(s.initiator, s.dlci), control, give.filter(|&g| g > 0), payload))
}

// ----------------------------------------------------------------------------
// Receiving

/// The headset opened RFCOMM (PSM 3) to us on link `handle`.
pub fn channel_opened(handle: u16, local: u16) {
    let mut s = SESSION.lock();
    if s.is_some() {
        return;
    }
    *s = Some(new_session(handle, local, false));
    crate::info!("bt", "HFP: RFCOMM opened by the device");
}

fn new_session(handle: u16, chan: u16, initiator: bool) -> Session {
    Session {
        handle,
        chan,
        initiator,
        dlci: 0,
        open: false,
        credits: false,
        tx_credits: 0,
        rx_used: 0,
        pending: VecDeque::new(),
        line: String::new(),
        slc: false,
        negotiation: false,
        msbc: false,
        codec: CODEC_CVSD,
        proposed: None,
        events: VecDeque::new(),
    }
}

/// An RFCOMM frame from link `handle`, channel `local`.
pub fn receive(handle: u16, local: u16, p: &[u8]) {
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut commands: Vec<String> = Vec::new();
    {
        let mut guard = SESSION.lock();
        let Some(s) = guard.as_mut().filter(|s| s.handle == handle && s.chan == local) else { return };
        if p.len() < 4 {
            return;
        }
        let dlci = p[0] >> 2;
        let control = p[1] & !PF;
        let (len, mut at) = if p[2] & 1 != 0 { ((p[2] >> 1) as usize, 3) } else { ((p[2] >> 1) as usize | (p[3] as usize) << 7, 4) };
        let mut credit = 0;
        if control == UIH && p[1] & PF != 0 && dlci != 0 && s.credits {
            credit = *p.get(at).unwrap_or(&0) as u32;
            at += 1;
        }
        let Some(body) = p.get(at..at + len) else { return };
        match control {
            SABM => {
                out.push(response_frame(s, UA, dlci));
                if dlci != 0 {
                    s.dlci = dlci;
                    s.open = true;
                    out.push(mcc(s, MCC_MSC, true, &[addr(true, dlci), 0x8D]));
                    crate::info!("bt", "HFP: channel {} open", dlci >> 1);
                }
            }
            DISC => {
                out.push(response_frame(s, UA, dlci));
                if dlci == 0 || dlci == s.dlci {
                    s.open = false;
                    s.dlci = 0;
                }
            }
            UA | DM => s.events.push_back((control, dlci)),
            UIH if dlci == 0 => multiplexer(s, body, &mut out),
            UIH if dlci == s.dlci && s.open => {
                s.tx_credits += credit;
                if !body.is_empty() {
                    s.rx_used += 1;
                    s.line.push_str(&String::from_utf8_lossy(body));
                    while let Some(i) = s.line.find('\r') {
                        let cmd: String = s.line.drain(..=i).collect();
                        let cmd = cmd.trim().trim_start_matches('\n');
                        if !cmd.is_empty() {
                            commands.push(String::from(cmd));
                        }
                    }
                }
                // Data waiting for the credits that just came.
                while s.tx_credits > 0 {
                    let Some(d) = s.pending.pop_front() else { break };
                    if let Some(f) = data(s, &d) {
                        out.push(f);
                    }
                }
                // Credits back before the headset runs out.
                if s.credits && s.rx_used >= u32::from(CREDITS) / 2 && commands.is_empty() {
                    let give = core::mem::take(&mut s.rx_used) as u8;
                    out.push(frame(addr(s.initiator, s.dlci), UIH | PF, Some(give), &[]));
                }
            }
            _ => {}
        }
        for f in &out {
            send_raw(handle, local, f);
        }
    }
    WAKE.notify_all();
    for c in commands {
        at_command(&c);
    }
}

/// A multiplexer command or answer.
fn multiplexer(s: &mut Session, body: &[u8], out: &mut Vec<Vec<u8>>) {
    let (Some(&kind), Some(&len)) = (body.first(), body.get(1)) else { return };
    let command = kind & 0x02 != 0;
    let kind = kind & 0xFC;
    let values = body.get(2..2 + (len >> 1) as usize).unwrap_or(&[]);
    match (kind, command) {
        (MCC_PN, true) if values.len() >= 8 => {
            // Their parameters for a channel: credits if they ask for them,
            // a frame size we both take.
            let wants = values[1] >> 4 == 0x0F;
            let mtu = u16::from_le_bytes([values[4], values[5]]).clamp(23, MTU);
            s.credits = wants;
            s.tx_credits = if wants { u32::from(values[7] & 7) } else { 0 };
            let mut v = values[..8].to_vec();
            v[1] = if wants { 0xE0 } else { 0 };
            v[4..6].copy_from_slice(&mtu.to_le_bytes());
            v[7] = if wants { CREDITS } else { 0 };
            out.push(mcc(s, MCC_PN, false, &v));
        }
        (MCC_PN, false) if values.len() >= 8 => {
            s.credits = values[1] >> 4 == 0x0E;
            s.tx_credits = if s.credits { u32::from(values[7] & 7) } else { 0 };
            s.events.push_back((MCC_PN, values[0] & 0x3F));
        }
        (MCC_MSC, true) => out.push(mcc(s, MCC_MSC, false, values)),
        (MCC_RPN | MCC_RLS, true) => out.push(mcc(s, kind, false, values)),
        (MCC_TEST, true) => out.push(mcc(s, MCC_TEST, false, values)),
        (_, true) => out.push(mcc(s, MCC_NSC, false, &[body[0]])),
        _ => {}
    }
}

/// Sends AT text to the headset (CR LF around it).
fn reply(text: &str) {
    let mut guard = SESSION.lock();
    let Some(s) = guard.as_mut().filter(|s| s.open) else { return };
    let (handle, chan) = (s.handle, s.chan);
    let msg = format!("\r\n{text}\r\n");
    if let Some(f) = data(s, msg.as_bytes()) {
        send_raw(handle, chan, &f);
    }
}

/// One AT command of the headset.
fn at_command(c: &str) {
    let upper = c.to_ascii_uppercase();
    let ok = |extra: &[&str]| {
        for e in extra {
            reply(e);
        }
        reply("OK");
    };
    if let Some(v) = upper.strip_prefix("AT+BRSF=") {
        crate::info!("bt", "HFP: the headset's features {v}");
        let features: u32 = v.trim().parse().unwrap_or(0);
        if let Some(s) = SESSION.lock().as_mut() {
            s.negotiation = ag_features() & AG_CODEC_NEGOTIATION != 0 && features & HF_CODEC_NEGOTIATION != 0;
        }
        ok(&[&format!("+BRSF: {}", ag_features())]);
    } else if let Some(v) = upper.strip_prefix("AT+BAC=") {
        crate::info!("bt", "HFP: the headset's codecs {v}");
        if let Some(s) = SESSION.lock().as_mut() {
            s.msbc = v.split(',').any(|c| c.trim().parse() == Ok(CODEC_MSBC));
            // A new list ends a selection under way (and may take mSBC away).
            s.proposed = None;
            if !s.msbc {
                s.codec = CODEC_CVSD;
            }
        }
        ok(&[]);
        WAKE.notify_all();
    } else if let Some(v) = upper.strip_prefix("AT+BCS=") {
        let agreed = SESSION.lock().as_mut().is_some_and(|s| {
            let yes = s.proposed.is_some() && s.proposed == v.trim().parse().ok();
            if yes {
                s.codec = s.proposed.take().unwrap_or(CODEC_CVSD);
            }
            yes
        });
        if agreed {
            ok(&[]);
        } else {
            reply("ERROR");
        }
        WAKE.notify_all();
    } else if upper == "AT+BCC" {
        // The headset asks for the codec to be chosen again.
        let want = SESSION.lock().as_ref().filter(|s| s.negotiation).map(|s| if s.msbc { CODEC_MSBC } else { CODEC_CVSD });
        match want {
            Some(codec) => {
                ok(&[]);
                propose(codec);
            }
            None => reply("ERROR"),
        }
    } else if upper == "AT+CIND=?" {
        ok(&["+CIND: (\"service\",(0,1)),(\"call\",(0,1)),(\"callsetup\",(0-3)),(\"callheld\",(0-2)),(\"signal\",(0-5)),(\"roam\",(0,1)),(\"battchg\",(0-5))"]);
    } else if upper == "AT+CIND?" {
        ok(&["+CIND: 1,0,0,0,5,0,5"]);
    } else if upper.starts_with("AT+CMER=") {
        ok(&[]);
        connected();
    } else if upper == "AT+CHLD=?" {
        ok(&["+CHLD: (0,1,2,3)"]);
    } else if upper == "AT+COPS?" {
        ok(&["+COPS: 0,0,\"justOS\""]);
    } else if let Some(v) = upper.strip_prefix("AT+VGS=") {
        crate::info!("bt", "HFP: speaker volume {v}/15");
        ok(&[]);
    } else if let Some(v) = upper.strip_prefix("AT+VGM=") {
        crate::info!("bt", "HFP: microphone volume {v}/15");
        ok(&[]);
    } else if ["AT+CLIP", "AT+CCWA", "AT+CMEE", "AT+NREC", "AT+BIA", "AT+XAPL", "AT+IPHONEACCEV", "AT+XEVENT", "AT+BIND", "AT+BIEV", "AT+COPS=", "AT+CLCC", "AT+CNUM", "AT+BTRH", "AT+CHUP", "AT+CKPD"]
        .iter()
        .any(|p| upper.starts_with(p))
    {
        ok(&[]);
    } else {
        reply("ERROR");
    }
}

/// Proposes `codec` to the headset (+BCS); it answers with AT+BCS.
fn propose(codec: u8) {
    if let Some(s) = SESSION.lock().as_mut() {
        s.proposed = Some(codec);
    }
    reply(&format!("+BCS: {codec}"));
}

/// Agrees on `codec` with the headset; whether it did.
fn select(codec: u8) -> bool {
    propose(codec);
    let answered = WAKE.wait_for_timeout(2000, || SESSION.lock().as_ref().is_none_or(|s| s.proposed.is_none()).then_some(()));
    let mut guard = SESSION.lock();
    let Some(s) = guard.as_mut() else { return false };
    s.proposed = None;
    answered.is_some() && s.codec == codec
}

/// The service level connection is up: the headset's microphone is a
/// sound input.
fn connected() {
    let mut guard = SESSION.lock();
    let Some(s) = guard.as_mut() else { return };
    if s.slc {
        return;
    }
    s.slc = true;
    let wide = s.negotiation && s.msbc;
    drop(guard);
    crate::info!("bt", "HFP: connected, the headset's microphone is a sound input");
    // The input's rate is said once: with mSBC it is 16 kHz, and a link
    // that falls back to CVSD is brought up to it.
    WIDE_INPUT.store(wide, Ordering::Release);
    if wide {
        MIC_WIDE.register();
    } else {
        MIC.register();
    }
}

// ----------------------------------------------------------------------------
// Opening RFCOMM ourselves

/// A moment after A2DP connects on link `handle`: unless the headset opened
/// RFCOMM itself, look up its hands-free channel and open it.
pub fn connect(handle: u16) {
    let _ = crate::task::spawn("bt-hfp", move || {
        crate::task::sleep_ms(1500);
        if SESSION.lock().is_some() {
            return;
        }
        let Some(channel) = sdp::rfcomm_channel(handle, sdp::UUID_HANDSFREE) else {
            crate::info!("bt", "HFP: the device has no hands-free service");
            return;
        };
        match open(handle, channel) {
            Ok(()) => crate::info!("bt", "HFP: channel {channel} opened"),
            Err(e) => {
                crate::info!("bt", "HFP: not there ({e})");
                let chan = SESSION.lock().take().filter(|s| s.handle == handle).map(|s| s.chan);
                if let Some(c) = chan {
                    l2cap::close(handle, c);
                }
            }
        }
    });
}

/// Waits for the multiplexer's answer `kind` on `dlci`.
fn wait_event(kind: u8, dlci: u8, ms: u64) -> Result<(), &'static str> {
    let got = WAKE.wait_for_timeout(ms, || {
        let mut g = SESSION.lock();
        let s = g.as_mut()?;
        let i = s.events.iter().position(|&(k, d)| d == dlci && (k == kind || k == DM))?;
        s.events.remove(i)
    });
    match got {
        Some((k, _)) if k == kind => Ok(()),
        Some(_) => Err("refused"),
        None => Err("no answer"),
    }
}

fn open(handle: u16, channel: u8) -> Result<(), &'static str> {
    let chan = l2cap::open(handle, PSM_RFCOMM).map_err(|_| "no RFCOMM channel")?;
    let dlci = channel << 1;
    let first = {
        let mut g = SESSION.lock();
        if g.is_some() {
            return Err("already open");
        }
        let s = new_session(handle, chan, true);
        let f = command_frame(&s, SABM, 0);
        *g = Some(s);
        f
    };
    send_raw(handle, chan, &first);
    wait_event(UA, 0, 5000)?;
    let pn = {
        let g = SESSION.lock();
        let s = g.as_ref().ok_or("gone")?;
        let mtu = MTU.to_le_bytes();
        mcc(s, MCC_PN, true, &[dlci, 0xF0, 0, 0, mtu[0], mtu[1], 0, CREDITS])
    };
    send_raw(handle, chan, &pn);
    wait_event(MCC_PN, dlci, 5000)?;
    let sabm = {
        let mut g = SESSION.lock();
        let s = g.as_mut().ok_or("gone")?;
        s.dlci = dlci;
        command_frame(s, SABM, dlci)
    };
    send_raw(handle, chan, &sabm);
    wait_event(UA, dlci, 5000)?;
    let msc = {
        let mut g = SESSION.lock();
        let s = g.as_mut().ok_or("gone")?;
        s.open = true;
        mcc(s, MCC_MSC, true, &[addr(true, dlci), 0x8D])
    };
    send_raw(handle, chan, &msc);
    Ok(())
}

/// Channel `local` of link `handle` closed.
pub fn channel_closed(handle: u16, local: u16) {
    let mut s = SESSION.lock();
    if s.as_ref().is_some_and(|s| s.handle == handle && s.chan == local) {
        *s = None;
        drop(s);
        end();
    }
}

/// Link `handle` went (None: all of them).
pub fn link_gone(handle: Option<u16>) {
    let mut s = SESSION.lock();
    if s.as_ref().is_some_and(|s| handle.is_none_or(|h| h == s.handle)) {
        *s = None;
        drop(s);
        end();
    }
    let sco = SCO.lock().filter(|l| handle.is_none_or(|h| l.acl == h));
    if let Some(l) = sco {
        sco_gone(l.handle);
    }
}

fn end() {
    WAKE.notify_all();
    let narrow = MIC.registered.swap(false, Ordering::AcqRel);
    if MIC_WIDE.registered.swap(false, Ordering::AcqRel) || narrow {
        capture::remove_device(capture::BLUETOOTH);
        crate::info!("bt", "HFP: the headset's microphone is gone");
    }
}

// ----------------------------------------------------------------------------
// The SCO link and the sound

#[derive(Clone, Copy)]
struct Sco {
    handle: u16,
    /// The ACL link it belongs to.
    acl: u16,
    /// Transparent data: mSBC.
    msbc: bool,
}

impl Sco {
    fn rate(&self) -> u32 {
        if self.msbc { justsbc::msbc::RATE } else { RATE }
    }
}

static SCO: IrqLock<Option<Sco>> = IrqLock::new(None);
/// The microphone's input runs at 16 kHz.
static WIDE_INPUT: AtomicBool = AtomicBool::new(false);
/// The mSBC link's decoder.
static RECEIVER: Mutex<Option<Receiver>> = Mutex::new(None);
/// Samples from the headset's microphone (mono, at the input's rate), until
/// read.
static MIC_IN: IrqLock<VecDeque<i16>> = IrqLock::new(VecDeque::new());
static MIC_WAKE: Event = Event::new();
/// What the headset hears: the system's sound at the link's rate, mono.
static EAR: IrqLock<Ear> = IrqLock::new(Ear { samples: VecDeque::new(), pos: 0 });

struct Ear {
    samples: VecDeque<i16>,
    /// Where the link's next sample is, in the source, in 1/65536.
    pos: u64,
}

/// The A2DP output got `frames` stereo frames at `rate`: the headset hears
/// them too while the SCO link is up.
pub fn played(samples: &[i16], frames: usize, rate: u32) {
    let Some(link) = SCO.lock().map(|l| l.rate()) else { return };
    if rate == 0 {
        return;
    }
    let step = (u64::from(rate) << 16) / u64::from(link);
    let mut e = EAR.lock();
    let mut pos = e.pos;
    while ((pos >> 16) as usize) < frames {
        let i = (pos >> 16) as usize * 2;
        let (l, r) = (samples.get(i).copied().unwrap_or(0), samples.get(i + 1).copied().unwrap_or(0));
        e.samples.push_back(((i32::from(l) + i32::from(r)) / 2) as i16);
        pos += step;
    }
    e.pos = pos - ((frames as u64) << 16);
    let max = link as usize;
    if e.samples.len() > max {
        let over = e.samples.len() - max;
        e.samples.drain(..over);
    }
}

/// A Synchronous Connection Complete event.
pub fn sco_complete(p: &[u8]) {
    if p.len() < 17 {
        return;
    }
    let handle = u16::from_le_bytes([p[1], p[2]]) & 0x0FFF;
    if p[0] != 0 {
        crate::warn!("bt", "HFP: no SCO link (status {:02x})", p[0]);
        SCO_FAILED.store(true, Ordering::Release);
        SCO_WAKE.notify_all();
        return;
    }
    let mut a = [0u8; 6];
    a.copy_from_slice(&p[3..9]);
    let acl = ST.lock().conns.iter().find(|c| c.addr == a).map(|c| c.handle).unwrap_or(0);
    let msbc = p[16] == AIR_TRANSPARENT;
    *RECEIVER.lock() = msbc.then(Receiver::default);
    *SCO.lock() = Some(Sco { handle, acl, msbc });
    MIC_IN.lock().clear();
    *EAR.lock() = Ear { samples: VecDeque::new(), pos: 0 };
    crate::info!("bt", "HFP: SCO link {handle:#x} open (air mode {})", p[16]);
    SCO_WAKE.notify_all();
    let gen = SCO_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    if crate::task::spawn("bt-sco", move || sender(gen)).is_none() {
        crate::warn!("bt", "HFP: no thread for the SCO link");
    }
}

static SCO_WAKE: WaitQueue = WaitQueue::new();
static SCO_FAILED: AtomicBool = AtomicBool::new(false);
/// Something records from the microphone.
static RECORDING: AtomicBool = AtomicBool::new(false);
/// Held by whoever opens or closes the link.
static SCO_TURN: Mutex<()> = Mutex::new(());
static SCO_GEN: AtomicU64 = AtomicU64::new(0);

/// A link went: if it was the SCO link, the sound stops.
pub fn sco_gone(handle: u16) {
    let mut s = SCO.lock();
    if s.is_some_and(|l| l.handle == handle) {
        *s = None;
        drop(s);
        SCO_GEN.fetch_add(1, Ordering::AcqRel);
        MIC_WAKE.signal();
        SCO_WAKE.notify_all();
        crate::info!("bt", "HFP: SCO link closed");
    }
}

/// SCO data from the controller.
pub fn sco_data(p: &[u8]) {
    if p.len() < 3 {
        return;
    }
    let handle = u16::from_le_bytes([p[0], p[1]]) & 0x0FFF;
    let Some(link) = SCO.lock().filter(|l| l.handle == handle) else { return };
    let n = (p[2] as usize).min(p.len() - 3);
    let data = &p[3..3 + n];
    let wide = WIDE_INPUT.load(Ordering::Acquire);
    let mut samples = Vec::new();
    if link.msbc {
        let mut r = RECEIVER.lock();
        let Some(r) = r.as_mut() else { return };
        r.push(data, &mut samples);
        // A headset that opened mSBC by itself on a narrow input.
        if !wide {
            samples = samples.iter().step_by(2).copied().collect();
        }
    } else {
        for b in data.chunks_exact(2) {
            let s = i16::from_le_bytes([b[0], b[1]]);
            samples.push(s);
            if wide {
                samples.push(s);
            }
        }
    }
    let mut m = MIC_IN.lock();
    m.extend(samples);
    let max = if wide { justsbc::msbc::RATE } else { RATE } as usize;
    if m.len() > max {
        let over = m.len() - max;
        m.drain(..over);
    }
    drop(m);
    MIC_WAKE.signal();
}

/// Sends what the headset hears, in real time, while the link is up.
fn sender(gen: u64) {
    let start = crate::time::uptime_ns();
    let mut sent: u64 = 0;
    let mut packets: u64 = 0;
    let mut msbc = justsbc::msbc::Sender::default();
    while SCO_GEN.load(Ordering::Acquire) == gen {
        let Some(l) = *SCO.lock() else { break };
        let due = (crate::time::uptime_ns() - start) * u64::from(l.rate()) / 1_000_000_000;
        // Samples in a packet, and its bytes.
        let (samples, len) = if l.msbc { (justsbc::msbc::SAMPLES, justsbc::msbc::PACKET) } else { (SCO_LEN / 2, SCO_LEN) };
        while sent + samples as u64 <= due {
            let mut pkt = Vec::with_capacity(3 + len);
            pkt.extend_from_slice(&l.handle.to_le_bytes());
            pkt.push(len as u8);
            let mut pcm = Vec::with_capacity(samples);
            let mut e = EAR.lock();
            pcm.extend((0..samples).map(|_| e.samples.pop_front().unwrap_or(0)));
            drop(e);
            if l.msbc {
                msbc.packet(&pcm, &mut pkt);
            } else {
                pkt.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
            }
            if super::send_sco(&pkt) != OK {
                break;
            }
            sent += samples as u64;
            packets += 1;
        }
        crate::task::sleep_ms(if l.msbc { 5 } else { 6 });
    }
    crate::info!("bt", "HFP: {packets} SCO packets sent");
}

fn open_sco() {
    if SCO.lock().is_some() {
        return;
    }
    let Some((acl, negotiation, msbc)) = SESSION.lock().as_ref().filter(|s| s.slc).map(|s| (s.handle, s.negotiation, s.msbc)) else {
        return;
    };
    if negotiation && msbc {
        if select(CODEC_MSBC) {
            if setup_sco(acl, &LINK_T2) || setup_sco(acl, &LINK_T1) {
                return;
            }
            crate::warn!("bt", "HFP: no wideband link, trying CVSD");
        } else {
            crate::warn!("bt", "HFP: the headset did not agree on mSBC, trying CVSD");
        }
        if !select(CODEC_CVSD) {
            if let Some(s) = SESSION.lock().as_mut() {
                s.codec = CODEC_CVSD;
            }
        }
    }
    setup_sco(acl, &LINK_CVSD);
}

/// The bytes of Setup and of Accept Synchronous Connection after the link's
/// handle or address: 8000 bytes a second each way, then the link's.
fn sco_params(l: &Link) -> Vec<u8> {
    let mut c = Vec::with_capacity(15);
    c.extend_from_slice(&8000u32.to_le_bytes());
    c.extend_from_slice(&8000u32.to_le_bytes());
    c.extend_from_slice(&l.latency.to_le_bytes());
    c.extend_from_slice(&l.voice.to_le_bytes());
    c.push(l.retransmission);
    c.extend_from_slice(&l.packets.to_le_bytes());
    c
}

/// Sets up a synchronous link on ACL link `acl`; whether it came.
fn setup_sco(acl: u16, l: &Link) -> bool {
    let mut c = Vec::from(acl.to_le_bytes());
    c.extend_from_slice(&sco_params(l));
    SCO_FAILED.store(false, Ordering::Release);
    if let Err(e) = super::command(0x0428, &c) {
        crate::warn!("bt", "HFP: SCO refused ({e:02x})");
        return false;
    }
    let came = SCO_WAKE.wait_for_timeout(5000, || {
        (SCO.lock().is_some() || SCO_FAILED.load(Ordering::Acquire)).then_some(())
    });
    if came.is_none() {
        crate::warn!("bt", "HFP: the SCO link did not come");
    }
    SCO.lock().is_some()
}

fn close_sco() {
    let Some(l) = *SCO.lock() else { return };
    let _ = super::command(0x0406, &[l.handle as u8, (l.handle >> 8) as u8, 0x13]);
}

/// The parameters to accept a SCO link the headset asks for (Accept
/// Synchronous Connection Request), after its address.
pub fn accept_params() -> Vec<u8> {
    let msbc = SESSION.lock().as_ref().is_some_and(|s| s.codec == CODEC_MSBC);
    // For CVSD every basic packet type.
    sco_params(if msbc { &LINK_T2 } else { &Link { packets: 0x003F, ..LINK_CVSD } })
}

// ----------------------------------------------------------------------------
// The microphone, as a sound input

struct Mic {
    desc: CaptureDesc,
    registered: AtomicBool,
}

// SAFETY: the descriptor's context is unused; the functions take no state
// from it.
unsafe impl Sync for Mic {}

static MIC: Mic = Mic::new(RATE);
static MIC_WIDE: Mic = Mic::new(justsbc::msbc::RATE);

const fn name() -> [u8; 40] {
    let mut n = [0u8; 40];
    let s = b"Bluetooth headset";
    let mut i = 0;
    while i < s.len() {
        n[i] = s[i];
        i += 1;
    }
    n
}

impl Mic {
    const fn new(rate: u32) -> Mic {
        Mic {
            desc: CaptureDesc { ctx: core::ptr::null_mut(), rate, channels: 1, capture: mic_capture, read: mic_read, name: name() },
            registered: AtomicBool::new(false),
        }
    }

    fn register(&'static self) {
        if !self.registered.swap(true, Ordering::AcqRel) {
            capture::register(capture::BLUETOOTH, &self.desc);
        }
    }
}

unsafe extern "C" fn mic_capture(_ctx: *mut c_void, on: u32) -> Status {
    // Opening the link waits for the controller: not in the capture thread.
    // One at a time, each doing what was asked last: a recording that stops
    // while its link is being negotiated must not leave it open.
    RECORDING.store(on != 0, Ordering::Release);
    let _ = crate::task::spawn("bt-sco-open", || {
        let _turn = SCO_TURN.lock();
        if RECORDING.load(Ordering::Acquire) { open_sco() } else { close_sco() }
    });
    OK
}

unsafe extern "C" fn mic_read(_ctx: *mut c_void, samples: *mut i16, frames: usize) -> Status {
    if MIC_IN.lock().is_empty() && SCO.lock().is_some() {
        MIC_WAKE.wait(Some(20));
    }
    let mut m = MIC_IN.lock();
    let n = frames.min(m.len());
    for i in 0..n {
        // SAFETY: the capture thread gives room for `frames` samples.
        unsafe { *samples.add(i) = m.pop_front().unwrap_or(0) };
    }
    n as Status
}
