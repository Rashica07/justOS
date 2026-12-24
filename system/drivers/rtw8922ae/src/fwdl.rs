//! The firmware download of the 802.11be generation (mac_be.c, fw.c): the
//! CPU stopped, started again in download mode, then the main firmware and
//! the baseband processor's, each as a header command followed by the
//! sections' packets on the firmware channel.

use crate::pci::Rings;
use crate::{Chip, Fail};
use rtw8922a::fw::{self, Image, Secure};
use rtw8922a::h2c;
use rtw8922a::regs::*;

pub static FIRMWARE: &[u8] = include_bytes!("../firmware/rtw8922a_fw-3.bin");

/// What stops a download: the card (with the status it reports) or the file.
pub enum Error {
    File(&'static str),
    Card(Fail),
}

impl From<Fail> for Error {
    fn from(f: Fail) -> Error {
        Error::Card(f)
    }
}

impl Chip {
    /// rtw89_mac_disable_cpu_be.
    pub fn disable_cpu(&self) {
        self.clr32(R_BE_PLATFORM_ENABLE, B_BE_WCPU_EN);
        self.set32(R_BE_PLATFORM_ENABLE, B_BE_HOLD_AFTER_RESET);
        self.set32(R_BE_PLATFORM_ENABLE, B_BE_WCPU_EN);
        self.w32(R_BE_WCPU_FW_CTRL, self.r32(R_BE_WCPU_FW_CTRL) & B_BE_RUN_ENV_MASK);
        self.set32(R_BE_DCPU_PLATFORM_ENABLE, B_BE_DCPU_PLATFORM_EN);
        self.w32(R_BE_UDM0, 0);
        self.w32(R_BE_HALT_C2H, 0);
        self.w32(R_BE_UDM2, 0);
    }

    /// set_cpu_en and wcpu_on: the CPU waits for the firmware (of the baseband
    /// processor too).
    fn enable_cpu_for_download(&self) {
        self.set32(R_BE_WCPU_FW_CTRL, B_BE_WLANCPU_FWDL_EN | B_BE_BBMCU0_FWDL_EN);
        for (name, reg) in [("R_BE_HALT_C2H", R_BE_HALT_C2H), ("R_BE_UDM1", R_BE_UDM1), ("R_BE_UDM2", R_BE_UDM2)] {
            let v = self.r32(reg);
            if v != 0 {
                justdrv::warn!("{name} not empty before boot: {v:#010x}");
            }
        }
        for reg in [R_BE_UDM1, R_BE_UDM2, R_BE_HALT_H2C, R_BE_HALT_C2H, R_BE_HALT_H2C_CTRL, R_BE_HALT_C2H_CTRL] {
            self.w32(reg, 0);
        }
        self.w32(R_BE_HISR0, B_BE_HALT_C2H_INT);
        self.set32(R_BE_SYS_CLK_CTRL, B_BE_CPU_CLK_EN);
        self.clr32(R_BE_SYS_CFG5, B_BE_WDT_WAKE_PCIE_EN | B_BE_WDT_WAKE_USB_EN);
        self.clr32(R_BE_WCPU_FW_CTRL, B_BE_WDT_PLT_RST_EN | B_BE_WCPU_ROM_CUT_GET);
        self.mask16(R_BE_BOOT_REASON, B_BE_BOOT_REASON_MASK, 0);
        self.clr32(R_BE_PLATFORM_ENABLE, B_BE_WCPU_EN);
        self.clr32(R_BE_PLATFORM_ENABLE, B_BE_HOLD_AFTER_RESET);
        self.set32(R_BE_PLATFORM_ENABLE, B_BE_WCPU_EN);
    }

    /// The raw download status (B_BE_WCPU_FWDL_STATUS_MASK): 3 is "firmware
    /// ready", 4 checksum, 5 and 6 security, 7 wrong chip cut.
    pub fn download_status(&self) -> u32 {
        (self.r32(R_BE_WCPU_FW_CTRL) & B_BE_WCPU_FWDL_STATUS_MASK) >> B_BE_WCPU_FWDL_STATUS_MASK.trailing_zeros()
    }

    /// One image: the header by command, then its sections.
    fn download_image(&self, rings: &mut Rings, img: &Image<'_>, done_bit: u32, seq: u8) -> Result<(), Error> {
        self.poll(R_BE_WCPU_FW_CTRL, 1000, |v| v & B_BE_H2C_PATH_RDY != 0)?;
        rings.send(self, &h2c::fwdl_header(seq, &fw::download_header(img)), false)?;
        self.poll(R_BE_WCPU_FW_CTRL, 1000, |v| v & B_BE_DLFW_PATH_RDY != 0)?;
        // The AX names, as rtw89_fw_download_hdr uses them on every chip.
        self.w32(R_AX_HALT_H2C_CTRL, 0);
        self.w32(R_AX_HALT_C2H_CTRL, 0);
        for s in img.sections.iter().filter(|s| !s.ignore) {
            for p in fw::packets(img, s) {
                rings.send(self, &p, true)?;
            }
        }
        rings.flush(self)?;
        // The CPU clears its download bit when the image is taken.
        self.poll(R_BE_WCPU_FW_CTRL, 1000, |v| v & done_bit == 0)?;
        Ok(())
    }

    /// rtw89_fw_download with include_bb: the whole thing, once.
    fn download_once(&self, rings: &mut Rings, main: &Image<'_>, bb: &Image<'_>) -> Result<(), Error> {
        self.disable_cpu();
        self.enable_cpu_for_download();
        // Only for the Wi-Fi firmware, as rtw89_fw_download_suit.
        self.w32(R_BE_SECURE_BOOT_MALLOC_INFO, 0x2024_8000);
        self.download_image(rings, main, B_BE_WLANCPU_FWDL_EN, 0)?;
        self.download_image(rings, bb, B_BE_BBMCU0_FWDL_EN, 1)?;
        justdrv::sleep_ms(5);
        self.poll(R_BE_WCPU_FW_CTRL, 1000, |v| (v & B_BE_WCPU_FWDL_STATUS_MASK) >> B_BE_WCPU_FWDL_STATUS_MASK.trailing_zeros() == 3)?;
        Ok(())
    }

    /// Loads the firmware, five tries as rtw89.
    pub fn download(&self, rings: &mut Rings, secure: Option<&Secure>) -> Result<[u8; 4], Error> {
        let file = fw::select(FIRMWARE, self.cv).map_err(Error::File)?;
        let main = fw::parse(file, secure).map_err(Error::File)?;
        let bb = fw::bbmcu(FIRMWARE, self.cv).ok_or(Error::File("no baseband firmware for this cut"))?;
        let bb = fw::parse(bb, secure).map_err(Error::File)?;
        let mut tries = 0;
        loop {
            match self.download_once(rings, &main, &bb) {
                Ok(()) => return Ok(main.version),
                Err(e) => {
                    tries += 1;
                    if tries == 5 {
                        return Err(e);
                    }
                    if let Error::Card(Fail(w, v)) = e {
                        justdrv::warn!("firmware download, try {tries}: {w} ({v:#010x}), status {}", self.download_status());
                    }
                }
            }
        }
    }
}
