//! A serial output resource ("SOR"): the block that turns a head's pixels
//! into HDMI, DVI or DisplayPort. Volta and later, from nouveau's
//! `nvkm/engine/disp/{gm200,gv100,tu102,ga102}.c` (MIT licensed).

use crate::regs::{Chip, Regs};
use crate::vbios::{Drive, Output};

/// How a SOR sends, as the display engine numbers it.
pub const TMDS_A: u8 = 1;
pub const TMDS_B: u8 = 2;
pub const TMDS_DUAL: u8 = 5;
pub const DP_A: u8 = 8;
pub const DP_B: u8 = 9;

/// The links a protocol uses: 1 A, 2 B, 3 both.
pub fn link_of(proto: u8) -> u8 {
    match proto {
        TMDS_B | DP_B => 2,
        TMDS_DUAL => 3,
        _ => 1,
    }
}

pub struct Sor<'a, R: Regs> {
    pub r: &'a R,
    pub chip: Chip,
    pub id: u8,
    pub link: u8,
}

impl<R: Regs> Sor<'_, R> {
    fn at(&self) -> u32 {
        self.id as u32 * 0x800
    }
    fn link_at(&self) -> u32 {
        self.at() + if self.link == 2 { 0x80 } else { 0 }
    }

    /// Powers the SOR up; it stays so.
    pub fn power(&self) -> bool {
        let r = self.r;
        r.wait(0x61_c004 + self.at(), 0x8000_0000, 0, 2000)
            && {
                r.mask(0x61_c004 + self.at(), 0x8000_0001, 0x8000_0001);
                r.wait(0x61_c004 + self.at(), 0x8000_0000, 0, 2000)
            }
            && r.wait(0x61_c030 + self.at(), 0x1000_0000, 0, 2000)
    }

    /// The clock divider; `tmds` for HDMI and DVI.
    pub fn clock(&self, tmds: bool, high_speed: bool) {
        let r = self.r;
        let high_speed = tmds && high_speed;
        if self.chip.0 >= 0x172 {
            r.wr(0xec08 + self.id as u32 * 0x10, 0);
            r.wr(0xec04 + self.id as u32 * 0x10, high_speed as u32);
            return;
        }
        if tmds {
            r.mask(0x61_2300 + self.at(), 0x7c_0000, if high_speed { 0x14 } else { 0x0a } << 18);
        }
        let dual = self.link == 3;
        r.mask(0x61_2300 + self.at(), 0x707, ((dual || high_speed) as u32) << 8 | dual as u32);
    }

    /// The link rate (in 270 MB/s units) and lanes.
    pub fn dp_links(&self, bw: u8, lanes: u8, enhanced: bool) -> bool {
        let r = self.r;
        let mut control = ((1u32 << lanes) - 1) << 16;
        if enhanced {
            control |= 0x4000;
        }
        if self.chip.turing() {
            let clock = if self.chip.0 >= 0x172 {
                match bw {
                    0x06 => 0,
                    0x0a => 0x4_0000,
                    0x14 => 0x8_0000,
                    0x1e => 0xc_0000,
                    0x08 => 0x10_0000,
                    0x09 => 0x14_0000,
                    0x0c => 0x18_0000,
                    0x10 => 0x1c_0000,
                    _ => return false,
                }
            } else {
                (bw as u32) << 18
            };
            r.mask(0x61_2300 + self.at(), 0x7c_0000, clock);
            r.delay_us(40_000);
            r.mask(0x61_2300 + self.at(), 0x3_0000, 0x1_0000);
            r.mask(0x61_c10c + self.link_at(), 3, 1);
        } else {
            r.mask(0x61_2300 + self.at(), 0x7c_0000, (bw as u32) << 18);
        }
        r.mask(0x61_c10c + self.link_at(), 0x401f_4000, control);
        true
    }

    /// Powers `lanes` lanes, or none.
    pub fn dp_power(&self, lanes: u8) -> bool {
        let r = self.r;
        r.mask(0x61_c130 + self.link_at(), 0xf, (1 << lanes) - 1);
        r.mask(0x61_c034 + self.at(), 0x8000_0000, 0x8000_0000);
        r.wait(0x61_c034 + self.at(), 0x8000_0000, 0, 2000)
    }

    pub fn dp_pattern(&self, pattern: u8) {
        let v = match pattern {
            0 => 0x1010_1010,
            1 => 0x0101_0101,
            2 => 0x0202_0202,
            3 => 0x0303_0303,
            _ => 0x1b1b_1b1b,
        };
        let reg = if self.link & 1 != 0 { 0x61_c110 } else { 0x61_c12c };
        self.r.mask(reg + self.at(), 0x1f1f_1f1f, v);
    }

    pub fn dp_drive(&self, lane: u8, d: &Drive) {
        let (r, at, by) = (self.r, self.link_at(), lane as u32 * 8);
        let byte = |reg: u32, v: u8| {
            r.mask(reg + at, 0xff << by, (v as u32) << by);
        };
        byte(0x61_c118, d.dc);
        byte(0x61_c120, d.pe);
        let pull = (d.tx as u32 & 0xf) << 8;
        if lane == 0 || r.rd(0x61_c130 + at) & 0xf00 < pull {
            r.mask(0x61_c130 + at, 0xf00, pull);
        }
        byte(0x61_c13c, d.pc);
    }

    /// HDMI 2.0: scrambling and the four times slower clock.
    pub fn scdc(&self, high_speed: bool, scramble: bool) {
        self.r.mask(0x61_c5bc + self.at(), 3, (high_speed as u32) << 1 | scramble as u32);
    }
}

/// Connects an output's pads to a SOR, or to none.
pub fn route<R: Regs>(r: &R, out: &Output, sor: Option<(u8, u8)>) {
    let pads = out.or.trailing_zeros() * 0x100;
    let mut v = sor.map_or(0, |(id, link)| ((link == 2) as u32) << 4 | (id as u32 + 1));
    for half in 0..2 {
        if out.link & 1 << half != 0 {
            r.mask(0x61_2308 + pads + half * 0x80, 0x1f, v);
            if sor.is_some() {
                v += 0x10;
            }
        }
    }
}

/// The SOR an output's pads are connected to, and its link.
pub fn routed<R: Regs>(r: &R, out: &Output) -> Option<(u8, u8)> {
    let half = out.link.trailing_zeros().min(1);
    let v = r.rd(0x61_2308 + out.or.trailing_zeros() * 0x100 + half * 0x80);
    let id = (v & 0xf) as u8;
    (id != 0).then(|| (id - 1, if v & 0x10 != 0 { 2 } else { 1 }))
}

/// Stops the HDMI extras of a head.
pub fn hdmi_off<R: Regs>(r: &R, head: u8) {
    r.mask(0x61_65c0 + head as u32 * 0x800, 0x4000_0000, 0);
    for reg in [0x6f_0100, 0x6f_00c0, 0x6f_0000] {
        r.mask(reg + head as u32 * 0x400, 1, 0);
    }
}

/// The picture's description for the monitor (an "AVI infoframe"): plain
/// RGB, the full range named if the monitor lets itself be told.
fn picture_frame(selectable_range: bool) -> [u8; 14] {
    let mut b = [0u8; 14];
    b[1] = 0x10;
    b[2] = 8;
    b[3] = if selectable_range { 2 << 2 } else { 0 };
    let head = 0x82u8 + 2 + 13;
    b[0] = b.iter().fold(head, |s, v| s.wrapping_add(*v)).wrapping_neg();
    b
}

/// Makes a head's output HDMI and not only DVI.
pub fn hdmi_on<R: Regs>(r: &R, head: u8, t: &crate::monitor::Timing, selectable_range: bool) {
    let (frames, at) = (head as u32 * 0x400, head as u32 * 0x800);
    let f = picture_frame(selectable_range);
    let word = |i: usize| u32::from_le_bytes([0, 1, 2, 3].map(|n| f.get(i + n).copied().unwrap_or(0)));
    r.mask(0x6f_0000 + frames, 1, 0);
    r.wr(0x6f_0008 + frames, 0x82 | 2 << 8 | 13 << 16);
    r.wr(0x6f_000c + frames, word(0));
    r.wr(0x6f_0010 + frames, word(4) & 0xff_ffff);
    r.wr(0x6f_0014 + frames, word(7));
    r.wr(0x6f_0018 + frames, word(11) & 0xff_ffff);
    r.mask(0x6f_0000 + frames, 1, 1);
    r.mask(0x6f_0100 + frames, 0x1_0001, 0);
    // The "general control" packet, and audio's clock made by the hardware.
    r.mask(0x6f_00c0 + frames, 1, 0);
    r.wr(0x6f_00cc + frames, 0x10);
    r.mask(0x6f_00c0 + frames, 1, 1);
    r.wr(0x6f_0080 + frames, 0x8200_0000);
    let packets = (t.h[3] - t.h[0]).saturating_sub(56 + 18) / 32;
    r.mask(0x61_65c0 + at, 0x401f_007f, 0x4000_0000 | packets.min(31) << 16 | 56);
}
