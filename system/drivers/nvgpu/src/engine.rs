//! The graphics engine of Kepler, Maxwell and Pascal, offered to
//! programs through the kernel's nouveau interface.
//!
//! The library (`work.rs` and what it uses) knows the hardware. Here are the
//! card as this driver reaches it, the kernel's calls, which only queue work,
//! and the thread that does the work in order. There are no interrupts: the
//! thread looks while jobs run. A job that hangs stops the engine until the
//! next start.

use crate::heads::{self, Io, Memory, REGISTERS, WINDOW_TAKEN};
use crate::Gpu;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use justdrv::{
    AmdgpuMap, Event, GpuDone, Mmio, Mutex, NouveauDesc, NouveauPush, Status, AMDGPU_MAP_NONE, AMDGPU_MAP_SPARSE, AMDGPU_MAP_SYSTEM,
    AMDGPU_MAP_VIDEO, E_INVAL, E_IO, E_NOMEM, OK,
};
use nv_gpu::acr::Files;
use nv_gpu::bus::Gpios;
use nv_gpu::mem::{self, Card, Pool, Ranges, PAGE};
use nv_gpu::regs::{read_vbios, Regs, Vram};
use nv_gpu::vbios::{OutKind, Output};
use nv_gpu::work::{self, Clear, Core, Done as _, Target};
use nv_gpu::{gr, grctx, init, vmm};

/// The driver's part of video memory: page tables, channels, contexts.
const OWN: u64 = 48 << 20;
/// Kept away from both ends of video memory, where firmware has its things.
const ENDS: u64 = 16 << 20;
/// The most buffers in one job.
const PUSHES: usize = 1024;

/// Video memory through the small window in the registers, for the time
/// before the big one is set up.
struct Peek<'a>(&'a Io);

/// The registers and the driver's part of video memory, mapped.
struct Bar {
    io: Io,
    virt: *mut u8,
    from: u64,
}

macro_rules! registers {
    ($name:ty, $io:tt) => {
        impl Regs for $name {
            fn rd(&self, reg: u32) -> u32 {
                self.$io.rd(reg)
            }
            fn wr(&self, reg: u32, value: u32) {
                self.$io.wr(reg, value)
            }
            fn rd8(&self, reg: u32) -> u8 {
                self.$io.rd8(reg)
            }
            fn wr8(&self, reg: u32, value: u8) {
                self.$io.wr8(reg, value)
            }
            fn delay_us(&self, us: u32) {
                self.$io.delay_us(us)
            }
            fn now_ms(&self) -> u64 {
                self.$io.now_ms()
            }
        }
    };
}
registers!(Peek<'_>, 0);
registers!(Bar, io);

impl Card for Peek<'_> {
    fn vrd(&self, at: u64) -> u32 {
        Vram(self.0).read(at)
    }
    fn vwr(&self, at: u64, value: u32) {
        Vram(self.0).write(at, value);
    }
}

impl Bar {
    fn at(&self, at: u64) -> *mut u32 {
        assert!((self.from..self.from + OWN).contains(&at) && at % 4 == 0, "not the driver's video memory");
        // SAFETY: within the mapping, just checked.
        unsafe { self.virt.add((at - self.from) as usize) as *mut u32 }
    }
}

impl Card for Bar {
    fn vrd(&self, at: u64) -> u32 {
        // SAFETY: mapped, aligned video memory.
        unsafe { self.at(at).read_volatile() }
    }
    fn vwr(&self, at: u64, value: u32) {
        // SAFETY: as above.
        unsafe { self.at(at).write_volatile(value) }
    }
}

struct Done(GpuDone, usize);

impl work::Done for Done {
    fn done(self, ok: bool) {
        // SAFETY: the kernel's callback with its cookie, called once.
        unsafe { (self.0)(self.1 as *mut c_void, if ok { 0 } else { 1 }) }
    }
}

/// Work for the driver's thread.
enum Work {
    Map {
        map: AmdgpuMap,
        pages: Vec<u64>,
        done: Done,
    },
    Run {
        channel: u32,
        pushes: Vec<(u64, u32)>,
        done: Done,
    },
    /// Its answer goes to `Engine::opened`.
    Open {
        channel: u32,
        vm: u32,
    },
    Close(u32),
    Destroy(u32),
}

// SAFETY: the pages pointer of a queued map is not used (its list is copied).
unsafe impl Send for Work {}

struct Queue {
    work: VecDeque<Work>,
    /// The address spaces, and the channels with theirs.
    vms: Vec<u32>,
    channels: BTreeMap<u32, u32>,
    next_vm: u32,
}

struct Engine {
    bar: &'static Bar,
    /// The chip runs signed microcode and has the page kinds that came
    /// with it.
    signed: bool,
    queue: Mutex<Queue>,
    wake: Event,
    /// Held by who opens a channel, until the thread has answered.
    opening: Mutex<()>,
    answered: Event,
    opened: AtomicBool,
    /// Free video memory, in pages.
    memory: Mutex<Ranges>,
    window: u64,
    clear: Mutex<Clear>,
    lost: AtomicBool,
}

// SAFETY: registers and video memory are reached with volatile accesses; what
// needs an order is behind the locks or only used by the thread.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

struct Runner {
    e: &'static Engine,
    core: Core<'static, Bar, Done>,
}

impl Runner {
    fn act(&mut self, w: Work) {
        match w {
            Work::Map { map, pages, done } => {
                let to = match map.kind {
                    AMDGPU_MAP_SYSTEM => Target::System(&pages),
                    AMDGPU_MAP_VIDEO => Target::Video(map.video),
                    _ => Target::Nothing,
                };
                let ok = self.core.map(map.vm, map.addr, map.count, &to, map.flags as u32);
                done.done(ok);
            }
            Work::Run { channel, pushes, done } => self.core.run(channel, &pushes, done),
            Work::Open { channel, vm } => {
                let ok = self.core.open(channel, vm);
                self.e.opened.store(ok, Ordering::Release);
                self.e.answered.signal();
            }
            Work::Close(channel) => self.core.close(channel),
            Work::Destroy(vm) => self.core.destroy(vm),
        }
    }

    fn look(&mut self) {
        self.core.poll();
        self.e.lost.store(self.core.lost(), Ordering::Release);
        for note in self.core.notes.drain(..) {
            justdrv::warn!("nvgpu: {note}");
        }
    }

    fn work(&mut self) {
        let mut idle = 0u32;
        loop {
            self.look();
            let next = self.e.queue.lock().work.pop_front();
            if let Some(w) = next {
                self.act(w);
                idle = 0;
            } else if !self.core.busy() {
                self.e.wake.wait(1000);
                idle = 0;
            } else {
                // Short jobs end while it looks; long ones are not worth it.
                idle += 1;
                if idle > 200 {
                    self.e.wake.wait(1);
                }
            }
        }
    }
}

unsafe extern "C" fn thread(ctx: *mut c_void) {
    // SAFETY: ctx is the leaked Runner, given to this thread only.
    unsafe { &mut *(ctx as *mut Runner) }.work();
}

// ----------------------------------------------------------------------------
// The kernel's calls

unsafe fn engine<'a>(ctx: *mut c_void) -> &'a Engine {
    // SAFETY: ctx is the leaked Engine.
    unsafe { &*(ctx as *const Engine) }
}

unsafe extern "C" fn vm_create(ctx: *mut c_void) -> Status {
    // SAFETY: the kernel passes the descriptor's context.
    let e = unsafe { engine(ctx) };
    if e.lost.load(Ordering::Acquire) {
        return E_IO;
    }
    let mut q = e.queue.lock();
    let id = q.next_vm;
    q.next_vm += 1;
    q.vms.push(id);
    id as Status
}

unsafe extern "C" fn vm_destroy(ctx: *mut c_void, vm: u32) {
    // SAFETY: as above.
    let e = unsafe { engine(ctx) };
    let mut q = e.queue.lock();
    if let Some(i) = q.vms.iter().position(|&v| v == vm) {
        q.vms.swap_remove(i);
        q.channels.retain(|_, its| *its != vm);
        q.work.push_back(Work::Destroy(vm));
    }
    drop(q);
    e.wake.signal();
}

unsafe extern "C" fn channel_create(ctx: *mut c_void, vm: u32) -> Status {
    // SAFETY: as above.
    let e = unsafe { engine(ctx) };
    let _one = e.opening.lock();
    let mut q = e.queue.lock();
    if !q.vms.contains(&vm) {
        return E_INVAL;
    }
    let Some(channel) = (1..work::PROGRAMS).find(|id| !q.channels.contains_key(id)) else { return E_NOMEM };
    q.channels.insert(channel, vm);
    q.work.push_back(Work::Open { channel, vm });
    drop(q);
    e.wake.signal();
    e.answered.wait(justdrv::WAIT_FOREVER);
    if !e.opened.load(Ordering::Acquire) {
        e.queue.lock().channels.remove(&channel);
        return if e.lost.load(Ordering::Acquire) { E_IO } else { E_NOMEM };
    }
    channel as Status
}

unsafe extern "C" fn channel_destroy(ctx: *mut c_void, channel: u32) {
    // SAFETY: as above.
    let e = unsafe { engine(ctx) };
    let mut q = e.queue.lock();
    if q.channels.remove(&channel).is_some() {
        q.work.push_back(Work::Close(channel));
    }
    drop(q);
    e.wake.signal();
}

unsafe extern "C" fn mem_alloc(ctx: *mut c_void, bytes: u64, align: u64, visible: bool, offset: *mut u64) -> Status {
    // SAFETY: as above.
    let e = unsafe { engine(ctx) };
    if bytes == 0 || (bytes | align) % PAGE != 0 {
        return E_INVAL;
    }
    if e.lost.load(Ordering::Acquire) {
        return E_IO;
    }
    let end = if visible { e.window / PAGE } else { u64::MAX };
    let Some(at) = e.memory.lock().alloc(bytes / PAGE, (align / PAGE).max(1), end, !visible) else { return E_NOMEM };
    if !e.clear.lock().clear(e.bar, at * PAGE, bytes) {
        // The engine may still write there: the memory is not given back.
        return E_IO;
    }
    // SAFETY: the kernel passes a valid pointer.
    unsafe { *offset = at * PAGE };
    OK
}

unsafe extern "C" fn mem_free(ctx: *mut c_void, offset: u64, bytes: u64) {
    // SAFETY: as above.
    unsafe { engine(ctx) }.memory.lock().free(offset / PAGE, bytes / PAGE);
}

unsafe extern "C" fn vm_map(ctx: *mut c_void, map: *const AmdgpuMap, done: GpuDone, cookie: *mut c_void) -> Status {
    // SAFETY: as above; the map is valid for the call.
    let (e, map) = unsafe { (engine(ctx), *map) };
    if !work::allowed(map.addr, map.count) || map.kind == AMDGPU_MAP_SPARSE || map.kind > AMDGPU_MAP_NONE {
        return E_INVAL;
    }
    if u32::try_from(map.flags).ok().and_then(|k| vmm::kind(k, e.signed)).is_none() {
        return E_INVAL;
    }
    let pages = if map.kind == AMDGPU_MAP_SYSTEM {
        // SAFETY: the kernel passes `count` page addresses for the call.
        unsafe { core::slice::from_raw_parts(map.pages, map.count as usize) }.to_vec()
    } else {
        Vec::new()
    };
    let mut q = e.queue.lock();
    if !q.vms.contains(&map.vm) {
        return E_INVAL;
    }
    q.work.push_back(Work::Map { map, pages, done: Done(done, cookie as usize) });
    drop(q);
    e.wake.signal();
    OK
}

unsafe extern "C" fn submit(
    ctx: *mut c_void,
    channel: u32,
    pushes: *const NouveauPush,
    count: usize,
    done: GpuDone,
    cookie: *mut c_void,
) -> Status {
    // SAFETY: as above.
    let e = unsafe { engine(ctx) };
    if count > PUSHES {
        return E_INVAL;
    }
    if e.lost.load(Ordering::Acquire) {
        return E_IO;
    }
    let mut list = Vec::with_capacity(count);
    for i in 0..count {
        // SAFETY: the list is valid for the call.
        let p = unsafe { *pushes.add(i) };
        // An entry without a length would be a command of its own.
        if p.addr % 4 != 0 || p.addr >= vmm::END || p.bytes & 0x7f_fffc == 0 || p.bytes & 0xff00_0003 != 0 {
            return E_INVAL;
        }
        list.push((p.addr, p.bytes));
    }
    let mut q = e.queue.lock();
    if !q.channels.contains_key(&channel) {
        return E_INVAL;
    }
    q.work.push_back(Work::Run { channel, pushes: list, done: Done(done, cookie as usize) });
    drop(q);
    e.wake.signal();
    OK
}

unsafe extern "C" fn clock(ctx: *mut c_void) -> u64 {
    // SAFETY: as above.
    let io = &unsafe { engine(ctx) }.bar.io;
    let read = |reg: usize| io.rd(reg as u32) as u64;
    loop {
        let (high, low) = (read(nv_gpu::PTIMER_TIME_1), read(nv_gpu::PTIMER_TIME_0));
        if read(nv_gpu::PTIMER_TIME_1) == high {
            return high << 32 | low;
        }
    }
}

// ----------------------------------------------------------------------------

static ANSWERS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_answer(_: *mut c_void, answer: u32) {
    ANSWERS.fetch_add(if answer == 0 { 1 } else { 0x100 }, Ordering::Release);
}

/// Stage 6: a channel in an address space of its own, the way programs' will
/// be: the 3D engine writes to video memory, the copy engine to the
/// computer's memory.
fn test(core: &mut Core<'static, Bar, Done>, bar: &Bar, model: &gr::Model, page: u64) -> Result<(), String> {
    const VIDEO: u64 = 0x1_0000_0000;
    const RAM: u64 = 0x80_0000_0000;
    let out = justdrv::Dma::new(PAGE as usize).ok_or("no memory")?;
    out.write::<u32>(0, 0);
    bar.vfill(page, PAGE, 0);
    // The commands in the first half of the page, the answer in the other.
    let words = work::trial(model, (VIDEO + 0x800, 0x600d_0001), (RAM, 0x600d_0002));
    for (i, &w) in words.iter().enumerate() {
        bar.vwr(page + i as u64 * 4, w);
    }
    let ok = core.open(1, 1) && core.map(1, VIDEO, 1, &Target::Video(page), 0) && core.map(1, RAM, 1, &Target::System(&[out.phys()]), 0);
    if !ok {
        return Err(format!("no channel for the test ({})", core.notes.join("; ")));
    }
    core.run(1, &[(VIDEO, words.len() as u32 * 4)], Done(count_answer, 0));
    let done = justdrv::wait_until(2000, || {
        core.poll();
        ANSWERS.load(Ordering::Acquire) != 0
    });
    let got = (bar.vrd(page + 0x800), out.read::<u32>(0), out.read::<u32>(PAGE as usize - 4));
    if !done || got != (0x600d_0001, 0x600d_0002, 0x600d_0002) {
        // The page stays the card's.
        core::mem::forget(out);
        return Err(format!(
            "the job {} (video memory {:#x}, memory {:#x} and {:#x}; {})",
            if done { "wrote something else" } else { "did not end" },
            got.0,
            got.1,
            got.2,
            core.notes.join("; ")
        ));
    }
    core.destroy(1);
    Ok(())
}

/// The firmware's picture must stay where it is when the window changes, or
/// be replaced by the driver's own first.
fn settle(gpu: &Gpu, io: &Io, busy: &mut Vec<(u64, u64)>) -> Result<(), String> {
    let Some((number, fb)) = gpu.screen else { return Ok(()) };
    if io.rd(0x1704) & 1 << 31 == 0 || !heads::firmware_stands() {
        return Ok(());
    }
    let (at, bytes) = (fb.phys - gpu.window.0, fb.pitch as u64 * fb.height as u64);
    let straight = heads::quiet(|| (0..bytes).step_by(1 << 16).chain([bytes - 1]).all(|i| vmm::shown(&Peek(io), at + i) == Some(at + i)));
    if straight {
        busy.push((at, bytes));
        return Ok(());
    }
    justdrv::display_changed(number);
    if !justdrv::wait_until(5000, || !heads::firmware_stands()) {
        return Err(String::from("the firmware's picture is seen through page tables and could not be replaced"));
    }
    Ok(())
}

/// Stages 5 to 7: starts the graphics engine and offers it to programs.
pub fn start(gpu: &Gpu, memory: Memory) -> Result<(), String> {
    let Some(model) = gr::model(gpu.chip) else {
        justdrv::info!("nvgpu stage 5: the graphics engine of this chip cannot be started yet");
        return Ok(());
    };
    let io = Io(Mmio::map(gpu.regs.0, REGISTERS).ok_or("stage 5 failed: cannot map the registers")?);
    let Memory { size: vram, mut busy } = memory;
    settle(gpu, &io, &mut busy).map_err(|e| format!("stage 5 failed: {e}"))?;
    let window = gpu.window.1.min(vram);
    busy.extend([(0, ENDS), (vram.saturating_sub(ENDS), ENDS)]);
    let shares = mem::share(vram, window, OWN, &busy).ok_or("stage 5 failed: no room for the driver in video memory")?;
    let virt = justdrv::map_framebuffer(gpu.window.0 + shares.own, OWN as usize).ok_or("stage 5 failed: cannot map video memory")?;
    // A page the card reads when it orders its accesses to memory.
    let order = justdrv::Dma::new(PAGE as usize).ok_or("stage 5 failed: no memory")?;
    let bios = heads::quiet(|| read_vbios(&io, gpu.chip)).ok_or("stage 5 failed: no video BIOS")?;
    let gpios = Gpios::new(&bios, gpu.chip);

    let mut pool = Pool { ranges: Ranges::default(), visible: window };
    pool.ranges.free(shares.own / PAGE, OWN / PAGE);
    let from = shares.own;
    let started = heads::quiet(|| {
        // Nothing here listens to interrupts.
        io.wr(0x140, 0);
        if gpu.chip.pascal() {
            io.wr(0x180, u32::MAX);
            io.wr(0x184, u32::MAX);
        }
        io.wr(0x10_0c10, (order.phys() >> 8) as u32);
        let inst = vmm::window(&Peek(&io), &mut pool, window).ok_or("no page tables for the window")?;
        WINDOW_TAKEN.store(true, Ordering::Release);
        if !vmm::open_window(&Peek(&io), inst, model.maxwell) {
            return Err(String::from("the window does not change"));
        }
        // The same page both ways.
        let page = pool.take(&Peek(&io), PAGE).ok_or("no memory for the driver")?;
        let bar: &'static Bar = Box::leak(Box::new(Bar { io, virt, from }));
        bar.vwr(page, 0x600d_0000);
        bar.flush();
        let seen = Peek(&bar.io).vrd(page);
        if seen != 0x600d_0000 {
            return Err(format!("the window shows other memory ({seen:#x})"));
        }
        let script = || {
            let Some(at) = bios.engine_script().filter(|_| model.maxwell && !model.signed()) else { return };
            let out = Output {
                kind: OutKind::Tmds,
                or: 1,
                link: 1,
                heads: 0,
                location: 0,
                extdev: 0,
                i2c: 0xff,
                connector: 0xff,
                dp_bw: 0,
                dp_lanes: 0,
            };
            let kept = bar.rd(0x61_9444);
            if let Err(e) = init::run(&bar.io, gpu.chip, &bios, &gpios, init::Target { out, or: 0, link: 0, head: 0 }, at) {
                justdrv::warn!("nvgpu: the graphics engine's script in the video BIOS: {e}");
            }
            bar.wr(0x61_9444, kept);
        };
        let voltage = if model.maxwell && !gpu.chip.pascal() { bios.engine_voltage() } else { Vec::new() };
        let files = if model.signed() {
            Some(Files::new(gpu.chip, justdrv::firmware).ok_or("NVIDIA's microcode is not among the system's files")?)
        } else {
            None
        };
        let (core, clear) = work::start(bar, gpu.chip, model, pool, vram, files, &voltage, script)?;
        Ok((bar, core, clear, page))
    });
    // The card keeps the address from now on.
    core::mem::forget(order);
    let (bar, mut core, clear, page) = started.map_err(|e: String| format!("stage 5 failed: {e}"))?;
    let units = core.units();
    justdrv::info!(
        "nvgpu stage 5: the graphics engine runs its microcode: {} clusters, {} texture units, {} pixel units",
        units.gpcs,
        units.tpcs,
        units.rops
    );
    test(&mut core, bar, model, page).map_err(|e| format!("stage 6 failed: {e}"))?;
    justdrv::info!("nvgpu stage 6: a channel in its own address space wrote to video memory and to memory");

    let e: &'static Engine = Box::leak(Box::new(Engine {
        bar,
        signed: model.signed(),
        queue: Mutex::new(Queue { work: VecDeque::new(), vms: Vec::new(), channels: BTreeMap::new(), next_vm: 1 }),
        wake: Event::new(),
        opening: Mutex::new(()),
        answered: Event::new(),
        opened: AtomicBool::new(false),
        memory: Mutex::new(shares.ranges),
        window,
        clear: Mutex::new(clear),
        lost: AtomicBool::new(false),
    }));
    let runner = Box::leak(Box::new(Runner { e, core }));
    let pci = justdrv::Pci(gpu.device);
    let desc: &'static NouveauDesc = Box::leak(Box::new(NouveauDesc {
        ctx: e as *const Engine as *mut c_void,
        pci_device: pci.read16(2) as u32,
        pci_revision: pci.read16(8) as u32 & 0xff,
        chipset: gpu.chip.0 as u32,
        gpcs: units.gpcs,
        tpcs: units.tpcs,
        rops: units.rops,
        va_end: vmm::END,
        private_start: grctx::PRIVATE,
        private_end: grctx::PRIVATE_END,
        vram_size: shares.size,
        visible_size: shares.visible,
        visible_phys: gpu.window.0,
        vm_create,
        vm_destroy,
        mem_alloc,
        mem_free,
        vm_map,
        channel_create,
        channel_destroy,
        submit,
        clock,
    }));
    if justdrv::spawn("nvgpu-run", thread, runner as *mut Runner as *mut c_void) < 0 {
        return Err("stage 7 failed: cannot start the submission thread".to_string());
    }
    if justdrv::nouveau_register(gpu.device, desc) < 0 {
        return Err("stage 7 failed: the kernel did not take the GPU".to_string());
    }
    justdrv::info!(
        "nvgpu stage 7: offered to programs (Mesa nouveau): {} MiB of video memory, {} MiB seen by the processor",
        shares.size >> 20,
        shares.visible >> 20
    );
    Ok(())
}
