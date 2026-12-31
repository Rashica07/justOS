//! ACPI Video Extensions screen backlight (`_BCL`, `_BCM`, `_BQC`, ACPI 6.5 B.6).
//!
//! Discovers any ACPI video output device that implements `_BCL` and `_BCM`
//! (standard on Acer, Dell, HP, Lenovo, ASUS, Toshiba and most x86 laptops),
//! maps requested 0..=100% brightness to the nearest firmware-supported level,
//! and handles hardware Fn brightness notifications (`0x86` up, `0x87` down).

use super::aml::{self, Aml};
use crate::sync::IrqLock;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use justaml::{NodeId, ObjectType, Value};

#[derive(Clone)]
struct Backlight {
    node: NodeId,
    /// Sorted, deduplicated brightness levels returned by `_BCL` (0..=100).
    levels: Vec<u8>,
}

static FOUND: IrqLock<Option<Backlight>> = IrqLock::new(None);
static AVAILABLE: AtomicBool = AtomicBool::new(false);
static CURRENT: AtomicU8 = AtomicU8::new(100);
static APPLYING: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicU8 = AtomicU8::new(u8::MAX);

/// Picks the closest level in `levels` (sorted ascending) to `pct`.
fn nearest_level(levels: &[u8], pct: u8) -> u8 {
    if pct == 0 {
        return levels.first().copied().unwrap_or(0);
    }
    levels
        .iter()
        .copied()
        .min_by_key(|&l| l.abs_diff(pct))
        .unwrap_or(pct.min(100))
}

/// Discovers an ACPI `_BCL`/`_BCM` LCD backlight device (called on the AML task at boot).
pub(super) fn discover(aml: &mut Aml) {
    for node in aml.nodes_of(ObjectType::Device) {
        if aml.child(node, "_BCL").is_none() || aml.child(node, "_BCM").is_none() {
            continue;
        }
        let Ok(Some(Value::Package(pkg))) = aml.evaluate_child(node, "_BCL", &[]) else {
            continue;
        };
        // ACPI B.6.2: first two entries are AC and battery defaults; indices 2.. are supported levels.
        let slice = if pkg.len() > 2 { &pkg[2..] } else { &pkg[..] };
        let mut levels: Vec<u8> = slice
            .iter()
            .filter_map(|v| v.as_integer())
            .filter(|&n| n <= 100)
            .map(|n| n as u8)
            .collect();
        levels.sort_unstable();
        levels.dedup();
        if levels.is_empty() {
            continue;
        }
        let cur = aml
            .evaluate_child(node, "_BQC", &[])
            .ok()
            .flatten()
            .and_then(|v| v.as_integer())
            .filter(|&n| n <= 100)
            .map_or(100, |n| n as u8);
        CURRENT.store(cur, Ordering::Relaxed);
        crate::info!(
            "acpi",
            "display backlight at {} ({} levels, current {}%)",
            aml.path(node),
            levels.len(),
            cur
        );
        *FOUND.lock() = Some(Backlight { node, levels });
        AVAILABLE.store(true, Ordering::Release);
        return;
    }
}

/// Whether the firmware exposes a controllable ACPI video backlight.
pub fn available() -> bool {
    AVAILABLE.load(Ordering::Acquire)
}

/// Sets the hardware backlight level (0..=100; 0 dims to minimum / off).
/// Runs asynchronously on the AML task so the GUI loop never stalls.
pub fn set_percent(pct: u8) {
    if !available() {
        return;
    }
    let clamped = pct.min(100);
    PENDING.store(clamped, Ordering::Release);
    if APPLYING.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = crate::task::spawn("acpi-backlight", || {
        loop {
            let want = PENDING.swap(u8::MAX, Ordering::AcqRel);
            if want == u8::MAX {
                APPLYING.store(false, Ordering::Release);
                if PENDING.load(Ordering::Acquire) == u8::MAX || APPLYING.swap(true, Ordering::AcqRel) {
                    break;
                }
                continue;
            }
            let Some(bl) = FOUND.lock().clone() else { break };
            let node = bl.node;
            let target = if want == 0 { 0 } else { nearest_level(&bl.levels, want) };
            let _ = aml::with(1500, move |aml| {
                let _ = aml.evaluate_child(node, "_BCM", &[Value::Integer(u64::from(target))]);
            });
            CURRENT.store(target, Ordering::Relaxed);
        }
    });
}

/// Handles ACPI video brightness hotkeys (`0x86` up, `0x87` down) on the AML task.
pub(super) fn notified(aml: &mut Aml, node: NodeId, code: u64) -> bool {
    let Some(bl) = FOUND.lock().clone() else { return false };
    if bl.node != node || !matches!(code, 0x86 | 0x87) {
        return false;
    }
    let cur = CURRENT.load(Ordering::Relaxed);
    let idx = bl.levels.iter().position(|&l| l >= cur).unwrap_or(bl.levels.len().saturating_sub(1));
    let next_idx = if code == 0x86 {
        (idx + 1).min(bl.levels.len() - 1)
    } else {
        idx.saturating_sub(1)
    };
    let next = bl.levels[next_idx];
    let _ = aml.evaluate_child(bl.node, "_BCM", &[Value::Integer(u64::from(next))]);
    CURRENT.store(next, Ordering::Relaxed);
    crate::gui::set_brightness(u32::from(next).clamp(20, 100));
    true
}
