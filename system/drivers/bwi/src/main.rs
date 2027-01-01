//! Broadcom BCM4311 / BCM4312 (802.11b/g SoftMAC on SSB) bring-up driver.
//!
//! Runs stages 1-3 (PCI BAR0, SSB enumeration, SPROM check) and checks for
//! firmware in `sys:/system/firmware/b43/`. Returns `E_NODEV` until PHY,
//! radio, and DMA TX/RX are implemented.

#![no_std]
#![no_main]

use bwi_hw::fw::{self, FirmwareSet};
use bwi_hw::phy;
use bwi_hw::regs::{
    CORE_80211, GEN_IRQ_REASON, MAC_CTL, MAC_CTL_GMODE, PCI_BAR0_WIN, RADIO_HWENABLED_HI, RADIO_HWENABLED_LO, SSB_CLKCTLST,
    SSB_CLKCTLST_FORCEALP, SSB_CLKCTLST_FORCEHT, SSB_CLKCTLST_HAVEHT, SSB_TMSLOW, SSB_TMSLOW_80211_GMODE, SSB_TMSLOW_80211_PHY_CLKEN,
    SSB_TMSLOW_80211_PHY_RESET,
};
use bwi_hw::ssb::Backplane;
use bwi_hw::{sprom, ssb, Io};
use justdrv::{DeviceInfo, Mmio, Pci, Status, E_IO, E_NODEV, E_NOMEM, RES_MEMORY};

justdrv::driver! {
    name: "bwi",
    version: "0.1.0",
    probe: probe,
}

/// BAR0 needs at least the 4 KiB core window plus the 4 KiB SPROM shadow area.
const MIN_BAR0: usize = 0x2000;

struct Bar0<'a> {
    mmio: Mmio,
    pci: &'a Pci,
}

impl Io for Bar0<'_> {
    fn read32(&self, offset: u32) -> u32 {
        self.mmio.read32(offset as usize)
    }

    fn read16(&self, offset: u32) -> u16 {
        self.mmio.read16(offset as usize)
    }

    fn write32(&self, offset: u32, val: u32) {
        self.mmio.write32(offset as usize, val);
    }

    fn write16(&self, offset: u32, val: u16) {
        self.mmio.write16(offset as usize, val);
    }

    fn set_window(&self, addr: u32) {
        self.pci.write32(PCI_BAR0_WIN, addr);
    }

    fn delay_us(&self, us: u32) {
        justdrv::sleep_ms(us.div_ceil(1000).max(1) as u64);
    }
}

fn probe(dev: &DeviceInfo) -> Status {
    justdrv::info!("stage 1: PCI {:04x}:{:04x}, subsystem {:04x}:{:04x}", dev.vendor, dev.device, dev.subsystem_vendor, dev.subsystem);

    let bar = dev.resources[0];
    if bar.kind != RES_MEMORY || (bar.size as usize) < MIN_BAR0 {
        justdrv::warn!("stage 1 failed: BAR0 missing or smaller than {MIN_BAR0:#x}");
        return E_IO;
    }

    let pci = Pci(dev.id);
    pci.enable(false, true, true);
    let Some(mmio) = Mmio::map(bar.base, MIN_BAR0) else {
        return E_NOMEM;
    };
    let io = Bar0 { mmio, pci: &pci };

    let bp = match ssb::enumerate(&io) {
        Ok(bp) => bp,
        Err(err) => {
            justdrv::warn!("stage 2 failed: SSB enumeration error: {err:?}");
            return E_IO;
        }
    };

    justdrv::info!("stage 2: SSB chip {:#06x} rev {} pkg {}, {} cores", bp.chip.chip_id, bp.chip.chip_rev, bp.chip.package, bp.cores.len());
    for core in &bp.cores {
        justdrv::info!("  core {}: id {:#05x} ({}) rev {} base {:#010x}", core.index, core.id, core.name(), core.rev, core.base);
    }

    let dot11 = bp.find(CORE_80211);
    let dot11_rev = dot11.map_or(0, |c| c.rev);
    let fw_name = Backplane::suggested_firmware(dot11_rev);

    match sprom::read_and_parse(&io) {
        Ok(s) => match s.il0_mac {
            Some(m) => justdrv::info!(
                "stage 3: SPROM rev {}, MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, boardflags {:#x}",
                s.revision,
                m[0],
                m[1],
                m[2],
                m[3],
                m[4],
                m[5],
                s.boardflags_lo.unwrap_or(0)
            ),
            None => justdrv::info!("stage 3: SPROM rev {} (CRC ok; MAC offset not mapped yet)", s.revision),
        },
        Err(err) => justdrv::warn!("stage 3 failed: SPROM error: {err:?}"),
    }

    if let Some(core) = dot11 {
        // Enable 802.11 core in G-mode with PHY clock on and pulse PHY reset high then low.
        ssb::core_enable(&io, core.base, SSB_TMSLOW_80211_GMODE | SSB_TMSLOW_80211_PHY_CLKEN | SSB_TMSLOW_80211_PHY_RESET);
        io.delay_us(50);
        let tmslow_on = io.read32(SSB_TMSLOW) & !SSB_TMSLOW_80211_PHY_RESET;
        io.write32(SSB_TMSLOW, tmslow_on);
        io.delay_us(50);

        // Switch BAR0 back to the 802.11 core before reading PHY/Radio registers
        // (sprom::read_and_parse leaves PCI_BAR0_WIN pointing at ChipCommon).
        io.set_window(core.base);
        let win_rb = pci.read32(PCI_BAR0_WIN);
        let tmslow_rb = io.read32(SSB_TMSLOW);

        // Request ALP + HT fast clock before touching MAC/PHY registers.
        let clk_before = io.read32(SSB_CLKCTLST);
        if clk_before != u32::MAX {
            io.write32(SSB_CLKCTLST, clk_before | SSB_CLKCTLST_FORCEALP | SSB_CLKCTLST_FORCEHT);
            for _ in 0..10 {
                if io.read32(SSB_CLKCTLST) & SSB_CLKCTLST_HAVEHT != 0 {
                    break;
                }
                io.delay_us(1000);
            }
        }
        let clk_after = io.read32(SSB_CLKCTLST);

        // Enable G-PHY mode in MAC_CTL before reading PHY_VER / RADIO registers.
        let mac_ctl = io.read32(MAC_CTL);
        if mac_ctl != u32::MAX {
            io.write32(MAC_CTL, mac_ctl | MAC_CTL_GMODE);
        }
        let mac_ctl_rb = io.read32(MAC_CTL);
        let phy_ver_raw = io.read16(phy::PHY_VER);

        let phy_info = phy::probe(&io);
        justdrv::info!(
            "stage 5: 802.11 core rev {} enabled={}, win={:#010x}, tmslow={:#010x}, clk={:#010x}->{:#010x}, mac_ctl={:#010x}, phy_ver={:#06x}, PHY type={} rev={}, Radio {:04x} rev {}",
            core.rev,
            ssb::core_is_enabled(&io, core.base),
            win_rb,
            tmslow_rb,
            clk_before,
            clk_after,
            mac_ctl_rb,
            phy_ver_raw,
            phy_info.phy_type,
            phy_info.phy_rev,
            phy_info.radio_id,
            phy_info.radio_rev
        );
    }

    if let Some(set) = FirmwareSet::for_core_rev(dot11_rev) {
        let files = [set.ucode, set.pcm, set.initvals, set.bsinitvals];
        let mut loaded = [None, None, None, None];
        let mut all_valid = true;
        for (i, path) in files.iter().enumerate() {
            match justdrv::firmware(path) {
                Some(blob) => match fw::parse(&blob) {
                    Ok(parsed) => {
                        justdrv::info!("stage 6: {path} ok ({} bytes)", parsed.payload.len());
                        loaded[i] = Some(blob);
                    }
                    Err(err) => {
                        justdrv::warn!("stage 6: {path} invalid ({err:?})");
                        all_valid = false;
                    }
                },
                None => {
                    justdrv::info!("stage 6: {path} missing");
                    all_valid = false;
                }
            }
        }
        if all_valid {
            // Stage 7: upload PSM microcode/PCM and apply initvals when all 4 blobs are present.
            for blob in loaded.iter().flatten() {
                if let Ok(parsed) = fw::parse(blob) {
                    let res = match parsed.kind {
                        fw::FwKind::Ucode | fw::FwKind::Pcm => fw::upload_psm(&io, &parsed),
                        fw::FwKind::InitVals => fw::apply_initvals(&io, &parsed),
                    };
                    if let Err(err) = res {
                        justdrv::warn!("stage 7: firmware upload error: {err:?}");
                    }
                }
            }
            let _ = phy::set_channel(&io, 1);
            let phy_ver_post = io.read16(phy::PHY_VER);
            let phy_ver32_post = io.read32(phy::PHY_VER);
            let phy_radio_post = io.read16(phy::PHY_RADIO);
            let rf_hi = io.read32(RADIO_HWENABLED_HI);
            let rf_lo = io.read16(RADIO_HWENABLED_LO);
            let rf_lo32 = io.read32(0x0498);
            let irq_reason = io.read32(GEN_IRQ_REASON);
            let phy_post = phy::probe(&io);
            justdrv::info!(
                "stage 7b: post-fw phy_ver={:#06x} phy_ver32={:#010x} phy_radio={:#06x} rf_hi={:#010x} rf_lo={:#06x} rf_lo32={:#010x} irq={:#010x} PHY type={} rev={} Radio {:04x} rev {}",
                phy_ver_post,
                phy_ver32_post,
                phy_radio_post,
                rf_hi,
                rf_lo,
                rf_lo32,
                irq_reason,
                phy_post.phy_type,
                phy_post.phy_rev,
                phy_post.radio_id,
                phy_post.radio_rev
            );
            justdrv::info!("stage 7: PSM microcode & initvals uploaded, tuned ch 1; DMA TX/RX + wifi_register pending hardware test");
        }
    } else {
        let fw_status = if justdrv::firmware(fw_name).is_some() { "found" } else { "missing" };
        justdrv::info!("stage 4: expected firmware {fw_name} ({fw_status}); MAC/PHY/DMA TX/RX not implemented yet");
    }

    // Honest return: no Wi-Fi interface is registered yet.
    E_NODEV
}
