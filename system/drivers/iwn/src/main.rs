//! Intel WiFi Link 5100 and Ultimate N WiFi Link 5300. See README.md.

#![no_std]
#![no_main]

extern crate alloc;

mod radio;

use alloc::format;
use alloc::string::String;
use iwn_hw::fw::Firmware;
use iwn_hw::reg::HW_REV;
use iwn_hw::Io;
use justdrv::{DeviceInfo, Mmio, Pci, Status, E_IO, E_NODEV, E_NOMEM, RES_MEMORY};

justdrv::driver! {
    name: "iwn",
    version: "0.2.3",
    probe: probe,
}

const FIRMWARE: &str = "iwn/iwlwifi-5000-5.ucode";
/// The registers.
pub(crate) const BAR: usize = 0x2000;

pub(crate) struct Regs(pub(crate) Mmio);

impl Io for Regs {
    fn read(&self, reg: u32) -> u32 {
        self.0.read32(reg as usize)
    }
    fn write(&self, reg: u32, value: u32) {
        self.0.write32(reg as usize, value);
    }
    fn delay_us(&self, us: u32) {
        if us >= 1000 {
            justdrv::sleep_ms(u64::from(us.div_ceil(1000)));
        } else {
            // A read across PCIe takes about half a microsecond or more.
            for _ in 0..us * 2 {
                let _ = self.0.read32(HW_REV as usize);
            }
        }
    }
}

pub(crate) fn mac_text(m: &[u8]) -> String {
    m.iter().map(|b| format!("{b:02x}")).collect::<alloc::vec::Vec<_>>().join(":")
}

/// The card's own retry timeout (configuration byte 0x41) gets in the way
/// of the processor's idle states.
pub fn no_retry_timeout(pci: &Pci) {
    pci.write32(0x40, pci.read32(0x40) & !0xff00);
}

fn probe(dev: &DeviceInfo) -> Status {
    let is_5100 = match (dev.vendor, dev.device) {
        (0x8086, 0x4232 | 0x4237) => true,
        (0x8086, 0x4235 | 0x4236) => false,
        _ => return E_NODEV,
    };
    justdrv::info!(
        "stage 1: card {:04x}:{:04x}, subsystem {:04x}:{:04x}",
        dev.vendor, dev.device, dev.subsystem_vendor, dev.subsystem
    );
    let bar = dev.resources[0];
    if bar.kind != RES_MEMORY || (bar.size as usize) < BAR {
        justdrv::warn!("BAR 0 is not the registers");
        return E_IO;
    }
    let pci = Pci(dev.id);
    pci.enable(false, true, true);
    // The retry timeout disturbs the card's sleep states.
    no_retry_timeout(&pci);
    let aspm = pci.find_capability(0x10, 0).map_or(0, |cap| pci.read16(cap + 0x10) & 3) as u8;
    let Some(regs) = Mmio::map(bar.base, BAR) else { return E_NOMEM };
    let regs = Regs(regs);
    let revision = regs.read(HW_REV);
    if revision == u32::MAX {
        justdrv::warn!("the registers do not answer");
        return E_IO;
    }
    let Some(file) = justdrv::firmware(FIRMWARE) else {
        justdrv::warn!("firmware {FIRMWARE} is missing");
        return E_IO;
    };
    let fw = match Firmware::parse(&file) {
        Ok(fw) => fw,
        Err(e) => {
            justdrv::warn!("firmware {FIRMWARE}: {} ({:#x})", e.0, e.1);
            return E_IO;
        }
    };
    let v = fw.version;
    justdrv::info!(
        "stage 2: registers answer, revision {revision:#x} (type {}), ASPM {aspm}, firmware {}.{}.{}.{}",
        revision >> 4 & 0x1f, v[0], v[1], v[2], v[3]
    );
    radio::start(dev, regs, fw, aspm, is_5100)
}
