//! justOS driver for Qualcomm Wi-Fi 6 cards (QCA6390, WCN6855, QCN9074).
//!
//! Only the first stages are written: map the card, reset it the way the
//! Linux ath11k driver does, reset MHI and report what the boot ROM says.
//! Firmware download, QMI and WMI are still missing, so no radio is
//! registered. The sequences follow the Linux ath11k driver (The Linux
//! Foundation, Qualcomm Innovation Center), ISC licence; written again in
//! Rust, no code copied.
#![no_std]
#![no_main]
use justdrv::{DeviceInfo, Mmio, Pci, Status, E_IO, E_NODEV, RES_MEMORY};

justdrv::driver! { name: "ath11k", version: "0.1.0", probe: probe, }

const WINDOW: usize = 0x310c;
const MHI_CTRL: usize = 0x38;
const MHI_STATUS: usize = 0x48;
const BHI_OFF: usize = 0x28;
const BHI_EXECENV: usize = 0x28;

struct Dev(Mmio);
impl Dev {
    fn at(&self, off: usize) -> usize {
        if off < 0x80000 {
            return off;
        }
        self.0.write32(WINDOW, 0x4000_0000 | ((off >> 19) & 0x3f) as u32);
        0x80000 + (off & 0x7ffff)
    }
    fn r(&self, off: usize) -> u32 {
        let a = self.at(off);
        self.0.read32(a)
    }
    fn w(&self, off: usize, v: u32) {
        let a = self.at(off);
        self.0.write32(a, v)
    }

    fn sw_reset(&self) {
        justdrv::sleep_ms(100);
        for _ in 0..5 {
            if self.r(0x1e0_81b0) == 0x111 {
                break;
            }
            let v = self.r(0x1e4_02bc);
            self.w(0x1e4_02bc, v | 0x10);
            justdrv::sleep_ms(5);
        }
        self.w(0x1e0_8228, 2);
        let v = self.r(0x1f8_031c);
        self.w(0x1f8_031c, v & !0x4);
        let _ = self.r(0x1f8_0500);
        self.w(0x1f8_0504, 0);
        let _ = self.r(0x1f8_060c);
        let v = self.r(0x3008);
        self.w(0x3008, v | 2);
        justdrv::sleep_ms(10);
        self.w(0x3008, v & !2);
        justdrv::sleep_ms(10);
    }

    fn mhi_reset(&self) -> bool {
        let v = self.r(MHI_CTRL);
        self.w(MHI_CTRL, v | 2);
        justdrv::wait_until(500, || self.r(MHI_CTRL) & 2 == 0)
    }
}

fn probe(dev: &DeviceInfo) -> Status {
    if dev.vendor != 0x17cb || !matches!(dev.device, 0x1101 | 0x1103 | 0x1104) {
        return E_NODEV;
    }
    let name = match dev.device {
        0x1101 => "QCA6390",
        0x1103 => "WCN6855",
        _ => "QCN9074",
    };
    justdrv::info!("stage 1: card {:04x}:{:04x} ({name})", dev.vendor, dev.device);
    let Some(bar) = dev.resources.iter().find(|r| r.kind == RES_MEMORY && r.size >= 0x10_0000) else {
        justdrv::warn!("no memory BAR");
        return E_IO;
    };
    Pci(dev.id).enable(false, true, true);
    let Some(m) = Mmio::map(bar.base, bar.size as usize) else {
        justdrv::warn!("cannot map BAR 0");
        return E_IO;
    };
    let d = Dev(m);
    d.sw_reset();
    if !d.mhi_reset() {
        justdrv::warn!("stage 2: MHI reset did not finish");
        return E_IO;
    }
    let st = d.r(MHI_STATUS);
    let bhi = d.r(BHI_OFF) as usize;
    let ee = if bhi != 0 && bhi < 0x80000 { d.r(bhi + BHI_EXECENV) } else { 0xff };
    justdrv::info!("stage 2: MHI state {}, exec env {ee}", st >> 8 & 0xff);
    justdrv::warn!("firmware download, QMI and WMI are not written yet: no radio registered");
    E_IO
}
