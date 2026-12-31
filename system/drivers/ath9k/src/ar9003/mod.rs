//! The AR9003 family, whose registers, descriptors and calibration data are
//! laid out anew. Of its cards the AR9485 and the AR9565, with
//! one radio chain, and the AR9462, with two, are written, at 2.4 GHz.

pub mod board;
pub mod calib;
pub mod eeprom;
pub mod hw;
pub mod mac;
pub mod regs;
pub mod tables;
pub mod templates;

use regs as a;

#[cfg(test)]
mod tests;

/// The chips of the family the driver handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Ar9485,
    /// `later`: revision 2.1 instead of 2.0.
    Ar9462 {
        later: bool,
    },
    /// `later`: revision 1.1 instead of 1.0.
    Ar9565 {
        later: bool,
    },
}

/// The registers and fields that are not in the same place in all of them.
pub struct Layout {
    pub xtal: u32,
    pub pmu1: u32,
    pub pmu2: u32,
    pub long_shift: u32,
    pub tx_iq_control_0: u32,
    pub tx_iq_control_1: u32,
    pub tx_iq_status: u32,
    /// Where the transmit I/Q coefficients start.
    pub tx_iq_coefficients: u32,
    pub rfsilent_gpio: u32,
}

static LAYOUT_9485: Layout = Layout {
    xtal: a::AR_CH0_XTAL,
    pmu1: a::AR_PHY_PMU1,
    pmu2: a::AR_PHY_PMU2,
    long_shift: a::AR_PHY_SYNTH4_LONG_SHIFT_SELECT,
    tx_iq_control_0: a::AR_PHY_TX_IQCAL_CONTROL_0,
    tx_iq_control_1: a::AR_PHY_TX_IQCAL_CONTROL_1,
    tx_iq_status: a::AR_PHY_TX_IQCAL_STATUS_B0,
    tx_iq_coefficients: a::AR_SM_BASE + 0x3d0,
    rfsilent_gpio: a::EEP_RFSILENT_GPIO_SEL,
};

/// The AR9462 has it too.
static LAYOUT_9565: Layout = Layout {
    xtal: a::AR_CH0_XTAL_9565,
    pmu1: a::AR_PHY_PMU1_9565,
    pmu2: a::AR_PHY_PMU2_9565,
    long_shift: a::AR_PHY_SYNTH4_LONG_SHIFT_SELECT_9565,
    tx_iq_control_0: a::AR_PHY_TX_IQCAL_CONTROL_0_9565,
    tx_iq_control_1: a::AR_PHY_TX_IQCAL_CONTROL_1_9565,
    tx_iq_status: a::AR_PHY_TX_IQCAL_STATUS_B0_9565,
    tx_iq_coefficients: a::AR_SM_BASE + 0x450,
    rfsilent_gpio: a::EEP_RFSILENT_GPIO_SEL_9565,
};

/// A baseband register of chain 0, for another chain.
pub(crate) const fn of_chain(reg: u32, chain: usize) -> u32 {
    reg + 0x1000 * chain as u32
}

/// The same for a register of the radio (`AR_PHY_65NM_CH0_…`).
pub(crate) const fn of_radio(reg: u32, chain: usize) -> u32 {
    reg + 0x400 * chain as u32
}

/// The chains of a mask.
pub(crate) fn chains(mask: u8) -> impl Iterator<Item = usize> + Clone {
    (0..2).filter(move |c| mask & 1 << c != 0)
}

impl Model {
    /// The name of the card with this PCI id, and the bytes of BAR 0 the
    /// driver reaches: the analog registers are above the first 64 KiB, those
    /// the AR9462 and AR9565 share with Bluetooth above the first 128.
    pub fn from_pci(vendor: u16, device: u16) -> Option<(&'static str, usize)> {
        match (vendor, device) {
            (0x168c, 0x0032) => Some(("AR9485", 0x20000)),
            (0x168c, 0x0034) => Some(("AR9462", 0x21000)),
            (0x168c, 0x0036) => Some(("AR9565", 0x21000)),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Model::Ar9485 => "AR9485",
            Model::Ar9462 { .. } => "AR9462",
            Model::Ar9565 { .. } => "AR9565",
        }
    }

    pub fn layout(self) -> &'static Layout {
        match self {
            Model::Ar9485 => &LAYOUT_9485,
            Model::Ar9462 { .. } | Model::Ar9565 { .. } => &LAYOUT_9565,
        }
    }

    pub(crate) fn is_9565(self) -> bool {
        matches!(self, Model::Ar9565 { .. })
    }

    pub(crate) fn is_9462(self) -> bool {
        matches!(self, Model::Ar9462 { .. })
    }

    /// Whether the chip carries a Bluetooth radio beside the Wi-Fi one.
    pub(crate) fn has_bluetooth(self) -> bool {
        self != Model::Ar9485
    }

    /// The biggest block of calibration data its EEPROM carries.
    pub(crate) fn max_block(self) -> u32 {
        match self {
            Model::Ar9485 => 1088,
            Model::Ar9462 { .. } | Model::Ar9565 { .. } => 1023,
        }
    }

    /// The length of a transmit descriptor, in words, as the chip wants it.
    pub fn descriptor_words(self) -> u32 {
        match self {
            Model::Ar9485 => 0x17,
            Model::Ar9462 { .. } | Model::Ar9565 { .. } => 0x18,
        }
    }
}

/// The AR9485 boards, as PCI subsystem ids, that do not stand PCIe stopping
/// its PLL (`ATH9K_PCI_NO_PLL_PWRSAVE` in Linux).
pub const NO_PLL_POWERSAVE: [(u16, u16); 17] = [
    (0x1a3b, 0x2c97),
    (0x1a3b, 0x2100),
    (0x1c56, 0x4001),
    (0x11ad, 0x6627),
    (0x11ad, 0x6628),
    (0x105b, 0xe04e),
    (0x105b, 0xe04f),
    (0x144f, 0x7197),
    (0x1b9a, 0x2000),
    (0x1b9a, 0x2001),
    (0x1a3b, 0x1186),
    (0x1a3b, 0x1f86),
    (0x1a3b, 0x1195),
    (0x1a3b, 0x1f95),
    (0x1b9a, 0x1c00),
    (0x1b9a, 0x1c01),
    (0x1043, 0x850d),
];
