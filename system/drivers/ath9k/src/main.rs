//! Atheros 802.11n PCIe Wi-Fi of the AR9002 family (AR9285, AR9287), not yet
//! tried on hardware. No firmware file: the chip is driven through its
//! registers.
//!
//! The log says how far it got on a real card:
//!
//!   1. the memory BAR mapped;
//!   2. the chip powered on and identified, its EEPROM read and checked;
//!   3. reset, initialisation tables and calibration on channel 1;
//!   4. the DMA rings, the interrupt and the worker thread;
//!   5. the radio registered with the kernel (`wifi_register`), whose
//!      station does the rest, encryption included.
//!
//! See README.md for what is left out. The registers, tables and sequences
//! come from the Linux ath9k driver (ISC, Copyright (c) 2008-2011 Atheros
//! Communications Inc.; the notice is in src/lib.rs).

#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::String;
use ath9k_hw::hw::{frequency, Ath};
use ath9k_hw::{Chip, Io};
use justdrv::{DeviceInfo, Mmio, Pci, Status, E_IO, E_NODEV, E_NOMEM, RES_MEMORY};

mod radio;

justdrv::driver! {
    name: "ath9k",
    version: "0.1.0",
    probe: probe,
}

/// The card's registers.
pub(crate) struct Regs(pub(crate) Mmio);

/// Bytes of BAR 0 that hold registers.
const BAR_SIZE: usize = 0x10000;

impl Io for Regs {
    fn read(&self, reg: u32) -> u32 {
        self.0.read32(reg as usize)
    }

    fn write(&self, reg: u32, value: u32) {
        self.0.write32(reg as usize, value);
    }

    /// Below a millisecond the time of register reads is used (about half a
    /// microsecond each on PCIe), above it the thread sleeps.
    fn delay_us(&self, us: u32) {
        if us >= 1000 {
            justdrv::sleep_ms(us.div_ceil(1000) as u64);
        } else {
            for _ in 0..us * 2 {
                let _ = self.read(ath9k_hw::regs::AR_SREV);
            }
        }
    }
}

pub(crate) fn mac_text(m: &[u8]) -> String {
    let mut s = String::new();
    for (i, b) in m.iter().enumerate() {
        if i > 0 {
            s.push(':');
        }
        s.push_str(&alloc::format!("{b:02x}"));
    }
    s
}

fn probe(dev: &DeviceInfo) -> Status {
    let Some(chip) = Chip::from_pci(dev.vendor, dev.device) else { return E_NODEV };
    justdrv::info!(
        "stage 1: {} {:04x}:{:04x}, subsystem {:04x}:{:04x}",
        chip.name(),
        dev.vendor,
        dev.device,
        dev.subsystem_vendor,
        dev.subsystem
    );
    let bar = dev.resources[0];
    if bar.kind != RES_MEMORY || (bar.size as usize) < BAR_SIZE {
        justdrv::warn!("stage 1 failed: BAR 0 is not 64 KiB of memory");
        return E_IO;
    }
    let pci = Pci(dev.id);
    pci.enable(false, true, true);
    // No retries of the configuration space (pci.c: they upset some
    // machines' PCI express links).
    let v = pci.read32(0x40);
    if v & 0x0000_ff00 != 0 {
        pci.write32(0x40, v & 0xffff_00ff);
    }
    let Some(map) = Mmio::map(bar.base, BAR_SIZE) else { return E_NOMEM };

    let mut ath = match Ath::attach(Regs(map), chip) {
        Ok(a) => a,
        Err(f) => {
            justdrv::warn!("stage 2 failed: {} ({:#010x})", f.0, f.1);
            return E_IO;
        }
    };
    justdrv::info!(
        "stage 2: {} revision {}, EEPROM version 14.{}, MAC {}, {} transmit and {} receive chain(s)",
        chip.name(),
        ath.rev,
        ath.eep.minor(),
        mac_text(&ath.mac),
        ath.tx_chainmask.count_ones(),
        ath.rx_chainmask.count_ones()
    );

    let Some(first) = frequency(1) else { return E_IO };
    if let Err(f) = ath.reset(first) {
        justdrv::warn!("stage 3 failed: {} ({:#010x})", f.0, f.1);
        return E_IO;
    }
    justdrv::info!("stage 3: reset and calibrated on channel 1");

    radio::start(dev, ath)
}
