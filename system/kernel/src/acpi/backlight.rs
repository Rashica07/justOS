//! The screen's backlight through ACPI's video extensions (`_BCL`, `_BCM`,
//! `_BQC`; ACPI 6.5, appendix B.6), for laptops made for Windows 7 and
//! older. Later firmware keeps the methods but leaves the backlight to the
//! graphics driver, and they often do nothing: there the brightness stays
//! the software one.

use super::aml::{self, Aml};
use crate::sync::IrqLock;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use justaml::{NodeId, ObjectType, Value};

/// The output found, and its levels in order.
static FOUND: IrqLock<Option<(NodeId, Vec<u8>)>> = IrqLock::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The level asked for and not set yet (`NONE`: nothing).
static WANTED: AtomicU8 = AtomicU8::new(NONE);
static WORKING: AtomicBool = AtomicBool::new(false);
const NONE: u8 = u8::MAX;

fn nearest(levels: &[u8], pct: u8) -> u8 {
    levels.iter().copied().min_by_key(|l| l.abs_diff(pct)).unwrap_or(pct)
}

fn level(aml: &mut Aml, node: NodeId) -> Option<u8> {
    let v = aml.evaluate_child(node, "_BQC", &[]).ok().flatten()?.as_integer()?;
    u8::try_from(v).ok().filter(|v| *v <= 100)
}

/// Whether the firmware asks for Windows 8 or later: the graphics driver's.
fn modern() -> bool {
    let told = |phys: u64| super::table(phys).is_some_and(|t| t.windows(12).any(|w| w == b"Windows 2012"));
    super::dsdt().is_some_and(told) || super::tables().iter().any(|(sig, at)| sig == b"SSDT" && told(*at))
}

/// Looks for the panel (on the AML task, at start). Only one that says its
/// level too: what is set can then be checked.
pub(super) fn discover(aml: &mut Aml) {
    if modern() {
        return;
    }
    for node in aml.nodes_of(ObjectType::Device) {
        if ["_BCL", "_BCM", "_BQC"].iter().any(|m| aml.child(node, m).is_none()) {
            continue;
        }
        let Ok(Some(Value::Package(list))) = aml.evaluate_child(node, "_BCL", &[]) else { continue };
        // The first two are the levels on mains and on battery.
        let mut levels: Vec<u8> = list.iter().skip(2).filter_map(|v| v.as_integer()).filter(|&n| n <= 100).map(|n| n as u8).collect();
        levels.sort_unstable();
        levels.dedup();
        let Some(now) = level(aml, node).filter(|_| levels.len() > 1) else { continue };
        crate::info!("acpi", "screen backlight: {}, {} levels, now {now}%", aml.path(node), levels.len());
        *FOUND.lock() = Some((node, levels));
        ACTIVE.store(true, Ordering::Release);
        crate::gui::backlight_is(u32::from(now));
        return;
    }
}

/// The backlight follows [`set`]: the picture is not dimmed too.
pub fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

/// Sets the backlight to the level nearest to `pct`, in a thread of its own
/// (the firmware may take long). If the level read back is not that one,
/// the brightness goes back to the software one.
pub fn set(pct: u8) {
    if !active() {
        return;
    }
    WANTED.store(pct.min(100), Ordering::Release);
    if WORKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let started = crate::task::spawn("acpi-backlight", || loop {
        let want = WANTED.swap(NONE, Ordering::AcqRel);
        if want == NONE {
            WORKING.store(false, Ordering::Release);
            if WANTED.load(Ordering::Acquire) == NONE || WORKING.swap(true, Ordering::AcqRel) {
                return;
            }
            continue;
        }
        let Some((node, levels)) = FOUND.lock().clone() else { continue };
        let to = nearest(&levels, want);
        let read = aml::with(2000, move |aml| {
            let _ = aml.evaluate_child(node, "_BCM", &[Value::Integer(u64::from(to))]);
            level(aml, node)
        });
        if read != Some(Some(to)) {
            crate::warn!("acpi", "screen backlight: asked for {to}%, got {read:?}: software brightness");
            ACTIVE.store(false, Ordering::Release);
            crate::gui::restyle();
        }
    });
    if started.is_none() {
        WORKING.store(false, Ordering::Release);
    }
}

/// The brightness keys, where the firmware leaves them to the system (0x86
/// up, 0x87 down).
pub(super) fn notified(node: NodeId, code: u64) -> bool {
    if !active() || !matches!(code, 0x86 | 0x87) {
        return false;
    }
    let Some((_, levels)) = FOUND.lock().clone().filter(|f| f.0 == node) else { return false };
    let now = nearest(&levels, crate::gui::brightness() as u8);
    let next = if code == 0x86 { levels.iter().find(|l| **l > now) } else { levels.iter().rev().find(|l| **l < now) };
    if let Some(l) = next {
        crate::gui::set_brightness(u32::from(*l));
    }
    true
}
