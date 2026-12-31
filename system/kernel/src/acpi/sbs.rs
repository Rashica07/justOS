//! ACPI Smart Battery Subsystem (SBS, ACPI 6.5 chapters 10.2 & 13.9).
//!
//! Laptops that expose `ACPI0001` (SMBus Host Controller) + `ACPI0002` (Smart
//! Battery Subsystem) instead of `PNP0C0A` communicate with the battery pack
//! over the Embedded Controller's SMBus registers (`_EC` gives the base EC
//! offset). Reads standard SBS commands from address `0x0B` (battery) and
//! `0x09` (charger).

use super::aml::Aml;
use super::ec;
use super::power::Battery;
use alloc::string::String;

/// Standard SBS SMBus addresses (7-bit).
const ADDR_CHARGER: u8 = 0x09;
const ADDR_BATTERY: u8 = 0x0B;

/// EC SMBus register offsets relative to `_EC` base (ACPI 13.9.2).
const SMB_PRTCL: u8 = 0x00;
const SMB_STS: u8 = 0x01;
const SMB_ADDR: u8 = 0x02;
const SMB_CMD: u8 = 0x03;
const SMB_DATA0: u8 = 0x04;
const SMB_DATA1: u8 = 0x05;

/// EC SMBus Read Word protocol code.
const PRTCL_READ_WORD: u8 = 0x09;
/// Status bit 7 = transfer done; bits 4..0 = error code (0 = OK).
const STS_DONE: u8 = 0x80;
const STS_ERR_MASK: u8 = 0x1F;

/// Standard Smart Battery Data Specification (v1.1) command codes.
const SBS_VOLTAGE: u8 = 0x09;
const SBS_CURRENT: u8 = 0x0A;
const SBS_REMAINING: u8 = 0x0F;
const SBS_FULL_CHARGE: u8 = 0x10;
const SBS_STATUS: u8 = 0x16;
const SBS_CYCLE_COUNT: u8 = 0x17;
const SBS_DESIGN_CAP: u8 = 0x18;
const SBS_CHARGER_STATUS: u8 = 0x13;

/// Discovered EC-SMBus host controller (`ACPI0001`).
#[derive(Clone, Copy, Debug)]
pub(super) struct SbsHost {
    pub path_ec_base: u8,
}

/// Discovers an `ACPI0001` SMBus Host Controller with an `ACPI0002` Smart Battery
/// child (or standalone `ACPI0001` with `_EC`), returning its EC base register.
pub(super) fn discover(aml: &mut Aml) -> Option<SbsHost> {
    if !ec::present() {
        return None;
    }
    let hosts = aml.find_devices(&["ACPI0001"]);
    let has_sbs = !aml.find_devices(&["ACPI0002"]).is_empty();
    if hosts.is_empty() || !has_sbs {
        return None;
    }
    for h in hosts {
        // `_EC` returns a 16-bit integer: high byte = base offset in EC space, low byte = GPE query.
        if let Some(ec_val) = aml.integer(h, "_EC") {
            let base = ((ec_val >> 8) & 0xFF) as u8;
            if base != 0 {
                crate::info!("acpi", "Smart Battery SMBus host at {} (EC base {:#04x})", aml.path(h), base);
                return Some(SbsHost { path_ec_base: base });
            }
        }
    }
    None
}

/// Performs an EC-SMBus Read Word transaction `(addr7, cmd) -> Option<u16>`.
fn smbus_read_word(base: u8, addr7: u8, cmd: u8) -> Option<u16> {
    if !ec::write(base.checked_add(SMB_ADDR)?, addr7 << 1) {
        return None;
    }
    if !ec::write(base.checked_add(SMB_CMD)?, cmd) {
        return None;
    }
    if !ec::write(base.checked_add(SMB_PRTCL)?, PRTCL_READ_WORD) {
        return None;
    }
    let mut sts = 0u8;
    for _ in 0..40 {
        sts = ec::read(base.checked_add(SMB_STS)?)?;
        if sts & STS_DONE != 0 {
            break;
        }
        crate::task::sleep_ms(1);
    }
    if (sts & STS_DONE) == 0 || (sts & STS_ERR_MASK) != 0 {
        return None;
    }
    let lo = ec::read(base.checked_add(SMB_DATA0)?)? as u16;
    let hi = ec::read(base.checked_add(SMB_DATA1)?)? as u16;
    Some(lo | (hi << 8))
}

/// Polls the Smart Battery over EC-SMBus, returning `(Battery, Option<ac_online>)`.
pub(super) fn poll_battery(host: SbsHost) -> Option<(Battery, Option<bool>)> {
    let base = host.path_ec_base;
    let status = smbus_read_word(base, ADDR_BATTERY, SBS_STATUS)?;
    let voltage = smbus_read_word(base, ADDR_BATTERY, SBS_VOLTAGE).map(u32::from);
    let remaining = smbus_read_word(base, ADDR_BATTERY, SBS_REMAINING).map(u32::from);
    let full = smbus_read_word(base, ADDR_BATTERY, SBS_FULL_CHARGE).map(u32::from);
    let design = smbus_read_word(base, ADDR_BATTERY, SBS_DESIGN_CAP).map(u32::from);
    let cycles = smbus_read_word(base, ADDR_BATTERY, SBS_CYCLE_COUNT).filter(|&c| c > 0).map(u32::from);
    let current_signed = smbus_read_word(base, ADDR_BATTERY, SBS_CURRENT).map(|w| w as i16);

    // SBS BatteryStatus bit 6 = discharging; bit 5 = fully charged; bit 4 = fully discharged.
    let mut acpi_state = 0u32;
    if status & (1 << 6) != 0 {
        acpi_state |= 1; // discharging
    } else if current_signed.is_some_and(|c| c > 0) {
        acpi_state |= 2; // charging
    }
    if status & (1 << 4) != 0 {
        acpi_state |= 4; // critical / fully discharged
    }
    let rate = current_signed.map(|c| c.unsigned_abs() as u32);
    // Smart Battery Charger bit 15 = AC_PRESENT.
    let ac = smbus_read_word(base, ADDR_CHARGER, SBS_CHARGER_STATUS).map(|s| s & (1 << 15) != 0);

    Some((
        Battery {
            path: String::from("\\_SB.SBS0"),
            present: true,
            watts: false, // SBS reports in mAh / mA by default
            design,
            full,
            remaining,
            rate,
            voltage,
            cycles,
            model: String::from("Smart Battery"),
            kind: String::from("SBS"),
            vendor: String::from("ACPI"),
            state: acpi_state,
        },
        ac,
    ))
}
