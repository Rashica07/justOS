//! Modified GRUB2 configuration generator for justOS dual-boot setups.
//!
//! Generates a clean `grub.cfg` that boots justOS (UEFI chainload of
//! `\EFI\JUSTOS\BOOTX64.EFI` or BIOS MBR slot chainload) alongside Windows
//! Boot Manager and Linux installations, and can idempotently inject a
//! `justOS` entry into an existing `grub.cfg`.

use alloc::format;
use alloc::string::String;

/// Marker comment used to detect whether a `grub.cfg` already has a justOS entry.
pub const MARKER: &str = "# justOS-grub-entry";

/// Generates the `menuentry "justOS"` snippet for UEFI or BIOS GRUB2.
pub fn justos_entry(uefi: bool) -> String {
    if uefi {
        String::from(
            "# justOS-grub-entry\n\
menuentry \"justOS\" --class os {\n\
    insmod part_gpt\n\
    insmod part_msdos\n\
    insmod fat\n\
    search --no-floppy --file --set=root /EFI/JUSTOS/BOOTX64.EFI\n\
    chainloader /EFI/JUSTOS/BOOTX64.EFI\n\
}\n",
        )
    } else {
        String::from(
            "# justOS-grub-entry\n\
menuentry \"justOS\" --class os {\n\
    insmod part_msdos\n\
    insmod fat\n\
    insmod chain\n\
    search --no-floppy --file --set=root /JUSTOS/BOOT.CTL\n\
    chainloader +1\n\
}\n",
        )
    }
}

/// Generates a complete standalone modified `grub.cfg` supporting justOS,
/// Windows Boot Manager, and UEFI firmware setup.
pub fn generate_cfg(uefi: bool, timeout: u32) -> String {
    let entry = justos_entry(uefi);
    let win = if uefi {
        "menuentry \"Windows\" --class windows {\n\
    insmod part_gpt\n\
    insmod fat\n\
    search --no-floppy --file --set=root /EFI/Microsoft/Boot/bootmgfw.efi\n\
    chainloader /EFI/Microsoft/Boot/bootmgfw.efi\n\
}\n\n\
menuentry \"UEFI Firmware Settings\" {\n\
    fwsetup\n\
}\n"
    } else {
        "menuentry \"Windows (BIOS)\" --class windows {\n\
    insmod part_msdos\n\
    insmod ntfs\n\
    insmod chain\n\
    search --no-floppy --file --set=root /bootmgr\n\
    chainloader +1\n\
}\n"
    };
    format!(
        "# Modified GRUB configuration for justOS\n\
set default=0\n\
set timeout={timeout}\n\
set menu_color_normal=white/black\n\
set menu_color_highlight=black/light-gray\n\n\
{entry}\n\
{win}"
    )
}

/// Injects the `justOS` entry into an existing `grub.cfg` if not already present.
pub fn inject_entry(existing: &str, uefi: bool) -> String {
    if existing.contains(MARKER) || existing.contains("EFI/JUSTOS/BOOTX64.EFI") {
        return String::from(existing);
    }
    let mut out = String::from(existing);
    if !out.ends_with('\n') && !out.is_empty() {
        out.push('\n');
    }
    out.push('\n');
    out.push_str(&justos_entry(uefi));
    out
}
