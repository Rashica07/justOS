//! 802.11n aggregation: several frames sent as one and acknowledged
//! together (A-MPDU, IEEE 802.11-2020 10.24-10.25). The two sides agree on a
//! *block acknowledgement* for each traffic class with ADDBA frames; the
//! receiver then puts back in order what arrived around a lost frame.

use crate::frame::{self, Header};
use alloc::vec::Vec;

/// Category of the block acknowledgement action frames.
pub const CATEGORY: u8 = 3;
pub const ADDBA_REQUEST: u8 = 0;
pub const ADDBA_RESPONSE: u8 = 1;
pub const DELBA: u8 = 2;
/// Status of a refused request.
pub const REFUSED: u16 = 37;
/// The most frames in a window (802.11n).
pub const WINDOW: u16 = 64;
/// How long a frame waits for the ones before it (ms).
pub const PATIENCE: u64 = 100;

/// What the card is told of an agreement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Agreement {
    /// For what we send rather than what we receive.
    pub tx: bool,
    /// Made, rather than ended.
    pub on: bool,
    pub tid: u8,
    /// The first sequence number of the window.
    pub ssn: u16,
    /// Frames in the window.
    pub size: u16,
}

/// The parameters of an agreement in ADDBA frames: A-MSDU allowed (bit 0),
/// immediate acknowledgement (1), traffic class (2-5), window (6-15).
fn parameters(tid: u8, size: u16, amsdu: bool) -> [u8; 2] {
    (amsdu as u16 | 1 << 1 | (tid as u16 & 15) << 2 | size << 6).to_le_bytes()
}

pub fn request(token: u8, tid: u8, size: u16, ssn: u16) -> [u8; 9] {
    let p = parameters(tid, size, false);
    let s = (ssn << 4).to_le_bytes();
    [CATEGORY, ADDBA_REQUEST, token, p[0], p[1], 0, 0, s[0], s[1]]
}

pub fn response(token: u8, status: u16, tid: u8, size: u16, amsdu: bool) -> [u8; 9] {
    let p = parameters(tid, size, amsdu);
    let s = status.to_le_bytes();
    [CATEGORY, ADDBA_RESPONSE, token, s[0], s[1], p[0], p[1], 0, 0]
}

/// A block acknowledgement action frame, read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Request {
        token: u8,
        tid: u8,
        size: u16,
        ssn: u16,
        amsdu: bool,
        immediate: bool,
    },
    Response {
        token: u8,
        status: u16,
        tid: u8,
        size: u16,
    },
    /// `initiator`: ended by the side that sends the data.
    End {
        tid: u8,
        initiator: bool,
    },
}

pub fn parse(b: &[u8]) -> Option<Action> {
    let w = |at: usize| Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]));
    if *b.first()? != CATEGORY {
        return None;
    }
    let tid = |p: u16| (p >> 2 & 15) as u8;
    match *b.get(1)? {
        ADDBA_REQUEST => {
            let (p, ssc) = (w(3)?, w(7)?);
            Some(Action::Request { token: b[2], tid: tid(p), size: p >> 6, ssn: ssc >> 4, amsdu: p & 1 != 0, immediate: p & 2 != 0 })
        }
        ADDBA_RESPONSE => {
            let (status, p) = (w(3)?, w(5)?);
            Some(Action::Response { token: b[2], status, tid: tid(p), size: p >> 6 })
        }
        DELBA => {
            let p = w(2)?;
            Some(Action::End { tid: (p >> 12) as u8, initiator: p & 1 << 11 != 0 })
        }
        _ => None,
    }
}

/// `a - b` on the 12-bit circle of sequence numbers.
fn ahead(a: u16, b: u16) -> u16 {
    a.wrapping_sub(b) & 0x0FFF
}

/// The frames received under an agreement, put back in order.
pub struct Reorder {
    /// The next frame to pass on.
    head: u16,
    size: u16,
    /// Frames waiting for `head`, at `sequence number % WINDOW` (which
    /// divides the 4096 numbers, as a smaller window may not).
    held: Vec<Option<(Header, Vec<u8>)>>,
    waiting: usize,
    /// When the wait for `head` ends.
    until: u64,
}

impl Reorder {
    pub fn new(ssn: u16, size: u16) -> Reorder {
        let size = size.clamp(1, WINDOW);
        Reorder { head: ssn & 0x0FFF, size, held: (0..WINDOW).map(|_| None).collect(), waiting: 0, until: 0 }
    }

    /// When [`Reorder::late`] has something to do.
    pub fn deadline(&self) -> Option<u64> {
        (self.waiting > 0).then_some(self.until)
    }

    fn step(&mut self, out: &mut Vec<(Header, Vec<u8>)>) {
        let at = (self.head % WINDOW) as usize;
        if let Some(f) = self.held[at].take() {
            self.waiting -= 1;
            out.push(f);
        }
        self.head = ahead(self.head, 0xFFF); // + 1
    }

    /// Passes on what follows without a gap.
    fn run(&mut self, now: u64, out: &mut Vec<(Header, Vec<u8>)>) {
        while self.waiting > 0 && self.held[(self.head % WINDOW) as usize].is_some() {
            self.step(out);
        }
        self.until = now + PATIENCE;
    }

    /// A frame arrived: what can be passed on now, in order.
    pub fn push(&mut self, h: &Header, f: &[u8], now: u64) -> Vec<(Header, Vec<u8>)> {
        let mut out = Vec::new();
        let d = ahead(h.seq, self.head);
        if d >= 0x800 {
            return out; // before the window: had already, or given up
        }
        if d == 0 {
            // The usual case: nothing to keep.
            self.head = ahead(self.head, 0xFFF);
            out.push((*h, f.to_vec()));
            self.run(now, &mut out);
            return out;
        }
        if d >= self.size {
            // The sender gave up on the first ones: the window moves.
            let head = ahead(h.seq, self.size - 1);
            while self.head != head && self.waiting > 0 {
                self.step(&mut out);
            }
            self.head = head;
            self.run(now, &mut out);
        }
        if h.seq == self.head {
            self.head = ahead(self.head, 0xFFF);
            out.push((*h, f.to_vec()));
            self.run(now, &mut out);
            return out;
        }
        let at = (h.seq % WINDOW) as usize;
        if self.held[at].is_none() {
            if self.waiting == 0 {
                self.until = now + PATIENCE;
            }
            self.held[at] = Some((*h, f.to_vec()));
            self.waiting += 1;
        }
        out
    }

    /// The missing frame is not coming: goes on without it.
    pub fn late(&mut self, now: u64) -> Vec<(Header, Vec<u8>)> {
        let mut out = Vec::new();
        if self.waiting > 0 && now >= self.until {
            while self.held[(self.head % WINDOW) as usize].is_none() {
                self.step(&mut out);
            }
            self.run(now, &mut out);
        }
        out
    }

    /// The agreement ended: all that waited.
    pub fn end(mut self) -> Vec<(Header, Vec<u8>)> {
        let mut out = Vec::new();
        while self.waiting > 0 {
            self.step(&mut out);
        }
        out
    }
}

/// Is `h` the kind of frame an agreement covers?
pub fn covers(h: &Header) -> bool {
    h.qos.is_some() && h.kind == frame::QOS_DATA && h.addr1[0] & 1 == 0
}
