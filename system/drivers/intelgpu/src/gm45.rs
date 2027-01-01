//! The screen of a GM45 laptop across sleep.
//!
//! This generation is not started by the driver: the screen stays as the
//! video BIOS set it up. Suspend to RAM takes that away, and most laptops'
//! firmware does not light the panel again on waking up. So before sleeping
//! the registers of the mode that is shown are read, the panel, the planes,
//! the pipes and the clocks are turned off in order, and on waking up the
//! same mode is written back and turned on in the opposite order.
//!
//! Registers and order follow Linux's i915_suspend.c, i915_ums.c and
//! intel_lvds.c (MIT licence, Copyright 2006-2013 Intel Corporation, Jesse
//! Barnes, Daniel Vetter, Eric Anholt), written again for justOS.
//! DisplayPort and SDVO chips need more than their registers written back:
//! with a monitor there the driver leaves the computer awake.

use crate::display::Io;
use alloc::vec::Vec;

pub const DEVICE: u16 = 0x2A42;
/// Crestline (GM965 / GL960 / GME965) primary display PCI IDs.
pub const CRESTLINE_GM965: u16 = 0x2A02;
pub const CRESTLINE_GME965: u16 = 0x2A12;
/// Where the register window ends and the global GTT's 32-bit entries start (GM45).
pub const GTT: u64 = 2 << 20;
/// Crestline (Gen4) maps MMIO registers in 0..512 KiB and GTT at 512 KiB.
pub const GTT_CRESTLINE: u64 = 512 << 10;

/// Whether `device` uses the Gen4/GM45 LVDS laptop sleep & native-panel path.
pub fn is_supported(device: u16) -> bool {
    matches!(device, DEVICE | CRESTLINE_GM965 | CRESTLINE_GME965)
}

/// Byte offset of the global GTT inside BAR0 for `device`.
pub fn gtt_offset(device: u16) -> u64 {
    match device {
        CRESTLINE_GM965 | CRESTLINE_GME965 => GTT_CRESTLINE,
        _ => GTT,
    }
}

const ON: u32 = 1 << 31;
/// PIPECONF: the pipe is running (read only).
const RUNNING: u32 = 1 << 30;

const FW_BLC_SELF: usize = 0x20E0;
const MI_ARB_STATE: usize = 0x20E4;
const DPLL: [usize; 2] = [0x6014, 0x6018];
const DPLL_MD: [usize; 2] = [0x601C, 0x6020];
/// FPA0, FPA1; pipe B's are 8 bytes further.
const FP: [usize; 2] = [0x6040, 0x6044];
/// Clock gating: display, render (two), memory.
const CLOCK_GATES: [usize; 4] = [0x6200, 0x6204, 0x6208, 0x6210];
const PALETTE: usize = 0xA000;
const PALETTE_STEP: usize = 0x800;
/// HTOTAL to VSYNC, PIPESRC, BCLRPAT; pipe B's are 0x1000 further, like
/// every pipe and plane register.
const TIMINGS: [usize; 8] = [0x60000, 0x60004, 0x60008, 0x6000C, 0x60010, 0x60014, 0x6001C, 0x60020];
const STEP: usize = 0x1000;
const ADPA: usize = 0x61100;
/// HDMI (or a chip on the SDVO bus) on ports B and C.
const HDMI: [usize; 2] = [0x61140, 0x61160];
const HDMI_ENCODING: u32 = 3 << 10;
const DP: [usize; 3] = [0x64100, 0x64200, 0x64300];
const LVDS: usize = 0x61180;
const PP_STATUS: usize = 0x61200;
const PP_CONTROL: usize = 0x61204;
/// Power-up and power-down delays, the reference divisor.
const PP_DELAYS: [usize; 3] = [0x61208, 0x6120C, 0x61210];
/// Lets the panel's and its clock's registers be written.
const UNLOCK: u32 = 0xABCD << 16;
const PP_TARGET_ON: u32 = 1;
/// The sequencer is at work.
const PP_SEQUENCE: u32 = 3 << 28;
const PFIT_CONTROL: usize = 0x61230;
const PFIT_RATIOS: usize = 0x61234;
const BLC_CTL2: usize = 0x61250;
const BLC_CTL: usize = 0x61254;
const BLC_HIST: usize = 0x61260;
/// The line of the frame the pipe is sending to the monitor.
const PIPEDSL: usize = 0x70000;
const PIPECONF: usize = 0x70008;
const DSPARB: usize = 0x70030;
const WATERMARKS: [usize; 3] = [0x70034, 0x70038, 0x7003C];
const CURCNTR: [usize; 2] = [0x70080, 0x700C0];
const CURBASE: [usize; 2] = [0x70084, 0x700C4];
const DSPCNTR: usize = 0x70180;
/// The linear offset, stride, position, size, tile offset.
const PLANE: [usize; 5] = [0x70184, 0x70188, 0x7018C, 0x70190, 0x701A4];
const DSPSURF: usize = 0x7019C;
const VGACNTRL: usize = 0x71400;

/// Written back before anything is turned on.
const COMMON: [usize; 9] = [
    CLOCK_GATES[0], CLOCK_GATES[1], CLOCK_GATES[2], CLOCK_GATES[3],
    DSPARB, WATERMARKS[0], WATERMARKS[1], WATERMARKS[2], FW_BLC_SELF,
];

/// The two pipes, with the offset of their registers.
fn pipes() -> [(usize, usize); 2] {
    [(0, 0), (1, STEP)]
}

/// Why the mode on the screen could not be brought back, if so.
pub fn check(io: &impl Io) -> Result<(), &'static str> {
    if io.rd(DPLL[0]) == u32::MAX {
        return Err("the registers read all ones");
    }
    if io.rd(VGACNTRL) & ON == 0 {
        return Err("the screen comes through the VGA plane");
    }
    if !pipes().iter().any(|&(p, o)| io.rd(DPLL[p]) & ON != 0 && io.rd(PIPECONF + o) & ON != 0) {
        return Err("no pipe is on");
    }
    if DP.iter().any(|&r| io.rd(r) & ON != 0) {
        return Err("a DisplayPort monitor is on");
    }
    if HDMI.iter().any(|&r| io.rd(r) & (ON | HDMI_ENCODING) == ON) {
        return Err("a monitor behind an SDVO chip is on");
    }
    if [ADPA, LVDS, HDMI[0], HDMI[1]].iter().all(|&r| io.rd(r) & ON == 0) {
        return Err("no output is on");
    }
    Ok(())
}

/// The registers of the mode on the screen.
pub struct Saved {
    regs: Vec<(usize, u32)>,
    palettes: [Vec<u32>; 2],
}

impl Saved {
    fn get(&self, r: usize) -> u32 {
        self.regs.iter().find(|&&(a, _)| a == r).map_or(0, |&(_, v)| v)
    }

    fn set(&mut self, r: usize, v: u32) {
        self.regs.iter_mut().filter(|(a, _)| *a == r).for_each(|x| x.1 = v);
    }

    fn put(&self, io: &impl Io, r: usize) {
        io.wr(r, self.get(r));
    }

    /// The registers that say what is on, for the journal.
    pub fn summary(&self) -> [u32; 8] {
        [DPLL[0], DPLL[1], PIPECONF, PIPECONF + STEP, LVDS, ADPA, PFIT_CONTROL, BLC_CTL].map(|r| self.get(r))
    }
}

pub fn save(io: &impl Io) -> Saved {
    let mut list: Vec<usize> = Vec::new();
    list.extend(COMMON);
    list.extend([MI_ARB_STATE, ADPA, HDMI[0], HDMI[1], LVDS, PP_CONTROL]);
    list.extend(PP_DELAYS);
    list.extend([PFIT_CONTROL, PFIT_RATIOS, BLC_CTL2, BLC_CTL, BLC_HIST, VGACNTRL]);
    for (p, o) in pipes() {
        list.extend([DPLL[p], DPLL_MD[p], FP[0] + p * 8, FP[1] + p * 8, CURCNTR[p], CURBASE[p]]);
        list.extend(TIMINGS.iter().map(|r| r + o));
        list.extend(PLANE.iter().map(|r| r + o));
        list.extend([PIPECONF + o, DSPCNTR + o, DSPSURF + o]);
    }
    let regs: Vec<(usize, u32)> = list.into_iter().map(|r| (r, io.rd(r))).collect();
    // The palette runs on the pipe's clock.
    let palettes = pipes().map(|(p, _)| {
        if io.rd(DPLL[p]) & ON == 0 {
            return Vec::new();
        }
        (0..256).map(|i| io.rd(PALETTE + p * PALETTE_STEP + i * 4)).collect()
    });
    Saved { regs, palettes }
}

/// The laptop's panel, when the firmware stretches a smaller picture on it:
/// the pipe runs at the panel's own timings and the scaler does the rest, so
/// a picture as large as the panel needs no other clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    /// The offset of the pipe's registers, and of its plane's.
    pipe: usize,
    pub width: u32,
    pub height: u32,
    /// What the firmware set: PIPESRC, scaler, stride, position, size,
    /// surface, linear offset.
    firmware: [u32; 7],
}

const PIPESRC: usize = TIMINGS[6];
const DSPCNTR_FORMAT: u32 = 0xF << 26;
const DSPCNTR_XRGB: u32 = 6 << 26;
const DSPCNTR_TILED: u32 = 1 << 10;
const PLANE_PIPE: u32 = 3 << 24;

/// The registers a picture's size is in, in the order of `Panel::firmware`.
fn picture(pipe: usize) -> [usize; 7] {
    [PIPESRC + pipe, PFIT_CONTROL, PLANE[1] + pipe, PLANE[2] + pipe, PLANE[3] + pipe, DSPSURF + pipe, PLANE[0] + pipe]
}

pub fn panel(io: &impl Io) -> Option<Panel> {
    let lvds = io.rd(LVDS);
    let p = (lvds >> 30 & 1) as usize;
    let pipe = p * STEP;
    let (plane, pfit) = (io.rd(DSPCNTR + pipe), io.rd(PFIT_CONTROL));
    let fits = lvds & ON != 0
        && io.rd(PIPECONF + pipe) & ON != 0
        && pfit & ON != 0
        && (pfit >> 29 & 3) as usize == p
        && plane & ON != 0
        && (plane & PLANE_PIPE) >> 24 == p as u32
        && plane & DSPCNTR_FORMAT == DSPCNTR_XRGB
        && plane & DSPCNTR_TILED == 0;
    if !fits {
        return None;
    }
    // Active pixels less one, in the lower half of HTOTAL and VTOTAL.
    let (width, height) = ((io.rd(TIMINGS[0] + pipe) & 0xFFF) + 1, (io.rd(TIMINGS[3] + pipe) & 0xFFF) + 1);
    let source = io.rd(PIPESRC + pipe);
    let shown = ((source >> 16 & 0xFFF) + 1, (source & 0xFFF) + 1);
    let larger = width >= shown.0 && height >= shown.1 && (width, height) != shown;
    (larger && width <= 2048 && height <= 1536).then(|| Panel { pipe, width, height, firmware: picture(pipe).map(|r| io.rd(r)) })
}

/// How many lines the panel still has to read before it is past rows `y` to
/// `y + height` of the picture; 0 when it is not reading them (or there is
/// no panel). A line lasts about 18 microseconds.
pub fn beam_left(io: &impl Io, y: u32, height: u32) -> u32 {
    let lvds = io.rd(LVDS);
    let pipe = (lvds >> 30 & 1) as usize * STEP;
    if lvds & ON == 0 || io.rd(PIPECONF + pipe) & ON == 0 {
        return 0;
    }
    // The scaler may stretch the picture over the panel's lines.
    let (lines, rows) = ((io.rd(TIMINGS[3] + pipe) & 0xFFF) + 1, (io.rd(PIPESRC + pipe) & 0xFFF) + 1);
    let line = |row: u32| row.min(rows) * lines / rows;
    let now = io.rd(PIPEDSL + pipe) & 0x1FFF;
    if (line(y)..line(y.saturating_add(height))).contains(&now) { line(y.saturating_add(height)) - now } else { 0 }
}

impl Panel {
    /// Bytes in a row of a picture as large as the panel.
    pub fn pitch(&self) -> u32 {
        (self.width * 4).next_multiple_of(64)
    }

    /// Whether the picture is as large as the panel now.
    pub fn is_native(&self, io: &impl Io) -> bool {
        io.rd(PIPESRC + self.pipe) == self.source()
    }

    /// Where the picture starts in the graphics memory.
    pub fn start(&self) -> u64 {
        u64::from(self.firmware[5]) + u64::from(self.firmware[6])
    }

    fn source(&self) -> u32 {
        (self.width - 1) << 16 | (self.height - 1)
    }

    /// Shows a picture as large as the panel, from the start of the surface
    /// the firmware chose, or the firmware's. The scaler changes only with
    /// the pipe off: the screen goes dark and comes back. `blank` runs in
    /// the dark and empties the picture's memory: its rows are laid out for
    /// the other size and would be seen as lines until the next drawing.
    /// On failure the mode there was is put back (the picture is blank).
    pub fn show(&self, io: &impl Io, native: bool, blank: impl FnOnce()) -> Result<(), &'static str> {
        let before = save(io);
        let mut s = save(io);
        let values = if native {
            [self.source(), 0, self.pitch(), 0, (self.height - 1) << 16 | (self.width - 1), self.firmware[5], self.firmware[6]]
        } else {
            self.firmware
        };
        for (r, v) in picture(self.pipe).into_iter().zip(values) {
            s.set(r, v);
        }
        off(io);
        blank();
        restore(io, &s).inspect_err(|_| {
            let _ = restore(io, &before);
        })
    }
}

/// Turns the panel, the planes, the pipes and their clocks off, in order.
/// False if something did not stop in time.
pub fn off(io: &impl Io) -> bool {
    let mut ok = true;
    io.wr(PP_CONTROL, io.rd(PP_CONTROL) & 0xFFFF & !PP_TARGET_ON | UNLOCK);
    if io.rd(LVDS) & ON != 0 || io.rd(PP_STATUS) & ON != 0 {
        ok &= io.wait(PP_STATUS, ON | PP_SEQUENCE, 0, 2_000_000);
    }
    for (p, o) in pipes() {
        io.wr(CURCNTR[p], 0);
        io.wr(CURBASE[p], 0);
        io.rmw(DSPCNTR + o, ON, 0);
        // The address written is what makes the plane follow.
        io.wr(DSPSURF + o, io.rd(DSPSURF + o));
    }
    io.us(40_000);
    for (p, o) in pipes() {
        if io.rd(PIPECONF + o) & ON != 0 {
            io.rmw(PIPECONF + o, ON, 0);
            ok &= io.wait(PIPECONF + o, RUNNING, 0, 100_000);
        }
        if io.rd(DPLL[p]) & ON != 0 {
            io.rmw(DPLL[p], ON, 0);
        }
    }
    for port in [LVDS, ADPA, HDMI[0], HDMI[1]] {
        if io.rd(port) & ON != 0 {
            io.rmw(port, ON, 0);
        }
    }
    io.us(1000);
    ok
}

/// Whether the firmware lit the screen itself while waking up.
pub fn lit(io: &impl Io) -> bool {
    pipes().iter().any(|&(p, o)| io.rd(DPLL[p]) & ON != 0 && io.rd(PIPECONF + o) & ON != 0)
}

/// Writes the mode back and turns it on, from whatever state the firmware
/// left. Err says what did not start; the rest is written all the same.
pub fn restore(io: &impl Io, s: &Saved) -> Result<(), &'static str> {
    let mut failed = Ok(());
    off(io);
    s.put(io, VGACNTRL);
    io.wr(PP_CONTROL, UNLOCK);
    for r in COMMON {
        s.put(io, r);
    }
    // The upper half says which bits of the lower are written.
    io.wr(MI_ARB_STATE, s.get(MI_ARB_STATE) | 0xFFFF_0000);

    for (p, o) in pipes() {
        let pll = s.get(DPLL[p]);
        io.wr(DPLL[p], pll & !ON);
        io.rd(DPLL[p]);
        io.us(150);
        for f in FP {
            s.put(io, f + p * 8);
        }
        // The panel's pins are on before their clock.
        let lvds = s.get(LVDS);
        if lvds & ON != 0 && (lvds >> 30 & 1) as usize == p {
            io.wr(LVDS, lvds);
            io.rd(LVDS);
        }
        if pll & ON != 0 {
            io.wr(DPLL[p], pll);
            io.rd(DPLL[p]);
            io.us(150);
            s.put(io, DPLL_MD[p]);
            // Again, now that it is warm, for it to settle.
            for _ in 0..3 {
                io.wr(DPLL[p], pll);
                io.rd(DPLL[p]);
                io.us(150);
            }
        }
        for r in TIMINGS {
            s.put(io, r + o);
        }
    }
    // Before the pipe that uses it.
    s.put(io, PFIT_RATIOS);
    s.put(io, PFIT_CONTROL);
    for (p, o) in pipes() {
        for r in PLANE {
            s.put(io, r + o);
        }
        if s.get(PIPECONF + o) & ON != 0 {
            io.wr(PIPECONF + o, s.get(PIPECONF + o) & !RUNNING);
            if !io.wait(PIPECONF + o, RUNNING, RUNNING, 100_000) {
                failed = Err("the pipe did not start");
            }
        }
        if s.get(DPLL[p]) & ON != 0 {
            for (i, &v) in s.palettes[p].iter().enumerate() {
                io.wr(PALETTE + p * PALETTE_STEP + i * 4, v);
            }
        }
        s.put(io, DSPCNTR + o);
        s.put(io, DSPSURF + o);
        s.put(io, CURCNTR[p]);
        s.put(io, CURBASE[p]);
    }
    io.us(40_000);
    for r in [ADPA, HDMI[0], HDMI[1]] {
        s.put(io, r);
    }
    for r in PP_DELAYS {
        s.put(io, r);
    }
    let panel = s.get(PP_CONTROL) & 0xFFFF;
    if s.get(LVDS) & ON != 0 && panel & PP_TARGET_ON != 0 {
        io.wr(PP_CONTROL, UNLOCK | panel);
        if !io.wait(PP_STATUS, ON | PP_SEQUENCE, ON, 2_000_000) {
            failed = Err("the panel did not turn on");
        }
    }
    for r in [BLC_CTL2, BLC_CTL, BLC_HIST] {
        s.put(io, r);
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;
    use std::collections::HashMap;

    /// A GM45 that obeys the rules the order is about, and complains.
    #[derive(Default)]
    struct Chip {
        regs: RefCell<HashMap<usize, u32>>,
        wrong: RefCell<Vec<String>>,
        dead_pipe: bool,
    }

    impl Chip {
        fn get(&self, r: usize) -> u32 {
            self.regs.borrow().get(&r).copied().unwrap_or(0)
        }
        fn set(&self, r: usize, v: u32) {
            self.regs.borrow_mut().insert(r, v);
        }
        fn expect(&self, ok: bool, what: &str) {
            if !ok {
                self.wrong.borrow_mut().push(what.into());
            }
        }
        /// What S3 leaves: nothing.
        fn cut_power(&self) {
            self.regs.borrow_mut().clear();
        }
    }

    impl Io for Chip {
        fn rd(&self, r: usize) -> u32 {
            if r == PP_STATUS {
                return if self.get(PP_CONTROL) & 1 != 0 { ON } else { 0 };
            }
            for (p, o) in pipes() {
                let palette = PALETTE + p * PALETTE_STEP;
                if (palette..palette + 1024).contains(&r) {
                    self.expect(self.get(DPLL[p]) & ON != 0, "palette read without a clock");
                }
                if r == PIPECONF + o {
                    let v = self.get(r) & !RUNNING;
                    return if v & ON != 0 && !self.dead_pipe { v | RUNNING } else { v };
                }
            }
            self.get(r)
        }
        fn wr(&self, r: usize, v: u32) {
            let locked = self.get(PP_CONTROL) >> 16 != 0xABCD;
            if r == LVDS || DPLL.contains(&r) || PP_DELAYS.contains(&r) {
                self.expect(!locked, "panel register written while locked");
            }
            for (p, o) in pipes() {
                let palette = PALETTE + p * PALETTE_STEP;
                if (palette..palette + 1024).contains(&r) {
                    self.expect(self.get(DPLL[p]) & ON != 0, "palette written without a clock");
                }
                let running = self.get(PIPECONF + o) & ON != 0;
                if r == PIPECONF + o && v & ON != 0 {
                    self.expect(self.get(DPLL[p]) & ON != 0, "pipe without a clock");
                    self.expect(self.get(TIMINGS[0] + o) != 0, "pipe without timings");
                }
                if r == DSPCNTR + o && v & ON != 0 {
                    self.expect(running, "plane without a pipe");
                }
                if r == DPLL[p] && v & ON == 0 && self.get(r) & ON != 0 {
                    self.expect(!running, "clock stopped under a pipe");
                }
                if r == DPLL[p] && v & ON != 0 && self.get(LVDS) >> 30 & 1 == p as u32 && p == 1 {
                    self.expect(self.get(LVDS) & ON != 0, "the panel's clock before its pins");
                }
                if r == PFIT_CONTROL && v & ON != 0 && v >> 29 & 3 == p as u32 {
                    self.expect(!running, "scaler changed under a pipe");
                }
            }
            if r == PP_CONTROL && v & 1 != 0 {
                self.expect(self.get(LVDS) & ON != 0 && lit(self), "panel power without a picture");
            }
            let status = if r == PIPECONF || r == PIPECONF + STEP { RUNNING } else { 0 };
            self.set(r, v & !status);
        }
        fn us(&self, _: u32) {}
    }

    /// 1024 x 768 stretched on a 1600 x 900 panel by pipe B.
    fn laptop() -> Chip {
        let c = Chip::default();
        for (i, r) in TIMINGS.iter().enumerate() {
            c.set(r + STEP, 0x0300_0100 + i as u32);
        }
        for (r, v) in [
            (VGACNTRL, ON | 0x2C4), (DPLL[1], 0x9801_6003), (DPLL_MD[1], 0x3), (FP[0] + 8, 0x2_1007), (FP[1] + 8, 0x2_1007),
            (LVDS, 0xC230_0300), (PIPECONF + STEP, ON), (DSPCNTR + STEP, 0xD900_0000), (PLANE[1] + STEP, 4096),
            (PFIT_CONTROL, 0xA000_0640), (PP_CONTROL, 1), (PP_DELAYS[0], 0x00C8_07D0), (PP_DELAYS[1], 0x01F4_07D0),
            (PP_DELAYS[2], 0x0004_1605), (BLC_CTL2, ON), (BLC_CTL, 0x1000_0800), (DSPARB, 0x1D9C), (WATERMARKS[0], 0x3F8F_0F0F),
        ] {
            c.set(r, v);
        }
        for i in 0..256 {
            c.set(PALETTE + PALETTE_STEP + i * 4, i as u32 * 0x1_0101);
        }
        c
    }

    /// The registers, but for the lock on the panel's.
    fn state(c: &Chip) -> Vec<(usize, u32)> {
        let mut v: Vec<(usize, u32)> = c.regs.borrow().iter().map(|(&r, &v)| (r, v)).filter(|&(r, v)| v != 0 && r != MI_ARB_STATE).collect();
        v.iter_mut().filter(|(r, _)| *r == PP_CONTROL).for_each(|(_, v)| *v &= 0xFFFF);
        v.sort_unstable();
        v
    }

    fn same(c: &Chip, before: &[(usize, u32)]) {
        let now = state(c);
        let odd: Vec<_> = now.iter().filter(|x| !before.contains(x)).chain(before.iter().filter(|x| !now.contains(x))).collect();
        assert!(odd.is_empty(), "{odd:x?}");
    }

    fn quiet(c: &Chip) {
        assert_eq!(c.wrong.borrow().as_slice(), &[] as &[String]);
    }

    #[test]
    fn a_picture_as_large_as_the_panel() {
        let c = laptop();
        assert_eq!(panel(&c), None);
        for (r, v) in [
            (TIMINGS[0], 1999 << 16 | 1599), (TIMINGS[3], 911 << 16 | 899), (PIPESRC, 1023 << 16 | 767),
            (PLANE[3], 767 << 16 | 1023),
        ] {
            c.set(r + STEP, v);
        }
        let before = state(&c);
        let p = panel(&c).unwrap();
        assert_eq!((p.width, p.height, p.pitch(), p.is_native(&c)), (1600, 900, 6400, false));
        // The picture is emptied once, where nobody sees it.
        let dark = core::cell::Cell::new(0);
        let blank = || {
            assert!(!lit(&c) && c.get(PP_CONTROL) & PP_TARGET_ON == 0 && c.get(DSPCNTR + STEP) & ON == 0);
            dark.set(dark.get() + 1);
        };
        p.show(&c, true, blank).unwrap();
        assert!(p.is_native(&c));
        assert_eq!((c.get(PFIT_CONTROL), c.get(PLANE[1] + STEP)), (0, 6400));
        assert_eq!(c.get(PLANE[3] + STEP), 899 << 16 | 1599);
        // Sleep brings it back as it is.
        let s = save(&c);
        off(&c);
        c.cut_power();
        restore(&c, &s).unwrap();
        assert!(p.is_native(&c));
        p.show(&c, false, blank).unwrap();
        assert_eq!(dark.get(), 2);
        same(&c, &before);
        quiet(&c);
    }

    #[test]
    fn the_mode_comes_back_after_power_was_cut() {
        let c = laptop();
        let before = state(&c);
        check(&c).unwrap();
        let s = save(&c);
        assert!(off(&c) && !lit(&c));
        c.cut_power();
        restore(&c, &s).unwrap();
        same(&c, &before);
        quiet(&c);
    }

    #[test]
    fn the_mode_comes_back_with_the_power_on() {
        let c = laptop();
        let before = state(&c);
        let s = save(&c);
        off(&c);
        restore(&c, &s).unwrap();
        same(&c, &before);
        // And over a mode the firmware set while waking up.
        c.cut_power();
        for (r, v) in [(DPLL[0], ON | 5), (TIMINGS[0], 9), (PIPECONF, ON), (DSPCNTR, ON), (ADPA, ON)] {
            c.set(r, v);
        }
        restore(&c, &s).unwrap();
        same(&c, &before);
        quiet(&c);
    }

    #[test]
    fn what_cannot_come_back_is_refused() {
        for (r, v, why) in [
            (VGACNTRL, 0, "the screen comes through the VGA plane"),
            (PIPECONF + STEP, 0, "no pipe is on"),
            (DP[1], ON, "a DisplayPort monitor is on"),
            (HDMI[0], ON, "a monitor behind an SDVO chip is on"),
            (LVDS, 0, "no output is on"),
            (DPLL[0], u32::MAX, "the registers read all ones"),
        ] {
            let c = laptop();
            c.set(r, v);
            assert_eq!(check(&c), Err(why));
        }
        let c = laptop();
        c.set(HDMI[0], ON | 2 << 10);
        assert_eq!(check(&c), Ok(()));
    }

    #[test]
    fn a_pipe_that_stays_still_is_told() {
        let mut c = laptop();
        let s = save(&c);
        off(&c);
        c.dead_pipe = true;
        assert_eq!(restore(&c, &s), Err("the pipe did not start"));
    }

    #[test]
    fn copies_wait_for_the_panel_to_pass() {
        let c = laptop();
        c.set(TIMINGS[3] + STEP, 911 << 16 | 899);
        c.set(PIPESRC + STEP, 1599 << 16 | 899);
        let left = |line: u32, y, h| {
            c.set(PIPEDSL + STEP, line);
            beam_left(&c, y, h)
        };
        assert_eq!([left(99, 700, 200), left(700, 700, 200), left(890, 700, 200), left(905, 700, 200)], [0, 200, 10, 0]);
        // 768 rows stretched over the 900 lines.
        c.set(PIPESRC + STEP, 1023 << 16 | 767);
        assert_eq!([left(449, 384, 384), left(450, 384, 384), left(899, 384, 9999)], [0, 450, 1]);
        c.set(LVDS, 0);
        assert_eq!(left(700, 0, 768), 0);
    }
}
