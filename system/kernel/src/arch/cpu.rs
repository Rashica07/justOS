//! Thin wrappers over privileged x86-64 instructions.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

#[inline]
pub fn inb(port: u16) -> u8 {
    let v: u8;
    // SAFETY: port I/O in ring 0 has no memory effects.
    unsafe { asm!("in al, dx", out("al") v, in("dx") port, options(nomem, nostack, preserves_flags)) };
    v
}

#[inline]
pub fn outb(port: u16, v: u8) {
    // SAFETY: see inb.
    unsafe { asm!("out dx, al", in("dx") port, in("al") v, options(nomem, nostack, preserves_flags)) };
}

#[inline]
pub fn inw(port: u16) -> u16 {
    let v: u16;
    // SAFETY: see inb.
    unsafe { asm!("in ax, dx", out("ax") v, in("dx") port, options(nomem, nostack, preserves_flags)) };
    v
}

#[inline]
pub fn outw(port: u16, v: u16) {
    // SAFETY: see inb.
    unsafe { asm!("out dx, ax", in("dx") port, in("ax") v, options(nomem, nostack, preserves_flags)) };
}

#[inline]
pub fn inl(port: u16) -> u32 {
    let v: u32;
    // SAFETY: see inb.
    unsafe { asm!("in eax, dx", out("eax") v, in("dx") port, options(nomem, nostack, preserves_flags)) };
    v
}

#[inline]
pub fn outl(port: u16, v: u32) {
    // SAFETY: see inb.
    unsafe { asm!("out dx, eax", in("dx") port, in("eax") v, options(nomem, nostack, preserves_flags)) };
}

#[inline]
pub fn io_wait() {
    outb(0x80, 0);
}

/// Disables interrupts and returns whether they were enabled.
#[inline]
pub fn irq_save() -> bool {
    let flags: u64;
    // SAFETY: reads RFLAGS and masks interrupts.
    unsafe { asm!("pushfq; pop {}; cli", out(reg) flags, options(nomem)) };
    flags & (1 << 9) != 0
}

#[inline]
pub fn irq_restore(enabled: bool) {
    if enabled {
        // SAFETY: re-enables interrupts that were enabled before irq_save.
        unsafe { asm!("sti", options(nomem, nostack)) };
    }
}

#[inline]
pub fn enable_irq() {
    // SAFETY: ring 0.
    unsafe { asm!("sti", options(nomem, nostack)) };
}

#[inline]
pub fn disable_irq() {
    // SAFETY: ring 0.
    unsafe { asm!("cli", options(nomem, nostack)) };
}

/// Waits for the next interrupt (interrupts must be enabled to wake up).
#[inline]
pub fn halt() {
    // SAFETY: ring 0.
    unsafe { asm!("hlt", options(nomem, nostack)) };
}

/// Atomically enables interrupts and halts: no interrupt can slip in between.
#[inline]
pub fn enable_and_halt() {
    // SAFETY: ring 0.
    unsafe { asm!("sti; hlt", options(nomem, nostack)) };
}

pub fn halt_forever() -> ! {
    loop {
        disable_irq();
        halt();
    }
}

#[inline]
pub fn read_cr2() -> u64 {
    let v: u64;
    // SAFETY: ring 0.
    unsafe { asm!("mov {}, cr2", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

#[inline]
pub fn read_cr3() -> u64 {
    let v: u64;
    // SAFETY: ring 0.
    unsafe { asm!("mov {}, cr3", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// # Safety
/// `pml4` must be a valid top-level page table that maps the running code.
#[inline]
pub unsafe fn write_cr3(pml4: u64) {
    // SAFETY: guaranteed by the caller.
    unsafe { asm!("mov cr3, {}", in(reg) pml4, options(nostack, preserves_flags)) };
}

pub fn read_cr0() -> u64 {
    let v: u64;
    // SAFETY: ring 0.
    unsafe { asm!("mov {}, cr0", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

pub fn read_cr4() -> u64 {
    let v: u64;
    // SAFETY: ring 0.
    unsafe { asm!("mov {}, cr4", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// # Safety
/// The value must keep the kernel's paging and protection working.
pub unsafe fn write_cr4(v: u64) {
    // SAFETY: guaranteed by the caller.
    unsafe { asm!("mov cr4, {}", in(reg) v, options(nostack, preserves_flags)) };
}

/// Writes every modified cache line back to memory and empties the caches
/// (before the processor loses its power).
pub fn wbinvd() {
    // SAFETY: ring 0; only costs time.
    unsafe { asm!("wbinvd", options(nostack, preserves_flags)) };
}

#[inline]
pub fn invlpg(addr: u64) {
    // SAFETY: only drops a TLB entry.
    unsafe { asm!("invlpg [{}]", in(reg) addr, options(nostack, preserves_flags)) };
}

#[inline]
pub fn rdmsr(msr: u32) -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: ring 0; callers only use architectural MSRs.
    unsafe { asm!("rdmsr", in("ecx") msr, out("eax") lo, out("edx") hi, options(nomem, nostack, preserves_flags)) };
    (hi as u64) << 32 | lo as u64
}

/// # Safety
/// Writing an MSR can change how the CPU behaves in any way.
#[inline]
pub unsafe fn wrmsr(msr: u32, v: u64) {
    // SAFETY: guaranteed by the caller.
    unsafe { asm!("wrmsr", in("ecx") msr, in("eax") v as u32, in("edx") (v >> 32) as u32, options(nostack, preserves_flags)) };
}

#[derive(Clone, Copy, Debug)]
pub struct CpuidResult {
    pub eax: u32,
    pub ebx: u32,
    pub ecx: u32,
    pub edx: u32,
}

pub fn cpuid(leaf: u32, sub: u32) -> CpuidResult {
    let r = core::arch::x86_64::__cpuid_count(leaf, sub);
    CpuidResult { eax: r.eax, ebx: r.ebx, ecx: r.ecx, edx: r.edx }
}

static EMULATED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// The hypervisor's signature (CPUID 0x40000000), if there is one:
/// "TCGTCGTCGTCG" under QEMU's emulator, "KVMKVMKVM" under KVM.
pub fn hypervisor(out: &mut [u8; 12]) -> Option<&str> {
    if cpuid(1, 0).ecx & (1 << 31) == 0 {
        return None;
    }
    let r = cpuid(0x4000_0000, 0);
    out[0..4].copy_from_slice(&r.ebx.to_le_bytes());
    out[4..8].copy_from_slice(&r.ecx.to_le_bytes());
    out[8..12].copy_from_slice(&r.edx.to_le_bytes());
    let len = out.iter().position(|&b| b == 0).unwrap_or(12);
    core::str::from_utf8(&out[..len]).ok()
}

/// Notes whether the processor is emulated (QEMU's TCG): there `pause`
/// stops the virtual processor and takes QEMU's global lock, which every
/// other virtual processor needs for its devices and interrupts, so spin
/// loops leave it out ([`relax`]).
pub fn detect_emulation() {
    let mut sig = [0u8; 12];
    let tcg = hypervisor(&mut sig) == Some("TCGTCGTCGTCG");
    EMULATED.store(tcg, core::sync::atomic::Ordering::Relaxed);
}

pub fn emulated() -> bool {
    EMULATED.load(core::sync::atomic::Ordering::Relaxed)
}

/// One turn of a spin loop: `pause` on a real processor, nothing on an
/// emulated one (see [`detect_emulation`]).
#[inline]
pub fn relax() {
    if !emulated() {
        core::hint::spin_loop();
    }
}

/// The hint for MWAIT's deepest idle state, or None without MONITOR and
/// MWAIT: a processor with nothing to do for a long while (stopped for
/// sleep) draws the least power there.
pub fn mwait_hint() -> Option<u32> {
    if cpuid(1, 0).ecx & (1 << 3) == 0 || cpuid(0, 0).eax < 5 {
        return None;
    }
    let leaf = cpuid(5, 0);
    if leaf.ecx & 1 == 0 {
        return Some(0);
    }
    // EDX has four bits per state, from C0 up: how many sub-states it
    // has. The hint names a state by its number minus one (the firmware
    // may still hold the processor to a shallower one).
    let deepest = (1..8u32).rev().find(|n| (leaf.edx >> (4 * n)) & 0xF != 0).unwrap_or(1);
    Some((deepest - 1) << 4)
}

/// Whether an interrupt can end MWAIT while interrupts are off.
pub fn mwait_breaks_on_irq() -> bool {
    mwait_hint().is_some() && cpuid(5, 0).ecx & 0b11 == 0b11
}

/// Watches the cache line of `line`: a write to it ends the next [`mwait`].
#[inline]
pub fn monitor(line: *const u8) {
    // SAFETY: ring 0; MONITOR only arms the watch.
    unsafe { asm!("monitor", in("rax") line, in("ecx") 0u32, in("edx") 0u32, options(nostack, readonly)) };
}

/// Waits in the idle state `hint` until the watched line is written to
/// or, with `irq_break`, an interrupt arrives even with interrupts off.
#[inline]
pub fn mwait(hint: u32, irq_break: bool) {
    // SAFETY: ring 0; MWAIT only waits.
    unsafe { asm!("mwait", in("eax") hint, in("ecx") irq_break as u32, options(nostack, nomem)) };
}

/// With interrupts off: lets the waiting ones run their handlers, then
/// turns interrupts off again.
#[inline]
pub fn let_interrupts_in() {
    // SAFETY: ring 0; STI takes effect after the next instruction.
    unsafe { asm!("sti; nop; cli", options(nomem, nostack)) };
}

/// The CPU brand string ("QEMU Virtual CPU", "Intel(R) Core(TM) ...").
pub fn brand(out: &mut [u8; 48]) -> &str {
    if cpuid(0x8000_0000, 0).eax < 0x8000_0004 {
        return "unknown CPU";
    }
    for i in 0..3 {
        let r = cpuid(0x8000_0002 + i, 0);
        for (j, v) in [r.eax, r.ebx, r.ecx, r.edx].iter().enumerate() {
            out[i as usize * 16 + j * 4..i as usize * 16 + j * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    let len = out.iter().position(|&b| b == 0).unwrap_or(48);
    core::str::from_utf8(&out[..len]).unwrap_or("unknown CPU").trim()
}

/// Whether pages can be marked not executable ([`crate::mem::paging::NO_EXEC`]).
pub fn has_nx() -> bool {
    cpuid(0x8000_0000, 0).eax >= 0x8000_0001 && cpuid(0x8000_0001, 0).edx & (1 << 20) != 0
}

/// Whether ring 0 can be kept from running programs' pages (SMEP).
pub fn has_smep() -> bool {
    cpuid(0, 0).eax >= 7 && cpuid(7, 0).ebx & (1 << 7) != 0
}

/// Turns on what keeps a bug in the kernel from running as code what is
/// only data, or what a program wrote: no-execute pages (EFER.NXE) and SMEP
/// (CR4.SMEP). Every processor, before it loads the kernel's page tables.
pub fn enable_protections() {
    if has_nx() {
        // SAFETY: ring 0; EFER.NXE exists as CPUID said and only gives bit
        // 63 of page table entries its meaning.
        unsafe { wrmsr(0xC000_0080, rdmsr(0xC000_0080) | (1 << 11)) };
    }
    if has_smep() {
        // SAFETY: ring 0; CR4.SMEP exists as CPUID said, and the kernel
        // never runs code from a page mapped for user access.
        unsafe { write_cr4(read_cr4() | (1 << 20)) };
    }
}

/// Enables the SSE unit so SSE/SSE2 instructions work. Programs built for a
/// standard x86-64 target (every Linux or Windows program, and much C code)
/// use them from the first instructions; without this they fault with an
/// invalid opcode. The kernel itself is built soft-float and needs nothing,
/// but turning SSE on is harmless for it.
pub fn enable_sse() {
    let (mut cr0, mut cr4): (u64, u64);
    // SAFETY: ring 0. Clears CR0.EM (no x87 emulation), sets CR0.MP, and sets
    // CR4.OSFXSR | CR4.OSXMMEXCPT so the CPU saves SSE state and reports SSE
    // exceptions as #XF. Also sets CR0.WP: the kernel too faults when it
    // writes to a read-only page, which is how a Linux program's page that
    // still maps a file's shared frame gets copied first.
    unsafe {
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack, preserves_flags));
        cr0 = (cr0 & !(1 << 2)) | (1 << 1) | (1 << 16);
        asm!("mov cr0, {}", in(reg) cr0, options(nomem, nostack, preserves_flags));
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));
        cr4 |= (1 << 9) | (1 << 10);
        asm!("mov cr4, {}", in(reg) cr4, options(nomem, nostack, preserves_flags));
    }
    enable_xsave();
}

// ----------------------------------------------------------------------------
// Programs' floating-point and vector state: FXSAVE, or XSAVE with AVX

/// The state components the kernel turns on when the processor has them:
/// x87 and SSE always; AVX (the upper halves of YMM); AVX-512 (opmasks, the
/// upper halves of ZMM0-15, ZMM16-31) only all three together.
const XFEATURE_X87_SSE: u64 = 0b11;
const XFEATURE_AVX: u64 = 1 << 2;
const XFEATURE_AVX512: u64 = 0b111 << 5;

/// XCR0 as set (0: no XSAVE, the FXSAVE path), the size of a standard-form
/// XSAVE area for it, and whether XSAVEOPT is there.
static XCR0: AtomicU64 = AtomicU64::new(0);
static XSAVE_SIZE: AtomicU32 = AtomicU32::new(512);
static XSAVEOPT: AtomicBool = AtomicBool::new(false);

/// Turns on XSAVE (CR4.OSXSAVE) and, in XCR0, the components above the
/// processor supports: this is what makes AVX usable by programs (CPUID
/// then reports OSXSAVE, and XGETBV the enabled state). Without XSAVE
/// nothing changes and threads keep a 512-byte FXSAVE area. Run on every
/// processor (and after waking from sleep, which clears XCR0); they agree.
fn enable_xsave() {
    if cpuid(1, 0).ecx & (1 << 26) == 0 {
        return;
    }
    let d = cpuid(0xD, 0);
    let supported = d.eax as u64 | (d.edx as u64) << 32;
    let mut xcr0 = XFEATURE_X87_SSE;
    if supported & XFEATURE_AVX != 0 {
        xcr0 |= XFEATURE_AVX;
        if supported & XFEATURE_AVX512 == XFEATURE_AVX512 {
            xcr0 |= XFEATURE_AVX512;
        }
    }
    // SAFETY: ring 0; CR4.OSXSAVE (bit 18) exists as CPUID said, and XCR0
    // gets only supported bits, x87 included, AVX-512 only with AVX.
    unsafe {
        write_cr4(read_cr4() | 1 << 18);
        asm!("xsetbv", in("ecx") 0u32, in("eax") xcr0 as u32, in("edx") (xcr0 >> 32) as u32, options(nomem, nostack, preserves_flags));
    }
    // EBX: the size of the area for the components now in XCR0.
    let size = cpuid(0xD, 0).ebx.max(576);
    XSAVE_SIZE.store(size, Ordering::Relaxed);
    XSAVEOPT.store(cpuid(0xD, 1).eax & 1 != 0, Ordering::Relaxed);
    XCR0.store(xcr0, Ordering::Relaxed);
}

/// The enabled XSAVE components (0: FXSAVE only).
pub fn xcr0() -> u64 {
    XCR0.load(Ordering::Relaxed)
}

/// Bytes of a thread's saved state: the XSAVE area, or 512 for FXSAVE.
pub fn fpu_size() -> usize {
    if xcr0() != 0 { XSAVE_SIZE.load(Ordering::Relaxed) as usize } else { 512 }
}

/// Saves the processor's state into `area` (fpu_size bytes, 64-byte
/// aligned). `opt`: XSAVEOPT may skip what is unchanged since the last
/// XRSTOR from the same area, so only for an area nothing else writes.
///
/// # Safety
/// `area` must be writable for fpu_size bytes and 64-byte aligned.
pub unsafe fn fpu_save(area: *mut u8, opt: bool) {
    // SAFETY: guaranteed by the caller; EDX:EAX all ones asks for every
    // component XCR0 enables.
    unsafe {
        if xcr0() == 0 {
            asm!("fxsave64 [{}]", in(reg) area, options(nostack, preserves_flags));
        } else if opt && XSAVEOPT.load(Ordering::Relaxed) {
            asm!("xsaveopt64 [{}]", in(reg) area, in("eax") u32::MAX, in("edx") u32::MAX, options(nostack, preserves_flags));
        } else {
            asm!("xsave64 [{}]", in(reg) area, in("eax") u32::MAX, in("edx") u32::MAX, options(nostack, preserves_flags));
        }
    }
}

/// Loads the processor's state from `area`.
///
/// # Safety
/// `area` must be a 64-byte aligned image as fpu_save writes it, with a
/// valid MXCSR and (for XSAVE) a header of only enabled components.
pub unsafe fn fpu_restore(area: *const u8) {
    // SAFETY: guaranteed by the caller.
    unsafe {
        if xcr0() == 0 {
            asm!("fxrstor64 [{}]", in(reg) area, options(nostack, preserves_flags));
        } else {
            asm!("xrstor64 [{}]", in(reg) area, in("eax") u32::MAX, in("edx") u32::MAX, options(nostack, preserves_flags));
        }
    }
}

/// A heap buffer for a thread's FPU state, fpu_size bytes, 64-byte aligned.
pub struct FpuArea {
    ptr: *mut u8,
    size: usize,
}

// SAFETY: a plain owned buffer.
unsafe impl Send for FpuArea {}
unsafe impl Sync for FpuArea {}

impl FpuArea {
    /// The initial state: FCW 0x037F, MXCSR 0x1F80, every XSAVE component
    /// in its initial configuration (an all-zero header).
    pub fn new() -> FpuArea {
        let size = fpu_size();
        let layout = alloc::alloc::Layout::from_size_align(size, 64).unwrap();
        // SAFETY: a non-zero size.
        let ptr = unsafe { alloc::alloc::alloc_zeroed(layout) };
        if ptr.is_null() {
            alloc::alloc::handle_alloc_error(layout);
        }
        let mut a = FpuArea { ptr, size };
        let b = a.bytes_mut();
        b[0..2].copy_from_slice(&0x037Fu16.to_le_bytes());
        b[24..28].copy_from_slice(&0x1F80u32.to_le_bytes());
        a
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: our own buffer of `size` bytes.
        unsafe { core::slice::from_raw_parts_mut(self.ptr, self.size) }
    }

    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.ptr
    }

    pub fn as_ptr(&self) -> *const u8 {
        self.ptr
    }
}

impl Drop for FpuArea {
    fn drop(&mut self) {
        let layout = alloc::alloc::Layout::from_size_align(self.size, 64).unwrap();
        // SAFETY: allocated in new with this layout.
        unsafe { alloc::alloc::dealloc(self.ptr, layout) };
    }
}
