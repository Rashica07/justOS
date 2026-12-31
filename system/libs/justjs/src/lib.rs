//! JavaScript for justOS programs (QuickJS, see `build.rs`). The code runs in
//! a sandbox that reaches nothing: no files, no network, no processes.

#![no_std]

extern crate alloc;

use alloc::alloc::{alloc, dealloc, Layout};
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;

/// How long one `eval`, with the promises it settles, may run.
const TIME_MS: u64 = 4000;
const MEMORY: usize = 192 * 1024 * 1024;
/// The stack QuickJS runs on (a program's own is small), and how much of it
/// JavaScript may use.
const STACK: usize = 2 * 1024 * 1024;
const STACK_LIMIT: usize = 1536 * 1024;

extern "C" {
    fn justjs_new(memory_limit: usize, stack_limit: usize) -> *mut c_void;
    fn justjs_eval(js: *mut c_void, source: *const u8, len: usize, ms: u64) -> i32;
    fn justjs_result(js: *const c_void, len: *mut usize) -> *const u8;
    fn justjs_put(js: *mut c_void, name: *const u8, data: *const u8, len: usize) -> i32;
    fn justjs_take(js: *mut c_void, name: *const u8, len: *mut usize) -> *const u8;
    fn justjs_free(js: *mut c_void);
}

// What the C code takes from the program. Each block starts with its size.

const HEADER: usize = 16;

fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size.checked_add(HEADER)?, HEADER).ok()
}

#[no_mangle]
extern "C" fn jh_alloc(size: usize) -> *mut u8 {
    let Some(layout) = layout(size) else { return null_mut() };
    // SAFETY: the layout is never empty.
    let block = unsafe { alloc(layout) };
    if block.is_null() {
        return block;
    }
    // SAFETY: the block holds the header and `size` bytes after it.
    unsafe {
        block.cast::<usize>().write(size);
        block.add(HEADER)
    }
}

/// # Safety
/// `ptr` came from `jh_alloc`.
#[no_mangle]
unsafe extern "C" fn jh_size(ptr: *const u8) -> usize {
    // SAFETY: the size is just before the bytes.
    unsafe { ptr.sub(HEADER).cast::<usize>().read() }
}

/// # Safety
/// `ptr` is null or came from `jh_alloc` and is not used again.
#[no_mangle]
unsafe extern "C" fn jh_free(ptr: *mut u8) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: the block was allocated with this layout.
    unsafe {
        let size = jh_size(ptr);
        if let Some(layout) = layout(size) {
            dealloc(ptr.sub(HEADER), layout);
        }
    }
}

/// # Safety
/// As `jh_free`, unless it returns null.
#[no_mangle]
unsafe extern "C" fn jh_realloc(ptr: *mut u8, size: usize) -> *mut u8 {
    if ptr.is_null() {
        return jh_alloc(size);
    }
    let new = jh_alloc(size);
    if !new.is_null() {
        // SAFETY: both blocks hold at least the smaller size.
        unsafe {
            core::ptr::copy_nonoverlapping(ptr, new, jh_size(ptr).min(size));
            jh_free(ptr);
        }
    }
    new
}

#[no_mangle]
extern "C" fn jh_now_ms() -> u64 {
    // Seconds from 1970 to 2000, where justOS's clock starts.
    (justrt::time::now() + 946_684_800) * 1000 + justrt::time::uptime_ms() % 1000
}

#[no_mangle]
extern "C" fn jh_abort() -> ! {
    panic!("JavaScript engine aborted")
}

/// The thread block musl's code reads through FS: its own address first (the
/// thread itself), the rest zero (the C locale, and the stack canary).
static mut THREAD: [u64; 512] = [0; 512];

fn set_thread_pointer() -> Result<(), String> {
    let block = &raw mut THREAD;
    // SAFETY: a program has one thread, and only C code reads the block.
    unsafe { block.cast::<u64>().write(block as u64) };
    justrt::process::set_fs(block.cast()).map_err(|_| String::from("cannot start JavaScript: no thread pointer"))
}

/// Calls `f(arg)` with the stack pointer at `top`.
///
/// # Safety
/// `top` is the 16-byte aligned end of memory large enough for `f`.
unsafe fn on_stack(top: *mut u8, f: extern "C" fn(*mut c_void), arg: *mut c_void) {
    // SAFETY: r12 is preserved by `f`, so the old stack pointer comes back.
    unsafe {
        core::arch::asm!(
            "mov r12, rsp",
            "mov rsp, {top}",
            "call {f}",
            "mov rsp, r12",
            top = in(reg) top,
            f = in(reg) f,
            in("rdi") arg,
            out("r12") _,
            clobber_abi("C"),
        );
    }
}

pub struct Sandbox {
    js: *mut c_void,
    stack: Vec<u128>,
}

struct Call<'a> {
    js: *mut c_void,
    source: &'a [u8],
    failed: i32,
}

extern "C" fn run(arg: *mut c_void) {
    // SAFETY: `arg` is the `Call` that `eval` passes.
    unsafe {
        let call = &mut *arg.cast::<Call<'_>>();
        call.failed = justjs_eval(call.js, call.source.as_ptr(), call.source.len() - 1, TIME_MS);
    }
}

impl Sandbox {
    pub fn new() -> Result<Sandbox, String> {
        set_thread_pointer()?;
        // SAFETY: a plain constructor.
        let js = unsafe { justjs_new(MEMORY, STACK_LIMIT) };
        if js.is_null() {
            return Err(String::from("cannot start JavaScript: out of memory"));
        }
        Ok(Sandbox { js, stack: alloc::vec![0; STACK / 16] })
    }

    /// Like [`Sandbox::eval`]; what the page asks of the program meanwhile
    /// (`__host`) is asked of `host`.
    pub fn eval_with(&mut self, source: &str, host: &mut Asked<'_>) -> Result<String, String> {
        // SAFETY: only the length of its life changes: it is taken away again
        // before this returns, and nothing unwinds here.
        let host = unsafe { core::mem::transmute::<*mut Asked<'_>, *mut Asked<'static>>(host) };
        // SAFETY: a program has one thread.
        let old = unsafe { core::ptr::replace(&raw mut NEAR, Some(host)) };
        let out = self.eval(source);
        // SAFETY: as above.
        unsafe { NEAR = old };
        out
    }

    /// The value of `source` as text ("" for undefined and null), or the error.
    pub fn eval(&mut self, source: &str) -> Result<String, String> {
        let mut bytes = Vec::with_capacity(source.len() + 1);
        bytes.extend_from_slice(source.as_bytes());
        bytes.push(0);
        let mut call = Call { js: self.js, source: &bytes, failed: 0 };
        let top = self.stack.as_mut_ptr_range().end.cast::<u8>();
        // SAFETY: `top` ends a 16-byte aligned block of STACK bytes, more than
        // the STACK_LIMIT JavaScript may use.
        unsafe { on_stack(top, run, (&raw mut call).cast()) };
        let mut len = 0;
        // SAFETY: the result lives until the next call on `js`.
        let text = unsafe {
            let ptr = justjs_result(self.js, &mut len);
            if ptr.is_null() { &[] } else { core::slice::from_raw_parts(ptr, len) }
        };
        let text = String::from_utf8_lossy(text).into_owned();
        if call.failed != 0 { Err(text) } else { Ok(text) }
    }

    /// Gives the page `data`, a `Uint8Array` in the global `__in`. False when
    /// it has no room for it.
    pub fn put(&mut self, data: &[u8]) -> bool {
        // SAFETY: copied before the call returns.
        unsafe { justjs_put(self.js, c"__in".as_ptr().cast(), data.as_ptr(), data.len()) != 0 }
    }

    /// The bytes the page left in the global `__out`, a `Uint8Array`.
    pub fn take(&mut self) -> &[u8] {
        let mut len = 0;
        // SAFETY: they stay where they are until the page runs again, which
        // borrows this mutably.
        unsafe {
            let ptr = justjs_take(self.js, c"__out".as_ptr().cast(), &mut len);
            if ptr.is_null() { &[] } else { core::slice::from_raw_parts(ptr, len) }
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        // SAFETY: made by `justjs_new`, freed once.
        unsafe { justjs_free(self.js) };
    }
}

/// What the page's side asks of the program at once (`__host`): a number for
/// what, a text; the answer, if there is one.
pub type Host = fn(u32, &str, &[u8]) -> Option<Vec<u8>>;

/// The same, for as long as one [`Sandbox::eval_with`].
pub type Asked<'a> = dyn FnMut(u32, &str, &[u8]) -> Option<Vec<u8>> + 'a;

static mut HOST: Option<Host> = None;
static mut NEAR: Option<*mut Asked<'static>> = None;

pub fn set_host(f: Host) {
    // SAFETY: a program has one thread, and no script runs now.
    unsafe { HOST = Some(f) };
}

/// # Safety
/// `text` is `len` bytes, `data` `size` or null, `out` is writable. The answer is of `jh_alloc`.
#[no_mangle]
unsafe extern "C" fn jh_host(what: i32, text: *const u8, len: usize, data: *const u8, size: usize, out: *mut usize) -> *mut u8 {
    // SAFETY: see above; one thread.
    let (text, host) = unsafe { (core::slice::from_raw_parts(text, len), HOST) };
    let text = String::from_utf8_lossy(text);
    // SAFETY: as above; the page does not run meanwhile.
    let data = if data.is_null() { &[][..] } else { unsafe { core::slice::from_raw_parts(data, size) } };
    // SAFETY: `eval_with` holds it while the page runs; taken away while it
    // is used, so that it is never borrowed twice.
    let near = unsafe { core::ptr::replace(&raw mut NEAR, None) };
    let answer = match near {
        Some(f) => {
            // SAFETY: as above.
            let a = unsafe { (*f)(what as u32, &text, data) };
            // SAFETY: as above.
            unsafe { NEAR = near };
            a
        }
        None => host.and_then(|f| f(what as u32, &text, data)),
    };
    let Some(answer) = answer else { return null_mut() };
    let to = jh_alloc(answer.len().max(1));
    if !to.is_null() {
        // SAFETY: as long as the answer.
        unsafe {
            core::ptr::copy_nonoverlapping(answer.as_ptr(), to, answer.len());
            out.write(answer.len());
        }
    }
    to
}
