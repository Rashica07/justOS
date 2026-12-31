//! MediaTek 802.11ac/n chips with two antennas, 2.4 and 5 GHz: the USB
//! dongles MT7612U, MT7632U, MT7662U and the PCI Express cards MT7612E,
//! MT7662E, MT7602E. Not yet tried on hardware.
//!
//! Each stage is logged, so that a run on a real one tells how far it got:
//!
//!   1. the vendor interface with two bulk IN and six bulk OUT endpoints,
//!      or the card's registers in memory and its four rings;
//!   2. the chip's number, its EEPROM, the radio's power;
//!   3. the two firmware files from `system/firmware/mediatek`;
//!   4. the ROM patch and the firmware loaded and running;
//!   5. the MAC, its tables and the radio's tables;
//!   6. the first channel, with its first calibrations;
//!   7. transmitter and receiver on;
//!   8. the thread reading the packet endpoint, or the ring;
//!   9. the radio registered with the kernel (`wifi_register`), whose
//!      station does the rest.
//!
//! Left out: 40/80 MHz and 802.11ac rates, the chip's encryption (CCMP is
//! done in software), Bluetooth of the combined chips, the power limits of
//! the single countries, radar channels, power saving.
//!
//! Registers and sequences come from the Linux mt76 driver, BSD-3-Clause-
//! Clear licence; the code is written anew. See README.md.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;
use hw::{Dev, Endpoints, Fail};
use justdrv::usb::{endpoints, speed_name, EndpointDescriptor, UsbInterface, EP_BULK};
use justdrv::{DeviceInfo, Mmio, Pci, Status, BUS_USB, E_IO, E_NODEV, E_NOMEM, RES_MEMORY};
use mt76x2u_hw as lib;

mod hw;
mod pci;
mod radio;

justdrv::driver! {
    name: "mt76x2u",
    version: "0.1.0",
    probe: probe,
}

const PATCH: &str = "mediatek/mt7662_rom_patch.bin";
const FIRMWARE: &str = "mediatek/mt7662.bin";

pub(crate) fn mac_text(m: &[u8]) -> alloc::string::String {
    let v: Vec<_> = m.iter().map(|b| alloc::format!("{b:02x}")).collect();
    v.join(":")
}

fn failed(stage: u32, f: Fail) -> Status {
    justdrv::warn!("stage {stage} failed: {} ({:#010x})", f.0, f.1);
    E_IO
}

fn probe(dev: &DeviceInfo) -> Status {
    if dev.bus == BUS_USB {
        probe_usb(dev)
    } else if dev.vendor == 0x14c3 && matches!(dev.device, 0x7612 | 0x7662 | 0x7602) {
        probe_pci(dev)
    } else {
        E_NODEV
    }
}

fn probe_pci(dev: &DeviceInfo) -> Status {
    let bar = &dev.resources[0];
    if bar.kind != RES_MEMORY || (bar.size as usize) < pci::BAR_SIZE {
        justdrv::warn!("stage 1 failed: BAR 0 is not 1 MiB of memory ({} KiB)", bar.size >> 10);
        return E_NODEV;
    }
    let config = Pci(dev.id);
    config.enable(false, true, true);
    // No power saving of the link (ASPM): the chip loses it.
    if let Some(cap) = config.find_capability(0x10, 0) {
        config.write16(cap + 0x10, config.read16(cap + 0x10) & !3);
    }
    let Some(io) = Mmio::map(bar.base, pci::BAR_SIZE) else { return E_NOMEM };
    let Some(rings) = pci::Rings::new(io) else {
        justdrv::warn!("stage 1 failed: no DMA memory below 4 GiB");
        return E_NOMEM;
    };
    justdrv::info!("stage 1: PCI {:04x}:{:04x}, registers at {:#x}", dev.vendor, dev.device, bar.base);
    match Dev::new_pci(rings) {
        Ok(d) => go(dev, d),
        Err(f) => failed(2, f),
    }
}

fn probe_usb(dev: &DeviceInfo) -> Status {
    if dev.interface == 0 || dev.class != 0xff {
        return E_NODEV;
    }
    // SAFETY: the host controller driver keeps the interface alive while
    // the device exists.
    let iface: &'static UsbInterface = unsafe { &*(dev.interface as *const UsbInterface) };
    // SAFETY: as above.
    let config = unsafe { iface.config() };
    let eps: Vec<EndpointDescriptor> = endpoints(config, iface.number, 0).filter(|e| e.kind() == EP_BULK).collect();
    let ins: Vec<u8> = eps.iter().filter(|e| e.is_in()).map(|e| e.address).collect();
    let outs: Vec<u8> = eps.iter().filter(|e| !e.is_in()).map(|e| e.address).collect();
    justdrv::info!(
        "stage 1: {:04x}:{:04x}, {}, {} bulk IN, {} bulk OUT endpoint(s)",
        dev.vendor,
        dev.device,
        speed_name(iface.speed),
        ins.len(),
        outs.len()
    );
    if ins.len() != 2 || outs.len() != 6 {
        justdrv::warn!("stage 1 failed: two bulk IN and six bulk OUT endpoints wanted");
        return E_NODEV;
    }
    let ep = Endpoints { rx: ins[0], answers: ins[1], commands: outs[0], data: outs[1] };

    match Dev::new(iface, ep) {
        Ok(d) => go(dev, d),
        Err(f) => failed(2, f),
    }
}

/// The stages after the second, the same on both buses.
fn go(dev: &DeviceInfo, mut d: Dev) -> Status {
    let mac = d.eeprom.mac();
    let (two, five) = d.eeprom.bands();
    justdrv::info!("stage 2: MT{:04x} revision {:#x}, MAC {}, 2.4 GHz: {two}, 5 GHz: {five}", d.chip, d.rev, mac_text(&mac));
    if mac == [0; 6] || mac[0] & 1 != 0 {
        justdrv::warn!("stage 2 failed: no MAC address in the EEPROM");
        return E_IO;
    }

    let (Some(patch), Some(fw)) = (justdrv::firmware(PATCH), justdrv::firmware(FIRMWARE)) else {
        justdrv::warn!("stage 3 failed: {PATCH} or {FIRMWARE} is not in system/firmware");
        return E_NODEV;
    };
    let Some(f) = lib::firmware(&fw) else {
        return failed(3, Fail("the firmware file's lengths do not add up", fw.len() as u32));
    };
    justdrv::info!("stage 3: {FIRMWARE} ({} KiB), version {}.{}.{:02}, build {:#x}", fw.len() >> 10, f.version >> 12, f.version >> 8 & 15, f.version & 15, f.build);

    let patched = match d.load_patch(&patch) {
        Ok(p) => p,
        Err(f) => return failed(4, f),
    };
    if let Err(f) = d.load_firmware(&f) {
        return failed(4, f);
    }
    justdrv::info!("stage 4: ROM patch {}, firmware running", if patched { "loaded" } else { "already there" });

    if let Err(f) = d.mac_init() {
        return failed(5, f);
    }
    justdrv::info!("stage 5: MAC and radio tables set up");

    let channels = d.channels();
    if !d.tune(channels[0]) {
        return failed(6, Fail("the firmware did not go to the channel", channels[0] as u32));
    }
    justdrv::info!("stage 6: channel {}", channels[0]);
    d.start();
    if d.rings().is_some() {
        d.steady_link();
    }
    justdrv::info!("stage 7: transmitter and receiver on");
    radio::start(dev, d, mac, channels)
}
