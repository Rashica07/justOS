//! G-PHY (802.11g baseband) and Broadcom 2050 radio register access and channel tuning.

use crate::Io;

/// 802.11 core MMIO registers for indirect PHY & Radio access.
pub const PHY_VER: u32 = 0x03E0;
pub const PHY_RADIO: u32 = 0x03E2;
/// Current channel reported to the running PSM microcode (`B43_MMIO_CHANNEL`).
pub const MMIO_CHANNEL: u32 = 0x03F0;
pub const RADIO_CTL: u32 = 0x03F6;
pub const RADIO_CTL_ID: u16 = 0x0001;
pub const RADIO_DATA_HI: u32 = 0x03F8;
pub const RADIO_DATA_LO: u32 = 0x03FA;
pub const PHY_ADDR: u32 = 0x03FC;
pub const PHY_DATA: u32 = 0x03FE;

/// Radio 2050 channel register.
pub const RADIO2050_CHANNEL: u16 = 0x0043;
/// G-PHY channel/RF control register.
pub const GPHY_RF_CHANNEL: u16 = 0x0008;

/// 2.4 GHz 802.11b/g channels supported by BCM4311/BCM4312.
pub const CHANNELS_2G: [u8; 13] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];

/// Broadcom Radio 2050 synthesizer channel codes for 2.4 GHz channels 1..=14
/// (`b43_radio_channel_codes_bg` from Linux `b43/phy_g.c`).
pub const RADIO_CHANNEL_CODES_BG: [u8; 14] = [12, 17, 22, 27, 32, 37, 42, 47, 52, 57, 62, 67, 72, 84];

/// Decoded PHY & Radio identity from the 802.11 core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhyInfo {
    pub analog_rev: u8,
    pub phy_type: u8,
    pub phy_rev: u8,
    pub radio_manuf: u16,
    pub radio_id: u16,
    pub radio_rev: u8,
}

/// Reads PHY version and Radio 2050 ID registers from the 802.11 core.
pub fn probe<T: Io>(io: &T) -> PhyInfo {
    let ver = io.read16(PHY_VER);
    // Write B43_RADIOCTL_ID (0x0001) to RADIO_CTL to read radio ID words.
    io.write16(RADIO_CTL, RADIO_CTL_ID);
    let lo = io.read16(RADIO_DATA_LO);
    let hi = io.read16(RADIO_DATA_HI);
    let id_raw = ((hi as u32) << 16) | (lo as u32);
    PhyInfo {
        analog_rev: ((ver >> 12) & 0x0F) as u8,
        phy_type: ((ver >> 8) & 0x0F) as u8,
        phy_rev: (ver & 0xFF) as u8,
        radio_manuf: (id_raw & 0x0FFF) as u16,
        radio_id: ((id_raw >> 12) & 0xFFFF) as u16,
        radio_rev: ((id_raw >> 28) & 0x0F) as u8,
    }
}

/// Reads a 16-bit G-PHY register via indirect `PHY_ADDR` / `PHY_DATA`.
pub fn read<T: Io>(io: &T, reg: u16) -> u16 {
    io.write16(PHY_ADDR, reg);
    io.read16(PHY_DATA)
}

/// Writes a 16-bit G-PHY register via indirect `PHY_ADDR` / `PHY_DATA`.
pub fn write<T: Io>(io: &T, reg: u16, val: u16) {
    io.write16(PHY_ADDR, reg);
    io.write16(PHY_DATA, val);
}

/// Tunes Radio 2050 + G-PHY to 2.4 GHz channel `ch` (1..=13) using
/// `b43_radio_channel_codes_bg` and informs the running PSM via `MMIO_CHANNEL`.
pub fn set_channel<T: Io>(io: &T, ch: u8) -> bool {
    let Some(&code) = RADIO_CHANNEL_CODES_BG.get((ch as usize).wrapping_sub(1)) else {
        return false;
    };
    if !(1..=13).contains(&ch) {
        return false;
    }
    write(io, GPHY_RF_CHANNEL, ch as u16);
    io.write16(MMIO_CHANNEL, ch as u16);
    io.write16(RADIO_CTL, RADIO2050_CHANNEL);
    io.write16(RADIO_DATA_LO, code as u16);
    io.delay_us(50);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    struct FakePhyIo {
        phy_ver: u16,
        radio_lo: Cell<u16>,
        radio_hi: u16,
        phy_addr: Cell<u16>,
        phy_data: Cell<u16>,
        radio_ctl: Cell<u16>,
    }

    impl Io for FakePhyIo {
        fn read32(&self, _offset: u32) -> u32 {
            0
        }
        fn read16(&self, offset: u32) -> u16 {
            match offset {
                PHY_VER => self.phy_ver,
                RADIO_DATA_LO => self.radio_lo.get(),
                RADIO_DATA_HI => self.radio_hi,
                PHY_DATA => self.phy_data.get(),
                _ => 0,
            }
        }
        fn write32(&self, _offset: u32, _val: u32) {}
        fn write16(&self, offset: u32, val: u16) {
            match offset {
                PHY_ADDR => self.phy_addr.set(val),
                PHY_DATA => self.phy_data.set(val),
                RADIO_CTL => self.radio_ctl.set(val),
                RADIO_DATA_LO => self.radio_lo.set(val),
                _ => {}
            }
        }
        fn set_window(&self, _addr: u32) {}
        fn delay_us(&self, _us: u32) {}
    }

    #[test]
    fn probe_should_decode_gphy_and_radio2050_ids() {
        // analog=2, type=2 (G-PHY), rev=7 => 0x2207
        // radio_rev=5, radio_id=0x2050, manuf=0x17f => (5<<28) | (0x2050<<12) | 0x17f = 0x5205_017f
        let io = FakePhyIo {
            phy_ver: 0x2207,
            radio_lo: Cell::new(0x017f),
            radio_hi: 0x5205,
            phy_addr: Cell::new(0),
            phy_data: Cell::new(0),
            radio_ctl: Cell::new(0),
        };
        let info = probe(&io);
        assert_eq!(info.phy_type, 2);
        assert_eq!(info.phy_rev, 7);
        assert_eq!(info.radio_id, 0x2050);
        assert_eq!(info.radio_manuf, 0x017F);
        assert_eq!(info.radio_rev, 5);
    }

    #[test]
    fn set_channel_should_reject_out_of_band_and_tune_valid() {
        let io = FakePhyIo {
            phy_ver: 0,
            radio_lo: Cell::new(0),
            radio_hi: 0,
            phy_addr: Cell::new(0),
            phy_data: Cell::new(0),
            radio_ctl: Cell::new(0),
        };
        assert!(!set_channel(&io, 0));
        assert!(!set_channel(&io, 14));
        assert!(set_channel(&io, 6));
        assert_eq!(io.phy_addr.get(), GPHY_RF_CHANNEL);
        assert_eq!(io.phy_data.get(), 6);
        assert_eq!(io.radio_ctl.get(), RADIO2050_CHANNEL);
        assert_eq!(io.radio_lo.get(), 37); // b43_radio_channel_codes_bg[5]
    }

    #[test]
    fn register_constants_should_match_linux_b43_literals() {
        use crate::regs::{MAC_CTL_IHR_ENABLED, SSB_TMSLOW_80211_GMODE, SSB_TMSLOW_80211_PHY_CLKEN, SSB_TMSLOW_80211_PHY_RESET};
        assert_eq!(SSB_TMSLOW_80211_GMODE, 0x2000_0000);
        assert_eq!(SSB_TMSLOW_80211_PHY_CLKEN, 0x0004_0000);
        assert_eq!(SSB_TMSLOW_80211_PHY_RESET, 0x0008_0000);
        assert_eq!(MAC_CTL_IHR_ENABLED, 0x0000_0400);
        assert_eq!(PHY_ADDR, 0x03FC);
        assert_eq!(PHY_DATA, 0x03FE);
        assert_eq!(RADIO_CTL, 0x03F6);
        assert_eq!(RADIO_CTL_ID, 0x0001);
        assert_eq!(RADIO_DATA_HI, 0x03F8);
        assert_eq!(RADIO_DATA_LO, 0x03FA);
    }
}
