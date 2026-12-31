//! Synaptics PS/2 TouchPad 6-byte absolute-mode packet decoder and gesture
//! tracker (two-finger vertical/horizontal scroll, right-edge scroll, and
//! high-resolution pointer motion).

/// Decoded Synaptics 6-byte absolute packet (W-mode enabled).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet {
    pub x: u16,
    pub y: u16,
    pub z: u8,
    pub w: u8,
    pub left: bool,
    pub right: bool,
}

/// Output actions produced for one decoded Synaptics packet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub dx: i32,
    pub dy: i32,
    pub wheel: i32,
    pub hwheel: i32,
    pub buttons: u8,
}

/// Checks Synaptics 6-byte absolute packet sync bits (byte 0 & byte 3).
pub fn is_valid_sync(p: &[u8; 6]) -> bool {
    (p[0] & 0xC8) == 0x80 && (p[3] & 0xC8) == 0xC0
}

/// Decodes a validated 6-byte Synaptics absolute W-mode packet.
pub fn decode(p: &[u8; 6]) -> Option<Packet> {
    if !is_valid_sync(p) {
        return None;
    }
    let x = ((u16::from(p[3] & 0x10)) << 8) | ((u16::from(p[1] & 0x0F)) << 8) | u16::from(p[4]);
    let y = ((u16::from(p[3] & 0x20)) << 7) | ((u16::from(p[1] & 0xF0)) << 4) | u16::from(p[5]);
    let z = p[2];
    let w = ((p[0] & 0x30) >> 2) | ((p[0] & 0x04) >> 1) | ((p[3] & 0x04) >> 2);
    // Pads that are one button report it as the middle one: the difference
    // between the two copies of the bit.
    let left = (p[0] | (p[0] ^ p[3])) & 0x01 != 0;
    let right = (p[0] & 0x02) != 0;
    Some(Packet { x, y, z, w, left, right })
}

const TOUCH_ON_Z: u8 = 30;
const TOUCH_OFF_Z: u8 = 20;
const RIGHT_EDGE_X: u16 = 4900;
const MAX_DELTA: i32 = 800;
const MOVE_DIV: i32 = 12;
const SCROLL_STEP: i32 = 140;
/// A tap: at most this many packets (80 a second) and this much movement.
const TAP_PACKETS: u32 = 16;
const TAP_TRAVEL: i32 = 160;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Idle,
    Move,
    EdgeScroll,
    TwoFingerScroll,
}

/// Stateful motion and scroll tracker for Synaptics absolute coordinates.
pub struct Tracker {
    mode: Mode,
    last_x: u16,
    last_y: u16,
    rem_x: i32,
    rem_y: i32,
    scroll_y: i32,
    scroll_x: i32,
    /// Packets since the finger landed, and how far it went.
    packets: u32,
    travel: i32,
    pub w_mode: bool,
}

impl Tracker {
    pub const fn new() -> Self {
        Self {
            mode: Mode::Idle,
            last_x: 0,
            last_y: 0,
            rem_x: 0,
            rem_y: 0,
            scroll_y: 0,
            scroll_x: 0,
            packets: 0,
            travel: 0,
            w_mode: true,
        }
    }

    pub fn reset(&mut self) {
        self.mode = Mode::Idle;
        self.rem_x = 0;
        self.rem_y = 0;
        self.scroll_y = 0;
        self.scroll_x = 0;
    }

    pub fn feed(&mut self, pkt: Packet) -> Output {
        let mut out = Output {
            buttons: u8::from(pkt.left) | (u8::from(pkt.right) << 1),
            ..Output::default()
        };

        let touching = if self.mode == Mode::Idle { pkt.z >= TOUCH_ON_Z } else { pkt.z >= TOUCH_OFF_Z };
        if !touching || (pkt.x == 0 && pkt.y == 0) {
            // In this mode the pad leaves the tap to us. The button goes up
            // with the next packet: they go on for a second.
            if self.mode == Mode::Move && self.packets <= TAP_PACKETS && self.travel < TAP_TRAVEL {
                out.buttons |= 1;
            }
            self.reset();
            return out;
        }

        // Palm rejection when W-mode reports very wide contact at high pressure.
        if self.w_mode && pkt.w >= 11 && pkt.z > 110 {
            self.reset();
            return out;
        }

        let two_fingers = self.w_mode && pkt.w == 0;
        if self.mode == Mode::Idle {
            self.last_x = pkt.x;
            self.last_y = pkt.y;
            self.rem_x = 0;
            self.rem_y = 0;
            self.scroll_x = 0;
            self.scroll_y = 0;
            self.packets = 0;
            self.travel = 0;
            self.mode = if two_fingers {
                Mode::TwoFingerScroll
            } else if pkt.x >= RIGHT_EDGE_X {
                Mode::EdgeScroll
            } else {
                Mode::Move
            };
            return out;
        }

        self.packets = self.packets.saturating_add(1);
        if two_fingers || pkt.left || pkt.right {
            self.travel = TAP_TRAVEL; // no tap any more
        }

        // Switch seamlessly into two-finger scroll if a second finger lands.
        if two_fingers && self.mode != Mode::TwoFingerScroll {
            self.mode = Mode::TwoFingerScroll;
            self.last_x = pkt.x;
            self.last_y = pkt.y;
            self.scroll_x = 0;
            self.scroll_y = 0;
            return out;
        }
        if !two_fingers && self.mode == Mode::TwoFingerScroll {
            // Second finger lifted: wait cleanly until the next anchor.
            self.mode = Mode::Move;
            self.last_x = pkt.x;
            self.last_y = pkt.y;
            return out;
        }

        let raw_dx = i32::from(pkt.x) - i32::from(self.last_x);
        let raw_dy = i32::from(pkt.y) - i32::from(self.last_y);
        self.last_x = pkt.x;
        self.last_y = pkt.y;
        self.travel = self.travel.saturating_add(raw_dx.abs() + raw_dy.abs());

        if raw_dx.abs() > MAX_DELTA || raw_dy.abs() > MAX_DELTA {
            return out;
        }

        match self.mode {
            Mode::Move => {
                self.rem_x += raw_dx;
                self.rem_y += raw_dy;
                let dx = self.rem_x / MOVE_DIV;
                let dy = self.rem_y / MOVE_DIV;
                self.rem_x -= dx * MOVE_DIV;
                self.rem_y -= dy * MOVE_DIV;
                out.dx = dx;
                // Synaptics Y increases upward; screen Y increases downward.
                out.dy = -dy;
            }
            Mode::EdgeScroll => {
                // Moving finger down (raw_dy < 0) scrolls down (positive wheel).
                self.scroll_y += -raw_dy;
                let notches = self.scroll_y / SCROLL_STEP;
                self.scroll_y -= notches * SCROLL_STEP;
                out.wheel = notches;
            }
            Mode::TwoFingerScroll => {
                self.scroll_y += -raw_dy;
                let v = self.scroll_y / SCROLL_STEP;
                self.scroll_y -= v * SCROLL_STEP;
                out.wheel = v;

                self.scroll_x += raw_dx;
                let h = self.scroll_x / SCROLL_STEP;
                self.scroll_x -= h * SCROLL_STEP;
                out.hwheel = h;
            }
            Mode::Idle => {}
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(x: u16, y: u16, z: u8, w: u8, left: bool, right: bool) -> [u8; 6] {
        let b0 = 0x80
            | ((w & 0x0C) << 2)
            | ((w & 0x02) << 1)
            | u8::from(left)
            | (u8::from(right) << 1);
        let b1 = ((y >> 4) as u8 & 0xF0) | ((x >> 8) as u8 & 0x0F);
        let b2 = z;
        let b3 = 0xC0 | ((y >> 7) as u8 & 0x20) | ((x >> 8) as u8 & 0x10) | ((w & 0x01) << 2) | u8::from(left) | (u8::from(right) << 1);
        let b4 = (x & 0xFF) as u8;
        let b5 = (y & 0xFF) as u8;
        [b0, b1, b2, b3, b4, b5]
    }

    #[test]
    fn decode_round_trip() {
        let raw = encode(3210, 2750, 64, 5, true, false);
        let pkt = decode(&raw).expect("valid sync");
        assert_eq!(pkt, Packet { x: 3210, y: 2750, z: 64, w: 5, left: true, right: false });
    }

    #[test]
    fn single_finger_move_and_two_finger_scroll() {
        let mut tr = Tracker::new();
        // Single finger lands at (3000, 3000)
        let o0 = tr.feed(decode(&encode(3000, 3000, 50, 4, false, false)).unwrap());
        assert_eq!((o0.dx, o0.dy, o0.wheel), (0, 0, 0));
        // Moves right +120, up +60 -> screen dx=+10, dy=-5
        let o1 = tr.feed(decode(&encode(3120, 3060, 50, 4, false, false)).unwrap());
        assert_eq!((o1.dx, o1.dy), (10, -5));
        // Two fingers (w=0) land and swipe down (-280) and right (+280)
        let _ = tr.feed(decode(&encode(3000, 3000, 50, 0, false, false)).unwrap());
        let o2 = tr.feed(decode(&encode(3280, 2720, 50, 0, false, false)).unwrap());
        assert_eq!((o2.wheel, o2.hwheel), (2, 2));
    }

    #[test]
    fn right_edge_scroll() {
        let mut tr = Tracker::new();
        let _ = tr.feed(decode(&encode(5100, 3500, 55, 4, false, false)).unwrap());
        let o = tr.feed(decode(&encode(5100, 3200, 55, 4, false, false)).unwrap());
        assert_eq!((o.dx, o.dy, o.wheel), (0, 0, 2));
    }

    #[test]
    fn a_short_touch_is_a_click() {
        let touch = |tr: &mut Tracker, packets: usize, step: u16| {
            for i in 0..packets as u16 {
                tr.feed(decode(&encode(3000 + i * step, 3000, 50, 4, false, false)).unwrap());
            }
            let up = decode(&encode(0, 0, 0, 4, false, false)).unwrap();
            (tr.feed(up).buttons, tr.feed(up).buttons)
        };
        let mut tr = Tracker::new();
        assert_eq!(touch(&mut tr, 8, 1), (1, 0)); // pressed, then up
        assert_eq!(touch(&mut tr, 40, 1), (0, 0)); // rested
        assert_eq!(touch(&mut tr, 8, 60), (0, 0)); // moved
    }

    #[test]
    fn a_pad_that_is_a_button_clicks() {
        let mut raw = encode(3000, 3000, 50, 4, false, false);
        raw[3] |= 1;
        assert!(decode(&raw).unwrap().left);
    }
}
