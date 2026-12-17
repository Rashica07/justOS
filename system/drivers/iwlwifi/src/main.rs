//! Intel Wi-Fi 5, 6 and 6E (9260, 9560, AX200, AX201, AX210, AX211) PCIe
//! driver, not yet tried on a card.
//!
//! What it does, each stage logged so that a run on the real card tells
//! how far it got:
//!
//!   1. maps the card's registers (the first memory BAR);
//!   2. reads the MAC's revision (HW_REV) and, with the MAC awake, the
//!      radio's (HW_RF_ID);
//!   3. picks the firmware for the pair out of `system/firmware/iwlwifi`
//!      and takes it apart (sections, image loader, capabilities, the
//!      versions of the commands);
//!   4. powers the card up and resets it (start_hw);
//!   5. writes the context information (the sections, the receive ring,
//!      the command queue) and starts the card's CPUs; waits for ALIVE;
//!   6. on the AX210 family, gives the firmware its PNVM (the radio's
//!      settings for this SKU);
//!   7. reads the card's MAC address;
//!   8. the init commands: extended configuration, NVM done (and the wait
//!      for INIT_COMPLETE), antennas, Bluetooth coexistence, SoC latency,
//!      DQA, always-awake power, the regulatory domain;
//!   9. the MAC, PHY and link contexts, the auxiliary station and its queue
//!      (`radio`);
//!  10. the receive worker and the interrupt; the radio registered with the
//!      kernel (`wifi_register`), whose station does the rest.
//!
//! Only firmware that speaks the MLD API (the 22000 family with firmware
//! 77 and the AX210 family with 89 do) is driven on those families; the
//! 9000 family (firmware 46) takes the older path of `trans1` and
//! `radio1`, which loads an INIT image for the calibration and then the RT
//! one. Left out: hardware
//! scanning (the kernel's station tunes and listens itself), hardware
//! encryption (CCMP is done in software, frames go out with encryption
//! disabled), rate scaling (fixed legacy rates), power saving, DFS
//! channels, 6 GHz, the reduced-power tables, the firmware's debug
//! infrastructure.
//!
//! The registers, structures and sequences come from the Linux iwlwifi
//! driver (pcie/, mvm/, mld/, fw/api/, iwl-csr.h, iwl-prph.h), Copyright(C)
//! 2003-2024 Intel Corporation, licensed "GPL-2.0 OR BSD-3-Clause" and
//! used here under BSD-3-Clause; the code is written anew. See README.md.

#![no_std]
#![no_main]

extern crate alloc;

use iwl_fw::{self as fw, Family, Ucode};
use justdrv::{DeviceInfo, Mmio, Pci, Status, E_IO, E_NODEV, E_NOMEM, RES_MEMORY};
use trans::{Csr, Fail, Trans};
use trans1::Trans1;

mod radio;
mod radio1;
mod trans;
mod trans1;

justdrv::driver! {
    name: "iwlwifi",
    version: "0.1.0",
    probe: probe,
}

/// The MSI-X capability: the kernel programs its first entry when the
/// card has one, MSI otherwise.
const PCI_CAP_MSIX: u8 = 0x11;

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
    if dev.vendor != 0x8086 {
        return E_NODEV;
    }
    let Some(cfg) = fw::trans_cfg(dev.device) else { return E_NODEV };
    justdrv::info!(
        "stage 1: card {:04x}:{:04x}, subsystem {:04x}:{:04x}, revision {:#x}, {}",
        dev.vendor,
        dev.device,
        dev.subsystem_vendor,
        dev.subsystem,
        dev.revision,
        if cfg.integrated { "integrated (CNVi)" } else { "discrete" }
    );
    let Some((n, bar)) = dev.resources.iter().enumerate().find(|(_, r)| r.kind == RES_MEMORY && r.size >= 0x2000) else {
        for (i, r) in dev.resources.iter().enumerate() {
            justdrv::warn!("  BAR {i}: kind {} base {:#x} size {:#x}", r.kind, r.base, r.size);
        }
        justdrv::warn!("stage 1 failed: no memory BAR");
        return E_IO;
    };
    let pci = Pci(dev.id);
    pci.enable(false, true, true);
    let msix = pci.find_capability(PCI_CAP_MSIX, 0).is_some();
    let Some(r) = Mmio::map(bar.base, (bar.size as usize).min(0x10000)) else { return E_NOMEM };
    // Until the firmware says the family, only the Bz/earlier split matters
    // (the wake and reset bits); the device id tells it.
    let probe_csr = Csr::new(r, if cfg.bz { Family::Bz } else { Family::Gen2 });
    let hw_rev = probe_csr.r32(trans::HW_REV);
    justdrv::info!("stage 1: BAR {n} at {:#x} ({} KiB), {}", bar.base, bar.size >> 10, if msix { "MSI-X" } else { "MSI" });
    if hw_rev == u32::MAX {
        justdrv::warn!("stage 1 failed: the card does not answer (registers read all ones)");
        return E_IO;
    }

    // 2. The MAC and the radio.
    if let Err(f) = probe_csr.prepare_card_hw().and_then(|()| probe_csr.finish_nic_init()) {
        return failed(2, f);
    }
    let rf_id = probe_csr.r32(trans::HW_RF_ID);
    justdrv::info!("stage 2: HW_REV {hw_rev:#010x}, HW_RF_ID {rf_id:#010x}");

    // 3. The firmware.
    let Some((family, ucode_name, pnvm_name)) = fw::firmware_for(hw_rev, rf_id) else {
        justdrv::warn!("stage 3 failed: no firmware known for MAC type {:#x} and radio {:#x}", (hw_rev >> 4) & 0xFFF, (rf_id >> 12) & 0xFFF);
        return E_NODEV;
    };
    let Some(file) = justdrv::firmware(ucode_name) else {
        justdrv::warn!("stage 3 failed: {ucode_name} is not in system/firmware");
        return E_NODEV;
    };
    let uc = match Ucode::parse(&file) {
        Ok(u) => u,
        Err(e) => {
            justdrv::warn!("stage 3 failed: {ucode_name}: {e}");
            return E_IO;
        }
    };
    justdrv::info!(
        "stage 3: {ucode_name}, version {}.{} ({}), {} sections, {} commands listed",
        uc.major,
        uc.minor,
        uc.human,
        uc.sections.len(),
        uc.cmd_versions.len()
    );
    if family == Family::Gen1 {
        return probe_gen1(dev, r, cfg, msix, hw_rev, &uc);
    }
    if !uc.has_capa(fw::CAPA_MLD_API) {
        justdrv::warn!("stage 3 failed: this firmware does not speak the MLD API (only that one is written)");
        return E_NODEV;
    }
    let feats = radio::Features::of(&uc);
    justdrv::info!(
        "stage 3: antennas TX {:#x} RX {:#x}, LAR {}, CDB {}, ultra high band {}, RLC_CONFIG version {}, STA_CONFIG version {}, \
         SCD_QUEUE_CONFIG version {}",
        feats.tx_ant,
        feats.rx_ant,
        uc.has_capa(fw::CAPA_LAR_MULTI_MCC),
        feats.cdb,
        feats.wide_channel,
        feats.rlc_version,
        uc.cmd_version(3, 0x0A, 0),
        uc.cmd_version(5, 0x17, 0)
    );

    // 4. Power and reset.
    if (family == Family::Bz) != cfg.bz {
        justdrv::warn!("stage 3 failed: the chip's family {family:?} does not match device {:04x}", dev.device);
        return E_NODEV;
    }
    let csr = Csr::new(r, family);
    if let Err(f) = trans::start_hw(&csr, family, &cfg, msix) {
        return failed(4, f);
    }
    justdrv::info!("stage 4: the card is up");

    // 5. The firmware runs.
    let mut t = match Trans::new(csr, family, cfg, msix, hw_rev, rf_id) {
        Ok(t) => t,
        Err(f) => return failed(5, f),
    };
    let alive = match t.start_fw(&uc) {
        Ok(a) => a,
        Err(f) => return failed(5, f),
    };
    justdrv::info!(
        "stage 5: ALIVE, LMAC {}.{}, UMAC {}, SKU {:#x}/{:#x}/{:#x}",
        alive.lmac_major,
        alive.lmac_minor,
        alive.umac_major,
        alive.sku[0],
        alive.sku[1],
        alive.sku[2]
    );

    // 6. The PNVM (AX210 family).
    match pnvm_name {
        None => justdrv::info!("stage 6: no PNVM for this family"),
        Some(name) => match justdrv::firmware(name) {
            None => justdrv::warn!("stage 6: {name} is not in system/firmware; going on without it"),
            Some(data) => {
                let mac_type = ((t.hw_rev >> 4) & 0xFFF) as u16;
                let rf_type = ((t.rf_id >> 12) & 0xFFF) as u16;
                match fw::pnvm_chunks(&data, alive.sku, mac_type, rf_type) {
                    Err(e) => justdrv::warn!("stage 6: {name}: {e}; going on without it"),
                    Ok(chunks) => match t.load_pnvm(&chunks, uc.has_capa(fw::CAPA_FRAGMENTED_PNVM)) {
                        Ok(()) => justdrv::info!("stage 6: PNVM loaded ({} chunks)", chunks.len()),
                        Err(f) => return failed(6, f),
                    },
                }
            }
        },
    }
    drop(uc);
    drop(file);

    // 7. The address.
    let mac = t.csr.mac_address();
    if !trans::valid_mac(&mac) {
        justdrv::warn!("stage 7 failed: no valid MAC address ({})", mac_text(&mac));
        return E_IO;
    }
    justdrv::info!("stage 7: MAC address {}", mac_text(&mac));

    // 8-10.
    radio::start(dev, t, mac, feats)
}

/// Stages 4-10 on the 9000 family: the INIT image calibrates, the card is
/// reset, the RT image runs with the results.
fn probe_gen1(dev: &DeviceInfo, r: Mmio, cfg: fw::TransCfg, msix: bool, hw_rev: u32, uc: &Ucode<'_>) -> Status {
    let feats = radio::Features::of(uc);
    let g = radio1::Gen1Fw::of(uc, dev.device);
    justdrv::info!(
        "stage 3: 9000 family, antennas TX {:#x} RX {:#x}, PHY config {:#010x}, paging {} KiB, station type API {}",
        feats.tx_ant,
        feats.rx_ant,
        g.phy_config,
        g.paging_size >> 10,
        g.sta_type
    );
    let csr = Csr::new(r, Family::Gen1);
    if let Err(f) = trans::start_hw(&csr, Family::Gen1, &cfg, msix) {
        return failed(4, f);
    }
    justdrv::info!("stage 4: the card is up");
    let mut t = match Trans1::new(csr, cfg, msix, hw_rev) {
        Ok(t) => t,
        Err(f) => return failed(5, f),
    };
    let db = match radio1::calibrate(&mut t, uc, &g, &feats) {
        Ok(db) => db,
        Err(f) => return failed(5, f),
    };
    t.stop();
    if let Err(f) = trans::start_hw(&t.csr, Family::Gen1, &cfg, msix) {
        return failed(5, f);
    }
    let alive = match radio1::run(&mut t, uc, &g) {
        Ok(a) => a,
        Err(f) => return failed(5, f),
    };
    justdrv::info!("stage 5: RT image alive, LMAC {}.{}, UMAC {}", alive.lmac_major, alive.lmac_minor, alive.umac_major);
    justdrv::info!("stage 6: no PNVM for this family");
    let mac = t.csr.mac_address();
    if !trans::valid_mac(&mac) {
        justdrv::warn!("stage 7 failed: no valid MAC address ({})", mac_text(&mac));
        return E_IO;
    }
    justdrv::info!("stage 7: MAC address {}", mac_text(&mac));
    radio1::start(dev, t, mac, feats, &g, &db)
}
