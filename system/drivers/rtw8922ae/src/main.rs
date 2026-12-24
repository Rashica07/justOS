//! Realtek RTL8922AE (802.11be, Wi-Fi 7) PCIe driver, not tried on the
//! card. It registers a radio of 20 MHz channels at 2.4 and 5 GHz (802.11n
//! rates); the firmware calibrates it when asked.
//!
//! Stages, each logged, so that a run on the card tells how far it got:
//!
//!   1. map the registers (BAR 2);
//!   2. the chip's cut;
//!   3. power on;
//!   4. the secure boot block of the efuse;
//!   5. the DMA rings, the buffers for the firmware download, the reset of
//!      the baseband;
//!   6. the firmware (Wi-Fi and baseband processor);
//!   7. the efuse: board type and MAC address;
//!   8. packet buffers, flow control, DMAC and CMAC of both bands;
//!   9. PCIe after the MAC, the firmware's first commands;
//!  10. baseband tables;
//!  11. radio tables;
//!  12. baseband settings and the IQK/DPK control table;
//!  13. the calibrations of the start, channel 1 and the transmit power;
//!  14. the station's role, port 0;
//!  15. listen on channels 1, 6 and 11;
//!  16. the receive worker;
//!  17. says that each channel joined on is calibrated;
//!  18. the radio registered with the kernel.
//!
//! The sequences follow the Linux v6.18 rtw89 driver; see ../README.md.

#![no_std]
#![no_main]

extern crate alloc;

use justdrv::{DeviceInfo, Mmio, Pci, Status, E_IO, E_NODEV, E_NOMEM, RES_MEMORY};
use rtw8922a::channel::{BbGain, Chan};
use rtw8922a::efuse;
use rtw8922a::fw::Secure;
use rtw8922a::h2c;
use rtw8922a::quota;
use rtw8922a::regs::*;
use rtw8922a::rfk;

mod chan;
mod fwdl;
mod gainreg;
mod mac;
mod pci;
mod phy;
mod power;
mod radio;

justdrv::driver! {
    name: "rtw8922ae",
    version: "0.1.0",
    probe: probe,
}

/// The registers: up to the second PHY's baseband processor window.
const MAP_MIN: usize = 0x6_0000;
const MAP_MAX: usize = 0x10_0000;

/// A wait that ran out, with the last value read.
pub(crate) struct Fail(pub &'static str, pub u32);

pub(crate) struct Chip {
    r: Mmio,
    pub cv: u8,
}

impl Chip {
    pub fn r8(&self, a: u32) -> u8 {
        self.r.read8(a as usize)
    }
    pub fn r16(&self, a: u32) -> u16 {
        self.r.read16(a as usize)
    }
    pub fn r32(&self, a: u32) -> u32 {
        self.r.read32(a as usize)
    }
    pub fn w8(&self, a: u32, v: u32) {
        self.r.write8(a as usize, v as u8)
    }
    pub fn w16(&self, a: u32, v: u32) {
        self.r.write16(a as usize, v as u16)
    }
    pub fn w32(&self, a: u32, v: u32) {
        self.r.write32(a as usize, v)
    }
    pub fn set8(&self, a: u32, b: u32) {
        self.w8(a, self.r8(a) as u32 | b)
    }
    pub fn clr8(&self, a: u32, b: u32) {
        self.w8(a, self.r8(a) as u32 & !b)
    }
    pub fn set16(&self, a: u32, b: u32) {
        self.w16(a, self.r16(a) as u32 | b)
    }
    pub fn set32(&self, a: u32, b: u32) {
        self.w32(a, self.r32(a) | b)
    }
    pub fn clr32(&self, a: u32, b: u32) {
        self.w32(a, self.r32(a) & !b)
    }
    /// Writes `v` into the field `mask`.
    pub fn mask32(&self, a: u32, mask: u32, v: u32) {
        self.w32(a, self.r32(a) & !mask | v << mask.trailing_zeros() & mask)
    }
    pub fn mask16(&self, a: u32, mask: u32, v: u32) {
        self.w16(a, self.r16(a) as u32 & !mask | v << mask.trailing_zeros() & mask)
    }
    /// The register of the second MAC band (RTW89_MAC_BE_BAND_REG_OFFSET).
    pub fn idx(&self, a: u32, mac: u32) -> u32 {
        a + mac * RTW89_MAC_BE_BAND_REG_OFFSET
    }
    /// Short waits: a register read takes about a microsecond.
    pub fn udelay(&self, us: u32) {
        for _ in 0..us {
            let _ = self.r32(R_AX_SYS_CFG1);
        }
    }
    pub fn mdelay(&self, ms: u64) {
        justdrv::sleep_ms(ms)
    }

    fn wait(&self, ms: u64, mut read: impl FnMut() -> u32, mut done: impl FnMut(u32) -> bool) -> Result<u32, u32> {
        let start = justdrv::time_ms();
        let mut spins = 0u32;
        loop {
            let v = read();
            if done(v) {
                return Ok(v);
            }
            if justdrv::time_ms() - start > ms {
                return Err(v);
            }
            spins += 1;
            if spins > 1000 {
                justdrv::sleep_ms(1);
            }
        }
    }
    pub fn poll(&self, a: u32, ms: u64, done: impl FnMut(u32) -> bool) -> Result<u32, Fail> {
        self.wait(ms, || self.r32(a), done).map_err(|v| Fail("a register poll", v))
    }
    pub fn poll16(&self, a: u32, ms: u32, done: impl FnMut(u32) -> bool) -> Result<u32, Fail> {
        self.wait(ms.max(1) as u64, || self.r16(a) as u32, done).map_err(|v| Fail("a register poll", v))
    }
    pub fn poll8(&self, a: u32, ms: u64, done: impl FnMut(u32) -> bool) -> Result<u32, Fail> {
        self.wait(ms, || self.r8(a) as u32, done).map_err(|v| Fail("a register poll", v))
    }

    /// The physical efuse, `len` bytes from `addr` (a multiple of 4), read
    /// through the efuse registers (efuse_be.c, the DDV dump).
    fn efuse_dump(&self, addr: u32, len: usize) -> Result<alloc::vec::Vec<u8>, Fail> {
        // rtw89_cnv_efuse_state_be(false).
        self.clr32(R_BE_WL_BT_PWR_CTRL, B_BE_BT_DISN_EN);
        self.poll(R_BE_IC_PWR_STATE, 100, |v| {
            (v & B_BE_WHOLE_SYS_PWR_STE_MASK) >> B_BE_WHOLE_SYS_PWR_STE_MASK.trailing_zeros() == MAC_AX_SYS_ACT
        })?;
        // rtw89_enable_efuse_pwr_cut_ddv_be.
        self.set8(R_BE_PMC_DBG_CTRL2, B_BE_SYSON_DIS_PMCR_BE_WRMSK);
        if self.cv != CHIP_CAV as u8 {
            self.set16(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_S);
            justdrv::sleep_ms(1);
            self.set16(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_B);
            self.w16(R_BE_SYS_ISO_CTRL, self.r16(R_BE_SYS_ISO_CTRL) as u32 & !B_BE_ISO_EB2CORE);
        }
        self.set32(R_BE_EFUSE_CTRL_2_V1, B_BE_EF_BURST);
        let mut out = alloc::vec::Vec::with_capacity(len);
        let mut result = Ok(());
        for i in 0..len / 4 {
            let a = addr + 4 * i as u32;
            self.w32(R_BE_EFUSE_CTRL, a << B_BE_EF_ADDR_MASK.trailing_zeros() & B_BE_EF_ADDR_MASK & !B_BE_EF_RDY);
            if let Err(e) = self.poll(R_BE_EFUSE_CTRL, 1000, |v| v & B_BE_EF_RDY != 0) {
                result = Err(e);
                break;
            }
            out.extend_from_slice(&self.r32(R_BE_EFUSE_CTRL_1_V1).to_le_bytes());
        }
        // rtw89_disable_efuse_pwr_cut_ddv_be, and cnv_efuse_state(true).
        if self.cv != CHIP_CAV as u8 {
            self.set16(R_BE_SYS_ISO_CTRL, B_BE_ISO_EB2CORE);
            self.w16(R_BE_SYS_ISO_CTRL, self.r16(R_BE_SYS_ISO_CTRL) as u32 & !B_BE_PWC_EV2EF_B);
            justdrv::sleep_ms(1);
            self.w16(R_BE_SYS_ISO_CTRL, self.r16(R_BE_SYS_ISO_CTRL) as u32 & !B_BE_PWC_EV2EF_S);
        }
        self.clr8(R_BE_PMC_DBG_CTRL2, B_BE_SYSON_DIS_PMCR_BE_WRMSK);
        self.clr32(R_BE_EFUSE_CTRL_2_V1, B_BE_EF_BURST);
        self.set32(R_BE_WL_BT_PWR_CTRL, B_BE_BT_DISN_EN);
        result.map(|()| out)
    }

    /// The MAC address as the chip loaded it (rtw8922a_read_efuse_mac_addr).
    fn mac_address(&self) -> [u8; 6] {
        let mut m = [0; 6];
        for i in 0..3 {
            m[2 * i..2 * i + 2].copy_from_slice(&self.r16(0x3104 + 2 * i as u32).to_le_bytes());
        }
        m
    }
}

fn warn(stage: u32, what: &str, e: Fail) {
    justdrv::warn!("stage {stage} failed: {what}: {} ({:#010x})", e.0, e.1);
}

/// Stages 5 to 13, with the card powered on and the rings allocated.
fn bring_up(chip: &Chip, rings: &mut pci::Rings, secure: Option<&Secure>) -> Option<radio::Up> {
    // 5. Buffers and DMA for the download.
    chip.set32(R_BE_HCI_FUNC_EN, B_BE_HCI_TXDMA_EN | B_BE_HCI_RXDMA_EN);
    chip.bb_preinit(0);
    chip.bb_preinit(1);
    chip.dmac_func_pre_en();
    if let Err(e) = chip.dle_init(&quota::DLFW, Some(quota::RUN.wde_quota[1])) {
        warn(5, "packet buffers for the download", e);
        return None;
    }
    chip.hfc_init(false, true);
    if let Err(e) = chip.pci_pre_init(rings) {
        warn(5, "PCIe set-up", e);
        return None;
    }
    justdrv::info!("stage 5: rings and download buffers ready");

    // 6. Firmware.
    match chip.download(rings, secure) {
        Ok(v) => justdrv::info!("stage 6: firmware {}.{}.{}.{} running (and the baseband processor's)", v[0], v[1], v[2], v[3]),
        Err(fwdl::Error::File(why)) => {
            justdrv::warn!("stage 6 failed: firmware file: {why}");
            return None;
        }
        Err(fwdl::Error::Card(e)) => {
            justdrv::warn!("stage 6 failed: {} ({:#010x}), download status {}", e.0, e.1, chip.download_status());
            return None;
        }
    }

    // 7. The efuse.
    let autoload = chip.r32(R_BE_SYS_WL_EFUSE_CTRL) & B_BE_AUTOLOAD_SUS != 0;
    let (rfe, factory, tssi) = match chip.efuse_dump(0, efuse::PHYSICAL_SIZE) {
        Ok(phys) => {
            let rf = efuse::logical(&phys, efuse::RF_BLOCK);
            justdrv::info!(
                "stage 7: efuse{}: RFE type {}, crystal trim {:#04x}, country bytes {:02x?}",
                if autoload { "" } else { " (autoload not confirmed)" },
                rf[efuse::RF_RFE_TYPE],
                rf[efuse::RF_XTAL_K],
                &rf[efuse::RF_COUNTRY..efuse::RF_COUNTRY + 2]
            );
            let factory = efuse::rx_gain(&rf);
            justdrv::info!("stage 7: factory receive gain {factory:?}");
            (rf[efuse::RF_RFE_TYPE], factory, efuse::tssi(&rf))
        }
        Err(e) => {
            warn(7, "efuse read", e);
            return None;
        }
    };
    let m = chip.mac_address();
    justdrv::info!("stage 7: MAC address {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", m[0], m[1], m[2], m[3], m[4], m[5]);
    chip.enable_bb_rf();

    // 8. The MAC.
    let mut seq = h2c::Seq::default();
    let send = |rings: &mut pci::Rings, seq: &mut h2c::Seq, cmds: &[h2c::Cmd]| -> Result<(), Fail> {
        for c in cmds {
            rings.send(chip, &seq.next(c), false)?;
        }
        rings.flush(chip)
    };
    let r = chip.trx_init().and_then(|()| send(rings, &mut seq, &[h2c::notify_dbcc(true)]));
    if let Err(e) = r {
        warn(8, "MAC set-up", e);
        return None;
    }
    chip.trx_init_late();
    justdrv::info!("stage 8: packet buffers, flow control, DMAC and both CMAC set up");

    // 9. PCIe after the MAC, the first commands.
    if let Err(e) = send(rings, &mut seq, &chip.feature_commands()) {
        warn(9, "block ack CAM command", e);
        return None;
    }
    chip.pci_post_init();
    if let Err(e) = send(rings, &mut seq, &[h2c::ofld_cfg()]) {
        warn(9, "offload command", e);
        return None;
    }
    justdrv::info!("stage 9: {} messages from the firmware so far", count_c2h(chip, rings));

    // 10-12. Baseband and radio. rtw89_chip_reset_bb_rf does nothing on
    // this generation.
    let mut gain = BbGain { factory, ..Default::default() };
    match chip.bb_tables(rfe, &mut gain) {
        Ok(n) => justdrv::info!("stage 10: {n} baseband table entries written to both PHYs"),
        Err(e) => {
            warn(10, "baseband tables", e);
            return None;
        }
    }
    match chip.rf_tables(rings, &mut seq, rfe) {
        Ok(n) => justdrv::info!("stage 11: {n} radio table entries written to both radios"),
        Err(e) => {
            warn(11, "radio tables", e);
            return None;
        }
    }
    if let Err(e) = chip.bb_sethw_and_nctl(rfe) {
        warn(12, "IQK/DPK control table", e);
        return None;
    }
    justdrv::info!("stage 12: baseband set up; {} messages from the firmware", count_c2h(chip, rings));

    // 13. Both radio paths, the calibrations of the start, then channel 1 in
    // the single link mode.
    chip.cfg_txrx_path(false);
    let chan = Chan::new(1)?;
    start_calibrations(chip, rings, &mut seq, chan);
    if let Err(e) = chip.set_channel(chan, &gain) {
        warn(13, "channel setting", e);
        return None;
    }
    if let Err(e) = chip.set_txpwr(chan, rfe) {
        warn(13, "transmit power", e);
        return None;
    }
    justdrv::info!("stage 13: tuned to channel {} ({} MHz)", chan.num, chan.freq);
    Some(radio::Up { seq, gain, rfe, tssi, mac: m })
}

/// Waits a moment and empties the receive queues; the count of the
/// firmware's messages.
/// __rtw8922a_rfk_init_late on both PHYs. One that fails is only told, as in
/// rtw89.
fn start_calibrations(chip: &Chip, rings: &mut pci::Rings, seq: &mut h2c::Seq, chan: Chan) {
    let mut good = 0;
    for phy in 0..2 {
        for (name, cmd, ms) in
            [("notice", rfk::pre_notify(phy, None), 5), ("DACK", rfk::dack(phy), 58), ("RX DCK", rfk::rxdck(phy, chan, false), 128)]
        {
            if let Err(Fail(w, v)) = rings.send(chip, &seq.next(&cmd), false) {
                justdrv::warn!("calibration {name}, PHY {phy}: {w} ({v:#010x})");
                continue;
            }
            let start = justdrv::time_ms();
            let mut state = None;
            while state.is_none() && justdrv::time_ms() - start <= ms {
                justdrv::sleep_ms(1);
                rings.receive(chip, |p, m| {
                    if p.kind == rtw8922a::desc::RX_C2H {
                        state = rfk::report(m).or(state);
                    }
                });
            }
            match state {
                Some(rfk::STATE_OK) => good += 1,
                Some(s) => justdrv::warn!("calibration {name}, PHY {phy}: state {s}"),
                None => justdrv::warn!("calibration {name}, PHY {phy}: no answer in {ms} ms"),
            }
        }
    }
    justdrv::info!("stage 13: {good} of 6 calibration steps of the start went well");
}

fn count_c2h(chip: &Chip, rings: &mut pci::Rings) -> u32 {
    justdrv::sleep_ms(20);
    let mut n = 0;
    rings.receive(chip, |p, m| {
        if p.kind != rtw8922a::desc::RX_C2H {
            return;
        }
        n += 1;
        if n <= 4 {
            justdrv::info!("C2H: {:02x?}", &m[..m.len().min(12)]);
        }
    });
    if rings.bad_tags > 0 {
        justdrv::warn!("{} receive buffers with an unexpected tag", rings.bad_tags);
    }
    n
}

fn probe(dev: &DeviceInfo) -> Status {
    if dev.vendor != 0x10EC || !matches!(dev.device, 0x8922 | 0x892B) {
        return E_NODEV;
    }
    justdrv::info!(
        "stage 1: card {:04x}:{:04x}, subsystem {:04x}:{:04x}, revision {:#x}",
        dev.vendor,
        dev.device,
        dev.subsystem_vendor,
        dev.subsystem,
        dev.revision
    );
    // rtw89 uses BAR 2.
    let bar = [2usize, 0, 1, 3, 4, 5]
        .into_iter()
        .map(|i| (i, dev.resources[i]))
        .find(|(_, r)| r.kind == RES_MEMORY && r.size as usize >= MAP_MIN);
    let Some((n, bar)) = bar else {
        justdrv::warn!("stage 1 failed: no memory BAR of at least {} KiB", MAP_MIN >> 10);
        return E_IO;
    };
    Pci(dev.id).enable(false, true, true);
    let Some(r) = Mmio::map(bar.base, (bar.size as usize).min(MAP_MAX)) else { return E_NOMEM };
    let mut chip = Chip { r, cv: 0 };
    let cfg1 = chip.r32(R_AX_SYS_CFG1);
    justdrv::info!("stage 1: BAR {n} at {:#x} ({} KiB), SYS_CFG1 {cfg1:#010x}", bar.base, bar.size >> 10);
    if cfg1 == u32::MAX {
        justdrv::warn!("stage 1 failed: the card does not answer (registers read all ones)");
        return E_IO;
    }
    chip.cv = ((cfg1 & B_AX_CHIP_VER_MASK) >> B_AX_CHIP_VER_MASK.trailing_zeros()) as u8;
    justdrv::info!("stage 2: RTL8922A, chip cut {}", chip.cv);

    // 3. Power.
    if let Err(e) = chip.power_on() {
        warn(3, "power on", e);
        return E_IO;
    }
    justdrv::info!("stage 3: powered on (IC_PWR_STATE {:#010x})", chip.r32(R_BE_IC_PWR_STATE));

    // 4. Secure boot.
    let secure = match chip.efuse_dump(efuse::SECURE_AT, 4) {
        Ok(b) => efuse::secure([b[0], b[1], b[2], b[3]]),
        Err(e) => {
            warn(4, "secure boot block", e);
            power_off(&chip);
            return E_IO;
        }
    };
    match &secure {
        Some(s) => justdrv::info!("stage 4: secure boot chip (signature version {:#x})", s.sb_sel_mgn),
        None => justdrv::info!("stage 4: not a secure boot chip"),
    }

    let Some(mut rings) = pci::Rings::new() else {
        justdrv::warn!("stage 5 failed: no DMA memory");
        power_off(&chip);
        return E_NOMEM;
    };
    let Some(up) = bring_up(&chip, &mut rings, secure.as_ref()) else {
        stop(&chip);
        return E_IO;
    };
    let radio = radio::Radio::new(chip, rings, up);
    if !radio.prepare() {
        stop(radio.chip());
        return E_IO;
    }
    radio.start(dev)
}

/// Stops the DMA, which has to come before the rings are freed, and switches
/// the card off.
fn stop(chip: &Chip) {
    chip.disable_cpu();
    chip.pci_stop();
    power_off(chip);
}

fn power_off(chip: &Chip) {
    if let Err(e) = chip.power_off() {
        justdrv::warn!("power off: {} ({:#010x})", e.0, e.1);
    }
}
