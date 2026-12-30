//! UEFI runtime services: the firmware's variables (the boot entries).
//!
//! The UEFI loader hands over the firmware's system table (BootInfo version
//! 2). justOS never calls SetVirtualAddressMap, so the firmware's runtime
//! code expects the addresses it had before the loader left: physical
//! ones. Each call runs, with interrupts off, on a page table of its own
//! that maps the low memory 1:1 (the direct map's tables put at address 0)
//! besides the kernel half, as Linux does with `efi=old_map`.

use crate::arch::cpu;
use crate::mem::{self, paging};
use crate::sync::IrqLock;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

/// The physical address of the firmware's system table, 0: none (BIOS, an
/// older loader).
static SYSTEM_TABLE: AtomicU64 = AtomicU64::new(0);
/// One call at a time: the firmware is not reentrant.
static CALL: IrqLock<()> = IrqLock::new(());

/// The global variables' vendor GUID (Boot####, BootOrder).
pub const GLOBAL: [u8; 16] = [0x61, 0xDF, 0xE4, 0x8B, 0xCA, 0x93, 0xD2, 0x11, 0xAA, 0x0D, 0x00, 0xE0, 0x98, 0x03, 0x2B, 0x8C];

pub const NON_VOLATILE: u32 = 1;
pub const BOOTSERVICE_ACCESS: u32 = 2;
pub const RUNTIME_ACCESS: u32 = 4;

const NOT_FOUND: u64 = (1 << 63) | 14;
const BUFFER_TOO_SMALL: u64 = (1 << 63) | 5;

pub fn init(system_table: u64) {
    SYSTEM_TABLE.store(system_table, Ordering::Relaxed);
}

/// 0 not asked yet, 1 off, 2 on, 3 not known (no UEFI).
static SECURE_BOOT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Whether the firmware enforces Secure Boot (the `SecureBoot` variable);
/// None when started by BIOS. Asked once.
pub fn secure_boot() -> Option<bool> {
    let mut v = SECURE_BOOT.load(Ordering::Relaxed);
    if v == 0 {
        v = match available().then(|| get("SecureBoot", &GLOBAL)).flatten() {
            Some(b) => 1 + (b.first() == Some(&1)) as u8,
            None if available() => 1,
            None => 3,
        };
        SECURE_BOOT.store(v, Ordering::Relaxed);
    }
    match v {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

/// Whether the firmware's variables can be reached (started by UEFI, with
/// a loader that passes the table).
pub fn available() -> bool {
    runtime().is_some()
}

/// The runtime services table (physical address).
fn runtime() -> Option<u64> {
    let st = SYSTEM_TABLE.load(Ordering::Relaxed);
    if st == 0 {
        return None;
    }
    // SAFETY: the system table is in firmware memory the frame allocator
    // never hands out, reachable through the direct map.
    let (sig, rt) = unsafe { (*(mem::phys_to_virt(st) as *const u64), *(mem::phys_to_virt(st + 88) as *const u64)) };
    // "IBI SYST"
    (sig == 0x5453_5953_2049_4249 && rt != 0).then_some(rt)
}

/// Runs `f` with the runtime page table, interrupts off.
fn with_firmware<R>(f: impl FnOnce(u64) -> R) -> Option<R> {
    let rt = runtime()?;
    let _one = CALL.lock();
    let pml4 = paging::new_address_space()?;
    // SAFETY: a fresh table; entry 0 gets the direct map's lower tables, so
    // that virtual address = physical address below the direct map's top.
    unsafe {
        let k = &*(mem::phys_to_virt(paging::kernel_pml4()) as *const [u64; 512]);
        let t = &mut *(mem::phys_to_virt(pml4) as *mut [u64; 512]);
        // The firmware's code runs from here.
        t[0] = k[256] & !paging::NO_EXEC;
    }
    let flags = cpu::irq_save();
    let before = cpu::read_cr3();
    // SAFETY: the new table maps the kernel half like the old one, so this
    // code and its stack stay where they are.
    unsafe { cpu::write_cr3(pml4) };
    let r = f(rt);
    // SAFETY: back to the table that was in use.
    unsafe { cpu::write_cr3(before) };
    cpu::irq_restore(flags);
    mem::frame::free(pml4);
    Some(r)
}

type GetVariable = unsafe extern "efiapi" fn(*const u16, *const [u8; 16], *mut u32, *mut usize, *mut u8) -> u64;
type SetVariable = unsafe extern "efiapi" fn(*const u16, *const [u8; 16], u32, usize, *const u8) -> u64;

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

/// A variable's value (None: there is none, or no firmware).
pub fn get(name: &str, guid: &[u8; 16]) -> Option<Vec<u8>> {
    let n = wide(name);
    let mut buf = vec![0u8; 1024];
    loop {
        let mut size = buf.len();
        let mut attrs = 0u32;
        let status = with_firmware(|rt| {
            // SAFETY: GetVariable is at 72 in the runtime services table;
            // every pointer is to memory of this call, mapped in the kernel
            // half of the firmware's page table.
            unsafe {
                let f: GetVariable = core::mem::transmute(*(rt as *const u64).add(9));
                f(n.as_ptr(), guid, &mut attrs, &mut size, buf.as_mut_ptr())
            }
        })?;
        match status {
            0 => {
                buf.truncate(size);
                return Some(buf);
            }
            BUFFER_TOO_SMALL if size > buf.len() && size <= 1 << 20 => buf.resize(size, 0),
            _ => return None,
        }
    }
}

/// Sets a variable (empty `data`: deletes it).
pub fn set(name: &str, guid: &[u8; 16], attrs: u32, data: &[u8]) -> Result<(), String> {
    let n = wide(name);
    let status = with_firmware(|rt| {
        // SAFETY: SetVariable is at 88; the pointers are to this call's memory.
        unsafe {
            let f: SetVariable = core::mem::transmute(*(rt as *const u64).add(11));
            f(n.as_ptr(), guid, attrs, data.len(), data.as_ptr())
        }
    })
    .ok_or_else(|| String::from("no UEFI runtime services"))?;
    match status {
        0 => Ok(()),
        NOT_FOUND if data.is_empty() => Ok(()),
        s => Err(alloc::format!("the firmware said {:#x}", s & !(1 << 63))),
    }
}

/// The boot entries in the firmware's order: (number, description).
pub fn boot_entries() -> Vec<(u16, String)> {
    let order = get("BootOrder", &GLOBAL).unwrap_or_default();
    order
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .map(|n| (n, get(&alloc::format!("Boot{n:04X}"), &GLOBAL).map(|v| description(&v)).unwrap_or_default()))
        .collect()
}

/// The boot entry of Windows (its boot manager), if the firmware has one:
/// for "Riavvia in Windows" on a computer where justOS sits next to it.
pub fn windows_entry() -> Option<u16> {
    if !available() {
        return None;
    }
    boot_entries().into_iter().find(|(_, d)| d.to_ascii_lowercase().contains("windows")).map(|e| e.0)
}

/// The entry the next start uses, once (BootNext), then the order again.
pub fn set_boot_next(number: u16) -> Result<(), String> {
    if get(&alloc::format!("Boot{number:04X}"), &GLOBAL).is_none() {
        return Err(alloc::format!("there is no boot entry Boot{number:04X}"));
    }
    set("BootNext", &GLOBAL, NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS, &number.to_le_bytes())
}

/// The description of an EFI_LOAD_OPTION.
fn description(opt: &[u8]) -> String {
    let words: Vec<u16> =
        opt.get(6..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&w| w != 0).collect();
    String::from_utf16_lossy(&words)
}

/// An EFI_LOAD_OPTION that starts `path` (backslashes) from the GPT
/// partition `number` (from 1) at `start`, `sectors` long, with GUID
/// `part_guid`.
pub fn load_option(desc: &str, number: u32, start: u64, sectors: u64, part_guid: &[u8; 16], path: &str) -> Vec<u8> {
    let mut dp = Vec::new();
    // Hard drive media device path.
    dp.extend_from_slice(&[4, 1, 42, 0]);
    dp.extend_from_slice(&number.to_le_bytes());
    dp.extend_from_slice(&start.to_le_bytes());
    dp.extend_from_slice(&sectors.to_le_bytes());
    dp.extend_from_slice(part_guid);
    dp.extend_from_slice(&[2, 2]); // GPT, GUID signature
    // File path.
    let file: Vec<u8> = path.encode_utf16().chain([0]).flat_map(|w| w.to_le_bytes()).collect();
    dp.extend_from_slice(&[4, 4]);
    dp.extend_from_slice(&((4 + file.len()) as u16).to_le_bytes());
    dp.extend_from_slice(&file);
    // End.
    dp.extend_from_slice(&[0x7F, 0xFF, 4, 0]);
    let mut opt = Vec::new();
    opt.extend_from_slice(&1u32.to_le_bytes()); // LOAD_OPTION_ACTIVE
    opt.extend_from_slice(&(dp.len() as u16).to_le_bytes());
    opt.extend(desc.encode_utf16().chain([0]).flat_map(|w| w.to_le_bytes()));
    opt.extend_from_slice(&dp);
    opt
}

/// Adds (or replaces) the boot entry called `desc`, last in BootOrder: the
/// first entry (Windows) stays the one that starts by itself. Returns its
/// number.
pub fn add_boot_entry(desc: &str, option: &[u8]) -> Result<u16, String> {
    if !available() {
        return Err(String::from("no UEFI runtime services (started by BIOS?)"));
    }
    let attrs = NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS;
    let entries = boot_entries();
    let number = match entries.iter().find(|(_, d)| d == desc) {
        Some(&(n, _)) => n,
        None => (0..0xFFFFu16).find(|n| get(&alloc::format!("Boot{n:04X}"), &GLOBAL).is_none()).ok_or("no free boot entry")?,
    };
    set(&alloc::format!("Boot{number:04X}"), &GLOBAL, attrs, option)?;
    let mut order: Vec<u16> = entries.iter().map(|e| e.0).filter(|&n| n != number).collect();
    order.push(number);
    let bytes: Vec<u8> = order.iter().flat_map(|n| n.to_le_bytes()).collect();
    set("BootOrder", &GLOBAL, attrs, &bytes)?;
    // Read back.
    if get(&alloc::format!("Boot{number:04X}"), &GLOBAL).as_deref() != Some(option) {
        return Err(String::from("the firmware did not keep the boot entry"));
    }
    Ok(number)
}
