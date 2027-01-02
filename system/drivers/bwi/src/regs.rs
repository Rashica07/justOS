//! Sonics Silicon Backplane (SSB) and SPROM constants for BCM4311/BCM4312.

/// PCI configuration register selecting which 4 KiB SSB core appears at BAR0.
pub const PCI_BAR0_WIN: u16 = 0x80;

/// Base physical address of the SSB core enumeration space on the backplane.
pub const SSB_ENUM_BASE: u32 = 0x1800_0000;
/// Size of one SSB core register block (4 KiB).
pub const SSB_CORE_SIZE: u32 = 0x1000;
/// Maximum number of cores scanned during enumeration.
pub const SSB_MAX_CORES: u32 = 16;

/// Target State Low register inside a core's configuration block.
pub const SSB_TMSLOW: u32 = 0x0F98;
/// Target State Low: core reset.
pub const SSB_TMSLOW_RESET: u32 = 0x0000_0001;
/// Target State Low: reject / disable clock.
pub const SSB_TMSLOW_REJECT: u32 = 0x0000_0002;
/// Target State Low: clock enable.
pub const SSB_TMSLOW_CLOCK: u32 = 0x0001_0000;
/// Target State Low: force gated clocks.
pub const SSB_TMSLOW_FGC: u32 = 0x0002_0000;
/// Target State Low: 802.11 core G-mode (802.11g) enable (`B43_TMSLOW_GMODE`).
pub const SSB_TMSLOW_80211_GMODE: u32 = 0x2000_0000;
/// Target State Low: 802.11 core PHY clock enable (`B43_TMSLOW_PHYCLKEN`).
pub const SSB_TMSLOW_80211_PHY_CLKEN: u32 = 0x0004_0000;
/// Target State Low: 802.11 core PHY reset (`B43_TMSLOW_PHYRESET`).
pub const SSB_TMSLOW_80211_PHY_RESET: u32 = 0x0008_0000;
/// Target State High register inside a core's configuration block.
pub const SSB_TMSHIGH: u32 = 0x0F9C;
/// ChipCommon system clock control register (rev >= 3, pre-PMU clock/PLL mode).
pub const CC_SYSCLKCTL: u32 = 0x00C0;
/// `CC_SYSCLKCTL`: enable idle low-power mode (clear for fast mode).
pub const CC_SYSCLKCTL_IDLPEN: u32 = 0x0000_0001;
/// `CC_SYSCLKCTL`: force PLL on (`ForcePLLOn`).
pub const CC_SYSCLKCTL_PLLEN: u32 = 0x0000_0004;
/// ChipCommon clock state status register (rev >= 3).
pub const CC_CLKSTSTR: u32 = 0x00C4;
/// Clock Control and Status register (PMU/PLL clock gating for the core).
pub const SSB_CLKCTLST: u32 = 0x01E0;
/// `SSB_CLKCTLST`: force ALP (low-power) clock request.
pub const SSB_CLKCTLST_FORCEALP: u32 = 0x0000_0001;
/// `SSB_CLKCTLST`: force HT (high-throughput / fast) clock request.
pub const SSB_CLKCTLST_FORCEHT: u32 = 0x0000_0002;
/// `SSB_CLKCTLST`: HT clock is available and stable.
pub const SSB_CLKCTLST_HAVEHT: u32 = 0x0002_0000;
/// Initiator / Target State Low register.
pub const SSB_TMSTATELOW: u32 = 0x0F90;
/// Core Identification Low register.
pub const SSB_IDLOW: u32 = 0x0FF8;
/// Core Identification High register.
pub const SSB_IDHIGH: u32 = 0x0FFC;

/// 802.11 core generic IRQ reason register.
pub const GEN_IRQ_REASON: u32 = 0x0020;
/// 802.11 core generic IRQ mask register.
pub const GEN_IRQ_MASK: u32 = 0x0024;
/// `GEN_IRQ_MASK` bits: MAC/TX/RX/ucode interrupts.
pub const GEN_IRQ_ALL: u32 = 0x0000_FFFF;
/// 802.11 core radio hardware-enable (RF-kill) status, high 32-bit register (rev >= 3: bit 16).
pub const RADIO_HWENABLED_HI: u32 = 0x0158;
/// 802.11 core radio hardware-enable (RF-kill) status, low 16-bit register (older cores: bit 4).
pub const RADIO_HWENABLED_LO: u32 = 0x049A;
/// 802.11 core MAC control register.
pub const MAC_CTL: u32 = 0x0120;
/// `MAC_CTL`: enable G-PHY / 802.11g mode.
pub const MAC_CTL_GMODE: u32 = 0x8000_0000;
/// `MAC_CTL`: keep MAC/PHY awake (do not sleep).
pub const MAC_CTL_AWAKE: u32 = 0x0400_0000;
/// `MAC_CTL`: hardware power-saving enable (clear to wake core).
pub const MAC_CTL_HWPS: u32 = 0x0200_0000;
/// `MAC_CTL`: enable internal hardware register access (`B43_MACCTL_IHR_ENABLED`).
pub const MAC_CTL_IHR_ENABLED: u32 = 0x0000_0400;
/// `MAC_CTL`: accept all frames (`B43_MACCTL_PROMISC`) so scan sees beacons and probe responses.
pub const MAC_CTL_PROMISC: u32 = 0x0100_0000;
/// `MAC_CTL`: run PSM microcode (`B43_MACCTL_PSM_RUN`).
pub const MAC_CTL_PSM_RUN: u32 = 0x0000_0002;
/// `MAC_CTL`: enable MAC engine.
pub const MAC_CTL_ENABLED: u32 = 0x0000_0001;
/// 802.11 core MAC command register.
pub const MAC_CMD: u32 = 0x0124;
/// 802.11 core PSM object memory control (address/bank).
pub const MAC_OBJ_CTL: u32 = 0x0160;
/// 802.11 core PSM object memory data port.
pub const MAC_OBJ_DATA: u32 = 0x0164;
/// PSM object memory bank for microcode (`ucode`).
pub const MAC_OBJ_UCODE: u32 = 0x0000_0000;
/// PSM object memory bank for shared/PCM data.
pub const MAC_OBJ_SHM: u32 = 0x0001_0000;

/// Core Code mask inside `SSB_IDHIGH` (bits 15, 11..=4).
pub const SSB_IDHIGH_CC_MASK: u32 = 0x0000_8FF0;
pub const SSB_IDHIGH_CC_SHIFT: u32 = 4;
/// Low 4 bits of the core revision inside `SSB_IDHIGH`.
pub const SSB_IDHIGH_RCLO_MASK: u32 = 0x0000_000F;
/// High 2–3 bits of the core revision inside `SSB_IDHIGH` (bits 14..=12).
pub const SSB_IDHIGH_RCHI_MASK: u32 = 0x0000_7000;
pub const SSB_IDHIGH_RCHI_SHIFT: u32 = 8;

/// Well-known SSB core IDs.
pub const CORE_CHIPCOMMON: u16 = 0x800;
pub const CORE_PCI: u16 = 0x804;
pub const CORE_80211: u16 = 0x812;
pub const CORE_PCIE: u16 = 0x820;

/// ChipCommon chip ID register offset (at core base).
pub const CC_CHIPID: u32 = 0x0000;
/// ChipCommon capabilities register offset.
pub const CC_CAPABILITIES: u32 = 0x0004;

/// Mask of the 16-bit chip identifier in `CC_CHIPID`.
pub const CC_ID_MASK: u32 = 0x0000_FFFF;
/// Shift and mask of the chip revision in `CC_CHIPID`.
pub const CC_REV_SHIFT: u32 = 16;
pub const CC_REV_MASK: u32 = 0x0000_000F;
/// Shift and mask of the package options in `CC_CHIPID`.
pub const CC_PKG_SHIFT: u32 = 20;
pub const CC_PKG_MASK: u32 = 0x0000_000F;
/// Shift and mask of the reported core count in `CC_CHIPID` (for CC rev >= 4).
pub const CC_NRCORES_SHIFT: u32 = 24;
pub const CC_NRCORES_MASK: u32 = 0x0000_000F;

/// Offset of the SPROM shadow area inside BAR0.
pub const SSB_SPROM_BASE: u32 = 0x1000;
/// SPROM size (in 16-bit words) for revisions 1, 2, and 3 (128 bytes).
pub const SPROM_WORDS_R123: usize = 64;
/// SPROM size (in 16-bit words) for revision 4+ (440 bytes).
pub const SPROM_WORDS_R4: usize = 220;

/// Byte offset of `il0mac` (802.11b/g wireless MAC) in SPROM rev 1, 2, and 3.
pub const SPROM1_IL0MAC_BYTE: usize = 0x48;
/// Byte offset of `et0mac` in SPROM rev 1, 2, and 3.
pub const SPROM1_ET0MAC_BYTE: usize = 0x4E;
/// Byte offset of low 16-bit board flags in SPROM rev 1, 2, and 3.
pub const SPROM1_BOARDFLAGS_LO_BYTE: usize = 0x72;

/// Reflected CRC-8 polynomial for Broadcom SSB SPROM: x^8 + x^7 + x^6 + x^4 + x^2 + 1.
pub const SPROM_CRC8_POLY: u8 = 0xAB;
