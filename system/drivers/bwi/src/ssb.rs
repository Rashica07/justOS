//! SSB (Sonics Silicon Backplane) core enumeration and ChipCommon inspection.

use alloc::vec::Vec;

use crate::regs::*;
use crate::{Error, Io};

/// One discovered core on the Sonics Silicon Backplane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Core {
    /// Zero-based index on the backplane.
    pub index: u8,
    /// SSB core code (e.g. `0x800` ChipCommon, `0x812` 802.11).
    pub id: u16,
    /// Core revision reconstructed from `SSB_IDHIGH`.
    pub rev: u8,
    /// Base address on the backplane (to write into `PCI_BAR0_WIN`).
    pub base: u32,
}

impl Core {
    /// Human-readable name for common SSB cores.
    pub fn name(self) -> &'static str {
        match self.id {
            CORE_CHIPCOMMON => "ChipCommon",
            CORE_PCI => "PCI",
            CORE_80211 => "802.11",
            CORE_PCIE => "PCIe",
            _ => "other",
        }
    }
}

/// Summary of the Broadcom chip discovered via ChipCommon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChipInfo {
    pub chip_id: u16,
    pub chip_rev: u8,
    pub package: u8,
    pub reported_cores: u8,
}

/// Result of enumerating an SSB backplane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backplane {
    pub chip: ChipInfo,
    pub cores: Vec<Core>,
}

impl Backplane {
    /// Returns the first core matching `id`, if present.
    pub fn find(&self, id: u16) -> Option<Core> {
        self.cores.iter().copied().find(|c| c.id == id)
    }

    /// Suggests the expected `b43` firmware file name for an 802.11 core rev.
    pub fn suggested_firmware(dot11_rev: u8) -> &'static str {
        match dot11_rev {
            5..=10 => "b43/ucode5.fw",
            11..=12 => "b43/ucode11.fw",
            13..=14 => "b43/ucode13.fw",
            15 => "b43/ucode15.fw",
            _ => "b43/ucode-unknown.fw",
        }
    }
}

/// Extracts `(core_id, core_rev)` from an `SSB_IDHIGH` register value.
pub fn decode_idhigh(idhigh: u32) -> (u16, u8) {
    let id = ((idhigh & SSB_IDHIGH_CC_MASK) >> SSB_IDHIGH_CC_SHIFT) as u16;
    let rev_lo = idhigh & SSB_IDHIGH_RCLO_MASK;
    let rev_hi = (idhigh & SSB_IDHIGH_RCHI_MASK) >> SSB_IDHIGH_RCHI_SHIFT;
    (id, (rev_lo | rev_hi) as u8)
}

/// Enumerates ChipCommon and all cores on the SSB backplane through BAR0.
pub fn enumerate<T: Io>(io: &T) -> Result<Backplane, Error> {
    io.set_window(SSB_ENUM_BASE);
    let first_idhigh = io.read32(SSB_IDHIGH);
    if first_idhigh == u32::MAX || first_idhigh == 0 {
        return Err(Error::NoResponse);
    }

    let (first_id, first_rev) = decode_idhigh(first_idhigh);
    if first_id != CORE_CHIPCOMMON {
        return Err(Error::MissingCore(CORE_CHIPCOMMON));
    }

    let cc_val = io.read32(CC_CHIPID);
    if cc_val == u32::MAX {
        return Err(Error::NoResponse);
    }
    let chip_id = (cc_val & CC_ID_MASK) as u16;
    let chip_rev = ((cc_val >> CC_REV_SHIFT) & CC_REV_MASK) as u8;
    let package = ((cc_val >> CC_PKG_SHIFT) & CC_PKG_MASK) as u8;
    let reported_cores = if first_rev >= 4 { ((cc_val >> CC_NRCORES_SHIFT) & CC_NRCORES_MASK) as u8 } else { 0 };

    let count = if reported_cores > 0 { (reported_cores as u32).min(SSB_MAX_CORES) } else { SSB_MAX_CORES };

    let mut cores = Vec::new();
    for idx in 0..count {
        let base = SSB_ENUM_BASE + idx * SSB_CORE_SIZE;
        io.set_window(base);
        let idhigh = io.read32(SSB_IDHIGH);
        if idhigh == u32::MAX || idhigh == 0 {
            break;
        }
        let (id, rev) = decode_idhigh(idhigh);
        cores.push(Core { index: idx as u8, id, rev, base });
    }

    if !cores.iter().any(|c| c.id == CORE_80211) {
        return Err(Error::MissingCore(CORE_80211));
    }

    // Restore window to ChipCommon.
    io.set_window(SSB_ENUM_BASE);
    Ok(Backplane { chip: ChipInfo { chip_id, chip_rev, package, reported_cores }, cores })
}

/// Returns whether the SSB core at `core_base` currently has its clock enabled and is out of reset.
pub fn core_is_enabled<T: Io>(io: &T, core_base: u32) -> bool {
    io.set_window(core_base);
    let tmslow = io.read32(SSB_TMSLOW);
    (tmslow & (SSB_TMSLOW_RESET | SSB_TMSLOW_REJECT | SSB_TMSLOW_CLOCK)) == SSB_TMSLOW_CLOCK
}

/// Resets and enables an SSB core at `core_base` with `core_flags` (e.g. `SSB_TMSLOW_80211_PHY_CLKEN`).
pub fn core_enable<T: Io>(io: &T, core_base: u32, core_flags: u32) {
    io.set_window(core_base);
    // Disable/reset first so the core starts from a clean state.
    let mut tmslow = io.read32(SSB_TMSLOW);
    if tmslow & SSB_TMSLOW_CLOCK != 0 {
        io.write32(SSB_TMSLOW, tmslow | SSB_TMSLOW_REJECT);
        io.delay_us(10);
    }
    io.write32(SSB_TMSLOW, SSB_TMSLOW_RESET | SSB_TMSLOW_CLOCK | SSB_TMSLOW_FGC | core_flags);
    let _ = io.read32(SSB_TMSLOW);
    io.delay_us(10);

    // Release reset while keeping force-gated clocks on, then drop FGC.
    tmslow = SSB_TMSLOW_CLOCK | SSB_TMSLOW_FGC | core_flags;
    io.write32(SSB_TMSLOW, tmslow);
    let _ = io.read32(SSB_TMSLOW);
    io.delay_us(10);

    io.write32(SSB_TMSLOW, SSB_TMSLOW_CLOCK | core_flags);
    let _ = io.read32(SSB_TMSLOW);
    io.delay_us(10);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    struct FakeIo {
        win: Cell<u32>,
        cores: [(u32, Cell<u32>); 4],
        cc_chipid: u32,
    }

    impl Io for FakeIo {
        fn read32(&self, offset: u32) -> u32 {
            let idx = ((self.win.get() - SSB_ENUM_BASE) / SSB_CORE_SIZE) as usize;
            if offset == CC_CHIPID && idx == 0 {
                return self.cc_chipid;
            }
            if offset == SSB_IDHIGH {
                return self.cores.get(idx).map_or(0, |c| c.0);
            }
            if offset == SSB_TMSLOW {
                return self.cores.get(idx).map_or(0, |c| c.1.get());
            }
            0
        }

        fn read16(&self, _offset: u32) -> u16 {
            0
        }

        fn write32(&self, offset: u32, val: u32) {
            let idx = ((self.win.get() - SSB_ENUM_BASE) / SSB_CORE_SIZE) as usize;
            if offset == SSB_TMSLOW {
                if let Some(c) = self.cores.get(idx) {
                    c.1.set(val);
                }
            }
        }

        fn write16(&self, _offset: u32, _val: u16) {}

        fn set_window(&self, addr: u32) {
            self.win.set(addr);
        }

        fn delay_us(&self, _us: u32) {}
    }

    fn encode_idhigh(id: u16, rev: u8) -> u32 {
        let rclo = (rev & 0x0F) as u32;
        let rchi = ((rev as u32) & 0x30) << SSB_IDHIGH_RCHI_SHIFT;
        ((id as u32) << SSB_IDHIGH_CC_SHIFT) | rclo | rchi
    }

    #[test]
    fn decode_idhigh_should_reconstruct_core_id_and_rev() {
        let raw = encode_idhigh(CORE_80211, 13);
        assert_eq!(decode_idhigh(raw), (CORE_80211, 13));
    }

    #[test]
    fn enumerate_should_find_bcm4311_cores_and_chip_info() {
        let io = FakeIo {
            win: Cell::new(0),
            cores: [
                (encode_idhigh(CORE_CHIPCOMMON, 17), Cell::new(0)),
                (encode_idhigh(CORE_80211, 11), Cell::new(0)),
                (encode_idhigh(CORE_PCIE, 1), Cell::new(0)),
                (0, Cell::new(0)),
            ],
            // 3 cores, pkg 0, rev 1, chip 0x4311
            cc_chipid: (3 << CC_NRCORES_SHIFT) | (1 << CC_REV_SHIFT) | 0x4311,
        };
        let bp = enumerate(&io).expect("enumeration should succeed");
        assert_eq!(bp.chip.chip_id, 0x4311);
        assert_eq!(bp.chip.chip_rev, 1);
        assert_eq!(bp.find(CORE_80211).map(|c| c.rev), Some(11));
        assert_eq!(Backplane::suggested_firmware(11), "b43/ucode11.fw");
        assert_eq!(Backplane::suggested_firmware(5), "b43/ucode5.fw");
    }

    #[test]
    fn enumerate_should_fail_when_bus_unresponsive() {
        let io = FakeIo { win: Cell::new(0), cores: [const { (u32::MAX, Cell::new(0)) }; 4], cc_chipid: u32::MAX };
        assert_eq!(enumerate(&io), Err(Error::NoResponse));
    }

    #[test]
    fn core_enable_should_clear_reset_and_set_clock() {
        let io = FakeIo {
            win: Cell::new(0),
            cores: [
                (encode_idhigh(CORE_CHIPCOMMON, 17), Cell::new(0)),
                (encode_idhigh(CORE_80211, 10), Cell::new(SSB_TMSLOW_RESET)),
                (0, Cell::new(0)),
                (0, Cell::new(0)),
            ],
            cc_chipid: (2 << CC_NRCORES_SHIFT) | 0x4311,
        };
        let dot11_base = SSB_ENUM_BASE + SSB_CORE_SIZE;
        assert!(!core_is_enabled(&io, dot11_base));
        core_enable(&io, dot11_base, SSB_TMSLOW_80211_PHY_CLKEN);
        assert!(core_is_enabled(&io, dot11_base));
        assert_eq!(io.cores[1].1.get(), SSB_TMSLOW_CLOCK | SSB_TMSLOW_80211_PHY_CLKEN);
    }
}
