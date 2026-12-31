//! Realtek 802.11n/ac PCIe and USB (rtw88) chip data and encoders, kept apart from
//! the driver so that they are tested on the build machine: the register
//! map, the condition-tile walker of the register tables and the RTL8723D,
//! RTL8812A, RTL8821A,
//! RTL8821C, RTL8822B and RTL8822C tables, the eFuse map, the firmware
//! headers, the power sequences, the
//! FIFO layout, the transmit and receive descriptors and the firmware
//! (H2C) messages.
//!
//! The values come from the Linux rtw88 driver (main.h, reg.h, phy.c,
//! efuse.c, fw.c, mac.c, pci.c, usb.c, tx.h, rx.h, rtw8723x.c/h, rtw8723d*.c/h,
//! rtw88xxa.c/h, rtw8812a*.c, rtw8821a*.c, rtw8821c*.c/h, rtw8822b*.c/h,
//! rtw8822c*.c/h),
//! Copyright(c)
//! 2018-2024 Realtek Corporation, dual licensed GPL-2.0 OR BSD-3-Clause;
//! used under the BSD-3-Clause terms, the code written anew.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;

pub mod table8188e;
pub mod table8192c;
pub mod table8723d;
pub mod table8812a;
pub mod table8814a;
pub mod table8821a;
pub mod table8821c;
pub mod table8822b;
pub mod table8822c;

/// Register addresses (reg.h, rtw8821c.h, pci.h).
pub mod reg {
    pub const SYS_FUNC_EN: u16 = 0x0002;
    pub const SYS_PW_CTRL: u16 = 0x0004;
    pub const SYS_CLK_CTRL: u16 = 0x0008;
    pub const RSV_CTRL: u16 = 0x001C;
    pub const RF_CTRL: u16 = 0x001F;
    pub const AFE_CTRL1: u16 = 0x0024;
    pub const AFE_CTRL2: u16 = 0x0028;
    pub const EFUSE_CTRL: u16 = 0x0030;
    pub const LDO_EFUSE_CTRL: u16 = 0x0034;
    pub const GPIO_MUXCFG: u16 = 0x0040;
    pub const LED_CFG: u16 = 0x004C;
    pub const PAD_CTRL1: u16 = 0x0064;
    pub const HCI_OPT_CTRL: u16 = 0x0074;
    pub const MCUFW_CTRL: u16 = 0x0080;
    pub const HIMR0: u16 = 0x00B0;
    pub const HISR0: u16 = 0x00B4;
    pub const HIMR1: u16 = 0x00B8;
    pub const HISR1: u16 = 0x00BC;
    pub const WLRF1: u16 = 0x00EC;
    pub const SYS_CFG1: u16 = 0x00F0;
    pub const CR: u16 = 0x0100;
    pub const TXDMA_PQ_MAP: u16 = 0x010C;
    pub const RXFF_BNDY: u16 = 0x011C;
    pub const FE1IMR: u16 = 0x0120;
    pub const H2CQ_CSR: u16 = 0x1330;
    pub const FIFOPAGE_CTRL_2: u16 = 0x0204;
    pub const AUTO_LLT_V1: u16 = 0x0208;
    pub const TXDMA_STATUS: u16 = 0x0210;
    pub const RQPN_CTRL_2: u16 = 0x022C;
    pub const FIFOPAGE_INFO_1: u16 = 0x0230;
    pub const FIFOPAGE_INFO_2: u16 = 0x0234;
    pub const FIFOPAGE_INFO_3: u16 = 0x0238;
    pub const FIFOPAGE_INFO_4: u16 = 0x023C;
    pub const FIFOPAGE_INFO_5: u16 = 0x0240;
    pub const H2C_HEAD: u16 = 0x0244;
    pub const H2C_TAIL: u16 = 0x0248;
    pub const H2C_READ_ADDR: u16 = 0x024C;
    pub const H2C_INFO: u16 = 0x0254;
    pub const FWHW_TXQ_CTRL: u16 = 0x0420;
    pub const BCNQ_BDNY_V1: u16 = 0x0424;
    pub const BCNQ1_BDNY_V1: u16 = 0x0456;
    pub const DATA_SC: u16 = 0x0483;
    pub const TXPAUSE: u16 = 0x0522;
    pub const BCN_CTRL: u16 = 0x0550;
    pub const USTIME_TSF: u16 = 0x055C;
    pub const TCR: u16 = 0x0604;
    pub const RCR: u16 = 0x0608;
    pub const MACID: u16 = 0x0610;
    pub const BSSID: u16 = 0x0618;
    pub const USTIME_EDCA: u16 = 0x0638;
    pub const RXFLTMAP0: u16 = 0x06A0;
    pub const RXFLTMAP2: u16 = 0x06A4;
    pub const CCK_CHECK: u16 = 0x0454;
    pub const HMETFR: u16 = 0x01CC;
    pub const HMEBOX0: u16 = 0x01D0;
    pub const HMEBOX0_EX: u16 = 0x01F0;
    pub const CPU_DMEM_CON: u16 = 0x1080;
    pub const CR_EXT: u16 = 0x1100;
    pub const DDMA_CH0SA: u16 = 0x1200;
    pub const DDMA_CH0DA: u16 = 0x1204;
    pub const DDMA_CH0CTRL: u16 = 0x1208;
    pub const LTECOEX_CTRL: u16 = 0x1700;
    pub const LTECOEX_WDATA: u16 = 0x1704;
    pub const LTECOEX_RDATA: u16 = 0x1708;
    pub const FW_DBG7: u16 = 0x10FC;
    pub const H2C_PKT_READADDR: u16 = 0x10D0;
    pub const H2C_PKT_WRITEADDR: u16 = 0x10D4;
    pub const HIMR3: u16 = 0x10B8;
    pub const HISR3: u16 = 0x10BC;
    pub const RFECTL: u16 = 0x0CB8;
    pub const RF_WRITE: u16 = 0x0C90;
    pub const RF_READ_BASE: u16 = 0x2800;
    pub const TXPWR_BASE: u16 = 0x1D00;

    // PCI DMA (pci.h).
    pub const PCI_CTRL: u16 = 0x0300;
    pub const PCI_CTRL3: u16 = 0x0303;
    pub const BCN_WORK: u16 = 0x0383;
    pub const RWPTR_CLR: u16 = 0x039C;
    pub const BCNQ_DESA: u16 = 0x0308;
    pub const RXQ_DESA: u16 = 0x0338;
    pub const RXQ_NUM: u16 = 0x0382;
    pub const RXQ_IDX: u16 = 0x03B4;
    pub const H2CQ_DESA: u16 = 0x1320;
    pub const H2CQ_NUM: u16 = 0x1328;
    pub const H2CQ_IDX: u16 = 0x132C;
    pub const MGMTQ_DESA: u16 = 0x0310;
    pub const MGMTQ_NUM: u16 = 0x0380;
    pub const MGMTQ_IDX: u16 = 0x03B0;
    pub const BEQ_DESA: u16 = 0x0328;
    pub const BEQ_NUM: u16 = 0x0388;
    pub const BEQ_IDX: u16 = 0x03A8;
}

/// Bits of the interrupt registers used.
pub mod irq {
    pub const ROK: u32 = 1 << 0;
    pub const BEDOK: u32 = 1 << 4;
    pub const MGNTDOK: u32 = 1 << 6;
    pub const C2HCMD: u32 = 1 << 10;
    /// HIMR0 as the driver programs it.
    pub const HIMR0: u32 = ROK | (1 << 2) | (1 << 3) | BEDOK | (1 << 5) | MGNTDOK | (1 << 7) | C2HCMD | (1 << 14);
    pub const HIMR1: u32 = 1 << 9;
    pub const HIMR3: u32 = 1 << 16;
}

/// The chips this driver knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// 802.11n, one path, 2.4 GHz only, an 8051-style WLAN CPU.
    Rtl8723d,
    /// 802.11ac, one path, USB only here, the 8051-style CPU too.
    Rtl8821a,
    /// 802.11ac, one or two paths, USB only, the same CPU.
    Rtl8812a,
    /// 802.11ac, four radio paths of which two streams are used, USB only
    /// here, the later chips' CPU.
    Rtl8814a,
    Rtl8821c,
    Rtl8822b,
    Rtl8822c,
    /// USB only (sold as RTL8188EUS and RTL8188ETV too).
    Rtl8188e,
    /// USB only here: RTL8188CUS, RTL8188RU and RTL8192CU, one or two paths
    /// (see [`Board92c`]).
    Rtl8192c,
}

impl Chip {
    pub fn from_pci(vendor: u16, device: u16) -> Option<Chip> {
        match (vendor, device) {
            (0x10ec, 0xd723) => Some(Chip::Rtl8723d),
            (0x10ec, 0xb821) | (0x10ec, 0xc821) => Some(Chip::Rtl8821c),
            (0x10ec, 0xb822) => Some(Chip::Rtl8822b),
            (0x10ec, 0xc822) | (0x10ec, 0xc82f) => Some(Chip::Rtl8822c),
            _ => None,
        }
    }
    /// The USB dongles (rtw8723du.c, rtw8821au.c, rtw8821cu.c, rtw8822bu.c,
    /// rtw8822cu.c device tables).
    pub fn from_usb(vendor: u16, product: u16) -> Option<Chip> {
        let c = match (vendor, product) {
            (0x0bda, 0xd723) | (0x7392, 0xd611) => Chip::Rtl8723d,
            (0x04f2, 0xaff7..=0xaffa)
            | (0x050d, 0x1004 | 0x1102 | 0x2102 | 0x2103)
            | (0x0586, 0x341f)
            | (0x06f8, 0xe033)
            | (0x07aa, 0x0056)
            | (0x07b8, 0x8178 | 0x8188 | 0x8189)
            | (0x0846, 0x9021 | 0x9041)
            | (0x0b05, 0x17ab | 0x17ba)
            | (0x0bda, 0x018a | 0x317f | 0x8170 | 0x8176..=0x8178 | 0x817a..=0x817f | 0x818a | 0x8191 | 0x8754)
            | (0x0df6, 0x0052 | 0x005c | 0x0061)
            | (0x0e66, 0x0019)
            | (0x0eb0, 0x9071)
            | (0x103c, 0x1629)
            | (0x13d3, 0x3357..=0x3359)
            | (0x2001, 0x3307..=0x330a | 0x330d)
            | (0x2019, 0x1201 | 0x4902 | 0xab2a | 0xab2b | 0xab2e | 0xed17)
            | (0x20f4, 0x624d | 0x648b)
            | (0x2357, 0x0100)
            | (0x4855, 0x0090 | 0x0091)
            | (0x7392, 0x7811 | 0x7822)
            | (0x9846, 0x9041) => Chip::Rtl8192c,
            (0x0bda, 0x0179 | 0x8179)
            | (0x056e, 0x4008)
            | (0x07b8, 0x8179)
            | (0x0b05, 0x18f0)
            | (0x2001, 0x330f | 0x3310 | 0x331b)
            | (0x2357, 0x010c | 0x0111)
            | (0x2c4e, 0x0102)
            | (0x7392, 0xb811) => Chip::Rtl8188e,
            (0x0bda, 0x0811 | 0x0820 | 0x0821 | 0x8822 | 0x0823 | 0xa811)
            | (0x0411, 0x0242 | 0x029b)
            | (0x04bb, 0x0953)
            | (0x056e, 0x4007 | 0x400e | 0x400f)
            | (0x0846, 0x9052)
            | (0x0e66, 0x0023)
            | (0x2001, 0x3314 | 0x3318)
            | (0x2019, 0xab32)
            | (0x20f4, 0x804b)
            | (0x2357, 0x011e..=0x0120)
            | (0x3823, 0x6249)
            | (0x7392, 0xa811 | 0xa812 | 0xa813 | 0xb611) => Chip::Rtl8821a,
            (0x0bda, 0x8812 | 0x881a | 0x881b | 0x881c)
            | (0x0409, 0x0408)
            | (0x0411, 0x025d)
            | (0x04bb, 0x0952)
            | (0x050d, 0x1106 | 0x1109)
            | (0x0586, 0x3426)
            | (0x0789, 0x016e)
            | (0x07b8, 0x8812)
            | (0x0846, 0x9051)
            | (0x0b05, 0x17d2)
            | (0x0df6, 0x0074)
            | (0x0e66, 0x0022)
            | (0x1058, 0x0632)
            | (0x13b1, 0x003f)
            | (0x148f, 0x9097)
            | (0x1740, 0x0100)
            | (0x2001, 0x330e | 0x3313 | 0x3315 | 0x3316)
            | (0x2019, 0xab30)
            | (0x20f4, 0x805b)
            | (0x2357, 0x0101 | 0x0103 | 0x010d..=0x010f | 0x0122)
            | (0x2604, 0x0012)
            | (0x7392, 0xa822) => Chip::Rtl8812a,
            (0x0bda, 0x8813)
            | (0x056e, 0x400b | 0x400d)
            | (0x0846, 0x9054)
            | (0x0b05, 0x1817 | 0x1852 | 0x1853)
            | (0x0e66, 0x0026)
            | (0x2001, 0x331a)
            | (0x20f4, 0x809a | 0x809b)
            | (0x2357, 0x0106)
            | (0x7392, 0xa833 | 0xa834) => Chip::Rtl8814a,
            (0x0bda, 0x2006 | 0x8731 | 0x8811 | 0xb820 | 0xb82b | 0xc80c | 0xc811 | 0xc820 | 0xc821 | 0xc82a | 0xc82b)
            | (0x2001, 0x331d)
            | (0x7392, 0xc811 | 0xd811) => Chip::Rtl8821c,
            (0x0bda, 0xb812 | 0xb82c | 0x2102 | 0xb81a)
            | (0x7392, 0xb822 | 0xc822 | 0xd822 | 0xe822 | 0xf822)
            | (0x0b05, 0x1841 | 0x184c | 0x19aa | 0x1870 | 0x1874)
            | (0x2001, 0x331e | 0x331c | 0x331f)
            | (0x13b1, 0x0043 | 0x0045)
            | (0x2357, 0x012d | 0x0138 | 0x0115 | 0x012e | 0x0116 | 0x0117)
            | (0x0846, 0x9055)
            | (0x0e66, 0x0025)
            | (0x04ca, 0x8602)
            | (0x20f4, 0x808a) => Chip::Rtl8822b,
            (0x0bda, 0xc82c | 0xc812 | 0xc82e | 0xd820 | 0xd82b) => Chip::Rtl8822c,
            _ => return None,
        };
        Some(c)
    }
    /// The name of the USB version.
    pub fn usb_name(self) -> &'static str {
        match self {
            Chip::Rtl8723d => "RTL8723DU",
            Chip::Rtl8188e => "RTL8188EU",
            Chip::Rtl8192c => "RTL8192CU/RTL8188CUS",
            Chip::Rtl8821a => "RTL8821AU",
            Chip::Rtl8812a => "RTL8812AU",
            Chip::Rtl8814a => "RTL8814AU",
            Chip::Rtl8821c => "RTL8821CU",
            Chip::Rtl8822b => "RTL8822BU",
            Chip::Rtl8822c => "RTL8822CU",
        }
    }
    /// Where a USB dongle keeps its MAC address in the logical eFuse.
    pub fn usb_mac_offset(self) -> usize {
        match self {
            Chip::Rtl8822c => 0x157,
            Chip::Rtl8812a | Chip::Rtl8188e => 0xd7,
            Chip::Rtl8814a => 0xd8,
            Chip::Rtl8192c => 0x16,
            _ => 0x107,
        }
    }
    /// The power sequences of a USB dongle.
    pub fn power_usb(self, on: bool) -> &'static [Pwr] {
        match (self, on) {
            (Chip::Rtl8723d, true) => &POWER_ON_8723D_USB,
            (Chip::Rtl8723d, false) => &POWER_OFF_8723D_USB,
            // Written out in the driver (power_on_8192c).
            (Chip::Rtl8192c, _) => &[],
            (Chip::Rtl8188e, true) => &POWER_ON_8188E_USB,
            (Chip::Rtl8188e, false) => &POWER_OFF_8188E_USB,
            (Chip::Rtl8821a, true) => &POWER_ON_8821A_USB,
            (Chip::Rtl8821a, false) => &POWER_OFF_8821A_USB,
            (Chip::Rtl8812a, true) => &POWER_ON_8812A_USB,
            (Chip::Rtl8812a, false) => &POWER_OFF_8812A_USB,
            (Chip::Rtl8814a, true) => &POWER_ON_8814A_USB,
            (Chip::Rtl8814a, false) => &POWER_OFF_8814A_USB,
            (Chip::Rtl8821c, true) => &POWER_ON_8821C_USB,
            (Chip::Rtl8821c, false) => &POWER_OFF_8821C_USB,
            (Chip::Rtl8822b, true) => &POWER_ON_8822B_USB,
            (Chip::Rtl8822b, false) => &POWER_OFF_8822B_USB,
            (Chip::Rtl8822c, true) => &POWER_ON_8822C_USB,
            (Chip::Rtl8822c, false) => &POWER_OFF_8822C_USB,
        }
    }
    /// The FIFO of a USB dongle with `bulk_out` bulk OUT endpoints: the
    /// page table follows the endpoints (page_table[2..4]).
    pub fn fifo_usb(self, bulk_out: usize) -> Fifo {
        let n = match self {
            Chip::Rtl8723d => return FIFO_8723D,
            Chip::Rtl8188e => return fifo_8188e(bulk_out),
            Chip::Rtl8192c => return fifo_8192c(bulk_out),
            Chip::Rtl8821a => return fifo_8821a(bulk_out),
            Chip::Rtl8812a => return fifo_8812a(bulk_out),
            // The same pages for any number of endpoints.
            Chip::Rtl8814a => return FIFO_8814A,
            Chip::Rtl8821c => 16,
            Chip::Rtl8822b | Chip::Rtl8822c => 64,
        };
        let x = if self == Chip::Rtl8821c { 14 } else { 64 };
        // High, low, normal, extra.
        let q = match bulk_out {
            2 => [n, 0, n, 0],
            3 => [n, n, n, 0],
            _ => [n, n, n, x],
        };
        match self {
            Chip::Rtl8821c => fifo(65536, 16384, 8, 0, q),
            Chip::Rtl8822b => fifo(262144, 24576, 8, 0, q),
            _ => fifo(262144, 24576, 16, 50, q),
        }
    }
    /// Transmit descriptors a USB transfer may carry (usb_tx_agg_desc_num).
    pub fn usb_agg_desc(self) -> u8 {
        match self {
            Chip::Rtl8723d | Chip::Rtl8812a | Chip::Rtl8188e | Chip::Rtl8192c => 1,
            Chip::Rtl8821a => 6,
            _ => 3,
        }
    }
    /// How many 16-bit words of the transmit descriptor the USB checksum
    /// covers (the first 32 bytes; the whole 48 on the RTL8822C).
    pub fn checksum_words(self) -> usize {
        if self == Chip::Rtl8822c {
            24
        } else {
            16
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Chip::Rtl8723d => "RTL8723DE",
            Chip::Rtl8188e => "RTL8188EU",
            Chip::Rtl8192c => "RTL8192CU/RTL8188CUS",
            Chip::Rtl8821a => "RTL8821AU",
            Chip::Rtl8812a => "RTL8812AU",
            Chip::Rtl8814a => "RTL8814AU",
            Chip::Rtl8821c => "RTL8821CE",
            Chip::Rtl8822b => "RTL8822BE",
            Chip::Rtl8822c => "RTL8822CE",
        }
    }
    pub fn firmware(self) -> &'static str {
        match self {
            Chip::Rtl8723d => "rtw88/rtw8723d_fw.bin",
            Chip::Rtl8188e => "rtw88/rtl8188eufw.bin",
            // The TSMC chips'; see [`Board92c::firmware`].
            Chip::Rtl8192c => "rtw88/rtl8192cufw_TMSC.bin",
            Chip::Rtl8821a => "rtw88/rtw8821a_fw.bin",
            Chip::Rtl8812a => "rtw88/rtw8812a_fw.bin",
            Chip::Rtl8814a => "rtw88/rtw8814a_fw.bin",
            Chip::Rtl8821c => "rtw88/rtw8821c_fw.bin",
            Chip::Rtl8822b => "rtw88/rtw8822b_fw.bin",
            Chip::Rtl8822c => "rtw88/rtw8822c_fw.bin",
        }
    }
    /// Physical, logical and protected eFuse sizes.
    pub fn efuse_sizes(self) -> (usize, usize, usize) {
        match self {
            Chip::Rtl8723d => (512, 512, 97),
            Chip::Rtl8188e => (256, 512, 0),
            Chip::Rtl8192c => (512, 128, 0),
            Chip::Rtl8821a | Chip::Rtl8812a => (512, 512, 0),
            Chip::Rtl8814a => (1024, 512, 0),
            Chip::Rtl8821c => (512, 512, 96),
            Chip::Rtl8822b => (1024, 768, 96),
            Chip::Rtl8822c => (512, 768, 124),
        }
    }
    pub fn fifo(self) -> Fifo {
        match self {
            Chip::Rtl8723d => FIFO_8723D,
            Chip::Rtl8188e => fifo_8188e(3),
            Chip::Rtl8192c => fifo_8192c(3),
            Chip::Rtl8821a => fifo_8821a(4),
            Chip::Rtl8812a => fifo_8812a(4),
            Chip::Rtl8814a => FIFO_8814A,
            Chip::Rtl8821c => FIFO_8821C,
            Chip::Rtl8822b => FIFO_8822B,
            Chip::Rtl8822c => FIFO_8822C,
        }
    }
    pub fn power_on(self) -> &'static [Pwr] {
        match self {
            Chip::Rtl8723d => &POWER_ON_8723D,
            Chip::Rtl8188e => &POWER_ON_8188E_USB,
            Chip::Rtl8192c => &[],
            Chip::Rtl8821a => &POWER_ON_8821A_USB,
            Chip::Rtl8812a => &POWER_ON_8812A_USB,
            Chip::Rtl8814a => &POWER_ON_8814A_USB,
            Chip::Rtl8821c => &POWER_ON,
            Chip::Rtl8822b => &POWER_ON_8822B,
            Chip::Rtl8822c => &POWER_ON_8822C,
        }
    }
    pub fn power_off(self) -> &'static [Pwr] {
        match self {
            Chip::Rtl8723d => &POWER_OFF_8723D,
            Chip::Rtl8188e => &POWER_OFF_8188E_USB,
            Chip::Rtl8192c => &[],
            Chip::Rtl8821a => &POWER_OFF_8821A_USB,
            Chip::Rtl8812a => &POWER_OFF_8812A_USB,
            Chip::Rtl8814a => &POWER_OFF_8814A_USB,
            Chip::Rtl8821c => &POWER_OFF,
            Chip::Rtl8822b => &POWER_OFF_8822B,
            Chip::Rtl8822c => &POWER_OFF_8822C,
        }
    }
    /// Steps of the eFuse power index per unit of the diffs, and the
    /// highest index.
    pub fn power_scale(self) -> (i32, i32) {
        match self {
            Chip::Rtl8822c => (2, 0x7f),
            _ => (1, 0x3f),
        }
    }
    /// What init_system_cfg sets in the high byte of SYS_FUNC_EN.
    pub fn sys_func_en(self) -> u8 {
        match self {
            Chip::Rtl8822b | Chip::Rtl8814a => 0xDC,
            Chip::Rtl8188e | Chip::Rtl8192c | Chip::Rtl8723d | Chip::Rtl8821a | Chip::Rtl8812a => 0xFD,
            _ => 0xD8,
        }
    }
    /// The radio's serial write and direct read registers of a path
    /// (RTL8723D: no direct read, the radio is read through the serial
    /// interface, see [`RF_SIPI_READ_8723D`]).
    pub fn rf_regs(self, path: u8) -> (u16, u16) {
        let b = path as usize & 1;
        match self {
            Chip::Rtl8723d | Chip::Rtl8188e | Chip::Rtl8192c => ([0x0840, 0x0844][b], 0),
            Chip::Rtl8821a => (0x0C90, 0),
            Chip::Rtl8812a => ([0x0C90, 0x0E90][b], 0),
            Chip::Rtl8814a => {
                let p = path as usize & 3;
                ([0x0C90, 0x0E90, 0x1890, 0x1A90][p], [0x2800, 0x2C00, 0x3800, 0x3C00][p])
            }
            Chip::Rtl8821c => (0x0C90, 0x2800),
            Chip::Rtl8822b => ([0x0C90, 0x0E90][b], [0x2800, 0x2C00][b]),
            Chip::Rtl8822c => ([0x1808, 0x4108][b], [0x3C00, 0x4C00][b]),
        }
    }
    /// The RTL8812A and RTL8821A: an 802.11ac radio on the older MAC.
    pub fn is_88xxa(self) -> bool {
        matches!(self, Chip::Rtl8812a | Chip::Rtl8821a)
    }
    /// The chips with the 802.11n generation's 8051 CPU (the RTL8812A and
    /// RTL8821A too): a WLAN CPU without the H2C queue, HIMR3, the
    /// section firmware download or the reserved firmware pages.
    pub fn wcpu_11n(self) -> bool {
        matches!(self, Chip::Rtl8723d | Chip::Rtl8188e | Chip::Rtl8192c) || self.is_88xxa()
    }
    /// The chips whose firmware leaves the rate to the driver; it sends
    /// one stream.
    pub fn own_rate(self) -> bool {
        matches!(self, Chip::Rtl8188e | Chip::Rtl8192c)
    }
    /// The transmit packet descriptor in bytes.
    pub fn tx_desc_size(self) -> usize {
        if self.own_rate() {
            TX_DESC_8188E
        } else if self.wcpu_11n() || self == Chip::Rtl8814a {
            TX_DESC_11N
        } else {
            TX_DESC
        }
    }
}

/// RTL8723D radio reads through the serial interface, per path: HSSI
/// parameter 1 and 2, the LSSI read-back and the PI read-back registers
/// (rtw8723x_common.rf_sipi_addr).
pub const RF_SIPI_READ_8723D: [(u16, u16, u16, u16); 2] = [(0x0820, 0x0824, 0x08a0, 0x08b8), (0x0828, 0x082c, 0x08a4, 0x08bc)];

// ---------------------------------------------------------------------------
// Register tables.

/// What the chip is, as the table conditions see it.
#[derive(Clone, Copy, Debug)]
pub struct Cond {
    pub cut: u8,
    pub pkg: u8,
    pub intf: u8,
    pub rfe: u8,
    /// RTL8812A: the amplifier types, see [`Efuse::amp`].
    pub amp: [u8; 4],
}

impl Cond {
    /// `cut` from REG_SYS_CFG1, `pkg` from the eFuse, PCIe.
    pub fn new(cut: u8, pkg: u8, rfe: u8) -> Cond {
        Cond { cut: if cut == 0 { 15 } else { cut }, pkg: if pkg == 0 { 15 } else { pkg }, intf: 1, rfe, amp: [0; 4] }
    }
    /// The same on USB (INTF_USB) when `usb`.
    pub fn bus(mut self, usb: bool) -> Cond {
        if usb {
            self.intf = 2;
        }
        self
    }
    fn matches(&self, tile: u32) -> bool {
        let cut = ((tile >> 24) & 0xf) as u8;
        let pkg = ((tile >> 12) & 0xf) as u8;
        let intf = ((tile >> 8) & 0xf) as u8;
        let rfe = (tile & 0xff) as u8;
        (cut == 0 || cut == self.cut) && (pkg == 0 || pkg == self.pkg) && (intf == 0 || intf == self.intf) && rfe == self.rfe
    }
}

/// Walks a table of (address, value) pairs, giving each pair whose
/// condition holds to `f`.
pub fn walk(table: &[u32], c: Cond, f: impl FnMut(u32, u32)) {
    walk_with(table, |tile, _| c.matches(tile), f)
}

/// The same for the RTL8821A, whose tables were written for the older
/// vendor driver (rtw_parse_tbl_phy_cond with cond2): cut, package and
/// bus as usual; a tile naming no external amplifier matches whatever its
/// Bluetooth bit says, one naming any never does, as the 8821A has none.
pub fn walk_8821a(table: &[u32], c: Cond, f: impl FnMut(u32, u32)) {
    walk_with(table, |tile, _| Cond { rfe: tile as u8, ..c }.matches(tile) && tile & 0x0f == 0, f)
}

/// The same for the RTL8812A, where `c.rfe` has the external amplifiers in
/// bits 0 to 3 and Bluetooth in bit 4 ([`Efuse::ext`]): a tile holds when
/// the board has all it names, each of the type in the tile's second word.
pub fn walk_8812a(table: &[u32], c: Cond, f: impl FnMut(u32, u32)) {
    let holds = |tile: u32, types: u32| {
        let want = tile as u8;
        if !(Cond { rfe: want, ..c }).matches(tile) {
            return false;
        }
        want & 0x0f == 0 || (want & c.rfe == want && (0..4).all(|i| want & (1 << i) == 0 || types.to_le_bytes()[i] == c.amp[i]))
    };
    walk_with(table, holds, f)
}

fn walk_with(table: &[u32], matches: impl Fn(u32, u32) -> bool, mut f: impl FnMut(u32, u32)) {
    let mut pos = (0u32, 0u32);
    let mut matched = true;
    let mut skipped = false;
    for &[a, d] in table.as_chunks::<2>().0 {
        if a & (1 << 31) != 0 {
            match (a >> 28) & 3 {
                3 => {
                    matched = true;
                    skipped = false;
                }
                2 => matched = !skipped,
                _ => pos = (a, d),
            }
        } else if a & (1 << 30) != 0 {
            if !skipped {
                matched = matches(pos.0, pos.1);
                skipped = matched;
            } else {
                matched = false;
            }
        } else if matched {
            f(a, d);
        }
    }
}

/// One step of a register table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Wait this many microseconds.
    Delay(u32),
    W8(u16, u8),
    W32(u16, u32),
    /// The bits of the mask set to the value (already shifted).
    Mask(u16, u32, u32),
    /// Radio register: path (0 A, 1 B), address, 20 bits.
    Rf(u8, u8, u32),
}

pub fn mac_op(a: u32, d: u32) -> Op {
    Op::W8(a as u16, d as u8)
}

pub fn bb_op(a: u32, d: u32) -> Op {
    match a {
        0xfe => Op::Delay(50_000),
        0xfd => Op::Delay(5_000),
        0xfc => Op::Delay(1_000),
        0xfb => Op::Delay(50),
        0xfa => Op::Delay(5),
        0xf9 => Op::Delay(1),
        _ => Op::W32(a as u16, d),
    }
}

pub fn rf_op(path: u8, a: u32, d: u32) -> Op {
    match a {
        0xffe => Op::Delay(50_000),
        0xfe => Op::Delay(100),
        _ => Op::Rf(path, a as u8, d & 0xfffff),
    }
}

/// Every step of the chip's tables, in the order Linux loads them.
pub fn tables(chip: Chip, c: Cond) -> Vec<Op> {
    match chip {
        Chip::Rtl8723d => tables_8723d(c),
        Chip::Rtl8188e => tables_8188e(),
        // By board, see bb_ops_8192c.
        Chip::Rtl8192c => Vec::new(),
        Chip::Rtl8821a => tables_8821a(c),
        Chip::Rtl8812a => tables_8812a(c),
        Chip::Rtl8814a => tables_8814a(c),
        Chip::Rtl8821c => tables_8821c(c),
        Chip::Rtl8822b => tables_8822b(c),
        Chip::Rtl8822c => tables_8822c(c),
    }
}

/// RTL8188E: baseband, AGC, radio; one board type, no conditions. The MAC
/// table goes in earlier, see [`mac_ops_8188e`].
fn tables_8188e() -> Vec<Op> {
    let mut v = Vec::new();
    for &(a, d) in &table8188e::BB {
        v.push(Op::W32(a, d));
        v.push(Op::Delay(1));
    }
    // The gain control starts over.
    v.extend([Op::W32(0x0c50, 0x6955_3422), Op::Delay(1), Op::W32(0x0c50, 0x6955_3420), Op::Delay(1)]);
    for &d in &table8188e::AGC {
        v.push(Op::W32(0x0c78, d));
        v.push(Op::Delay(1));
    }
    v
}

/// The RTL8188E radio table, its delays (0xfe) in microseconds.
pub fn rf_ops_8188e() -> Vec<Op> {
    let mut v = Vec::new();
    for &(a, d) in &table8188e::RF {
        if a == 0xfe {
            v.push(Op::Delay(d));
        } else {
            v.extend([Op::Rf(0, a as u8, d), Op::Delay(1)]);
        }
    }
    v
}

/// The RTL8188E MAC table, loaded right after the firmware.
pub fn mac_ops_8188e() -> Vec<Op> {
    table8188e::MAC.iter().map(|&(a, d)| Op::W8(a, d as u8)).collect()
}

/// The board of an RTL8188CUS, RTL8188RU or RTL8192CU: one chip family,
/// told apart by the version register and the eFuse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Board92c {
    /// RTL8192C: two receivers, and two transmitters unless it is a 1T2R.
    pub two_rx: bool,
    pub two_tx: bool,
    /// Made by UMC, not TSMC, and its cut.
    pub umc: bool,
    pub cut: u8,
    /// The eFuse's radio options: the board type (bits 7:5), how the
    /// power is limited (2:0).
    pub opt: u8,
}

impl Board92c {
    /// `id` is SYS_CFG1, `fsm` HPON_FSM (bits 23:22 say 1T2R).
    pub fn new(id: u32, fsm: u32) -> Board92c {
        let two_rx = id & 1 << 27 != 0;
        let two_tx = two_rx && fsm >> 22 & 3 != 1;
        Board92c { two_rx, two_tx, umc: id & 1 << 19 != 0, cut: (id >> 12 & 0xf) as u8, opt: 0 }
    }
    /// The first UMC cut of the RTL8188C.
    pub fn umc_a(&self) -> bool {
        self.umc && self.cut == 0 && !self.two_rx
    }
    /// RTL8188RU, with an amplifier.
    pub fn high_power(&self) -> bool {
        !self.two_rx && self.opt >> 5 == 1
    }
    pub fn minicard(&self) -> bool {
        self.opt >> 5 == 2
    }
    pub fn firmware(&self) -> &'static str {
        match (self.umc_a(), self.umc) {
            (true, _) => "rtw88/rtl8192cufw_A.bin",
            (_, true) => "rtw88/rtl8192cufw_B.bin",
            _ => Chip::Rtl8192c.firmware(),
        }
    }
}

fn slow_writes(v: &mut Vec<Op>, t: &[(u16, u32)]) {
    for &(a, d) in t {
        v.extend([Op::W32(a, d), Op::Delay(1)]);
    }
}

/// The RTL8192C baseband table, by board.
pub fn bb_ops_8192c(b: &Board92c) -> Vec<Op> {
    use table8192c::*;
    let (ru, one, mini) = (b.high_power(), !b.two_rx, b.minicard());
    let mut v = Vec::new();
    slow_writes(&mut v, if ru { &BB0_88RU } else if one { &BB0_88CU } else { &BB0_92CU });
    slow_writes(&mut v, if ru { &BB1_88RU } else if one || mini { &BB1_88CU } else { &BB1_92CU });
    slow_writes(&mut v, &BB2);
    slow_writes(&mut v, if one { &BB3_88C } else { &BB3_92C });
    slow_writes(&mut v, &BB4);
    slow_writes(&mut v, if ru { &BB5_88RU } else if one { &BB5_88CU } else { &BB5_92CU });
    v
}

/// The RTL8192C gain table.
pub fn agc_ops_8192c(b: &Board92c) -> Vec<Op> {
    let t = if b.high_power() { &table8192c::AGC_88RU } else { &table8192c::AGC };
    let mut v = Vec::new();
    for &d in t {
        slow_writes(&mut v, &[(0x0c78, d)]);
    }
    v
}

/// The RTL8192C radio table of a path; the second takes a part of it.
pub fn rf_ops_8192c(b: &Board92c, path: u8) -> Vec<Op> {
    use table8192c::*;
    let (ru, one, mini) = (b.high_power(), !b.two_rx, b.minicard());
    let parts: [&[(u16, u32)]; 6] = if path == 0 {
        [
            if ru { &RF0_88RU } else { &RF0 },
            if ru { &RF1_88RU } else if one && mini { &RF1_88CE } else { &RF1 },
            &RF2,
            if ru { &RF3_88RU } else if one { &RF3_88C } else { &RF3_92C },
            if one && !mini { &RF4_CU } else { &RF4_CE },
            &RF5,
        ]
    } else {
        [&RF0[..12], &[], &[], &RF3_92C, &RF4_CE, &RF5[..4]]
    };
    let mut v = Vec::new();
    for &(a, d) in parts.into_iter().flatten() {
        if a > 0xf8 {
            v.push(Op::Delay(d));
        } else {
            v.extend([Op::Rf(path, a as u8, d), Op::Delay(1)]);
        }
    }
    v
}

/// The RTL8192C MAC table, loaded right after the firmware.
pub fn mac_ops_8192c() -> Vec<Op> {
    table8192c::MAC.iter().map(|&(a, d)| Op::W8(a, d as u8)).collect()
}

/// The power registers of the second transmitter: CCK, OFDM, MCS 0 to 7.
pub const TXAGC_B_8192C: [(u16, u32); 20] = [
    (0x0838, 0x0000_ff00),
    (0x0838, 0x00ff_0000),
    (0x0838, 0xff00_0000),
    (0x086c, 0x0000_00ff),
    (0x0830, 0x0000_00ff),
    (0x0830, 0x0000_ff00),
    (0x0830, 0x00ff_0000),
    (0x0830, 0xff00_0000),
    (0x0834, 0x0000_00ff),
    (0x0834, 0x0000_ff00),
    (0x0834, 0x00ff_0000),
    (0x0834, 0xff00_0000),
    (0x083c, 0x0000_00ff),
    (0x083c, 0x0000_ff00),
    (0x083c, 0x00ff_0000),
    (0x083c, 0xff00_0000),
    (0x0848, 0x0000_00ff),
    (0x0848, 0x0000_ff00),
    (0x0848, 0x00ff_0000),
    (0x0848, 0xff00_0000),
];

/// The transmit power of each rate (4 CCK, 8 OFDM, 8 MCS) on a channel at
/// 20 MHz (r92c_get_txpower). `raw` is the eFuse from 0x5a: three channel
/// groups, a path in each nibble of the differences.
pub fn power_8192c(raw: &[u8; 32], b: &Board92c, ch: u8, path: u8) -> [u8; 20] {
    const CU0: [u8; 20] = [0, 0, 0, 0, 0x0c, 0x0c, 0x0c, 0x0a, 8, 6, 4, 2, 0x0e, 0x0d, 0x0c, 0x0a, 8, 6, 4, 2];
    const RU0: [u8; 20] = [0, 0, 0, 0, 8, 8, 8, 6, 6, 4, 4, 0, 8, 6, 6, 4, 4, 2, 2, 0];
    const G2: [u8; 20] = [0, 0, 0, 0, 4, 4, 4, 4, 4, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let p = path as usize & 1;
    let g = match ch {
        0..=3 => 0,
        4..=9 => 1,
        _ => 2,
    };
    let table = |g: usize| match (g, p) {
        (0, 0) if b.high_power() => RU0,
        (0, 0) => CU0,
        (2, _) if !b.high_power() => G2,
        _ => [0; 20],
    };
    let half = |o: usize| raw[o + g] >> (4 * p) & 0xf;
    let signed = |v: u8| ((v << 4) as i8 >> 4) as i32;
    let base = match b.opt & 7 {
        1 => table(g),
        2 => [0; 20],
        3 => table(0).map(|v| v.min(half(0x18))),
        _ => table(0),
    };
    let cck = raw[3 * p + g] as i32;
    let mut ht = raw[6 + 3 * p + g] as i32;
    if b.two_tx {
        ht = (ht - half(0x0c) as i32).max(0);
    }
    core::array::from_fn(|i| {
        let add = match i {
            0..=3 => cck,
            4..=11 => ht + half(0x12) as i32,
            _ => ht + signed(half(0x0f)),
        };
        (base[i] as i32 + add).clamp(0, 0x3f) as u8
    })
}

/// RTL8821A: baseband, AGC, radio A; the MAC table goes in earlier, see
/// [`mac_ops_8821a`].
fn tables_8821a(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk_8821a(&table8821a::BB, c, |a, d| v.push(bb_op(a, d)));
    walk_8821a(&table8821a::AGC, c, |a, d| v.push(bb_op(a, d)));
    walk_8821a(&table8821a::RF_A, c, |a, d| {
        v.push(rf_op(0, a, d));
        v.push(Op::Delay(1));
    });
    v
}

/// The RTL8821A MAC table, loaded right after the firmware.
pub fn mac_ops_8821a(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk_8821a(&table8821a::MAC, c, |a, d| v.push(mac_op(a, d)));
    v
}

/// RTL8812A: baseband, AGC, radio A and B; a card with one path has no use
/// for the radio B steps.
fn tables_8812a(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk_8812a(&table8812a::BB, c, |a, d| v.push(bb_op(a, d)));
    walk_8812a(&table8812a::AGC, c, |a, d| v.push(bb_op(a, d)));
    for (path, t) in [(0, &table8812a::RF_A[..]), (1, &table8812a::RF_B[..])] {
        walk_8812a(t, c, |a, d| {
            v.push(rf_op(path, a, d));
            v.push(Op::Delay(1));
        });
    }
    v
}

/// The RTL8812A MAC table, loaded right after the firmware.
pub fn mac_ops_8812a(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk_8812a(&table8812a::MAC, c, |a, d| v.push(mac_op(a, d)));
    v
}

/// What the AGC table changes on the low and high 5 GHz channels
/// (rtw8812a_phy_calibration); nothing on the others.
pub fn agc_diff_8812a(ch: u8, c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    let t: &[u32] = match ch {
        36..=64 => &table8812a::AGC_DIFF_LB,
        100.. => &table8812a::AGC_DIFF_HB,
        _ => return v,
    };
    walk_8812a(t, c, |a, d| v.push(bb_op(a, d)));
    v
}

/// RTL8822B: MAC, baseband, AGC, radio A; radio B comes from
/// [`rf_b_8822b`] on two-path cards (Linux loads rf_path_num paths).
/// RTL8814A: baseband, AGC, the four radios.
fn tables_8814a(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk(&table8814a::BB, c, |a, d| v.push(bb_op(a, d)));
    walk(&table8814a::AGC, c, |a, d| v.push(bb_op(a, d)));
    let rf = [&table8814a::RF_A[..], &table8814a::RF_B, &table8814a::RF_C, &table8814a::RF_D];
    for (path, t) in (0..).zip(rf) {
        walk(t, c, |a, d| {
            v.push(rf_op(path, a, d));
            v.push(Op::Delay(1));
        });
    }
    v
}

/// The RTL8814A MAC table, loaded right after the firmware.
pub fn mac_ops_8814a(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk(&table8814a::MAC, c, |a, d| v.push(mac_op(a, d)));
    v
}

fn tables_8822b(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk(&table8822b::MAC, c, |a, d| v.push(mac_op(a, d)));
    walk(&table8822b::BB, c, |a, d| v.push(bb_op(a, d)));
    walk(&table8822b::AGC, c, |a, d| v.push(bb_op(a, d)));
    walk(&table8822b::RF_A, c, |a, d| {
        v.push(rf_op(0, a, d));
        v.push(Op::Delay(1));
    });
    v
}

pub fn rf_b_8822b(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk(&table8822b::RF_B, c, |a, d| {
        v.push(rf_op(1, a, d));
        v.push(Op::Delay(1));
    });
    v
}

/// RTL8723D: MAC, baseband, AGC, radio A.
fn tables_8723d(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk(&table8723d::MAC, c, |a, d| v.push(mac_op(a, d)));
    walk(&table8723d::BB, c, |a, d| v.push(bb_op(a, d)));
    walk(&table8723d::AGC, c, |a, d| v.push(bb_op(a, d)));
    walk(&table8723d::RF_A, c, |a, d| {
        v.push(rf_op(0, a, d));
        v.push(Op::Delay(1));
    });
    v
}

fn tables_8821c(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk(&table8821c::MAC, c, |a, d| v.push(mac_op(a, d)));
    walk(&table8821c::BB, c, |a, d| v.push(bb_op(a, d)));
    walk(&table8821c::AGC, c, |a, d| v.push(bb_op(a, d)));
    if c.rfe == 2 || c.rfe == 4 {
        walk(&table8821c::AGC_BTG_TYPE2, c, |a, d| v.push(bb_op(a, d)));
    }
    walk(&table8821c::RF_A, c, |a, d| {
        v.push(rf_op(0, a, d));
        v.push(Op::Delay(1));
    });
    v
}

/// RTL8822C: baseband, AGC, the calibration init (behind its enable bits),
/// then radio B and radio A (Linux loads rf_tbl[] in that order).
fn tables_8822c(c: Cond) -> Vec<Op> {
    let mut v = Vec::new();
    walk(&table8822c::BB, c, |a, d| v.push(bb_op(a, d)));
    walk(&table8822c::AGC, c, |a, d| v.push(bb_op(a, d)));
    v.push(Op::Mask(0x1e24, 1 << 17, 1 << 17));
    v.push(Op::Mask(0x1cd0, 0xf000_0000, 0x7000_0000));
    walk(&table8822c::CAL_INIT, c, |a, d| v.push(bb_op(a, d)));
    for (path, t) in [(1u8, &table8822c::RF_B[..]), (0, &table8822c::RF_A[..])] {
        walk(t, c, |a, d| {
            v.push(rf_op(path, a, d));
            v.push(Op::Delay(1));
        });
    }
    v
}

// ---------------------------------------------------------------------------
// eFuse.

/// The logical map out of the physical eFuse bytes.
pub fn efuse_logical(phy: &[u8], chip: Chip) -> Option<Vec<u8>> {
    let (phys, log_size, protect) = chip.efuse_sizes();
    let mut log = alloc::vec![0xffu8; log_size];
    let end = phy.len().min(phys - protect);
    let mut i = 0;
    while i + 1 < end {
        let (h1, h2) = (phy[i], phy[i + 1]);
        if h1 == 0xff || ((h1 & 0x1f) == 0xf && h2 == 0xff) {
            break;
        }
        let (blk, word_en) = if h1 & 0x1f == 0xf {
            i += 2;
            ((((h2 & 0xf0) >> 1) | ((h1 >> 5) & 7)) as usize, h2 & 0xf)
        } else {
            i += 1;
            (((h1 & 0xf0) >> 4) as usize, h1 & 0xf)
        };
        for w in 0..4 {
            if word_en & (1 << w) != 0 {
                continue;
            }
            let l = (blk << 3) + (w << 1);
            if i + 1 >= end || l + 1 >= log_size {
                return None;
            }
            log[l] = phy[i];
            log[l + 1] = phy[i + 1];
            i += 2;
        }
    }
    Some(log)
}

/// The power indexes of one path, 2.4 and 5 GHz.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TxPower {
    pub cck: [u8; 6],
    pub bw40_2g: [u8; 5],
    pub ofdm_diff_2g: i8,
    pub bw20_diff_2g: i8,
    pub bw40_5g: [u8; 14],
    pub ofdm_diff_5g: i8,
    pub bw20_diff_5g: i8,
}

fn nibble(v: u8) -> i8 {
    ((v << 4) as i8) >> 4
}

/// What the driver uses of the eFuse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Efuse {
    pub mac: [u8; 6],
    pub rfe: u8,
    pub pkg: u8,
    pub rfe_btg: bool,
    pub xtal: u8,
    pub thermal: u8,
    pub swing_2g: u8,
    pub swing_5g: u8,
    pub channel_plan: u8,
    /// Path A (RTL8821C: the 2.4 GHz part from path B on rfe 2 and 4).
    pub power: TxPower,
    /// Path B (RTL8822C).
    pub power_b: TxPower,
    /// Paths C and D (RTL8814A).
    pub power_cd: [TxPower; 2],
    /// RTL8723D: the AFE option (0x04) and the Bluetooth setting (0xc3,
    /// bit 0 the antenna shared, bit 6 the auxiliary antenna).
    pub afe: u8,
    pub bt_setting: u8,
    /// RTL8812A: the external amplifiers, bit 0 the 2.4 GHz LNA, 1 the
    /// 2.4 GHz PA, 2 the 5 GHz LNA, 3 the 5 GHz PA, and their types in the
    /// same order.
    pub ext: u8,
    pub amp: [u8; 4],
    /// RTL8192C: the power block as it is (0x5a on, see [`power_8192c`])
    /// and the radio options (0x79).
    pub power_8192c: [u8; 32],
    pub opt_8192c: u8,
}

/// One path's power block (struct rtw_txpwr_idx, 42 bytes).
fn txpwr(log: &[u8], two: usize, five: usize) -> TxPower {
    let mut p = TxPower::default();
    p.cck.copy_from_slice(&log[two..two + 6]);
    p.bw40_2g.copy_from_slice(&log[two + 6..two + 11]);
    p.ofdm_diff_2g = nibble(log[two + 11]);
    p.bw20_diff_2g = nibble(log[two + 11] >> 4);
    p.bw40_5g.copy_from_slice(&log[five..five + 14]);
    p.ofdm_diff_5g = nibble(log[five + 14]);
    p.bw20_diff_5g = nibble(log[five + 14] >> 4);
    p
}

pub fn efuse_parse(log: &[u8], chip: Chip) -> Option<Efuse> {
    let path = |p: usize| 0x10 + p * 42;
    match chip {
        Chip::Rtl8723d => {
            if log.len() < 0xd6 {
                return None;
            }
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&log[0xd0..0xd6]);
            Some(Efuse {
                mac,
                rfe: 0,
                pkg: 0,
                rfe_btg: log[0xc3] & 1 != 0,
                xtal: log[0xb9],
                thermal: log[0xba],
                swing_2g: log[0xc6],
                swing_5g: 0,
                channel_plan: log[0xb8],
                power: txpwr(log, path(0), path(0) + 15),
                power_b: TxPower::default(),
                afe: log[0x04],
                bt_setting: log[0xc3],
                ..Efuse::default()
            })
        }
        Chip::Rtl8821a => {
            if log.len() < 0x10d {
                return None;
            }
            let blank = |v: u8, d: u8| if v == 0xff { d } else { v };
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&log[0x107..0x10d]);
            Some(Efuse {
                mac,
                rfe: 0,
                pkg: 0,
                // The board has Bluetooth (rf_board_option).
                rfe_btg: log[0xc1] & 0xe0 == 0x20,
                xtal: blank(log[0xb9], 0x20),
                thermal: log[0xba],
                swing_2g: blank(log[0xc6], 0),
                swing_5g: blank(log[0xc7], 0),
                channel_plan: log[0xb8],
                power: txpwr(log, path(0), path(0) + 15),
                power_b: TxPower::default(),
                afe: 0,
                bt_setting: log[0xc3],
                ..Efuse::default()
            })
        }
        Chip::Rtl8192c => {
            if log.len() < 0x7a {
                return None;
            }
            let mut e = Efuse { thermal: log[0x78] & 0x1f, channel_plan: log[0x75], opt_8192c: log[0x79], ..Efuse::default() };
            e.mac.copy_from_slice(&log[0x16..0x1c]);
            e.power_8192c.copy_from_slice(&log[0x5a..0x7a]);
            Some(e)
        }
        Chip::Rtl8188e => {
            if log.len() < 0xdd {
                return None;
            }
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&log[0xd7..0xdd]);
            Some(Efuse {
                mac,
                xtal: if log[0xb9] == 0xff { 0x20 } else { log[0xb9] },
                thermal: log[0xba],
                channel_plan: log[0xb8],
                power: txpwr(log, 0x10, 0x10 + 15),
                ..Efuse::default()
            })
        }
        Chip::Rtl8812a => {
            if log.len() < 0xdd {
                return None;
            }
            let blank = |v: u8, d: u8| if v == 0xff { d } else { v };
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&log[0xd7..0xdd]);
            // The amplifiers outside the chip and their types
            // (rtw8812a_read_amplifier_type).
            let (pa, lna2, lna5) = (log[0xbc], log[0xbd], log[0xbf]);
            let has = |v: u8, m: u8| v & m == m;
            let (l2, p2, l5, p5) = (has(lna2, 0x88), has(pa, 0x30), has(lna5, 0x88), has(pa, 0x03));
            let ext = l2 as u8 | (p2 as u8) << 1 | (l5 as u8) << 2 | (p5 as u8) << 3;
            let lna_type = |on: bool, v: u8| if on { ((v >> 4) & 3) << 2 | (v & 3) } else { 0 };
            let pa_type = |on: bool, v: u8| if on { ((v >> 6) & 1) << 2 | ((v >> 2) & 1) } else { 0 };
            let amp = [lna_type(l2, lna2), pa_type(p2, lna2), lna_type(l5, lna5), pa_type(p5, lna5)];
            // The front end (rtw8812a_read_rfe_type).
            let rfe = match log[0xca] {
                0xff => 0,
                v if v & 0x80 != 0 => match (l5, p5) {
                    (true, true) if l2 && p2 => 3,
                    (true, true) => 0,
                    (true, false) => 2,
                    _ => 4,
                },
                v if v & 0x3f == 4 && ext != 0 => 0,
                v => v & 0x3f,
            };
            Some(Efuse {
                mac,
                rfe,
                rfe_btg: log[0xc1] & 0xe0 == 0x20,
                xtal: blank(log[0xb9], 0x20),
                thermal: log[0xba],
                swing_2g: blank(log[0xc6], 0),
                swing_5g: blank(log[0xc7], 0),
                channel_plan: log[0xb8],
                power: txpwr(log, path(0), path(0) + 15),
                power_b: txpwr(log, path(1), path(1) + 15),
                bt_setting: log[0xc3],
                ext,
                amp,
                ..Efuse::default()
            })
        }
        Chip::Rtl8814a => {
            if log.len() < 0xde {
                return None;
            }
            let blank = |v: u8, d: u8| if v == 0xff { d } else { v };
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&log[0xd8..0xde]);
            let power = |p: usize| txpwr(log, path(p), path(p) + 15);
            Some(Efuse {
                mac,
                // rtw8814a_read_rfe_type; 1 is the USB default.
                rfe: if log[0xca] & 0x80 != 0 { 1 } else { log[0xca] & 0x3f },
                xtal: blank(log[0xb9], 0x20),
                thermal: log[0xba],
                swing_2g: blank(log[0xc6], 0),
                swing_5g: blank(log[0xc7], 0),
                channel_plan: log[0xb8],
                power: power(0),
                power_b: power(1),
                power_cd: [power(2), power(3)],
                bt_setting: log[0xc3],
                ..Efuse::default()
            })
        }
        Chip::Rtl8821c => {
            if log.len() < 0xd6 {
                return None;
            }
            let rfe = log[0xca] & 0x1f;
            let two = if rfe == 2 || rfe == 4 { path(1) } else { path(0) };
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&log[0xd0..0xd6]);
            Some(Efuse {
                mac,
                rfe,
                pkg: (log[0xca] >> 5) & 1,
                rfe_btg: matches!(rfe, 2 | 4 | 7 | 0xa | 0xc | 0xf),
                xtal: log[0xb9],
                thermal: log[0xba],
                swing_2g: log[0xc6],
                swing_5g: log[0xc7],
                channel_plan: log[0xb8],
                power: txpwr(log, two, path(0) + 15),
                power_b: TxPower::default(),
                afe: 0,
                bt_setting: 0,
                ..Efuse::default()
            })
        }
        Chip::Rtl8822b => {
            if log.len() < 0xd6 {
                return None;
            }
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&log[0xd0..0xd6]);
            Some(Efuse {
                mac,
                rfe: log[0xca],
                pkg: 0,
                rfe_btg: false,
                xtal: log[0xb9],
                thermal: log[0xba],
                swing_2g: log[0xc6],
                swing_5g: log[0xc7],
                channel_plan: log[0xb8],
                power: txpwr(log, path(0), path(0) + 15),
                power_b: txpwr(log, path(1), path(1) + 15),
                afe: 0,
                bt_setting: 0,
                ..Efuse::default()
            })
        }
        Chip::Rtl8822c => {
            if log.len() < 0x126 {
                return None;
            }
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&log[0x120..0x126]);
            Some(Efuse {
                mac,
                rfe: log[0xca],
                pkg: 0,
                rfe_btg: false,
                xtal: log[0xb9] & 0x7f,
                thermal: log[0xd0],
                swing_2g: log[0xc6],
                swing_5g: log[0xc7],
                channel_plan: log[0xb8],
                power: txpwr(log, path(0), path(0) + 15),
                power_b: txpwr(log, path(1), path(1) + 15),
                afe: 0,
                bt_setting: 0,
                ..Efuse::default()
            })
        }
    }
}

/// True if the address can be a card's own (not group, not all ones or zeros).
pub fn mac_valid(m: &[u8; 6]) -> bool {
    m[0] & 1 == 0 && *m != [0; 6] && *m != [0xff; 6]
}

// ---------------------------------------------------------------------------
// Transmit power.

/// The rate group of a channel (phy.c, rtw_get_channel_group).
pub fn channel_group(ch: u8, cck: bool) -> usize {
    match ch {
        1 | 2 | 36..=42 => 0,
        3..=5 | 44..=50 => 1,
        6..=8 | 52..=58 => 2,
        9..=11 | 60..=64 => 3,
        12 | 13 | 100..=106 => 4,
        14 => {
            if cck {
                5
            } else {
                4
            }
        }
        108..=114 => 5,
        116..=122 => 6,
        124..=130 => 7,
        132..=138 => 8,
        140..=144 => 9,
        149..=155 => 10,
        157..=163 => 11,
        165..=171 => 12,
        173..=177 => 13,
        _ => 0,
    }
}

/// The power index of every rate 0..20 (CCK 1-11M, OFDM 6-54M, MCS0-7) at
/// 20 MHz on a channel.
pub fn power_indexes(p: &TxPower, ch: u8, chip: Chip) -> [u8; 20] {
    let (f, max) = chip.power_scale();
    let clamp = |v: i32| v.clamp(0, max) as u8;
    let mut out = [0u8; 20];
    if ch <= 14 {
        let cck = p.cck[channel_group(ch, true)] as i32;
        let bw40 = p.bw40_2g[channel_group(ch, false).min(4)] as i32;
        for r in out.iter_mut().take(4) {
            *r = clamp(cck);
        }
        for r in out.iter_mut().take(12).skip(4) {
            *r = clamp(bw40 + f * p.ofdm_diff_2g as i32);
        }
        for r in out.iter_mut().skip(12) {
            *r = clamp(bw40 + f * p.bw20_diff_2g as i32);
        }
    } else {
        let bw40 = p.bw40_5g[channel_group(ch, false)] as i32;
        for r in out.iter_mut().take(12).skip(4) {
            *r = clamp(bw40 + f * p.ofdm_diff_5g as i32);
        }
        for r in out.iter_mut().skip(12) {
            *r = clamp(bw40 + f * p.bw20_diff_5g as i32);
        }
    }
    out
}

/// RTL8822C transmit power: per path a CCK reference (the 11M index) and
/// an OFDM one (MCS7), and per rate the smaller of the paths' differences,
/// four rates to a word at 0x3a00 (rtw8822c_set_tx_power_index).
pub struct Power8822c {
    pub cck_ref: [u8; 2],
    pub ofdm_ref: [u8; 2],
    pub diffs: [u32; 5],
}

pub fn power_8822c(paths: &[[u8; 20]]) -> Power8822c {
    let mut r = Power8822c { cck_ref: [0; 2], ofdm_ref: [0; 2], diffs: [0; 5] };
    for (i, p) in paths.iter().enumerate().take(2) {
        r.cck_ref[i] = p[3];
        r.ofdm_ref[i] = p[19];
    }
    for rate in 0..20 {
        let mut d = i32::MAX;
        for (i, p) in paths.iter().enumerate().take(2) {
            let rf = if rate < 4 { r.cck_ref[i] } else { r.ofdm_ref[i] };
            d = d.min(p[rate] as i32 - rf as i32);
        }
        if d == i32::MAX {
            d = 0;
        }
        r.diffs[rate / 4] |= ((d as u32) & 0x7f) << ((rate % 4) * 8);
    }
    r
}

/// The baseband swing (0xc1c bits 31:21) from the eFuse setting.
pub fn swing(setting: u8) -> u32 {
    const T: [u32; 4] = [0x200, 0x16a, 0x101, 0xb6];
    let s = if setting > 9 { 0 } else { setting };
    T[(s / 3) as usize]
}

// ---------------------------------------------------------------------------
// Firmware.

/// The firmware's sections, after the 64-byte header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FwInfo {
    pub version: u16,
    pub sub: u8,
    pub h2c_fmt: u16,
    /// (file offset, length with the 8-byte checksum, destination).
    pub sections: [(usize, usize, u32); 3],
    pub count: usize,
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

pub fn fw_parse(b: &[u8]) -> Result<FwInfo, &'static str> {
    if b.len() < 64 {
        return Err("too short");
    }
    let dmem = (le32(b, 0x24) as usize, le32(b, 0x20));
    let imem = (le32(b, 0x30) as usize, le32(b, 0x3c));
    let emem = (le32(b, 0x34) as usize, le32(b, 0x38));
    let has_emem = b[0x18] & (1 << 4) != 0;
    let mut total = 64 + dmem.0 + 8 + imem.0 + 8;
    if has_emem {
        total += emem.0 + 8;
    }
    if dmem.0 == 0 || imem.0 == 0 || total != b.len() {
        return Err("sizes do not add up");
    }
    let mut sections = [(0, 0, 0); 3];
    let mut off = 64;
    let mut count = 0;
    for (len, addr) in [dmem, imem, emem].into_iter().take(if has_emem { 3 } else { 2 }) {
        sections[count] = (off, len + 8, addr & 0x7fff_ffff);
        off += len + 8;
        count += 1;
    }
    Ok(FwInfo {
        version: u16::from_le_bytes([b[4], b[5]]),
        sub: b[6],
        h2c_fmt: u16::from_le_bytes([b[0x1c], b[0x1d]]),
        sections,
        count,
    })
}

/// The 32-byte header of the 802.11n firmware (one image, written to the
/// card in 4 KiB pages): version, sub-version and where the code starts.
pub const FW_HDR_11N: usize = 32;

pub fn fw_parse_11n(b: &[u8]) -> Result<FwInfo, &'static str> {
    if b.len() <= FW_HDR_11N {
        return Err("too short");
    }
    // Linux checks nothing more; the signature (0x23D1 for the RTL8723D,
    // 0x2101 for the RTL8821A, 0x9501 for the RTL8812A,
    // 0x88E1 for the RTL8188E) tells a wrong file apart.
    if !matches!(b[1], 0x21 | 0x23 | 0x88 | 0x95) {
        return Err("not an 802.11n image");
    }
    let len = b.len() - FW_HDR_11N;
    Ok(FwInfo {
        version: u16::from_le_bytes([b[4], b[5]]),
        sub: b[6],
        h2c_fmt: 0,
        sections: [(FW_HDR_11N, len, 0), (0, 0, 0), (0, 0, 0)],
        count: 1,
    })
}

// ---------------------------------------------------------------------------
// The FIFO (mac.c, rtw_set_trx_fifo_info, and the chips' page tables).

pub const PAGE: u32 = 128;

/// Where the reserved pages are and how the queues share the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fifo {
    pub txff_pages: u32,
    pub rxff_size: u32,
    /// The first reserved page (the driver's).
    pub boundary: u32,
    pub h2cq: u32,
    pub fw_txbuf: u32,
    /// High, low, normal, extra queue pages; the rest is public.
    pub queues: [u32; 4],
    pub pub_pages: u32,
}

/// Reserved pages from the top: CSI buffer, firmware TX buffer 4, CPU
/// instructions 0, H2C queue 8, H2C static info 8, extra info 24, driver.
const fn fifo(txff_size: u32, rxff_size: u32, drv: u32, csi: u32, queues: [u32; 4]) -> Fifo {
    let txff_pages = txff_size / PAGE;
    let boundary = txff_pages - (drv + 24 + 8 + 8 + 4 + csi);
    let fw_txbuf = txff_pages - csi - 4;
    let h2cq = fw_txbuf - 8;
    let pub_pages = boundary - queues[0] - queues[1] - queues[2] - queues[3] - 1;
    Fifo { txff_pages, rxff_size, boundary, h2cq, fw_txbuf, queues, pub_pages }
}

pub const FIFO_8814A: Fifo = fifo((2048 - 10) * PAGE, 23552, 8, 0, [32, 32, 32, 32]);
pub const FIFO_8821C: Fifo = fifo(65536, 16384, 8, 0, [16, 16, 16, 14]);
pub const FIFO_8822B: Fifo = fifo(262144, 24576, 8, 0, [64, 64, 64, 64]);
pub const FIFO_8822C: Fifo = fifo(262144, 24576, 16, 50, [64, 64, 64, 64]);

/// RTL8723D (802.11n): only the driver's 8 reserved pages at the top of
/// the 256, then high 12, normal 2, low 2, extra 0 and one gap page; no H2C
/// queue nor firmware buffer in the FIFO (rtw_set_trx_fifo_info).
pub const FIFO_8723D: Fifo = Fifo {
    txff_pages: 256,
    rxff_size: 16384,
    boundary: 248,
    h2cq: 0,
    fw_txbuf: 0,
    queues: [12, 2, 2, 0],
    pub_pages: 248 - 12 - 2 - 2 - 1,
};

/// RTL8821A: like the RTL8723D's, the page table by bulk OUT endpoints
/// (page_table_8821a).
const fn fifo_8821a(bulk_out: usize) -> Fifo {
    // High, low, normal, extra.
    let q: [u32; 4] = match bulk_out {
        0..=2 => [8, 0, 0, 0],
        3 => [8, 8, 0, 0],
        _ => [8, 8, 0, 4],
    };
    let pub_pages = 248 - q[0] - q[1] - q[2] - q[3] - 1;
    Fifo { txff_pages: 256, rxff_size: 16128, boundary: 248, h2cq: 0, fw_txbuf: 0, queues: q, pub_pages }
}

/// RTL8812A: one page less for the queues; as in Linux no extra queue pages
/// even with four endpoints (page_table_8812a).
const fn fifo_8812a(bulk_out: usize) -> Fifo {
    let low = if bulk_out > 2 { 16 } else { 0 };
    let pub_pages = 247 - 16 - low - 1;
    Fifo { txff_pages: 256, rxff_size: 16128, boundary: 247, h2cq: 0, fw_txbuf: 0, queues: [16, low, 0, 0], pub_pages }
}

/// RTL8188E: 177 pages of 128 bytes, the last seven reserved; the page
/// split by bulk OUT endpoints (FreeBSD r88eu.h). `rxff_size` is what the
/// frames may use, already without the firmware's part.
const fn fifo_8188e(bulk_out: usize) -> Fifo {
    let queues = match bulk_out {
        0 | 1 => [27, 0, 0, 0],
        2 => [14, 0, 13, 0],
        _ => [9, 9, 9, 0],
    };
    Fifo { txff_pages: 177, rxff_size: 0x2400, boundary: 170, h2cq: 0, fw_txbuf: 0, queues, pub_pages: 142 }
}

/// RTL8192C: 256 pages of 128 bytes, the last eight reserved.
const fn fifo_8192c(bulk_out: usize) -> Fifo {
    let queues = match bulk_out {
        0 | 1 => [16, 0, 0, 0],
        2 => [8, 0, 8, 0],
        _ => [6, 5, 5, 0],
    };
    Fifo { txff_pages: 256, rxff_size: 0x2800, boundary: 248, h2cq: 0, fw_txbuf: 0, queues, pub_pages: 231 }
}

/// The receive buffer the firmware keeps for its reports, at the top of
/// the RX FIFO (REPORT_BUF).
pub const REPORT_BUF: u32 = 128;

/// TXDMA_PQ_MAP: HI high (3), MG extra (0), BK low (1), BE low (1),
/// VI normal (2), VO normal (2).
pub const PQ_MAP: u16 = (3 << 14) | (1 << 10) | (1 << 8) | (2 << 6) | (2 << 4);

/// The DMA queue of each traffic queue (rqpn_table): VO, VI, BE, BK, MG,
/// HI; 0 extra, 1 low, 2 normal, 3 high. PCIe takes the one of four
/// endpoints; a USB dongle the one of its bulk OUT endpoints.
pub fn rqpn(chip: Chip, bulk_out: usize) -> [u8; 6] {
    match bulk_out {
        1 if chip.own_rate() => [3; 6],
        2 if chip.own_rate() => [3, 3, 2, 2, 3, 3],
        3 if chip.own_rate() => [3, 2, 1, 1, 3, 3],
        1 | 2 if chip.is_88xxa() || chip == Chip::Rtl8814a => [3, 3, 2, 2, 3, 3],
        3 if chip.is_88xxa() => [3, 2, 1, 1, 3, 3],
        _ if chip == Chip::Rtl8814a => [3, 2, 1, 1, 3, 3],
        2 => [2, 2, 2, 3, 3, 3],
        3 => [2, 2, 1, 1, 3, 3],
        _ => [2, 2, 1, 1, 0, 3],
    }
}

/// TXDMA_PQ_MAP for `bulk_out` endpoints.
pub fn pq_map(chip: Chip, bulk_out: usize) -> u16 {
    let m = rqpn(chip, bulk_out);
    (m[5] as u16) << 14 | (m[4] as u16) << 12 | (m[3] as u16) << 10 | (m[2] as u16) << 8 | (m[1] as u16) << 6 | (m[0] as u16) << 4
}

/// The bulk OUT endpoint (index among the interface's bulk OUT endpoints)
/// a frame of `qsel` goes to (usb.c, rtw_usb_parse): high queue the first,
/// normal the second, low the third, extra the fourth.
pub fn usb_out_index(chip: Chip, bulk_out: usize, q: u8) -> usize {
    let m = rqpn(chip, bulk_out);
    let dma = match q {
        0 | 3 => m[2],
        1 | 2 => m[3],
        4 | 5 => m[1],
        6 | 7 => m[0],
        qsel::MGMT => m[4],
        _ => m[5],
    };
    let i = match dma {
        3 => 0,
        2 => 1,
        1 => 2,
        _ => 3,
    };
    i.min(bulk_out.max(1) - 1)
}

/// The USB transmit descriptor checksum (tx.h, fill_txdesc_checksum_common):
/// the XOR of the first `words` 16-bit words, with the checksum field of
/// word 7 zero, into word 7 bits 0-15; `agg` packets in the transfer go in
/// bits 24-31.
pub fn usb_checksum(desc: &mut [u8], words: usize, agg: u8) {
    desc[28] = 0;
    desc[29] = 0;
    desc[31] = agg;
    let mut x = 0u16;
    for c in desc[..words * 2].as_chunks::<2>().0 {
        x ^= u16::from_le_bytes(*c);
    }
    desc[28..30].copy_from_slice(&x.to_le_bytes());
}

/// Where the next packet of a USB receive transfer starts, after one whose
/// descriptor gave `rx` (rx packets are aligned to 8 bytes, to 128 on the
/// RTL8188E and RTL8192C).
pub fn usb_rx_next(chip: Chip, rx: &Rx) -> usize {
    let a = if chip.own_rate() { 128 } else { 8 };
    (rx.start + rx.len).next_multiple_of(a)
}

// ---------------------------------------------------------------------------
// Power sequences (rtw8821c.c, PCIe or every interface).

/// One step: offset, mask, value; or a poll (offset, mask, value), or a
/// delay of microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pwr {
    W(u16, u8, u8),
    Poll(u16, u8, u8),
    /// Microseconds.
    Delay(u16),
}

use Pwr::{Delay, Poll, W};

const B0: u8 = 1;
const B1: u8 = 2;
const B2: u8 = 4;
const B3: u8 = 8;
const B4: u8 = 16;
const B5: u8 = 32;
const B6: u8 = 64;
const B7: u8 = 128;

pub static POWER_ON: [Pwr; 18] = [
    W(0x05, B3 | B4 | B7, 0),
    W(0x300, 0xff, 0),
    W(0x301, 0xff, 0),
    W(0x05, B4 | B3 | B2, 0),
    W(0x75, B0, B0),
    Poll(0x06, B1, B1),
    W(0x75, B0, 0),
    W(0x06, B0, B0),
    W(0x05, B7, 0),
    W(0x05, B4 | B3, 0),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x20, B3, B3),
    W(0x74, B5, B5),
    W(0x22, B1, 0),
    W(0x62, B7 | B6 | B5, B7 | B6 | B5),
    W(0x61, B7 | B6 | B5, 0),
    W(0x7C, B1, 0),
];

pub static POWER_OFF: [Pwr; 12] = [
    W(0x93, B3, 0),
    W(0x1F, 0xff, 0),
    W(0x49, B1, 0),
    W(0x06, B0, B0),
    W(0x02, B1, 0),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x20, B3, 0),
    W(0x67, B5, 0),
    W(0x05, B2, B2),
    W(0x81, B7 | B6, 0),
    W(0x90, B1, 0),
];

/// RTL8822B, PCIe: card disabled to card emulation to active. The writes
/// to 0x10A8-0x10AA after 0x20 are for cut C only: [`CUT_C_8822B`],
/// written once the sequence is done.
pub static POWER_ON_8822B: [Pwr; 19] = [
    W(0x05, B3 | B4 | B7, 0),
    W(0x300, 0xff, 0),
    W(0x301, 0xff, 0),
    W(0x12, B1, 0),
    W(0x12, B0, B0),
    W(0x05, B4 | B3 | B2, 0),
    W(0x75, B0, B0),
    Poll(0x06, B1, B1),
    W(0x75, B0, 0),
    W(0x06, B0, B0),
    W(0x05, B7, 0),
    W(0x05, B4 | B3, 0),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x20, B3, B3),
    W(0x29, 0xff, 0xF9),
    W(0x24, B2, 0),
    W(0x74, B5, B5),
    W(0xAF, B5, B5),
];

/// Written after POWER_ON_8822B on cut C.
pub static CUT_C_8822B: [Pwr; 3] = [W(0x10A8, 0xff, 0), W(0x10A9, 0xff, 0xef), W(0x10AA, 0xff, 0x0c)];

/// RTL8822B, PCIe: active to card emulation to card disabled.
pub static POWER_OFF_8822B: [Pwr; 13] = [
    W(0x93, B3, 0),
    W(0x1F, 0xff, 0),
    W(0xEF, 0xff, 0),
    W(0x49, B1, 0),
    W(0x06, B0, B0),
    W(0x02, B1, 0),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x20, B3, 0),
    W(0x67, B5, 0),
    W(0x05, B2, B2),
    W(0x81, B7 | B6, 0),
    W(0x90, B1, 0),
];

/// RTL8822C, PCIe: card disabled to card emulation to active.
pub static POWER_ON_8822C: [Pwr; 23] = [
    W(0x2E, B2, B2),
    W(0x2D, B0, 0),
    W(0x7F, B7, 0),
    W(0x05, B3 | B4 | B7, 0),
    W(0x05, B4 | B3 | B2, 0),
    W(0x75, B0, B0),
    Poll(0x06, B1, B1),
    W(0x75, B0, 0),
    W(0x2E, B3, 0),
    W(0x06, B0, B0),
    W(0x05, B4 | B3, 0),
    W(0x1018, B2, B2),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x74, B5, B5),
    W(0x71, B4, 0),
    W(0x62, B7 | B6 | B5, B7 | B6 | B5),
    W(0x61, B7 | B6 | B5, 0),
    W(0x1F, B7 | B6, B7),
    W(0xEF, B7 | B6, B7),
    W(0x1045, B4, B4),
    W(0x10, B2, B2),
    W(0x1064, B1, B1),
];

/// RTL8822C, PCIe: active to card emulation to card disabled.
pub static POWER_OFF_8822C: [Pwr; 15] = [
    W(0x93, B3, 0),
    W(0x1F, 0xff, 0),
    W(0xEF, 0xff, 0),
    W(0x1045, B4, 0),
    W(0x49, B1, 0),
    W(0x06, B0, B0),
    W(0x02, B1, 0),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x67, B5, 0),
    W(0x81, B7 | B6, 0),
    W(0x90, B1, 0),
    W(0x92, 0xff, 0x20),
    W(0x93, 0xff, 0x04),
    W(0x05, B2, B2),
];

/// RTL8723D, PCIe: card disabled to card emulation to active
/// (trans_carddis_to_cardemu_8723d, trans_cardemu_to_act_8723d; the test
/// cut's write to 0x68 left out).
pub static POWER_ON_8723D: [Pwr; 24] = [
    W(0x05, B3 | B7, 0),
    W(0x05, B3 | B4, 0),
    W(0x301, 0xff, 0),
    W(0x05, B4 | B3 | B2, 0),
    W(0x75, B0, B0),
    Poll(0x06, B1, B1),
    W(0x75, B0, 0),
    W(0x06, B0, B0),
    Poll(0x05, B1 | B0, 0),
    W(0x05, B7, 0),
    W(0x05, B4 | B3, 0),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x10, B6, B6),
    W(0x49, B1, B1),
    W(0x63, B1, B1),
    W(0x62, B1, 0),
    W(0x58, B0, B0),
    W(0x5A, B1, B1),
    W(0x69, B6, B6),
    W(0x1f, 0xff, 0),
    W(0x77, 0xff, 0),
    W(0x1f, 0xff, 7),
    W(0x77, 0xff, 7),
];

/// RTL8723D, PCIe: active to low power, pre card-disable, card emulation,
/// card disabled, post card-disable.
pub static POWER_OFF_8723D: [Pwr; 24] = [
    W(0x301, 0xff, 0xff),
    W(0x522, 0xff, 0xff),
    Poll(0x5F8, 0xff, 0),
    Poll(0x5F9, 0xff, 0),
    Poll(0x5FA, 0xff, 0),
    Poll(0x5FB, 0xff, 0),
    W(0x02, B0, 0),
    W(0x02, B1, 0),
    W(0x100, 0xff, 0x03),
    W(0x101, B1, 0),
    W(0x553, B5, B5),
    W(0x03, B2, 0),
    W(0x80, 0xff, 0),
    W(0x02, B0, 0),
    W(0x49, B1, 0),
    W(0x06, B0, B0),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x10, B6, 0),
    W(0x05, B2, B2),
    W(0x05, B3 | B4, B3 | B4),
    W(0x1D, B0, 0),
    W(0x1D, B0, B0),
    W(0x1C, 0xff, 0x0E),
];

// The USB power sequences (the RTW_PWR_INTF_USB_MSK rows of the same
// tables). The RTL8822B cut C rows are [`CUT_C_8822B`], as on PCIe.

pub static POWER_ON_8821C_USB: [Pwr; 15] = [
    W(0x4A, B0, 0),
    W(0x05, B3 | B4 | B7, 0),
    W(0x20, B0, B0),
    Delay(1000),
    W(0x00, B5, 0),
    W(0x05, B4 | B3 | B2, 0),
    Poll(0x06, B1, B1),
    W(0x06, B0, B0),
    W(0x05, B7, 0),
    W(0x05, B4 | B3, 0),
    W(0x10C3, B0, B0),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x20, B3, B3),
    W(0x7C, B1, 0),
];

pub static POWER_OFF_8821C_USB: [Pwr; 16] = [
    W(0x93, B3, 0),
    W(0x1F, 0xff, 0),
    W(0x49, B1, 0),
    W(0x06, B0, B0),
    W(0x02, B1, 0),
    W(0x10C3, B0, 0),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x20, B3, 0),
    W(0x00, B5, B5),
    W(0x07, 0xff, 0x20),
    W(0x67, B5, 0),
    W(0x4A, B0, 0),
    W(0x81, B7 | B6, 0),
    W(0x05, B3 | B4, B3),
    W(0x90, B1, 0),
];

pub static POWER_ON_8822B_USB: [Pwr; 20] = [
    W(0x4A, B0, 0),
    W(0x05, B3 | B4 | B7, 0),
    W(0x12, B1, 0),
    W(0x12, B0, B0),
    W(0x20, B0, B0),
    Delay(1000),
    W(0x00, B5, 0),
    W(0x05, B4 | B3 | B2, 0),
    Poll(0x06, B1, B1),
    W(0xFF1A, 0xff, 0),
    W(0x06, B0, B0),
    W(0x05, B7, 0),
    W(0x05, B4 | B3, 0),
    W(0x10C3, B0, B0),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x20, B3, B3),
    W(0x29, 0xff, 0xF9),
    W(0x24, B2, 0),
    W(0xAF, B5, B5),
];

pub static POWER_OFF_8822B_USB: [Pwr; 18] = [
    W(0x93, B3, 0),
    W(0x1F, 0xff, 0),
    W(0xEF, 0xff, 0),
    W(0xFF1A, 0xff, 0x30),
    W(0x49, B1, 0),
    W(0x06, B0, B0),
    W(0x02, B1, 0),
    W(0x10C3, B0, 0),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x20, B3, 0),
    W(0x00, B5, B5),
    W(0x07, 0xff, 0x20),
    W(0x67, B5, 0),
    W(0x4A, B0, 0),
    W(0x81, B7 | B6, 0),
    W(0x05, B3 | B4, B3),
    W(0x90, B1, 0),
];

pub static POWER_ON_8822C_USB: [Pwr; 20] = [
    W(0x2E, B2, B2),
    W(0x2D, B0, 0),
    W(0x7F, B7, 0),
    W(0x4A, B0, 0),
    W(0x05, B3 | B4 | B7, 0),
    W(0x00, B5, 0),
    W(0x05, B4 | B3 | B2, 0),
    Poll(0x06, B1, B1),
    W(0xFF1A, 0xff, 0),
    W(0x2E, B3, 0),
    W(0x06, B0, B0),
    W(0x05, B4 | B3, 0),
    W(0x1018, B2, B2),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x1F, B7 | B6, B7),
    W(0xEF, B7 | B6, B7),
    W(0x1045, B4, B4),
    W(0x10, B2, B2),
    W(0x1064, B1, B1),
];

pub static POWER_OFF_8822C_USB: [Pwr; 17] = [
    W(0x93, B3, 0),
    W(0x1F, 0xff, 0),
    W(0xEF, 0xff, 0),
    W(0x1045, B4, 0),
    W(0xFF1A, 0xff, 0x30),
    W(0x49, B1, 0),
    W(0x06, B0, B0),
    W(0x02, B1, 0),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x00, B5, B5),
    W(0x07, 0xff, 0x00),
    W(0x67, B5, 0),
    W(0x4A, B0, 0),
    W(0x81, B7 | B6, 0),
    W(0x90, B1, 0),
    W(0x05, B3 | B4, B3),
];

pub static POWER_ON_8723D_USB: [Pwr; 25] = [
    W(0x05, B3 | B7, 0),
    W(0x4A, B0, 0),
    W(0x05, B3 | B4, 0),
    W(0x20, B0, B0),
    Delay(1000),
    W(0x00, B5, 0),
    W(0x05, B4 | B3 | B2, 0),
    Poll(0x06, B1, B1),
    W(0x06, B0, B0),
    Poll(0x05, B1 | B0, 0),
    W(0x05, B7, 0),
    W(0x05, B4 | B3, 0),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x10, B6, B6),
    W(0x49, B1, B1),
    W(0x63, B1, B1),
    W(0x62, B1, 0),
    W(0x58, B0, B0),
    W(0x5A, B1, B1),
    W(0x69, B6, B6),
    W(0x1F, 0xff, 0x00),
    W(0x77, 0xff, 0x00),
    W(0x1F, 0xff, 0x07),
    W(0x77, 0xff, 0x07),
];

pub static POWER_OFF_8723D_USB: [Pwr; 26] = [
    W(0x522, 0xff, 0xff),
    Poll(0x5F8, 0xff, 0),
    Poll(0x5F9, 0xff, 0),
    Poll(0x5FA, 0xff, 0),
    Poll(0x5FB, 0xff, 0),
    W(0x02, B0, 0),
    Delay(2),
    W(0x02, B1, 0),
    W(0x100, 0xff, 0x03),
    W(0x101, B1, 0),
    W(0x553, B5, B5),
    W(0x03, B2, 0),
    W(0x80, 0xff, 0),
    W(0x02, B0, 0),
    W(0x49, B1, 0),
    W(0x06, B0, B0),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x10, B6, 0),
    W(0x00, B5, B5),
    W(0x20, B0, 0),
    W(0x05, B3 | B4, B3),
    W(0x4A, B0, 1),
    W(0x1D, B0, 0),
    W(0x1D, B0, B0),
    W(0x1C, 0xff, 0x0E),
];

/// RTL8821A over USB: card disabled to card emulation to active
/// (card_enable_flow_8821a, the USB steps only).
pub static POWER_ON_8821A_USB: [Pwr; 24] = [
    W(0x05, 0x88, 0),
    W(0x4A, 0x01, 0),
    W(0x05, 0x18, 0),
    W(0x20, 0x01, 0x01),
    W(0x67, 0x10, 0),
    Delay(1000),
    W(0x00, 0x20, 0),
    W(0x05, 0x1C, 0),
    Poll(0x06, 0x02, 0x02),
    W(0x06, 0x01, 0x01),
    W(0x05, 0x80, 0),
    W(0x05, 0x18, 0),
    W(0x05, 0x01, 0x01),
    Poll(0x05, 0x01, 0),
    W(0x4F, 0x01, 0x01),
    W(0x67, 0x30, 0x30),
    W(0x25, 0x40, 0),
    W(0x49, 0x02, 0x02),
    W(0x63, 0x02, 0x02),
    W(0x62, 0x02, 0),
    W(0x58, 0x01, 0x01),
    W(0x5A, 0x02, 0x02),
    W(0x2E, 0xFF, 0x82),
    W(0x10, 0x40, 0x40),
];

/// RTL8821A over USB: low power, then card emulation and card disable.
/// A reset of the 8051 goes between the two parts when its firmware runs
/// from RAM; these steps do not include it.
pub static POWER_OFF_8821A_USB: [Pwr; 21] = [
    W(0x522, 0xFF, 0xFF),
    Poll(0x5F8, 0xFF, 0),
    Poll(0x5F9, 0xFF, 0),
    Poll(0x5FA, 0xFF, 0),
    Poll(0x5FB, 0xFF, 0),
    W(0x02, 0x01, 0),
    Delay(2),
    W(0x02, 0x02, 0),
    W(0x100, 0xFF, 0x03),
    W(0x101, 0x02, 0),
    W(0x553, 0x20, 0x20),
    W(0x1F, 0xFF, 0),
    W(0x4F, 0x01, 0),
    W(0x49, 0x02, 0),
    W(0x06, 0x01, 0x01),
    W(0x05, 0x02, 0x02),
    Poll(0x05, 0x02, 0),
    W(0x00, 0x20, 0x20),
    W(0x20, 0x01, 0),
    W(0x05, 0x18, 0x08),
    W(0x4A, 0x01, 0x01),
];

/// RTL8812A over USB: card disabled to card emulation to active
/// (card_enable_flow_8812a, the USB steps only).
pub static POWER_ON_8812A_USB: [Pwr; 17] = [
    W(0x12, 0x01, 0x01),
    W(0x14, 0x80, 0),
    W(0x15, 0x01, 0),
    W(0x23, 0x10, 0),
    W(0x46, 0xFF, 0),
    W(0x43, 0xFF, 0),
    W(0x05, 0x08, 0),
    W(0x03, 0x04, 0x04),
    W(0x24, 0x02, 0x02),
    W(0x28, 0x08, 0x08),
    W(0x05, 0x04, 0),
    Poll(0x06, 0x02, 0x02),
    W(0x05, 0x08, 0),
    W(0x05, 0x01, 0x01),
    Poll(0x05, 0x01, 0),
    W(0x24, 0x02, 0),
    W(0x28, 0x08, 0),
];

/// RTL8188EU power on (FreeBSD r88eu_power_on): the baseband held in
/// reset, no hardware power down or suspend, the MAC asked for.
pub static POWER_ON_8188E_USB: [Pwr; 8] = [
    Poll(0x06, B1, B1),
    W(0x02, B0 | B1, 0),
    W(0x26, B7, B7),
    W(0x05, B7, 0),
    W(0x05, B4 | B3, 0),
    W(0x05, B0, B0),
    Poll(0x05, B0, 0),
    W(0x23, B4, 0),
];

/// RTL8188EU power off (FreeBSD r88eu_power_off): the queues stopped, the
/// firmware's CPU, the radio and the MAC off, then ready for USB suspend.
pub static POWER_OFF_8188E_USB: [Pwr; 31] = [
    W(0x4EC, B0 | B1, 0),
    W(0x100, 0xFF, 0),
    W(0x522, 0xFF, 0xFF),
    Poll(0x5F8, 0xFF, 0),
    Poll(0x5F9, 0xFF, 0),
    Poll(0x5FA, 0xFF, 0),
    Poll(0x5FB, 0xFF, 0),
    W(0x02, B0, 0),
    Delay(1),
    W(0x100, 0xFF, 0x3F),
    W(0x101, B1, 0),
    W(0x553, B5, B5),
    W(0x03, B2, 0),
    W(0x80, 0xFF, 0),
    W(0x194, B0, 0),
    W(0x1F, 0xFF, 0),
    W(0x23, B4, B4),
    W(0x05, B1, B1),
    Poll(0x05, B1, 0),
    W(0x26, B7, B7),
    W(0x05, B4 | B3, B3),
    W(0x07, 0xFF, 0),
    W(0x41, B4, 0),
    W(0xFE10, B4, B4),
    W(0x1D, B3, 0),
    W(0x1D, B3, B3),
    W(0x46, 0xFF, 0xFF),
    W(0x64, 0xFF, 0x08),
    W(0x65, 0xFF, 0x08),
    W(0x66, 0xFF, 0x08),
    W(0x67, 0xFF, 0),
];

/// RTL8814A over USB: card disable to emulation, then active.
pub static POWER_ON_8814A_USB: [Pwr; 15] = [
    W(0x10C2, 0x02, 0x02),
    W(0x12, 0x40, 0x40),
    W(0x15, 0x20, 0),
    W(0x15, 0x40, 0),
    W(0x23, 0x10, 0),
    W(0x46, 0xFF, 0),
    W(0x62, 0xFF, 0),
    W(0x05, 0x08, 0),
    W(0x05, 0x04, 0),
    Poll(0x06, 0x02, 0x02),
    W(0x05, 0x08, 0),
    W(0xF0, 0x80, 0),
    W(0x81, 0x30, 0x20),
    W(0x05, 0x01, 0x01),
    Poll(0x05, 0x01, 0),
];

/// RTL8814A over USB: active to emulation, then card disable.
pub static POWER_OFF_8814A_USB: [Pwr; 32] = [
    W(0xC00, 0xFF, 0x04),
    W(0xE00, 0xFF, 0x04),
    Delay(2),
    W(0x1F, 0xFF, 0),
    W(0x07, 0xFF, 0x28),
    W(0x08, 0x02, 0),
    W(0x66, 0x80, 0),
    W(0x41, 0x10, 0),
    W(0x42, 0x02, 0),
    W(0x4E, 0x20, 0x20),
    W(0x41, 0x01, 0),
    W(0x05, 0x02, 0x02),
    Poll(0x05, 0x02, 0),
    W(0x03, 0x04, 0),
    W(0x80, 0xFF, 0x01),
    W(0x81, 0xFF, 0x30),
    W(0x45, 0xFF, 0),
    W(0x46, 0xFF, 0xFF),
    W(0x47, 0xFF, 0),
    W(0x15, 0x40, 0x40),
    W(0x15, 0x20, 0x20),
    W(0x12, 0x40, 0),
    W(0x23, 0x10, 0x10),
    W(0x08, 0x02, 0),
    W(0x07, 0xFF, 0x20),
    W(0x1F, 0x02, 0),
    W(0x20, 0x02, 0),
    W(0x21, 0x02, 0),
    W(0x76, 0x02, 0),
    W(0x91, 0xA0, 0xA0),
    W(0x70, 0x08, 0x08),
    W(0x05, 0x08, 0x08),
];

/// RTL8812A over USB: low power, then card emulation and card disable.
pub static POWER_OFF_8812A_USB: [Pwr; 37] = [
    W(0x522, 0xFF, 0x7F),
    Poll(0x5F8, 0xFF, 0),
    Poll(0x5F9, 0xFF, 0),
    Poll(0x5FA, 0xFF, 0),
    Poll(0x5FB, 0xFF, 0),
    W(0xC00, 0xFF, 0x04),
    W(0xE00, 0xFF, 0x04),
    W(0x02, 0x01, 0),
    Delay(2),
    W(0x02, 0x02, 0),
    W(0x100, 0xFF, 0x03),
    W(0x101, 0x02, 0),
    W(0x553, 0x20, 0x20),
    W(0xC00, 0xFF, 0x04),
    W(0xE00, 0xFF, 0x04),
    W(0x02, 0x01, 0),
    Delay(2),
    W(0x07, 0xFF, 0x2A),
    W(0x08, 0x02, 0),
    W(0x05, 0x02, 0x02),
    Poll(0x05, 0x02, 0),
    W(0x03, 0x04, 0),
    W(0x80, 0xFF, 0x05),
    W(0x42, 0xF0, 0xCC),
    W(0x43, 0xFF, 0x07),
    W(0x45, 0xFF, 0),
    W(0x46, 0xFF, 0xFF),
    W(0x47, 0xFF, 0),
    W(0x14, 0x80, 0x80),
    W(0x15, 0x01, 0x01),
    W(0x12, 0x01, 0),
    W(0x23, 0x10, 0x10),
    W(0x08, 0x02, 0),
    W(0x07, 0xFF, 0x20),
    W(0x1F, 0x02, 0),
    W(0x76, 0x02, 0),
    W(0x05, 0x08, 0x08),
];

// ---------------------------------------------------------------------------
// Descriptors.

pub const TX_DESC: usize = 48;
/// The 802.11n chips' transmit descriptor: the same words, two fewer.
pub const TX_DESC_11N: usize = 40;
/// The RTL8188E's.
pub const TX_DESC_8188E: usize = 32;
pub const RX_DESC: usize = 24;

pub mod qsel {
    pub const BE: u8 = 0x00;
    pub const BEACON: u8 = 0x10;
    pub const HIGH: u8 = 0x11;
    pub const MGMT: u8 = 0x12;
    pub const H2C: u8 = 0x13;
}

pub mod rate {
    pub const CCK1M: u8 = 0x00;
    pub const OFDM6M: u8 = 0x04;
    pub const OFDM24M: u8 = 0x08;
    pub const MCS0: u8 = 0x0c;
    pub const RATEID_BGN_20M_2SS: u8 = 2;
    pub const RATEID_BGN_20M_1SS: u8 = 3;
    pub const RATEID_GN_N2SS: u8 = 4;
    pub const RATEID_GN_N1SS: u8 = 5;
    pub const RATEID_G: u8 = 7;
    pub const RATEID_B_20M: u8 = 8;
    pub const RATEID_BG: u8 = 6;
}

/// What goes into a transmit descriptor.
#[derive(Clone, Copy, Debug, Default)]
pub struct TxInfo {
    pub size: u16,
    pub offset: u8,
    pub qsel: u8,
    pub macid: u8,
    pub rate_id: u8,
    pub rate: u8,
    pub bmc: bool,
    pub fixed_rate: bool,
    pub hw_seq: bool,
    /// The sequence number, without `hw_seq`.
    pub seq: u16,
    /// Aggregation: how many frames at most (halved), and the spacing the
    /// receiver needs.
    pub agg: Option<(u8, u8)>,
}

/// An 802.11n access point: the firmware picks the rate of each frame
/// among those of [`Peer::mask`] (main.c, rtw_update_sta_info, at 20 MHz).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    /// A bit per rate, as the descriptors number them.
    pub mask: u32,
    pub rate_id: u8,
    /// The highest rate.
    pub rate: u8,
    pub short_gi: bool,
}

impl Peer {
    /// `mcs`: what the access point receives; `info`: its HT capabilities;
    /// `paths`: our antennas.
    pub fn new(mcs: [u8; 4], info: u16, paths: u8, ch: u8) -> Peer {
        let two = if paths > 1 { mcs[1] } else { 0 };
        // The lowest rates as a last resort: 1 and 5.5 Mbit/s and 6 on
        // 2.4 GHz, 6 and 9 on 5 GHz.
        let mask = (mcs[0] as u32) << 12 | (two as u32) << 20 | if ch > 14 { 0x30 } else { 0x15 };
        let rate_id = match (ch > 14, two != 0) {
            (true, true) => rate::RATEID_GN_N2SS,
            (true, false) => rate::RATEID_GN_N1SS,
            (false, true) => rate::RATEID_BGN_20M_2SS,
            (false, false) => rate::RATEID_BGN_20M_1SS,
        };
        Peer { mask, rate_id, rate: if two != 0 { rate::MCS0 + 15 } else { rate::MCS0 + 7 }, short_gi: info & 1 << 5 != 0 }
    }
}

impl TxInfo {
    /// A frame of `size` bytes sent at one fixed legacy rate on `ch`, with
    /// a 48-byte descriptor ([`TxInfo::offset`] is the descriptor size).
    pub fn frame(size: u16, qsel: u8, ch: u8, group: bool, data: bool) -> TxInfo {
        let (rate, rate_id) = if ch > 14 {
            (if data { rate::OFDM24M } else { rate::OFDM6M }, rate::RATEID_G)
        } else if data {
            (rate::OFDM24M, rate::RATEID_BG)
        } else {
            (rate::CCK1M, rate::RATEID_B_20M)
        };
        TxInfo { size, offset: TX_DESC as u8, qsel, macid: 0, rate_id, rate, bmc: group, fixed_rate: true, hw_seq: true, seq: 0, agg: None }
    }

    /// A data frame for an 802.11n access point. `seq` is the number in
    /// the frame: the station counts, as the agreement for aggregation
    /// names the first.
    pub fn frame_11n(size: u16, qsel: u8, p: &Peer, seq: u16, agg: Option<(u8, u8)>) -> TxInfo {
        TxInfo { size, offset: TX_DESC as u8, qsel, rate_id: p.rate_id, rate: p.rate, seq, agg, ..Default::default() }
    }
}

/// The transmit descriptor (tx.c, rtw_tx_fill_tx_desc), 48 bytes; the
/// 802.11n chips take the first [`TX_DESC_11N`] (no checksum on PCIe).
pub fn tx_desc(t: &TxInfo) -> [u8; TX_DESC] {
    let mut w = [0u32; 12];
    w[0] = t.size as u32 | (t.offset as u32) << 16 | (t.bmc as u32) << 24 | 1 << 26 | (t.hw_seq as u32) << 31;
    w[1] = (t.macid as u32 & 0x7f) | (t.qsel as u32 & 0x1f) << 8 | (t.rate_id as u32 & 0x1f) << 16;
    if t.qsel == qsel::HIGH {
        w[1] |= 1 << 29;
    }
    if t.fixed_rate {
        w[3] = 1 << 8 | 1 << 10;
    }
    if let Some((num, density)) = t.agg {
        w[2] = 1 << 12 | (density as u32 & 7) << 20;
        w[3] |= (num as u32 & 0x1f) << 17;
    }
    w[4] = t.rate as u32 & 0x7f;
    if t.hw_seq {
        w[8] = 1 << 15;
    } else {
        w[9] = (t.seq as u32 & 0xfff) << 12;
    }
    let mut b = [0u8; TX_DESC];
    for (i, v) in w.iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// The 16-byte PCIe transmit buffer descriptor of a packet of `len` bytes
/// (a `desc`-byte descriptor included) at `dma`.
pub fn tx_buf_desc(len: usize, desc: usize, dma: u32, beacon: bool) -> [u8; 16] {
    let mut b = [0u8; 16];
    let mut psb = ((len - 1) / 128 + 1) as u16;
    if beacon {
        psb |= 1 << 15;
    }
    b[0..2].copy_from_slice(&(desc as u16).to_le_bytes());
    b[2..4].copy_from_slice(&psb.to_le_bytes());
    b[4..8].copy_from_slice(&dma.to_le_bytes());
    b[8..10].copy_from_slice(&((len - desc) as u16).to_le_bytes());
    b[12..16].copy_from_slice(&(dma + desc as u32).to_le_bytes());
    b
}

/// A received packet as the receive descriptor tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rx {
    pub len: usize,
    /// Where the 802.11 frame starts, from the descriptor.
    pub start: usize,
    pub crc_err: bool,
    pub icv_err: bool,
    pub c2h: bool,
    /// Where the PHY status is, if any.
    pub phy: Option<usize>,
    pub rate: u8,
}

/// The RTL8188E transmit descriptor (FreeBSD r88e_tx_desc and
/// r92cu_tx_desc): 32 bytes, the checksum still to come. The firmware does
/// not choose the rate, so it is always the one given here; the hardware
/// falls back by itself.
pub fn tx_desc_8188e(t: &TxInfo) -> [u8; TX_DESC_8188E] {
    let mut w = [0u32; 8];
    w[0] = t.size as u32 | (t.offset as u32) << 16 | (t.bmc as u32) << 24 | 1 << 26 | 1 << 27 | 1 << 31;
    // The rates to fall back to: this chip has its own numbers.
    let fallback = match t.rate {
        rate::MCS0.. => 0,
        0..=3 => 6,
        _ => 4,
    };
    w[1] = (t.macid as u32 & 0x3f) | (t.qsel as u32 & 0x1f) << 8 | fallback << 16;
    w[4] = 1 << 8 | 8;
    w[5] = t.rate as u32 & 0x3f | 0x1f << 8 | 0xf << 13;
    if t.hw_seq {
        w[3] = 1 << 31;
    } else {
        // Data to an 802.11n access point: QoS, our own numbers.
        w[3] = (t.seq as u32 & 0xfff) << 16;
        w[4] |= 1 << 6;
    }
    match t.agg {
        Some((num, density)) => {
            w[2] = 1 << 12 | (density as u32 & 7) << 20;
            w[6] = (num as u32 & 0x1f) << 11;
        }
        None => w[2] = 1 << 16,
    }
    let mut b = [0u8; TX_DESC_8188E];
    for (c, v) in b.as_chunks_mut::<4>().0.iter_mut().zip(w) {
        c.copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// The RTL8192C transmit descriptor (FreeBSD r92c_tx_desc): as the
/// RTL8188E's, with some fields elsewhere.
pub fn tx_desc_8192c(t: &TxInfo) -> [u8; TX_DESC_8188E] {
    let mut b = tx_desc_8188e(t);
    let mut w: [u32; 8] = core::array::from_fn(|i| le32(&b, 4 * i));
    // Five bits of station; aggregate or not is said here.
    w[1] = w[1] & !0xff | t.macid as u32 & 0x1f | if t.agg.is_some() { 1 << 5 } else { 1 << 6 };
    w[2] &= 7 << 20;
    if t.hw_seq {
        w[3] = 0;
        w[4] |= 1 << 7;
    }
    for (c, v) in b.as_chunks_mut::<4>().0.iter_mut().zip(w) {
        c.copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// The descriptor of a received packet, by chip: the RTL8188E says what
/// is a report elsewhere, the RTL8192C sends none; both have six bits of
/// rate.
pub fn rx_desc_of(chip: Chip, b: &[u8]) -> Option<Rx> {
    let mut rx = rx_desc(b)?;
    if chip.own_rate() {
        let w3 = le32(b, 12);
        rx.c2h = chip == Chip::Rtl8188e && w3 >> 14 & 3 != 0;
        rx.rate = (w3 & 0x3f) as u8;
    }
    Some(rx)
}

pub fn rx_desc(b: &[u8]) -> Option<Rx> {
    if b.len() < RX_DESC {
        return None;
    }
    let w0 = le32(b, 0);
    let w2 = le32(b, 8);
    let w3 = le32(b, 12);
    let drv = ((w0 >> 16) & 0xf) as usize * 8;
    let shift = ((w0 >> 24) & 3) as usize;
    Some(Rx {
        len: (w0 & 0x3fff) as usize,
        start: RX_DESC + shift + drv,
        crc_err: w0 & (1 << 14) != 0,
        icv_err: w0 & (1 << 15) != 0,
        c2h: w2 & (1 << 28) != 0,
        phy: if w0 & (1 << 26) != 0 && drv > 0 { Some(RX_DESC + shift) } else { None },
        rate: (w3 & 0x7f) as u8,
    })
}

const LNA0: [i8; 8] = [22, 8, -6, -22, -31, -40, -46, -52];
const LNA1: [i8; 16] = [10, 6, 2, -2, -6, -10, -14, -17, -20, -24, -28, -31, -34, -37, -40, -44];

/// The received signal in dBm from the PHY status (rtw8821c.c, query_phy_status).
pub fn rx_rssi(phy: &[u8], rfe: u8) -> i8 {
    if phy.len() < 16 {
        return -100;
    }
    match phy[0] & 0xf {
        0 => {
            let w3 = le32(phy, 12);
            let vga = ((w3 >> 8) & 0x1f) as i32;
            let lna = ((((w3 >> 23) & 1) << 3) | ((w3 >> 13) & 7)) as usize;
            let gain = if rfe == 0 { LNA0.get(lna).copied().unwrap_or(-52) } else { LNA1[lna & 15] } as i32;
            (gain - 2 * vga).clamp(-100, 0) as i8
        }
        1 => (phy[1] as i32 - 110).clamp(-100, 0) as i8,
        _ => -100,
    }
}

/// The RTL8822C received signal in dBm (query_phy_status_page0/1): the
/// stronger path. `bnd` is the CCK gain range (low, high) read at set-up.
pub fn rx_rssi_8822c(phy: &[u8], paths: u8, bnd: (u8, u8)) -> i8 {
    if phy.len() < 20 {
        return -100;
    }
    let mut best = -100i32;
    match phy[0] & 0xf {
        0 => {
            let pw = [(phy[1], phy[2] & 0x3f), (phy[16], phy[19] & 0x3f)];
            for &(pwdb, gain) in pw.iter().take(paths.clamp(1, 2) as usize) {
                let mut p = pwdb as i32;
                if gain < bnd.0 {
                    p += 2 * (bnd.0 - gain) as i32;
                } else if gain > bnd.1 {
                    p -= 2 * (gain - bnd.1) as i32;
                }
                best = best.max(p - 110);
            }
        }
        1 => {
            for &pwdb in [phy[1], phy[2]].iter().take(paths.clamp(1, 2) as usize) {
                best = best.max(pwdb as i32 - 110);
            }
        }
        _ => {}
    }
    best.clamp(-100, 0) as i8
}

/// The RTL8188E received signal in dBm (r88e_get_rssi_cck, _ofdm);
/// `hipwr` is the baseband's CCK high power bit.
pub fn rx_rssi_8188e(phy: &[u8], rate: u8, hipwr: bool) -> i8 {
    if phy.len() < 8 {
        return -100;
    }
    let p = if rate <= 3 {
        let (lna, vga) = (phy[5] >> 5, (phy[5] & 0x1f) as i32);
        let v = 6 - 2 * vga;
        match lna {
            7 if vga > 27 => -94,
            7 => v - 46,
            6 => v - 44,
            5 => v - 28,
            4 => v - 22,
            3 => v - 10,
            2 => v + if hipwr { -6 } else { 4 },
            1 => v + 8,
            _ => v + 14,
        }
    } else {
        (phy[4] >> 1 & 0x7f) as i32 - 110
    };
    p.clamp(-100, 0) as i8
}

/// The RTL8192C received signal in dBm (r92c_get_rssi_cck, _ofdm);
/// `hipwr` is the baseband's CCK high power bit.
pub fn rx_rssi_8192c(phy: &[u8], rate: u8, hipwr: bool) -> i8 {
    if phy.len() < 8 {
        return -100;
    }
    let p = if rate <= 3 {
        let (step, v) = if hipwr { (phy[5] >> 5 & 3, (phy[5] & 0x1f) << 1) } else { (phy[5] >> 6, phy[5] & 0x3e) };
        [16, -12, -26, -46][step as usize] - v as i32
    } else {
        (phy[4] >> 1 & 0x7f) as i32 - 110
    };
    p.clamp(-100, 0) as i8
}

/// Whether a path's calibration on the RTL8192C succeeded: the failure
/// bits of the status and the results the chip gives when it did not.
pub fn iqk_valid_8192c(status: u32, path: u32, r: &[u32; 4]) -> bool {
    status & (1 << (28 + 3 * path) | 1 << (27 + 3 * path)) == 0
        && r[0] != 0x142
        && r[1] != 0x042
        && r[2] != 0x132
        && r[3] != 0x036
}

/// Two rounds of the RTL8188E's I/Q calibration agree.
pub fn iqk_agree(a: &[u32; 4], b: &[u32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 5)
}

/// The RTL8188E's transmit correction from the calibration's two results
/// and the gain `val` in use: for I and for Q, ten bits and the half bit
/// after them.
pub fn iqk_tx_8188e(tx0: u32, tx1: u32, val: u32) -> ((u32, u32), (u32, u32)) {
    let part = |t: u32| {
        // Ten bits with a sign.
        let p = ((t << 22) as i32 >> 22) * (val & 0x3ff) as i32;
        ((p >> 8) as u32 & 0x3ff, (p >> 7) as u32 & 1)
    };
    (part(tx0), part(tx1))
}

/// The fastest 802.11n rate of one stream for this signal: the RTL8188E
/// firmware does not choose it, so the driver does, with some margin over
/// the sensitivity the standard asks for.
pub fn rate_for_signal(dbm: i8) -> u8 {
    rate::MCS0
        + match dbm {
            -58.. => 7,
            -62..=-59 => 6,
            -66..=-63 => 5,
            -70..=-67 => 4,
            -74..=-71 => 3,
            -78..=-75 => 2,
            -82..=-79 => 1,
            _ => 0,
        }
}

/// The RTL8821A received signal in dBm (rtw88xxa_query_phy_status, path A):
/// on CCK (descriptor rate up to 11M) from the LNA and VGA indexes of the
/// second word, on OFDM and HT the gain byte of the first, 110 below.
pub fn rx_rssi_8821a(phy: &[u8], rate: u8) -> i8 {
    if phy.len() < 8 {
        return -100;
    }
    let p = if rate <= 3 {
        const LNA: [i32; 6] = [15, -1, -17, 0, -30, -38];
        let w1 = le32(phy, 4);
        let (lna, vga) = (((w1 >> 13) & 7) as usize, ((w1 >> 8) & 0x1f) as i32);
        match lna {
            0 | 1 | 2 | 4 | 5 => LNA[lna] - 2 * vga,
            _ => 0,
        }
    } else {
        (phy[0] & 0x7f) as i32 - 110
    };
    p.clamp(-100, 0) as i8
}

/// The RTL8812A received signal in dBm: the same words with its own LNA and
/// VGA steps, the better of the two paths on OFDM and faster
/// (rtw8812a_cck_rx_pwr).
pub fn rx_rssi_8812a(phy: &[u8], rate: u8, paths: u8) -> i8 {
    if phy.len() < 8 {
        return -100;
    }
    let p = if rate <= 3 {
        let w1 = le32(phy, 4);
        let vga = ((w1 >> 8) & 0x1f) as i32;
        match (w1 >> 13) & 7 {
            7 if vga <= 27 => -94 + 2 * (27 - vga),
            7 => -94,
            6 => -42 + 2 * (2 - vga),
            5 => -36 + 2 * (7 - vga),
            4 => -30 + 2 * (7 - vga),
            3 => -18 + 2 * (7 - vga),
            2 => 2 * (5 - vga),
            1 => 14 - 2 * vga,
            _ => 20 - 2 * vga,
        }
    } else {
        let a = phy[0] & 0x7f;
        let b = if paths > 1 { phy[1] & 0x7f } else { 0 };
        a.max(b) as i32 - 110
    };
    p.clamp(-100, 0) as i8
}

/// The RTL8814A received signal in dBm: the second best of the four paths
/// on OFDM and faster (rtw8814a_query_phy_status).
pub fn rx_rssi_8814a(phy: &[u8], rate: u8) -> i8 {
    if phy.len() < 28 {
        return -100;
    }
    let p = if rate <= 3 {
        let w1 = le32(phy, 4);
        let vga = ((w1 >> 8) & 0x1f) as i32;
        match (w1 >> 13) & 7 {
            7 => -38 - 2 * vga,
            5 => -28 - 2 * vga,
            3 => -8 - 2 * vga,
            2 => -1 - 2 * vga,
            _ => 0,
        }
    } else {
        let (a, b) = (phy[0] & 0x7f, phy[1] & 0x7f);
        let (c, d) = (phy[23] & 0x7f, phy[24] & 0x7f);
        a.max(b).min(c.max(d)) as i32 - 110
    };
    p.clamp(-100, 0) as i8
}

/// RTL8814A: the oscillator leakage the engine reports (0x1BFC), as the two
/// fields the radio's register 0x08 takes (rtw8814a_lok_one_shot).
pub fn lok_8814a(report: u32) -> (u32, u32) {
    let trim = |v: u32| {
        let mut t = (v & 0x1f).wrapping_add(0x10) & 0x1f;
        for i in 1..5 {
            t += (t & 1 << (4 - i)) << (i * 2);
        }
        t >> 4
    };
    (trim(report >> 1), trim(report >> 17))
}

/// The baseband swing of a path from the 8821A eFuse byte, two bits a path
/// (rtw88xxa_get_bb_swing).
pub fn swing_88xxa(setting: u8, path: u8) -> u32 {
    const T: [u32; 4] = [0x200, 0x16a, 0x101, 0x0b6];
    T[((setting >> (2 * (path & 3))) & 3) as usize]
}

/// The RTL8821A calibration's answer from its rounds: the mean of the
/// first two whose X and Y both differ by less than `near`, if any
/// (rtw8821a_iqk_finish).
pub fn iqk_agree_8821a(rounds: &[(i32, i32)], near: i32) -> Option<(i32, i32)> {
    for (i, a) in rounds.iter().enumerate() {
        for b in &rounds[i + 1..] {
            if (a.0 - b.0).abs() < near && (a.1 - b.1).abs() < near {
                return Some(((a.0 + b.0) / 2, (a.1 + b.1) / 2));
            }
        }
    }
    None
}

/// An 11-bit two's complement calibration result.
pub fn iqk_signed_8821a(v: u32) -> i32 {
    ((v << 21) as i32) >> 21
}

/// The RTL8812A receive correction out of the calibration's answer, 10 bits
/// each; the neutral one without an answer or with one out of reason
/// (rtw8812a_iqk_rx_fill).
pub fn iqk_rx_fill_8812a(answer: Option<(i32, i32)>) -> (u32, u32) {
    let half = |v: i32| (v as u32 & 0x7ff) >> 1;
    match answer.map(|(x, y)| (half(x), half(y))) {
        Some((x, y)) if x < 0x112 && !(0x12..=0x3ee).contains(&y) => (x, y),
        _ => (0x100, 0),
    }
}

/// The power training word from the MCS7 index (rtw88xxa_tx_power_training).
pub fn power_training_88xxa(mcs7: u8) -> u32 {
    let p = |less: i32| (mcs7 as i32 - less).max(2) as u32;
    p(10) | p(18) << 8 | p(24) << 16
}

/// The RTL8723D received signal in dBm (query_phy_status_page0/1): the
/// power byte of the first word, 97 below on CCK, 110 below on OFDM.
pub fn rx_rssi_8723d(phy: &[u8]) -> i8 {
    if phy.len() < 4 {
        return -100;
    }
    let p = match phy[0] & 0xf {
        0 => phy[1] as i32 - 97,
        1 => phy[1] as i32 - 110,
        _ => -100,
    };
    p.clamp(-100, 0) as i8
}

// ---------------------------------------------------------------------------
// The RTL8723D I/Q calibration's arithmetic (rtw8723x.h, rtw8723x.c).

/// A 10-bit two's complement result (Q10.8) as a signed number.
pub fn iqkxy_to_s32(v: i32) -> i32 {
    (v << 22) >> 22
}

/// The product of two Q10.8 numbers: the Q.8 value and the extra bit of
/// Q.9.
pub fn iqk_mult(x: i32, y: i32) -> (i32, i32) {
    let t = x.wrapping_mul(y);
    (t >> 8, (t >> 7) & 1)
}

/// Compares two calibration rounds `c1` and `c2` of `res` (each: S1 TX X,
/// Y, RX X, Y, then S0). True when they agree within 5 everywhere; else
/// the agreeing pairs, or a side's results when the other round failed
/// there, go into round 3, the hybrid (__rtw8723x_iqk_similarity_cmp).
pub fn iqk_similar(res: &mut [[i32; 8]; 4], c1: usize, c2: usize) -> bool {
    let mut bitmap = 0u32;
    let mut cand = [None::<usize>; 2];
    for i in 0..8 {
        let d = (iqkxy_to_s32(res[c1][i]) - iqkxy_to_s32(res[c2][i])).abs();
        if d <= 5 {
            continue;
        }
        if (i == 2 || i == 6) && bitmap == 0 {
            if res[c1][i] + res[c1][i + 1] == 0 {
                cand[i / 4] = Some(c2);
            } else if res[c2][i] + res[c2][i + 1] == 0 {
                cand[i / 4] = Some(c1);
            } else {
                bitmap |= 1 << i;
            }
        } else {
            bitmap |= 1 << i;
        }
    }
    if bitmap == 0 {
        let mut same = true;
        for (side, c) in cand.iter().enumerate() {
            if let Some(c) = *c {
                let r = side * 4..side * 4 + 2;
                let src = res[c];
                res[3][r.clone()].copy_from_slice(&src[r]);
                same = false;
            }
        }
        return same;
    }
    let src = res[c1];
    for (i, (d, s)) in res[3].iter_mut().zip(src).enumerate() {
        if bitmap & (3 << (i & !1)) == 0 {
            *d = s;
        }
    }
    false
}

/// The RTL8822B received signal in dBm (query_phy_status_page0/1): CCK
/// on path A only, OFDM the stronger path.
pub fn rx_rssi_8822b(phy: &[u8], paths: u8) -> i8 {
    if phy.len() < 4 {
        return -100;
    }
    let best = match phy[0] & 0xf {
        0 => phy[1] as i32 - 110,
        1 => [phy[1], phy[2]].iter().take(paths.clamp(1, 2) as usize).map(|&p| p as i32 - 110).max().unwrap_or(-100),
        _ => -100,
    };
    best.clamp(-100, 0) as i8
}

// ---------------------------------------------------------------------------
// H2C.

pub const H2C_PKT: usize = 32;

/// A firmware offload packet (fw.h): category 1, command 0xff, `sub`,
/// `len` bytes of payload after the 8-byte header.
pub fn h2c_packet(sub: u8, payload: &[u8], seq: u16) -> [u8; H2C_PKT] {
    let mut p = [0u8; H2C_PKT];
    p[0] = 1;
    p[1] = 0xff;
    p[2] = sub;
    let total = (8 + payload.len()) as u16;
    p[4..6].copy_from_slice(&total.to_le_bytes());
    p[6..8].copy_from_slice(&seq.to_le_bytes());
    p[8..8 + payload.len()].copy_from_slice(payload);
    p
}

// The commands of the four mailboxes (fw.h), for station 0: the access
// point. All chips have these, also without the H2C queue.

/// The access point is there, or gone.
pub fn media_status(on: bool) -> [u8; 8] {
    [0x01, on as u8, 0, 0, 0, 0, 0, 0]
}

/// The rates the firmware may choose from, starting over; no power
/// training.
pub fn ra_info(p: &Peer) -> [u8; 8] {
    let m = p.mask.to_le_bytes();
    [0x40, 0, p.rate_id | 1 << 5 | (p.short_gi as u8) << 7, 1 << 6, m[0], m[1], m[2], m[3]]
}

/// The upper half of the RTL8814A's rate mask, right after [`ra_info`]:
/// rates of three and four streams, none here.
pub fn ra_info_hi(p: &Peer) -> [u8; 8] {
    let c = ra_info(p);
    [0x46, c[1], c[2], c[3], 0, 0, 0, 0]
}

/// The access point's signal, by which the firmware chooses.
pub fn rssi_info(dbm: i8) -> [u8; 8] {
    [0x42, 0, 0, (dbm as i16 + 100).clamp(0, 100) as u8, 0, 0, 0, 0]
}

pub const H2C_GENERAL_INFO: u8 = 0x0D;
pub const H2C_IQK: u8 = 0x0E;
pub const H2C_PHYDM_INFO: u8 = 0x11;

/// General info: the firmware's TX buffer, in pages from the boundary.
pub fn general_info(f: &Fifo) -> [u8; 4] {
    [0, 0, (f.fw_txbuf - f.boundary) as u8, 0]
}

/// PHY info: RFE type, RF type (2 is 2T2R, 4 1T1R), cut, the paths in
/// and out (bit 0 A, bit 1 B).
pub fn phydm_info(rfe: u8, cut: u8, paths: u8) -> [u8; 8] {
    let (rf_type, ant) = if paths >= 2 { (2, 3) } else { (4, 1) };
    [rfe, rf_type, cut, ant | ant << 4, 0, 0, 0, 0]
}

/// The arithmetic of the RTL8822C DAC calibration on 10-bit two's
/// complement samples (rtw8822c.c, dac_iq_sort, dac_iq_offset, ...).
pub mod dack {
    /// Samples per measurement (DACK_SN_8822C).
    pub const SN: usize = 100;
    /// The size of a 10-bit two's complement value.
    pub fn mag(v: u32) -> u32 {
        if v >= 0x200 {
            0x400 - v
        } else {
            v
        }
    }

    /// rtw8822c_rf_minmax_cmp over a vector.
    pub fn minmax(v: &[u32; SN]) -> (u32, u32) {
        let (mut min, mut max) = (v[0], v[0]);
        for &x in v.iter() {
            if x >= 0x200 {
                if min >= 0x200 {
                    min = min.min(x);
                } else {
                    min = x;
                }
                if max >= 0x200 {
                    max = max.max(x);
                }
            } else {
                if min < 0x200 {
                    min = min.min(x);
                }
                if max >= 0x200 {
                    max = x;
                } else {
                    max = max.max(x);
                }
            }
        }
        (min, max)
    }

    pub fn delta(min: u32, max: u32) -> u32 {
        if (max < 0x200) == (min < 0x200) {
            max.wrapping_sub(min)
        } else {
            max + (0x400 - min)
        }
    }

    /// Negative values first, each half ascending (dac_iq_sort).
    pub fn sort(v: &mut [u32; SN]) {
        let key = |x: u32| if x >= 0x200 { x - 0x200 } else { x + 0x200 };
        v.sort_unstable_by_key(|&x| key(x));
    }

    /// The mean of the middle samples (dac_iq_offset).
    pub fn offset(v: &[u32; SN]) -> u32 {
        let (mut p, mut m) = (0u32, 0u32);
        for &x in &v[10..SN - 10] {
            if x > 0x200 {
                m += 0x400 - x;
            } else {
                p += x;
            }
        }
        let n = (SN - 20) as u32;
        if p > m {
            (p - m) / n
        } else {
            let t = (m - p) / n;
            if t != 0 {
                0x400 - t
            } else {
                0
            }
        }
    }

    #[cfg(test)]
    mod tests {
        extern crate std;
        use super::*;

        #[test]
        fn dack_math() {
            assert_eq!(mag(0x3ff), 1);
            assert_eq!(mag(3), 3);
            let mut v = [0u32; SN];
            for (i, x) in v.iter_mut().enumerate() {
                *x = if i % 2 == 0 { 0x3fe } else { 4 };
            }
            sort(&mut v);
            assert_eq!(v[0], 0x3fe);
            assert_eq!(v[SN - 1], 4);
            // Middle 80: 40 of -2, 40 of 4: mean +1.
            assert_eq!(offset(&v), 1);
            let (min, max) = minmax(&v);
            assert_eq!((min, max), (0x3fe, 4));
            assert_eq!(delta(min, max), 6);
            let w = [0x3fcu32; SN];
            assert_eq!(offset(&w), 0x3fc);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn fifo_layout() {
        let f = Chip::Rtl8821c.fifo();
        assert_eq!(f.txff_pages, 512);
        assert_eq!(f.boundary, 460);
        assert_eq!(f.h2cq, 500);
        assert_eq!(f.fw_txbuf, 508);
        assert_eq!(f.pub_pages, 397);
        assert_eq!(general_info(&f)[2], 48);
        assert_eq!(PQ_MAP, 0xc5a0);
        let f = Chip::Rtl8822c.fifo();
        assert_eq!(f.txff_pages, 2048);
        assert_eq!(f.boundary, 1938);
        assert_eq!(f.fw_txbuf, 1994);
        assert_eq!(f.h2cq, 1986);
        assert_eq!(f.pub_pages, 1938 - 256 - 1);
        assert_eq!(general_info(&f)[2], 56);
    }

    #[test]
    fn tables_walk() {
        // rfe 0: no AGC type 2, radio writes all below 0x100.
        let ops = tables(Chip::Rtl8821c, Cond::new(0, 0, 0));
        assert!(ops.len() > 3000, "{}", ops.len());
        assert!(ops.iter().all(|o| !matches!(o, Op::W32(a, _) if *a < 0x800)));
        let rf = ops.iter().filter(|o| matches!(o, Op::Rf(..))).count();
        assert!(rf > 500, "{rf}");
        // Every RF address in the table fits a byte, or is the long delay.
        for &[a, _] in table8821c::RF_A.as_chunks::<2>().0 {
            if a & 0xc000_0000 == 0 {
                assert!(a < 0x100 || a == 0xffe, "{a:#x}");
            }
        }
        // rfe 2 brings the BTG AGC table.
        let ops2 = tables(Chip::Rtl8821c, Cond::new(0, 0, 2));
        assert!(ops2.len() > ops.len());
        // RTL8822C: both radios, B first, then A.
        let ops = tables(Chip::Rtl8822c, Cond::new(3, 0, 0));
        let first_a = ops.iter().position(|o| matches!(o, Op::Rf(0, ..))).unwrap();
        let last_b = ops.iter().rposition(|o| matches!(o, Op::Rf(1, ..))).unwrap();
        assert!(last_b < first_a);
        let n = ops.iter().filter(|o| matches!(o, Op::Rf(0, ..))).count();
        assert!(n > 500, "{n}");
        assert!(ops.contains(&Op::Mask(0x1e24, 1 << 17, 1 << 17)));
        for &[a, _] in table8822c::RF_A.as_chunks::<2>().0.iter().chain(table8822c::RF_B.as_chunks::<2>().0) {
            if a & 0xc000_0000 == 0 {
                assert!(a < 0x100 || a == 0xffe, "{a:#x}");
            }
        }
    }

    #[test]
    fn walk_branches() {
        let t = [
            0x8000_0001,
            0, // IF rfe 1
            0x4000_0000,
            0,
            0x100,
            1,
            0x9000_0002,
            0, // ELIF rfe 2
            0x4000_0000,
            0,
            0x100,
            2,
            0xa000_0000,
            0, // ELSE
            0x100,
            3,
            0xb000_0000,
            0, // ENDIF
            0x200,
            9,
        ];
        for (rfe, want) in [(1, 1), (2, 2), (5, 3)] {
            let mut got = std::vec::Vec::new();
            walk(&t, Cond::new(0, 0, rfe), |a, d| got.push((a, d)));
            assert_eq!(got, [(0x100, want), (0x200, 9)], "rfe {rfe}");
        }
    }

    #[test]
    fn efuse_map() {
        // One 1-byte header: block 0x1a (0xd0 / 8), words 0..2 written.
        let mut phy = std::vec![0xffu8; 512];
        // Block 0xd0/8 = 26 needs the 2-byte header.
        phy[0] = ((26 & 7) << 5) as u8 | 0x0f;
        phy[1] = (((26 >> 3) << 4) as u8) | 0b1000;
        phy[2..8].copy_from_slice(&[0x00, 0xe0, 0x4c, 0x88, 0x21, 0xc0]);
        // Block 0x19 (0xc8): rfe at 0xca = word 1.
        phy[8] = ((25 & 7) << 5) as u8 | 0x0f;
        phy[9] = (((25 >> 3) << 4) as u8) | 0b1101;
        phy[10] = 0x22; // 0xca: rfe 2, package bit 5 set
        phy[11] = 0;
        // Block 1 (0x08..0x0f) and 2 (0x10): 1-byte header.
        phy[12] = (2 << 4) | 0b1110;
        phy[13] = 0x2d;
        phy[14] = 0x2e;
        let log = efuse_logical(&phy, Chip::Rtl8821c).unwrap();
        let e = efuse_parse(&log, Chip::Rtl8821c).unwrap();
        assert_eq!(e.mac, [0x00, 0xe0, 0x4c, 0x88, 0x21, 0xc0]);
        assert_eq!(e.rfe, 2);
        assert_eq!(e.pkg, 1);
        assert!(e.rfe_btg);
        assert!(mac_valid(&e.mac));
        assert_eq!(log[0x10], 0x2d);
        // rfe 2 takes 2.4 GHz from path B, still unwritten.
        assert_eq!(e.power.cck[0], 0xff);

        // RTL8822C: a 768-byte map, the address at 0x120 (block 0x24).
        let mut phy = std::vec![0xffu8; 512];
        phy[0] = ((0x24 & 7) << 5) as u8 | 0x0f;
        phy[1] = (((0x24 >> 3) << 4) as u8) | 0b1000;
        phy[2..8].copy_from_slice(&[0x00, 0xe0, 0x4c, 0x88, 0x22, 0xc0]);
        let log = efuse_logical(&phy, Chip::Rtl8822c).unwrap();
        assert_eq!(log.len(), 768);
        let e = efuse_parse(&log, Chip::Rtl8822c).unwrap();
        assert_eq!(e.mac, [0x00, 0xe0, 0x4c, 0x88, 0x22, 0xc0]);
        assert_eq!(e.xtal, 0x7f);
    }

    #[test]
    fn power() {
        let mut bw40_5g = [0; 14];
        bw40_5g[0] = 50;
        let p = TxPower {
            cck: [30, 31, 32, 33, 34, 35],
            bw40_2g: [40, 41, 42, 43, 44],
            ofdm_diff_2g: 2,
            bw20_diff_2g: -1,
            bw40_5g,
            ofdm_diff_5g: -2,
            ..Default::default()
        };
        let i = power_indexes(&p, 1, Chip::Rtl8821c);
        assert_eq!(&i[..4], &[30; 4]);
        assert_eq!(i[4], 42);
        assert_eq!(i[12], 39);
        let i = power_indexes(&p, 14, Chip::Rtl8821c);
        assert_eq!(i[0], 35);
        assert_eq!(i[4], 46);
        let i = power_indexes(&p, 36, Chip::Rtl8821c);
        assert_eq!(i[0], 0);
        assert_eq!(i[4], 48);
        assert_eq!(nibble(0xf), -1);
        assert_eq!(nibble(0x7), 7);
        assert_eq!(swing(0), 0x200);
        assert_eq!(swing(4), 0x16a);
        assert_eq!(swing(12), 0x200);
        // RTL8822C: diffs count twice, indexes up to 0x7f.
        let i = power_indexes(&p, 1, Chip::Rtl8822c);
        assert_eq!(i[4], 44);
        assert_eq!(i[12], 38);
        let mut a = [0u8; 20];
        let mut b = [0u8; 20];
        for r in 0..20 {
            a[r] = 40 + r as u8;
            b[r] = 42 + r as u8;
        }
        let pw = power_8822c(&[a, b]);
        assert_eq!(pw.cck_ref, [43, 45]);
        assert_eq!(pw.ofdm_ref, [59, 61]);
        // Rate 0: 40 - 43 = -3 on both paths.
        assert_eq!(pw.diffs[0] & 0xff, 0x7d);
        assert_eq!((pw.diffs[0] >> 24) & 0xff, 0);
        assert_eq!((pw.diffs[4] >> 24) & 0xff, 0);
        assert_eq!(power_8822c(&[a]).cck_ref, [43, 0]);
    }

    #[test]
    fn firmware_file() {
        let Ok(b) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../rootfs/system/firmware/rtw88/rtw8821c_fw.bin")) else {
            return;
        };
        let f = fw_parse(&b).unwrap();
        assert_eq!(f.count, 3);
        assert_eq!(f.sections[0], (64, 0x7ce8 + 8, 0x0020_0000));
        assert_eq!(f.sections[1].2, 0x0003_0000);
        assert_eq!(f.sections[2].2, 0x0010_0000);
        assert_eq!(f.version, 24);
        assert!(fw_parse(&b[..b.len() - 1]).is_err());
    }

    #[test]
    fn firmware_file_8822c() {
        let Ok(b) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../rootfs/system/firmware/rtw88/rtw8822c_fw.bin")) else {
            return;
        };
        let f = fw_parse(&b).unwrap();
        assert_eq!(f.count, 3);
        assert_eq!(f.version, 9);
        assert_eq!(f.sections[0].2, 0x0020_0000);
    }

    #[test]
    fn descriptors() {
        let t = TxInfo::frame(100, qsel::MGMT, 6, true, false);
        let d = tx_desc(&t);
        assert_eq!(le32(&d, 0), 100 | 48 << 16 | 1 << 24 | 1 << 26 | 1 << 31);
        assert_eq!(le32(&d, 4), 0x12 << 8 | 8 << 16);
        assert_eq!(le32(&d, 12), 0x500);
        assert_eq!(le32(&d, 32), 1 << 15);
        let b = tx_buf_desc(148, TX_DESC, 0x1000, false);
        assert_eq!(&b[..8], &[48, 0, 2, 0, 0, 0x10, 0, 0]);
        assert_eq!(&b[8..16], &[100, 0, 0, 0, 0x30, 0x10, 0, 0]);
        assert_eq!(tx_buf_desc(129, TX_DESC, 0, true)[3], 0x80);
        let b = tx_buf_desc(140, TX_DESC_11N, 0x1000, false);
        assert_eq!(&b[..2], &[40, 0]);
        assert_eq!(&b[8..10], &[100, 0]);
        assert_eq!(&b[12..14], &[0x28, 0x10]);

        let mut r = [0u8; 64];
        let w0: u32 = 30 | 1 << 26 | 4 << 16 | 1 << 24;
        r[..4].copy_from_slice(&w0.to_le_bytes());
        let x = rx_desc(&r).unwrap();
        assert_eq!(x.len, 30);
        assert_eq!(x.start, 24 + 1 + 32);
        assert_eq!(x.phy, Some(25));
        let mut phy = [0u8; 16];
        phy[0] = 1;
        phy[1] = 60;
        assert_eq!(rx_rssi(&phy, 0), -50);
        phy[0] = 0;
        let w3: u32 = 10 << 8 | 1 << 13; // vga 10, lna 1
        phy[12..16].copy_from_slice(&w3.to_le_bytes());
        assert_eq!(rx_rssi(&phy, 0), 8 - 20);
        assert_eq!(rx_rssi(&phy, 1), 6 - 20);
        let mut p = [0u8; 32];
        p[0] = 1;
        p[1] = 50;
        p[2] = 70;
        assert_eq!(rx_rssi_8822c(&p, 1, (0, 0)), -60);
        assert_eq!(rx_rssi_8822c(&p, 2, (0, 0)), -40);
        p[0] = 0;
        p[1] = 60;
        p[2] = 10; // gain below the low bound 14: 8 dB more
        assert_eq!(rx_rssi_8822c(&p, 1, (14, 40)), 60 + 8 - 110);
    }

    /// The bits are those of the Linux macros (tx.h, fw.h).
    #[test]
    fn eleven_n() {
        let p = Peer::new([0xFF, 0xFF, 0, 0], 0x2C, 2, 6);
        assert_eq!(p, Peer { mask: 0x0FFF_F015, rate_id: 2, rate: 0x1b, short_gi: true });
        assert_eq!(Peer::new([0xFF, 0xFF, 0, 0], 0x0C, 1, 6), Peer { mask: 0xF_F015, rate_id: 3, rate: 0x13, short_gi: false });
        assert_eq!(Peer::new([0xFF, 0xFF, 0xFF, 0], 0, 2, 36), Peer { mask: 0x0FFF_F030, rate_id: 4, rate: 0x1b, short_gi: false });
        assert_eq!(Peer::new([0xFF, 0, 0, 0], 0, 2, 36), Peer { mask: 0xF_F030, rate_id: 5, rate: 0x13, short_gi: false });
        let d = tx_desc(&TxInfo::frame_11n(1500, qsel::BE, &p, 0xABC, Some((31, 5))));
        let w: Vec<u32> = (0..12).map(|i| le32(&d, i * 4)).collect();
        assert_eq!(w, [1500 | 48 << 16 | 1 << 26, 2 << 16, 1 << 12 | 5 << 20, 31 << 17, 0x1b, 0, 0, 0, 0, 0xABC << 12, 0, 0]);
        let d = tx_desc(&TxInfo::frame_11n(1500, qsel::BE, &p, 1, None));
        assert_eq!((le32(&d, 8), le32(&d, 12), le32(&d, 36)), (0, 0, 1 << 12));
        assert_eq!(ra_info(&p), [0x40, 0, 0xA2, 0x40, 0x15, 0xF0, 0xFF, 0x0F]);
        assert_eq!(media_status(true), [1, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!((rssi_info(-60)[3], rssi_info(-110)[3], rssi_info(5)[3]), (40, 0, 100));
    }

    #[test]
    fn h2c() {
        let p = h2c_packet(H2C_PHYDM_INFO, &phydm_info(2, 3, 1), 7);
        assert_eq!(&p[..8], &[1, 0xff, 0x11, 0, 16, 0, 7, 0]);
        assert_eq!(&p[8..12], &[2, 4, 3, 0x11]);
        assert_eq!(&phydm_info(5, 3, 2)[..4], &[5, 2, 3, 0x33]);
        let g = h2c_packet(H2C_GENERAL_INFO, &general_info(&FIFO_8821C), 0);
        assert_eq!(&g[4..6], &[12, 0]);
        assert_eq!(g[10], 48);
        assert_eq!(Chip::from_pci(0x10ec, 0xc821), Some(Chip::Rtl8821c));
        assert_eq!(Chip::from_pci(0x10ec, 0xc822), Some(Chip::Rtl8822c));
        assert_eq!(Chip::from_pci(0x10ec, 0xc82f), Some(Chip::Rtl8822c));
        assert_eq!(Chip::from_pci(0x10ec, 0x8852), None);
    }

    #[test]
    fn chip_8822b() {
        let c = Chip::Rtl8822b;
        assert_eq!(Chip::from_pci(0x10ec, 0xb822), Some(c));
        let f = c.fifo();
        assert_eq!(f.txff_pages, 2048);
        assert_eq!(f.boundary, 1996);
        assert_eq!(f.fw_txbuf, 2044);
        assert_eq!(f.h2cq, 2036);
        assert_eq!(f.pub_pages, 1996 - 256 - 1);
        assert_eq!(c.rf_regs(1), (0x0E90, 0x2C00));
        assert_eq!(c.sys_func_en(), 0xDC);
        // rfe 2 tables: radio A only here, B apart.
        let ops = tables(c, Cond::new(2, 0, 2));
        assert!(ops.iter().any(|o| matches!(o, Op::W8(..))));
        assert!(!ops.iter().any(|o| matches!(o, Op::Rf(1, ..))));
        let n = ops.iter().filter(|o| matches!(o, Op::Rf(0, ..))).count();
        assert!(n > 300, "{n}");
        assert!(rf_b_8822b(Cond::new(2, 0, 2)).len() > 300);
        for &[a, _] in table8822b::RF_A.as_chunks::<2>().0.iter().chain(table8822b::RF_B.as_chunks::<2>().0) {
            if a & 0xc000_0000 == 0 {
                assert!(a < 0x100 || a == 0xffe, "{a:#x}");
            }
        }
        // eFuse: one block of the MAC address at 0xd0.
        let mut log = alloc::vec![0xffu8; 768];
        log[0xca] = 5;
        log[0xd0..0xd6].copy_from_slice(&[0, 0xe0, 0x4c, 1, 2, 3]);
        log[0x10 + 42] = 40;
        let e = efuse_parse(&log, c).unwrap();
        assert_eq!((e.rfe, e.mac[1], e.power_b.cck[0]), (5, 0xe0, 40));
        let mut p = [0u8; 8];
        p[0] = 1;
        p[1] = 40;
        p[2] = 60;
        assert_eq!(rx_rssi_8822b(&p, 2), -50);
        assert_eq!(rx_rssi_8822b(&p, 1), -70);
        p[0] = 0;
        assert_eq!(rx_rssi_8822b(&p, 2), -70);
        assert_eq!(POWER_ON_8822B.len() + CUT_C_8822B.len(), 22);
        let Ok(b) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../rootfs/system/firmware/rtw88/rtw8822b_fw.bin")) else {
            return;
        };
        let f = fw_parse(&b).unwrap();
        assert_eq!((f.count, f.version), (2, 30));
    }

    #[test]
    fn rtl8723d() {
        let c = Chip::Rtl8723d;
        assert_eq!(Chip::from_pci(0x10ec, 0xd723), Some(c));
        assert!(c.wcpu_11n() && !Chip::Rtl8822c.wcpu_11n());
        assert_eq!((c.tx_desc_size(), Chip::Rtl8822b.tx_desc_size()), (TX_DESC_11N, TX_DESC));
        assert_eq!(c.fifo().pub_pages, 231);
        assert_eq!(c.power_on().len(), 24);
        assert!(c.power_off().iter().any(|p| matches!(p, Pwr::Poll(0x05, 2, 0))));
        let ops = tables(c, Cond::new(0, 0, 0));
        assert!(ops.len() > 1000, "{}", ops.len());
        assert!(!ops.iter().any(|o| matches!(o, Op::Rf(1, ..))));
        // eFuse: AFE at 0x04, crystal 0xb9, BT setting 0xc3, MAC 0xd0.
        let mut log = alloc::vec![0xffu8; 512];
        log[0x04] = 0xe0;
        log[0x10] = 33;
        log[0xb9] = 0x20;
        log[0xc3] = 0x41;
        log[0xd0..0xd6].copy_from_slice(&[0, 0xe0, 0x4c, 7, 8, 9]);
        let e = efuse_parse(&log, c).unwrap();
        assert_eq!((e.afe >> 4, e.xtal, e.bt_setting, e.mac[3], e.power.cck[0]), (14, 0x20, 0x41, 7, 33));
        assert!(e.rfe_btg);
        // Received power: CCK 97 below, OFDM 110 below.
        assert_eq!(rx_rssi_8723d(&[0, 50, 0, 0]), -47);
        assert_eq!(rx_rssi_8723d(&[1, 50, 0, 0]), -60);
        assert_eq!(rx_rssi_8723d(&[1]), -100);
        // Power indexes: 20 rates, CCK from the CCK group.
        let mut p = TxPower::default();
        p.cck = [30; 6];
        p.bw40_2g = [32; 5];
        let idx = power_indexes(&p, 1, c);
        assert_eq!(idx[0], 30);
        assert!(idx[4..].iter().all(|&v| v > 0));
        let Ok(b) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../rootfs/system/firmware/rtw88/rtw8723d_fw.bin")) else {
            return;
        };
        let f = fw_parse_11n(&b).unwrap();
        assert_eq!((f.count, f.version, f.sections[0]), (1, 48, (32, b.len() - 32, 0)));
        assert!(fw_parse(&b).is_err() || b[1] == 0x23);
    }

    #[test]
    fn rtl8821a_conditions() {
        // IF with the Bluetooth bit only, then ELSE: the first branch holds.
        let t = [0x8000_0210, 0, 0x4000_0000, 0, 1, 11, 0xa000_0000, 0, 2, 22, 0xb000_0000, 0];
        let mut got = alloc::vec::Vec::new();
        walk_8821a(&t, Cond::new(0, 0, 0).bus(true), |a, _| got.push(a));
        assert_eq!(got, [1]);
        // A tile naming an external amplifier never holds.
        let mut t2 = t;
        t2[0] = 0x8000_0201;
        got.clear();
        walk_8821a(&t2, Cond::new(0, 0, 0).bus(true), |a, _| got.push(a));
        assert_eq!(got, [2]);
        let mut n = 0;
        walk_8821a(&table8821a::RF_A, Cond::new(0, 0, 0).bus(true), |_, _| n += 1);
        assert!(n > 100, "{n}");
    }

    #[test]
    fn rtl8821a_signal() {
        // OFDM: gain 60 is -50 dBm.
        assert_eq!(rx_rssi_8821a(&[60, 0, 0, 0, 0, 0, 0, 0], 4), -50);
        // CCK: LNA 2 (-17), VGA 10: -37 dBm; LNA 3 is not a gain.
        let w1 = ((2u32 << 13) | (10 << 8)).to_le_bytes();
        assert_eq!(rx_rssi_8821a(&[0, 0, 0, 0, w1[0], w1[1], 0, 0], 0), -37);
        assert_eq!(rx_rssi_8821a(&[0, 0, 0, 0, 0, 0x60, 0, 0], 0), 0);
        assert_eq!(rx_rssi_8821a(&[0; 4], 0), -100);
        assert_eq!((swing_88xxa(0b0100, 0), swing_88xxa(0b0100, 1), swing_88xxa(3, 0)), (0x200, 0x16a, 0x0b6));
    }

    #[test]
    fn iqk_math() {
        assert_eq!(iqkxy_to_s32(0x3ff), -1);
        assert_eq!(iqkxy_to_s32(0x200), -512);
        assert_eq!(iqkxy_to_s32(0x100), 256);
        assert_eq!(iqk_mult(256, 256), (256, 0));
        assert_eq!(iqk_mult(3, 64), (0, 1));
        assert_eq!(iqk_mult(-256, 128).0, -128);
        // Two rounds that agree.
        let mut r = [[0x100, 0, 0x100, 0, 0x101, 1, 0xff, 2], [0x102, 3, 0xfe, 1, 0x100, 0, 0x100, 0], [0; 8], [0; 8]];
        assert!(iqk_similar(&mut r, 0, 1));
        // S1 receive failed in round 0: round 1's S1 transmit goes to the hybrid.
        let mut r = [[0x100, 0, 0, 0, 0x100, 0, 0x100, 0], [0x101, 2, 0x100, 4, 0x100, 0, 0x100, 0], [0; 8], [0; 8]];
        assert!(!iqk_similar(&mut r, 0, 1));
        assert_eq!(r[3], [0x101, 2, 0, 0, 0, 0, 0, 0]);
        // S0 transmit X apart: only the other pairs are kept.
        let mut r = [[0x100, 0, 0x100, 0, 0x100, 0, 0x100, 0], [0x100, 0, 0x100, 0, 0x140, 0, 0x100, 0], [0; 8], [0; 8]];
        assert!(!iqk_similar(&mut r, 0, 1));
        assert_eq!(r[3], [0x100, 0, 0x100, 0, 0, 0, 0x100, 0]);
    }

    #[test]
    fn power_sequences() {
        assert!(POWER_ON.iter().any(|p| matches!(p, Pwr::Poll(0x05, 1, 0))));
        assert_eq!(POWER_OFF.len(), 12);
        assert!(Chip::Rtl8822c.power_on().iter().any(|p| matches!(p, Pwr::W(0x1064, 2, 2))));
        assert!(Chip::Rtl8822c.power_off().iter().any(|p| matches!(p, Pwr::Poll(0x05, 2, 0))));
    }

    #[test]
    fn rtl8821a_power() {
        assert!(POWER_ON_8821A_USB.contains(&Pwr::Poll(0x05, 1, 0)));
        assert!(POWER_OFF_8821A_USB.contains(&Pwr::Poll(0x05, 2, 0)));
        assert!(POWER_ON_8821A_USB.contains(&Pwr::Delay(1000)));
    }

    #[test]
    fn rtl8821a_dongle() {
        let c = Chip::Rtl8821a;
        assert_eq!(Chip::from_usb(0x2357, 0x0120), Some(c));
        assert_eq!(Chip::from_usb(0x0bda, 0x0811), Some(c));
        assert_eq!((c.tx_desc_size(), c.checksum_words(), c.usb_mac_offset()), (40, 16, 0x107));
        // Voice on the high queue with few endpoints; no fourth endpoint.
        assert_eq!(rqpn(c, 2), [3, 3, 2, 2, 3, 3]);
        assert_eq!((usb_out_index(c, 2, qsel::BE), usb_out_index(c, 3, qsel::BE), usb_out_index(c, 3, 6)), (1, 2, 0));
        assert_eq!(pq_map(c, 4), PQ_MAP);
        for n in 1..=4 {
            let f = c.fifo_usb(n);
            assert_eq!(f.queues.iter().sum::<u32>() + f.pub_pages + 1, f.boundary);
        }
        assert_eq!(c.fifo_usb(3).pub_pages, 231);
        let mut fw = [0u8; 40];
        fw[..8].copy_from_slice(&[0x01, 0x21, 0x13, 0, 0x2a, 0, 4, 0]);
        let i = fw_parse_11n(&fw).unwrap();
        assert_eq!((i.version, i.sub, i.sections[0]), (42, 4, (32, 8, 0)));
        let mut log = [0xffu8; 512];
        log[0x107..0x10d].copy_from_slice(&[0, 1, 2, 3, 4, 5]);
        let e = efuse_parse(&log, c).unwrap();
        assert_eq!((e.mac, e.xtal, e.swing_2g, e.rfe_btg), ([0, 1, 2, 3, 4, 5], 0x20, 0, false));
        log[0xc1] = 0x21;
        assert!(efuse_parse(&log, c).unwrap().rfe_btg);
        assert!(!mac_ops_8821a(Cond::new(1, 0, 0).bus(true)).is_empty());
        assert!(tables(c, Cond::new(1, 0, 0).bus(true)).iter().any(|o| matches!(o, Op::Rf(0, _, _))));
    }

    #[test]
    fn rtl8821a_calibration() {
        assert_eq!((iqk_signed_8821a(0x7ff), iqk_signed_8821a(0x200), iqk_signed_8821a(0x400)), (-1, 512, -1024));
        assert_eq!(iqk_agree_8821a(&[(500, 0), (520, 9), (502, 2)], 3), Some((501, 1)));
        assert_eq!(iqk_agree_8821a(&[(500, 0), (503, 0)], 3), None);
        assert_eq!(iqk_agree_8821a(&[(500, 0)], 4), None);
        assert_eq!(power_training_88xxa(40), 30 | 22 << 8 | 16 << 16);
        assert_eq!(power_training_88xxa(5), 0x020202);
    }

    #[test]
    fn rtl8812a_conditions() {
        // The board: a 5 GHz amplifier of type 5 and a 5 GHz LNA of type 0.
        let c = Cond { amp: [0, 0, 0, 5], ..Cond::new(3, 0, 0x0c).bus(true) };
        let got = |tile: u32, types: u32| {
            let t = [tile, types, 0x4000_0000, 0, 1, 11, 0xa000_0000, 0, 2, 22, 0xb000_0000, 0];
            let mut got = Vec::new();
            walk_8812a(&t, c, |a, _| got.push(a));
            got[0] == 1
        };
        assert!(got(0x8000_0008, 0x0500_0000));
        assert!(!got(0x8000_0008, 0x0400_0000));
        assert!(got(0x8000_000c, 0x0500_0000));
        assert!(!got(0x8000_000f, 0x0500_0000));
        // No amplifier named: whatever the board; the chip cut still counts.
        assert!(got(0x8000_0010, 0));
        assert!(!got(0x8200_0000, 0));
        // Both radios, and the AGC of the 5 GHz ends.
        let ops = tables(Chip::Rtl8812a, Cond::new(3, 0, 0).bus(true));
        for p in 0..2 {
            assert!(ops.iter().filter(|o| matches!(o, Op::Rf(q, _, _) if *q == p)).count() > 100);
        }
        assert!(!mac_ops_8812a(c).is_empty());
        let n = |ch| agc_diff_8812a(ch, c).len();
        assert!(n(36) > 0 && n(149) > 0 && n(6) == 0 && n(64) > 0);
    }

    #[test]
    fn rtl8812a_dongle() {
        let c = Chip::Rtl8812a;
        assert_eq!(Chip::from_usb(0x0bda, 0x8812), Some(c));
        assert_eq!(Chip::from_usb(0x2357, 0x010e), Some(c));
        assert_eq!((c.tx_desc_size(), c.checksum_words(), c.usb_agg_desc()), (40, 16, 1));
        assert_eq!((c.rf_regs(0), c.rf_regs(1)), ((0x0C90, 0), (0x0E90, 0)));
        assert_eq!(rqpn(c, 3), rqpn(Chip::Rtl8821a, 3));
        for n in 1..=4 {
            let f = c.fifo_usb(n);
            assert_eq!(f.queues.iter().sum::<u32>() + f.pub_pages + 1, f.boundary);
        }
        assert_eq!(c.fifo_usb(2).pub_pages, 230);
        let mut fw = [0u8; 40];
        fw[1] = 0x95;
        fw[4] = 52;
        assert_eq!(fw_parse_11n(&fw).unwrap().version, 52);
    }

    #[test]
    fn rtl8814a_dongle() {
        let c = Chip::Rtl8814a;
        assert_eq!((Chip::from_usb(0x0bda, 0x8813), Chip::from_usb(0x2357, 0x0106)), (Some(c), Some(c)));
        assert_eq!((c.tx_desc_size(), c.checksum_words(), c.usb_agg_desc(), c.wcpu_11n()), (40, 16, 3, false));
        assert_eq!((c.rf_regs(0), c.rf_regs(3)), ((0x0C90, 0x2800), (0x1A90, 0x3C00)));
        assert_eq!((rqpn(c, 2), rqpn(c, 3), rqpn(c, 4)), ([3, 3, 2, 2, 3, 3], [3, 2, 1, 1, 3, 3], [3, 2, 1, 1, 3, 3]));
        let f = c.fifo_usb(3);
        assert_eq!(f.queues.iter().sum::<u32>() + f.pub_pages + 1, f.boundary);
        assert_eq!((f.txff_pages, f.boundary), (2038, 2038 - 52));
        // All four radios get their table, whatever the front end.
        for rfe in 0..3 {
            let k = Cond::new(1, 0, rfe).bus(true);
            let ops = tables(c, k);
            for p in 0..4 {
                assert!(ops.iter().filter(|o| matches!(o, Op::Rf(q, _, _) if *q == p)).count() > 100);
            }
            assert!(!mac_ops_8814a(k).is_empty());
        }
    }

    #[test]
    fn rtl8814a_firmware() {
        let fw = include_bytes!("../../../../rootfs/system/firmware/rtw88/rtw8814a_fw.bin");
        assert_eq!(fw_parse(fw).unwrap().version, 33);
    }

    #[test]
    fn rtl8814a_efuse() {
        let mut log = [0xffu8; 512];
        log[0xd8..0xde].copy_from_slice(&[0, 1, 2, 3, 4, 5]);
        log[0x10 + 3 * 42] = 0x2a;
        log[0xc6] = 0b11_10_01_00;
        let e = efuse_parse(&log, Chip::Rtl8814a).unwrap();
        assert_eq!((e.mac, e.rfe, e.xtal, e.swing_5g), ([0, 1, 2, 3, 4, 5], 1, 0x20, 0));
        assert_eq!(e.power_cd[1].cck[0], 0x2a);
        assert_eq!([0, 1, 2, 3].map(|p| swing_88xxa(e.swing_2g, p)), [0x200, 0x16a, 0x101, 0x0b6]);
        log[0xca] = 2;
        assert_eq!(efuse_parse(&log, Chip::Rtl8814a).unwrap().rfe, 2);
        assert!(efuse_parse(&log[..0xdd], Chip::Rtl8814a).is_none());
    }

    #[test]
    fn rtl8814a_signal() {
        let mut phy = [0u8; 32];
        // Paths A to D: 40, 60, 70, 50 (bytes 0, 1, 23, 24).
        (phy[0], phy[1], phy[23], phy[24]) = (40, 60, 70 | 0x80, 50);
        assert_eq!(rx_rssi_8814a(&phy, 12), 60 - 110);
        // CCK: LNA 7, VGA 10.
        phy[4..8].copy_from_slice(&(7u32 << 13 | 10 << 8).to_le_bytes());
        assert_eq!(rx_rssi_8814a(&phy, 3), -58);
        assert_eq!(rx_rssi_8814a(&phy[..20], 3), -100);
    }

    #[test]
    fn rtl8812a_efuse() {
        let mut log = [0xffu8; 512];
        log[0xd7..0xdd].copy_from_slice(&[0, 1, 2, 3, 4, 5]);
        for a in [0xbc, 0xbd, 0xbf, 0xc1] {
            log[a] = 0;
        }
        let of = |log: &[u8]| efuse_parse(log, Chip::Rtl8812a).unwrap();
        let e = of(&log);
        assert_eq!((e.mac, e.xtal, e.rfe, e.ext, e.rfe_btg), ([0, 1, 2, 3, 4, 5], 0x20, 0, 0, false));
        // 5 GHz amplifiers: the LNA of type 0b0110, the PA of type 0b101.
        log[0xbc] = 0x03;
        log[0xbf] = 0x88 | 0x10 | 0x02 | 0x40 | 0x04;
        log[0xca] = 0x80;
        let e = of(&log);
        assert_eq!((e.rfe, e.ext, e.amp), (0, 0x0c, [0, 0, 6, 5]));
        log[0xbc] = 0;
        assert_eq!((of(&log).rfe, of(&log).ext), (2, 0x04));
        log[0xca] = 4;
        assert_eq!(of(&log).rfe, 0);
        log[0xca] = 1;
        assert_eq!(of(&log).rfe, 1);
        log[0xbf] = 0;
        log[0xca] = 0x81;
        assert_eq!(of(&log).rfe, 4);
    }

    #[test]
    fn rtl8812a_calibration() {
        assert_eq!(iqk_rx_fill_8812a(None), (0x100, 0));
        assert_eq!(iqk_rx_fill_8812a(Some((0x204, 6))), (0x102, 3));
        // A small negative Y is fine, a large one of either sign is not.
        assert_eq!(iqk_rx_fill_8812a(Some((0x204, -6))), (0x102, 0x3fd));
        assert_eq!(iqk_rx_fill_8812a(Some((0x204, 0x40))), (0x100, 0));
        assert_eq!(iqk_rx_fill_8812a(Some((0x230, 0))), (0x100, 0));
    }

    #[test]
    fn rtl8812a_signal() {
        // OFDM: the better path, the second only with two.
        let p = [50, 60, 0, 0, 0, 0, 0, 0];
        assert_eq!((rx_rssi_8812a(&p, 4, 2), rx_rssi_8812a(&p, 4, 1)), (-50, -60));
        let cck = |lna: u32, vga: u32| {
            let w = (lna << 13 | vga << 8).to_le_bytes();
            rx_rssi_8812a(&[0, 0, 0, 0, w[0], w[1], 0, 0], 0, 2)
        };
        assert_eq!((cck(7, 27), cck(7, 31), cck(7, 20), cck(4, 7), cck(0, 0)), (-94, -94, -80, -30, 0));
        assert_eq!(rx_rssi_8812a(&[0; 4], 0, 2), -100);
    }

    #[test]
    fn usb_dongles() {
        assert_eq!(Chip::from_usb(0x0bda, 0xc811), Some(Chip::Rtl8821c));
        assert_eq!(Chip::from_usb(0x0bda, 0xb812), Some(Chip::Rtl8822b));
        assert_eq!(Chip::from_usb(0x13b1, 0x0043), Some(Chip::Rtl8822b));
        assert_eq!(Chip::from_usb(0x0bda, 0xc82c), Some(Chip::Rtl8822c));
        assert_eq!(Chip::from_usb(0x7392, 0xd611), Some(Chip::Rtl8723d));
        assert_eq!(Chip::from_usb(0x10ec, 0xc822), None);
        // Four endpoints: the PCIe mapping; the queue of each qsel.
        let c = Chip::Rtl8821c;
        assert_eq!(pq_map(c, 4), PQ_MAP);
        assert_eq!(pq_map(c, 2), (3 << 14) | (3 << 12) | (3 << 10) | (2 << 8) | (2 << 6) | (2 << 4));
        assert_eq!((usb_out_index(c, 2, qsel::BE), usb_out_index(c, 2, qsel::MGMT), usb_out_index(c, 2, qsel::H2C)), (1, 0, 0));
        assert_eq!((usb_out_index(c, 3, qsel::BE), usb_out_index(c, 3, 6), usb_out_index(c, 3, qsel::BEACON)), (2, 1, 0));
        assert_eq!((usb_out_index(c, 4, qsel::MGMT), usb_out_index(c, 1, qsel::MGMT)), (3, 0));
        // Page tables.
        let f = Chip::Rtl8821c.fifo_usb(4);
        assert_eq!((f.queues, f.pub_pages, f.boundary), (FIFO_8821C.queues, FIFO_8821C.pub_pages, FIFO_8821C.boundary));
        assert_eq!(Chip::Rtl8822b.fifo_usb(2).queues, [64, 0, 64, 0]);
        assert_eq!(Chip::Rtl8822c.fifo_usb(3).pub_pages, FIFO_8822C.pub_pages + 64);
        assert_eq!(Chip::Rtl8723d.fifo_usb(2).pub_pages, FIFO_8723D.pub_pages);
        // Power sequences: each ends powered (0x05 bit 0 polled low).
        for c in [
            Chip::Rtl8188e,
            Chip::Rtl8723d,
            Chip::Rtl8821a,
            Chip::Rtl8812a,
            Chip::Rtl8814a,
            Chip::Rtl8821c,
            Chip::Rtl8822b,
            Chip::Rtl8822c,
        ] {
            assert!(c.power_usb(true).iter().any(|p| matches!(p, Pwr::Poll(0x05, 1, 0))));
            assert!(c.power_usb(false).iter().any(|p| matches!(p, Pwr::Poll(0x05, 2, 0))));
        }
        assert!(Chip::Rtl8821c.power_usb(true).contains(&Pwr::Delay(1000)));
        assert!(!Chip::Rtl8822c.power_usb(true).iter().any(|p| matches!(p, Pwr::Delay(_))));
        assert_eq!(Cond::new(2, 0, 0).bus(true).intf, 2);
        assert_eq!(Cond::new(2, 0, 0).bus(false).intf, 1);
    }

    #[test]
    fn rtl8192c() {
        let c = Chip::Rtl8192c;
        assert_eq!((Chip::from_usb(0x0bda, 0x8176), Chip::from_usb(0x0bda, 0x8178)), (Some(c), Some(c)));
        assert!(c.wcpu_11n() && c.own_rate() && c.tx_desc_size() == 32);
        for n in 1..4 {
            let f = c.fifo_usb(n);
            assert_eq!(f.queues.iter().sum::<u32>() + f.pub_pages, f.boundary - 1);
        }
        // Boards: TSMC 8188C, UMC first cut, 8192C, its 1T2R kind.
        let one = Board92c::new(1 << 12, 0);
        assert_eq!((one.two_rx, one.umc_a(), one.firmware()), (false, false, "rtw88/rtl8192cufw_TMSC.bin"));
        let a = Board92c::new(1 << 19, 0);
        assert!(a.umc_a() && a.firmware().ends_with("_A.bin"));
        assert!(Board92c::new(1 << 19 | 1 << 12, 0).firmware().ends_with("_B.bin"));
        let two = Board92c::new(1 << 27, 0);
        assert!(two.two_tx && !Board92c::new(1 << 27, 1 << 22).two_tx);
        let ru = Board92c { opt: 1 << 5, ..one };
        assert!(ru.high_power() && !Board92c { opt: 1 << 5, ..two }.high_power());
        // Tables differ by board; no radio address is lost.
        assert_ne!(bb_ops_8192c(&one), bb_ops_8192c(&two));
        assert_ne!(agc_ops_8192c(&one), agc_ops_8192c(&ru));
        for (b, p) in [(one, 0), (ru, 0), (two, 0), (two, 1)] {
            let v = rf_ops_8192c(&b, p);
            assert!(!v.is_empty() && v.iter().all(|o| matches!(o, Op::Delay(_)) || matches!(o, Op::Rf(q, 0..=0xf8, _) if *q == p)));
        }
        // Power: group 1, second path in the high nibbles, two streams off.
        let mut raw = [0u8; 32];
        (raw[1], raw[4], raw[7], raw[10]) = (0x20, 0x21, 0x28, 0x2a);
        (raw[0x0d], raw[0x10], raw[0x13]) = (0x31, 0xf2, 0x42);
        let p = power_8192c(&raw, &one, 6, 0);
        assert_eq!((p[0], p[4], p[12]), (0x20, 0x28 + 2 + 0x0c, 0x28 + 2 + 0x0e));
        let p = power_8192c(&raw, &two, 6, 1);
        assert_eq!((p[0], p[4], p[12]), (0x21, 0x2a - 3 + 4, 0x2a - 3 - 1));
        assert!(power_8192c(&[0xff; 32], &two, 1, 0).iter().all(|&v| v <= 0x3f));
        // Descriptors.
        let t = TxInfo { offset: 32, ..TxInfo::frame(100, qsel::MGMT, 1, true, false) };
        let d = tx_desc_8192c(&t);
        assert_eq!((le32(&d, 4), le32(&d, 8), le32(&d, 12)), (6 << 16 | (qsel::MGMT as u32) << 8 | 1 << 6, 0, 0));
        assert_eq!(le32(&d, 16), 1 << 8 | 1 << 7 | 8);
        let p = Peer::new([0xff, 0, 0, 0], 0, 1, 6);
        let d = tx_desc_8192c(&TxInfo::frame_11n(1500, qsel::BE, &p, 0x123, Some((8, 5))));
        assert_eq!((le32(&d, 4) & 0xff, le32(&d, 8), le32(&d, 12)), (1 << 5, 5 << 20, 0x123 << 16));
        assert_eq!((le32(&d, 16), le32(&d, 24)), (1 << 8 | 1 << 6 | 8, 8 << 11));
        // Nothing received is a report.
        let mut b = [0xffu8; 64];
        b[12] = 0x4c;
        assert_eq!(rx_desc_of(c, &b).map(|r| (r.rate, r.c2h)), Some((0x0c, false)));
        // Signal: OFDM 60 above -110; CCK step 1, 10 below.
        let phy = [0, 0, 0, 0, 120, 1 << 6 | 10, 0, 0];
        assert_eq!((rx_rssi_8192c(&phy, 4, false), rx_rssi_8192c(&phy, 0, false)), (-50, -22));
        assert_eq!(rx_rssi_8192c(&[0, 0, 0, 0, 0, 1 << 5 | 5, 0, 0], 0, true), -22);
        assert!(iqk_valid_8192c(1 << 31, 0, &[0x100, 0, 0x100, 0]) && !iqk_valid_8192c(1 << 31, 1, &[0; 4]));
        assert!(!iqk_valid_8192c(0, 0, &[0x142, 0, 0, 0]));
        // An eFuse of 128 bytes.
        let mut log = [0xffu8; 128];
        log[0x16..0x1c].copy_from_slice(&[2, 3, 4, 5, 6, 7]);
        (log[0x5a], log[0x79]) = (0x25, 0x20);
        let e = efuse_parse(&log, c).unwrap();
        assert_eq!((e.mac, e.power_8192c[0], e.opt_8192c), ([2, 3, 4, 5, 6, 7], 0x25, 0x20));
        for f in ["A", "B", "TMSC"] {
            let p = std::format!("{}/../../../rootfs/system/firmware/rtw88/rtl8192cufw_{f}.bin", env!("CARGO_MANIFEST_DIR"));
            if let Ok(b) = std::fs::read(p) {
                assert!(fw_parse_11n(&b).is_ok());
            }
        }
    }

    #[test]
    fn rtl8188e() {
        let c = Chip::Rtl8188e;
        assert_eq!(Chip::from_usb(0x0bda, 0x8179), Some(c));
        assert!(c.wcpu_11n() && !c.is_88xxa());
        // FreeBSD's queue maps (R92C_TRXDMA_CTRL_QMAP_HQ, _HQ_NQ, _3EP).
        assert_eq!((pq_map(c, 1), pq_map(c, 2), pq_map(c, 3)), (0xfff0, 0xfaf0, 0xf5b0));
        for n in 1..4 {
            let f = c.fifo_usb(n);
            assert_eq!(f.queues.iter().sum::<u32>() + f.pub_pages, f.boundary - 1);
        }
        // A beacon-like frame and one of an aggregate.
        let t = TxInfo { offset: 32, ..TxInfo::frame(100, qsel::MGMT, 1, true, false) };
        let d = tx_desc_8188e(&t);
        assert_eq!(le32(&d, 0), 100 | 32 << 16 | 1 << 24 | 0x8c00_0000);
        assert_eq!((d[5] & 0x1f, d[6], le32(&d, 12)), (qsel::MGMT, 6, 1 << 31));
        let p = Peer::new([0xff, 0, 0, 0], 0, 1, 6);
        let mut d = tx_desc_8188e(&TxInfo::frame_11n(1500, qsel::BE, &p, 0x123, Some((8, 5))));
        assert_eq!((le32(&d, 8), le32(&d, 12)), (1 << 12 | 5 << 20, 0x123 << 16));
        assert_eq!((d[20], d[6] & 0x1f, le32(&d, 24)), (rate::MCS0 + 7, 0, 8 << 11));
        usb_checksum(&mut d, c.checksum_words(), 0);
        let x = d.chunks(2).fold(0, |x, w| x ^ u16::from_le_bytes([w[0], w[1]]));
        assert_eq!(x, 0);
        // A received frame: rate from six bits, a report by its type.
        let mut b = [0u8; 64];
        b[12] = 0x4c;
        assert_eq!(rx_desc_of(c, &b).map(|r| (r.rate, r.c2h)), Some((0x0c, false)));
        b[13] = 0x80;
        assert!(rx_desc_of(c, &b).unwrap().c2h);
        let rx = Rx { len: 61, start: 24 + 32, crc_err: false, icv_err: false, c2h: false, phy: None, rate: 0 };
        assert_eq!(usb_rx_next(c, &rx), 128);
        // Signal: OFDM 60 above -110; CCK with LNA 5, VGA 10.
        let phy = [0, 0, 0, 0, 120, 5 << 5 | 10, 0, 0];
        assert_eq!((rx_rssi_8188e(&phy, 4, false), rx_rssi_8188e(&phy, 0, false)), (-50, -42));
        assert_eq!((rate_for_signal(-40), rate_for_signal(-95)), (rate::MCS0 + 7, rate::MCS0));
        // Tables: the radio's delays are 50 ms, no radio address is lost.
        let rf = rf_ops_8188e();
        assert_eq!(rf.iter().filter(|o| matches!(o, Op::Delay(50_000))).count(), 4);
        assert!(!rf.iter().any(|o| matches!(o, Op::Rf(_, 0xf9.., _))));
        assert!(tables(c, Cond::new(0, 0, 0)).contains(&Op::W32(0x0c78, 0x407f_0001)));
        assert_eq!(mac_ops_8188e()[0], Op::W8(0x26, 0x41));
        // Calibration: gain 1 (0x100) leaves the numbers as they are.
        assert!(iqk_agree(&[0x100, 5, 0, 9], &[0x105, 0, 5, 9]) && !iqk_agree(&[0; 4], &[0, 0, 6, 0]));
        assert_eq!(iqk_tx_8188e(0x100, 0x3fe, 0x100), ((0x100, 0), (0x3fe, 0)));
        assert_eq!(iqk_tx_8188e(0x101, 0x3ff, 0x080), ((0x80, 1), (0x3ff, 1)));
        // An eFuse with only the address.
        let mut log = [0xffu8; 512];
        log[0xd7..0xdd].copy_from_slice(&[2, 3, 4, 5, 6, 7]);
        let e = efuse_parse(&log, c).unwrap();
        assert_eq!((e.mac, e.xtal), ([2, 3, 4, 5, 6, 7], 0x20));
    }

    #[test]
    fn usb_checksum_and_rx() {
        let t = TxInfo { size: 100, offset: 48, qsel: qsel::BEACON, ..Default::default() };
        let mut d = tx_desc(&t);
        usb_checksum(&mut d, 16, 1);
        let mut x = 0u16;
        for (i, c) in d[..32].chunks(2).enumerate() {
            let w = u16::from_le_bytes([c[0], c[1]]);
            x ^= if i == 14 { 0 } else { w };
        }
        assert_eq!(u16::from_le_bytes([d[28], d[29]]), x);
        assert_eq!(d[31], 1);
        let rx = Rx { len: 61, start: 24 + 32, crc_err: false, icv_err: false, c2h: false, phy: None, rate: 0 };
        assert_eq!(usb_rx_next(Chip::Rtl8821c, &rx), 120);
        assert_eq!(Chip::Rtl8822c.usb_mac_offset(), 0x157);
        assert_eq!((Chip::Rtl8822c.checksum_words(), Chip::Rtl8723d.checksum_words()), (24, 16));
    }

    /// The leakage's sign bit stays first, the four size bits turn round.
    #[test]
    fn lok_8814a_bits() {
        assert_eq!(lok_8814a(0x10 << 1 | 0x10 << 17), (0, 0));
        assert_eq!(lok_8814a(0x00 << 1 | 0x18 << 17), (0b00001, 0b00010));
        assert_eq!(lok_8814a(0x11 << 1 | 0x1F << 17), (0b10000, 0b11110));
    }
}
