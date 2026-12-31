//! The VGA connector of a Broadwell desktop. The digital-to-analog converter
//! sits in the south bridge (Lynx Point or Wildcat Point): DDI E carries the
//! picture there over a two-lane link, FDI, and the bridge makes the pixel
//! clock and the timings again.
//!
//! After the Linux i915 driver (MIT licensed): intel_crt.c, intel_fdi.c
//! (hsw_*), intel_pch_display.c (lpt_*), intel_pch_refclk.c, intel_sbi.c.

use super::*;

pub(super) const DDI: u8 = 4;
/// Its pins on the south bridge: DDC, and hot-plug in SDEISR's numbering.
pub(super) const DDC: u8 = 2;
pub(super) const HPD: u32 = 1 << 19;
/// FDI runs at 2.7 GHz.
const FDI_KHZ: u32 = 270_000;

const SPLL_CTL: usize = 0x4_6020;
/// PORT_CLK_SEL: that PLL.
const SPLL: u8 = 3;
const FUSE_STRAP: usize = 0x4_2014;
const SFUSE_STRAP: usize = 0xC_2014;
const BUF: usize = DDI_BUF_CTL + DDI as usize * 0x100;
const TP_CTL: usize = DP_TP_CTL + DDI as usize * 0x100;
const TP_STATUS: usize = TP_CTL + 4;

// The converter.
const ADPA: usize = 0xE_1100;
const ADPA_TRIGGER: u32 = 1 << 16;
const ADPA_MONITOR: u32 = 3 << 24;
/// Looks for a monitor by itself: a 10 ms warm-up, every 4 s, half scale.
const ADPA_HOTPLUG: u32 = 1 << 23 | 1 << 22 | 1 << 21 | 1 << 20 | 1 << 18;
const ADPA_NO_SYNC: u32 = 1 << 10 | 1 << 11;

// The south bridge's end of the link, and its transcoder.
const RX_CTL: usize = 0xF_000C;
const RX_MISC: usize = 0xF_0010;
const RX_TUSIZE: usize = 0xF_0030;
const RX_PLL: u32 = 1 << 13;
const RX_PCDCLK: u32 = 1 << 4;
/// How the board wires the lanes: the firmware's word.
const RX_BOARD: u32 = 1 << 16 | 1 << 15;
const RX_LANES_DOWN: u32 = 2 << 26 | 2 << 24;
const PCH_CONF: usize = 0xF_0008;
const PCH_TIMINGS: usize = 0xE_0000;
const PCH_CHICKEN1: usize = 0xF_0060;
const PCH_CHICKEN2: usize = 0xF_0064;
const SOUTH_CHICKEN2: usize = 0xC_2004;
const PIXCLK_GATE: usize = 0xC_6020;

// The bridge's sideband registers: the clocks', and the PHY's.
const SBI_ADDR: usize = 0xC_6000;
const SBI_DATA: usize = 0xC_6004;
const SBI_CTL: usize = 0xC_6008;
const ICLK: u32 = 6 << 8;
const MPHY: u32 = 1 << 16 | 2 << 8;
const SSCDIVINTPHASE: u32 = 0x200;
const SSCDITHPHASE: u32 = 0x204;
const SSCCTL: u32 = 0x20C;
const SSCDIVINTPHASE6: u32 = 0x600;
const SSCCTL6: u32 = 0x60C;
const SSCAUXDIV6: u32 = 0x610;
const DBUFF0: u32 = 0x2A00;

/// The link's voltage levels.
const LEVELS: [(u32, u32); 9] = [
    (0x00FF_FFFF, 0x0001_000E),
    (0x00D7_5FFF, 0x0004_000A),
    (0x00C3_0FFF, 0x0007_0006),
    (0x00AA_AFFF, 0x000C_0000),
    (0x00FF_FFFF, 0x0004_000A),
    (0x00D7_5FFF, 0x0009_0004),
    (0x00C3_0FFF, 0x000C_0000),
    (0x00FF_FFFF, 0x0007_0006),
    (0x00D7_5FFF, 0x000C_0000),
];

/// The PHY's settings: register, bits to clear, bits to set.
const PHY: [(u32, u32, u32); 15] = [
    (0x8008, 0xFF << 24, 0x12 << 24),
    (0x2008, 0, 1 << 11),
    (0x2108, 0, 1 << 11),
    (0x206C, 0, 1 << 24 | 1 << 21 | 1 << 18),
    (0x216C, 0, 1 << 24 | 1 << 21 | 1 << 18),
    (0x2080, 7 << 13, 5 << 13),
    (0x2180, 7 << 13, 5 << 13),
    (0x208C, 0xFF, 0x1C),
    (0x218C, 0xFF, 0x1C),
    (0x2098, 0xFF << 16, 0x1C << 16),
    (0x2198, 0xFF << 16, 0x1C << 16),
    (0x20C4, 0, 1 << 27),
    (0x21C4, 0, 1 << 27),
    (0x20EC, 0xF << 28, 4 << 28),
    (0x21EC, 0xF << 28, 4 << 28),
];

/// Lanes for a pixel clock: 24 bits a pixel and 5 % for the clock's wobble.
/// None: more than the link's two.
pub(super) fn lanes(clock_khz: u32) -> Option<u32> {
    let lanes = (clock_khz as u64 * 24 * 21 / 20).div_ceil(FDI_KHZ as u64 * 8) as u32;
    (lanes <= 2).then_some(lanes)
}

/// The bridge's pixel clock, from 172.8 GHz: the divider in 64ths, and what
/// comes out in kHz. From 21 MHz up the divider before it is not needed.
fn pixel_clock(clock_khz: u32) -> Option<(u32, u32)> {
    const ROOT: u32 = 172_800_000;
    let steps = (ROOT + clock_khz / 2).checked_div(clock_khz)?;
    (128..=(0x7F + 2) * 64 + 63).contains(&steps).then(|| (steps, (ROOT + steps / 2) / steps))
}

impl<I: Io> Display<I> {
    /// The board has the connector: not on a laptop's bridge, by the straps,
    /// with DDI A leaving two lanes to E, and in the firmware's table.
    pub(super) fn vga_present(&self, gen: Gen) -> bool {
        gen == Gen::Bdw
            && self.chip.pch == Some(Pch::Lpt)
            && self.chip.vga
            && self.io.rd(SFUSE_STRAP) & 1 << 6 == 0
            && self.io.rd(DDI_BUF_CTL) & 1 << 4 == 0
    }

    /// Starts the search for a monitor and has the first answer now.
    pub(super) fn vga_watch(&self) {
        let io = &self.io;
        io.rmw(ADPA, 0x3FF << 16, ADPA_HOTPLUG);
        let old = io.rd(ADPA);
        io.wr(ADPA, old & !ON | ADPA_TRIGGER);
        io.wait(ADPA, ADPA_TRIGGER, 0, 1_000_000);
        io.wr(ADPA, old);
    }

    /// A monitor's 75 ohms load the converter.
    pub(super) fn vga_live(&self) -> bool {
        self.io.rd(ADPA) & ADPA_MONITOR != 0
    }

    pub(super) fn vga_probe(&mut self, port: usize) {
        let mut m = self.edid(|d, b| d.edid_gmbus(DDC, b)).unwrap_or_else(Monitor::unknown);
        // The cable carries no sound.
        m.eld.clear();
        let t = m.preferred();
        self.note(format!("VGA: monitor, {}x{} at {} Hz ({} timings)", t.width(), t.height(), t.refresh(), m.timings.len()));
        self.ports[port].plugged = Some((Sink::Vga, m));
    }

    // ------------------------------------------------------------------
    // Sideband

    fn sbi(&self, reg: u32, to: u32, write: Option<u32>) -> Result<u32, &'static str> {
        const BUSY: u32 = 1;
        let io = &self.io;
        if !io.wait(SBI_CTL, BUSY, 0, 100_000) {
            return Err("the south bridge's sideband is busy");
        }
        io.wr(SBI_ADDR, reg << 16);
        io.wr(SBI_DATA, write.unwrap_or(0));
        io.wr(SBI_CTL, to | (write.is_some() as u32) << 8 | BUSY);
        if !io.wait(SBI_CTL, BUSY, 0, 100_000) || io.rd(SBI_CTL) & 2 != 0 {
            return Err("the south bridge's sideband does not answer");
        }
        Ok(io.rd(SBI_DATA))
    }

    fn sbi_rmw(&self, reg: u32, to: u32, clear: u32, set: u32) -> Result<(), &'static str> {
        let v = self.sbi(reg, to, None)?;
        self.sbi(reg, to, Some(v & !clear | set)).map(drop)
    }

    // ------------------------------------------------------------------
    // Clocks

    /// The bridge's reference with its spread, and the link's PHY; left
    /// alone while a PLL the firmware started runs from it.
    fn vga_reference(&self) -> Result<(), &'static str> {
        let io = &self.io;
        let cpu_ssc = io.rd(FUSE_STRAP) & 1 << 21 != 0;
        // The reference in bits 28 and 29: 1 is the bridge's unless the
        // processor has its own; the bridge's alone is 2 for the SPLL. For a
        // WRPLL it is the other way round.
        let uses = |r: usize, always: u32, muxed: u32| {
            let v = io.rd(r);
            v & ON != 0 && (v >> 28 & 3 == always || v >> 28 & 3 == muxed && !cpu_ssc)
        };
        if uses(SPLL_CTL, 2, 1) || uses(0x4_6040, 1, 2) || uses(0x4_6060, 1, 2) {
            return Ok(());
        }
        io.rmw(PCH_CHICKEN1, 0, 1 << 4);
        self.sbi(SSCDITHPHASE, ICLK, Some(0))?;
        self.sbi_rmw(SSCDIVINTPHASE, ICLK, 0xFFFF, 0x25)?;
        // On, first by the other path.
        self.sbi_rmw(SSCCTL, ICLK, 1, 1 << 3)?;
        io.us(24);
        self.sbi_rmw(SSCCTL, ICLK, 1 << 3, 0)?;
        io.rmw(SOUTH_CHICKEN2, 0, 1 << 12);
        let on = io.wait(SOUTH_CHICKEN2, 1 << 13, 1 << 13, 100);
        io.rmw(SOUTH_CHICKEN2, 1 << 12, 0);
        if !on || !io.wait(SOUTH_CHICKEN2, 1 << 13, 0, 100) {
            return Err("the link's PHY did not reset");
        }
        for (r, clear, set) in PHY {
            self.sbi_rmw(r, MPHY, clear, set)?;
        }
        self.sbi_rmw(DBUFF0, ICLK, 0, 1)
    }

    fn vga_clock_off(&self) -> Result<(), &'static str> {
        self.io.wr(PIXCLK_GATE, 0);
        self.sbi_rmw(SSCCTL6, ICLK, 0, 1)
    }

    fn vga_clock_on(&self, steps: u32) -> Result<(), &'static str> {
        self.vga_clock_off()?;
        self.sbi_rmw(SSCDIVINTPHASE6, ICLK, 0x7F << 1 | 0x7F << 8 | 1 << 15, (steps / 64 - 2) << 1 | (steps % 64) << 8 | 1)?;
        self.sbi_rmw(SSCAUXDIV6, ICLK, 1 << 4, 0)?;
        self.sbi_rmw(SSCCTL6, ICLK, 1, 0)?;
        self.io.us(24);
        self.io.wr(PIXCLK_GATE, 1);
        Ok(())
    }

    // ------------------------------------------------------------------
    // The link

    /// Trains the link by itself, each level twice.
    fn vga_train(&self, lanes: u32) -> Result<(), &'static str> {
        const TP: u32 = ON | 1 << 15 | 1 << 18;
        let io = &self.io;
        for (i, l) in LEVELS.into_iter().enumerate() {
            self.buffer_level(DDI, i, l);
        }
        io.wr(RX_MISC, RX_LANES_DOWN | 2 << 20 | 0x90);
        let mut rx = io.rd(RX_CTL) & RX_BOARD | 1 << 6 | RX_PLL | (lanes - 1) << 19;
        io.wr(RX_CTL, rx);
        io.us(220);
        rx |= RX_PCDCLK;
        io.wr(RX_CTL, rx);
        self.bdw_clock(DDI, Some(SPLL));
        for i in 0..LEVELS.len() as u32 * 2 {
            io.wr(TP_CTL, TP);
            io.wr(BUF, ON | (lanes - 1) << 1 | (i / 2) << 24);
            io.us(600);
            io.wr(RX_TUSIZE, 63 << 25);
            io.wr(RX_CTL, rx | ON | 1 << 10);
            io.us(30);
            io.rmw(RX_MISC, 3 << 26 | 3 << 24, 0);
            io.us(5);
            if io.rd(TP_STATUS) & 1 << 12 != 0 {
                io.wr(TP_CTL, TP | 3 << 8);
                return Ok(());
            }
            io.rmw(RX_CTL, ON, 0);
            io.rmw(BUF, ON, 0);
            io.rmw(TP_CTL, ON, 0);
            io.wait(BUF, DDI_BUF_IDLE, DDI_BUF_IDLE, 8000);
            io.rmw(RX_MISC, 3 << 26 | 3 << 24, RX_LANES_DOWN);
        }
        Err("the link to the south bridge did not train")
    }

    pub(super) fn light_vga(&mut self, gen: Gen, pipe: u8, t: &Timing, lanes: u32) -> Result<(), &'static str> {
        let (steps, clock) = pixel_clock(t.clock_khz).ok_or("no clock for it")?;
        self.vga_reference()?;
        let io = &self.io;
        // 1350 MHz.
        io.wr(SPLL_CTL, ON | 1 << 28 | 1 << 26);
        io.us(20);
        self.vga_train(lanes)?;
        self.trans_clock(gen, pipe, Some(DDI));
        self.timings(gen, pipe, t);
        // At the clock the bridge really makes.
        let (data, ratio) = clocks::link_ratios(clock, FDI_KHZ, lanes);
        io.wr(tr(pipe, TRANS_DATA_M), 63 << 25 | data.0);
        io.wr(tr(pipe, TRANS_DATA_N), data.1);
        io.wr(tr(pipe, TRANS_LINK_M), ratio.0);
        io.wr(tr(pipe, TRANS_LINK_N), ratio.1);
        self.pipe_setup(gen, pipe, t);
        io.wr(tr(pipe, TRANS_FUNC), ON | self.func(gen, DDI, 4, lanes, t));
        self.trans_on(pipe)?;
        self.vga_clock_on(steps)?;
        for r in [TRANS_HTOTAL, TRANS_HBLANK, TRANS_HSYNC, TRANS_VTOTAL, TRANS_VBLANK, TRANS_VSYNC, TRANS_VSYNCSHIFT] {
            io.wr(PCH_TIMINGS + (r - TRANS_HTOTAL), io.rd(tr(pipe, r)));
        }
        io.rmw(PCH_CHICKEN2, 3 << 27, ON);
        io.wr(PCH_CONF, ON);
        if !io.wait(PCH_CONF, 1 << 30, 1 << 30, 100_000) {
            return Err("the south bridge's transcoder did not start");
        }
        io.wr(ADPA, ADPA_HOTPLUG | ON | (t.hsync_positive as u32) << 3 | (t.vsync_positive as u32) << 4);
        Ok(())
    }

    /// The rest of the way, once the pipe's transcoder is off.
    pub(super) fn vga_off(&mut self) {
        let io = &self.io;
        io.wr(ADPA, ADPA_HOTPLUG | ADPA_NO_SYNC);
        io.rmw(PCH_CONF, ON, 0);
        io.wait(PCH_CONF, 1 << 30, 0, 50_000);
        io.rmw(PCH_CHICKEN2, ON, 0);
        let clock = self.vga_clock_off();
        let io = &self.io;
        io.rmw(RX_CTL, ON, 0);
        io.rmw(BUF, ON, 0);
        io.rmw(TP_CTL, ON, 0);
        io.wait(BUF, DDI_BUF_IDLE, DDI_BUF_IDLE, 8000);
        self.bdw_clock(DDI, None);
        io.rmw(RX_MISC, 3 << 26 | 3 << 24, RX_LANES_DOWN);
        io.rmw(RX_CTL, RX_PCDCLK, 0);
        io.rmw(RX_CTL, RX_PLL, 0);
        io.rmw(SPLL_CTL, ON, 0);
        if let Err(e) = clock {
            self.note(format!("VGA: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits() {
        // One lane up to 85.7 MHz, two up to 171.4.
        assert_eq!([25_175, 85_500, 88_000, 171_000, 172_000].map(lanes), [Some(1), Some(1), Some(2), Some(2), None]);
        assert_eq!(pixel_clock(148_500), Some((1164, 148_454)));
        assert_eq!([0, 20_000].map(pixel_clock), [None; 2]);
        assert!(pixel_clock(25_000).is_some());
    }
}
