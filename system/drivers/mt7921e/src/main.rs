//! MediaTek Wi-Fi 6, 6E and 7 (MT7921, MT7922, MT7920, MT7925) PCIe
//! driver, not yet tried on a card.
//!
//! What it does, each stage logged so that a run on the real card tells
//! how far it got:
//!
//!   1. maps the card's registers (the first memory BAR);
//!   2. takes the card from its firmware (power ownership), reads the chip
//!      id, resets the Wi-Fi subsystem, sets up and starts the DMA rings;
//!   3. picks the ROM patch and RAM code out of `system/firmware/mediatek`
//!      and takes them apart;
//!   4. loads the patch and the RAM code and waits for the firmware to run;
//!   5. reads the card's MAC address (NIC capability);
//!   6. the eFuse calibration and the MAC's settings;
//!   7. the MAC and the radio on, the channels, our device (`radio`);
//!   8. the receive worker and the interrupt;
//!   9. the radio registered with the kernel (`wifi_register`), whose
//!      station does the rest.
//!
//! Left out: hardware scanning (the kernel's station tunes and listens
//! itself), hardware encryption (CCMP is done in software), rate control
//! (fixed legacy rates on the MT7921 family; the MT7925's firmware picks
//! the data rate among the legacy ones), HT/VHT/HE/EHT, multi-link, power
//! saving, DFS channels, 6 GHz, the regulatory CLC tables.
//!
//! The MT7925 speaks connac3 (its own register map, unified commands,
//! other descriptors): see `mt76_fw::c3`; which one is decided from the
//! PCI id, before the chip id can be read.
//!
//! The registers, structures and sequences come from the Linux mt76 driver
//! (mt7921/, mt7925/, mt792x_*, mt76_connac*), Copyright (C) 2016-2024
//! MediaTek Inc. and others, ISC licence; the code is written anew. See
//! README.md.

#![no_std]
#![no_main]

extern crate alloc;

use dev::{Dev, Fail};
use justdrv::{DeviceInfo, Mmio, Pci, Status, E_IO, E_NODEV, E_NOMEM, RES_MEMORY};
use mt76_fw::{self as fw, cmd, reg};

mod dev;
mod radio;

justdrv::driver! {
    name: "mt7921e",
    version: "0.1.0",
    probe: probe,
}

pub(crate) fn mac_text(m: &[u8]) -> alloc::string::String {
    let mut s = alloc::string::String::new();
    for (i, b) in m.iter().enumerate() {
        if i > 0 {
            s.push(':');
        }
        s.push_str(&alloc::format!("{b:02x}"));
    }
    s
}

fn failed(stage: u32, f: Fail) -> Status {
    justdrv::warn!("stage {stage} failed: {} ({:#010x})", f.0, f.1);
    E_IO
}

fn probe(dev: &DeviceInfo) -> Status {
    if dev.vendor != 0x14c3 {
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
    let Some((n, bar)) = dev.resources.iter().enumerate().find(|(_, r)| r.kind == RES_MEMORY && r.size >= 0x100000) else {
        for (i, r) in dev.resources.iter().enumerate() {
            justdrv::warn!("  BAR {i}: kind {} base {:#x} size {:#x}", r.kind, r.base, r.size);
        }
        justdrv::warn!("stage 1 failed: no memory BAR of 1 MiB");
        return E_IO;
    };
    let pci = Pci(dev.id);
    pci.enable(false, true, true);
    // The MT7925's L1 window and its remap register lie past 1 MiB.
    let c3 = fw::Chip::connac3_device(dev.device);
    let size = (bar.size as usize).min(if c3 { 0x200000 } else { 0x100000 });
    let Some(bar_map) = Mmio::map(bar.base, size) else { return E_NOMEM };
    justdrv::info!("stage 1: BAR {n} at {:#x} ({} KiB, {} KiB mapped)", bar.base, bar.size >> 10, size >> 10);

    // 2. Ownership, chip, reset, DMA.
    let mut d = match Dev::new(bar_map, size, c3) {
        Ok(d) => d,
        Err(f) => return failed(2, f),
    };
    justdrv::info!("stage 2: {} (id and revision {:#010x}), DMA rings running", d.chip.name(), d.rev);

    // 3. The firmware files.
    let (patch_name, ram_name) = d.chip.firmware();
    let Some(patch) = justdrv::firmware(patch_name) else {
        justdrv::warn!("stage 3 failed: {patch_name} is not in system/firmware");
        return E_NODEV;
    };
    let Some(ram) = justdrv::firmware(ram_name) else {
        justdrv::warn!("stage 3 failed: {ram_name} is not in system/firmware");
        return E_NODEV;
    };
    justdrv::info!("stage 3: {patch_name} ({} KiB), {ram_name} ({} KiB)", patch.len() >> 10, ram.len() >> 10);

    // 4. The firmware runs.
    if !c3 {
        d.r.wr(reg::SWDEF_MODE, 0);
    }
    if let Err(f) = d.driver_own() {
        return failed(4, f);
    }
    let version = match d.load_firmware(&patch, &ram) {
        Ok(v) => v,
        Err(f) => return failed(4, f),
    };
    drop(patch);
    drop(ram);
    justdrv::info!("stage 4: firmware {version} running");

    // 5. The MAC address.
    let caps = if c3 { d.mcu(fw::c3::CHIP_CONFIG, &fw::c3::nic_capab(), true) } else { d.mcu(cmd::GET_NIC_CAPAB, &[], true) };
    let caps = match caps {
        Ok(c) => c,
        Err(f) => return failed(5, f),
    };
    let mac = if c3 { fw::c3::nic_mac(&caps) } else { fw::nic_mac(&caps) };
    let Some(mac) = mac else {
        justdrv::warn!("stage 5 failed: no MAC address in the NIC capability ({} bytes)", caps.len());
        return E_IO;
    };
    justdrv::info!("stage 5: MAC address {}", mac_text(&mac));

    // 6. Calibration from the eFuse, the MAC's settings.
    let efuse = if c3 { d.mcu(fw::c3::EFUSE_CTRL, &fw::c3::eeprom(), false) } else { d.mcu(cmd::EFUSE_BUFFER_MODE, &[0, 1, 0, 0], true) };
    if let Err(f) = efuse {
        return failed(6, f);
    }
    d.mac_init();
    justdrv::info!("stage 6: eFuse calibration and MAC settings");

    radio::start(dev, d, mac)
}
