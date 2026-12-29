//! The terminals open at once (the Terminal window's tabs). The first one
//! is the system's console, there since boot; the others are made when a
//! tab is opened, each with its cells, its keys, its shell and the program
//! in front of it. A thread or a program belongs to the terminal it was
//! started from, and what it prints goes there.

use super::{Headless, Screen, Terminal, BLANK, HEADLESS_COLS, HEADLESS_ROWS};
use crate::sync::IrqLock;
use crate::task;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// How many terminals can be open.
pub const MAX: usize = 8;
/// The terminal of programs whose tab was closed: nothing shows them.
const NOWHERE: usize = 255;

/// The terminals with a tab.
static OPEN: [AtomicBool; MAX] = [const { AtomicBool::new(false) }; MAX];
/// The threads of the other terminals' shells (0: none).
static SHELLS: [AtomicU32; MAX] = [const { AtomicU32::new(0) }; MAX];
/// Shells told to end.
static CLOSING: [AtomicBool; MAX] = [const { AtomicBool::new(false) }; MAX];
/// The terminal that takes the keys typed in the interface.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
/// Another terminal was opened since boot: until then all is the first's.
static MANY: AtomicBool = AtomicBool::new(false);
/// The programs of the other terminals.
static PROGRAMS: IrqLock<BTreeMap<u32, usize>> = IrqLock::new(BTreeMap::new());
/// The other terminals' cells.
static TERMS: IrqLock<[Option<Box<Terminal>>; MAX]> = IrqLock::new([const { None }; MAX]);

#[derive(Clone, Default)]
struct Label {
    /// The shell's folder.
    cwd: String,
    /// The command it runs now.
    running: Option<String>,
}

static LABELS: IrqLock<[Option<Label>; MAX]> = IrqLock::new([const { None }; MAX]);
/// Bumped when a terminal opens, closes or changes its name.
static CHANGES: AtomicU64 = AtomicU64::new(0);

fn changed() {
    CHANGES.fetch_add(1, Ordering::Release);
    crate::dev::input::wake_gui_soon();
}

pub fn changes() -> u64 {
    CHANGES.load(Ordering::Acquire)
}

/// The terminal program `pid` belongs to.
pub fn of(pid: u32) -> usize {
    if !MANY.load(Ordering::Acquire) {
        return 0;
    }
    PROGRAMS.lock().get(&pid).copied().unwrap_or(0)
}

/// The terminal of the running thread.
pub fn here() -> usize {
    if !MANY.load(Ordering::Acquire) {
        return 0;
    }
    match task::current_pid() {
        0 => {
            let me = task::current_tid();
            SHELLS.iter().position(|s| s.load(Ordering::Acquire) == me).unwrap_or(0)
        }
        pid => of(pid),
    }
}

/// A program the running thread makes: it belongs to the same terminal.
pub fn inherit(child: u32) {
    let t = here();
    if t != 0 {
        PROGRAMS.lock().insert(child, t);
    }
}

/// Program `pid` ended.
pub fn forget(pid: u32) {
    if MANY.load(Ordering::Acquire) {
        PROGRAMS.lock().remove(&pid);
    }
}

/// Runs `f` on the cells of terminal `t`, if it is there.
pub(super) fn with<T>(t: usize, f: impl FnOnce(&mut Terminal) -> T) -> Option<T> {
    if t == 0 {
        return Some(f(&mut super::TERM.lock()));
    }
    TERMS.lock().get_mut(t)?.as_mut().map(|x| f(x))
}

/// The terminals with a tab, in order (one at least).
pub fn list() -> Vec<usize> {
    let mut l: Vec<usize> = (0..MAX).filter(|&t| OPEN[t].load(Ordering::Acquire)).collect();
    if l.is_empty() {
        OPEN[0].store(true, Ordering::Release);
        l.push(0);
    }
    l
}

pub fn active() -> usize {
    ACTIVE.load(Ordering::Acquire)
}

pub fn set_active(t: usize) {
    ACTIVE.store(t, Ordering::Release);
}

/// Terminal `t` was closed: its shell ends as soon as it can.
pub fn closing(t: usize) -> bool {
    CLOSING.get(t).is_none_or(|c| c.load(Ordering::Acquire))
}

/// A tab's name: the program it runs, or the folder its shell is in.
pub fn name(t: usize) -> String {
    let l = LABELS.lock();
    match l.get(t).and_then(Option::as_ref) {
        Some(Label { running: Some(r), .. }) => r.clone(),
        Some(Label { cwd, .. }) => match cwd.trim_end_matches('/').rsplit('/').next() {
            Some(last) if !last.is_empty() => String::from(last),
            _ => cwd.clone(),
        },
        None => String::from("Terminale"),
    }
}

/// Is a command running in it?
pub fn busy(t: usize) -> bool {
    LABELS.lock().get(t).and_then(Option::as_ref).is_some_and(|l| l.running.is_some())
}

/// The shell of this terminal is in `cwd` and runs `running`.
pub fn set_label(cwd: String, running: Option<String>) {
    let t = here();
    if t < MAX {
        LABELS.lock()[t] = Some(Label { cwd, running });
        changed();
    }
}

/// Opens another terminal, its shell in the folder of `from`'s. None when
/// there are already [`MAX`].
pub fn open(from: usize) -> Option<usize> {
    let t = (0..MAX).find(|&t| !OPEN[t].load(Ordering::Acquire) && SHELLS[t].load(Ordering::Acquire) == 0)?;
    if t != 0 {
        let cwd = LABELS.lock().get(from).and_then(Option::as_ref).map(|l| l.cwd.clone()).unwrap_or_default();
        let mut term = Box::new(Terminal::empty());
        term.cols = HEADLESS_COLS;
        term.rows = HEADLESS_ROWS;
        term.cells = alloc::vec![BLANK; HEADLESS_COLS * HEADLESS_ROWS];
        term.reset_scrollback();
        term.surface = Some(Screen::Headless(Headless { cols: HEADLESS_COLS, rows: HEADLESS_ROWS }));
        term.cursor = true;
        TERMS.lock()[t] = Some(term);
        LABELS.lock()[t] = Some(Label { cwd: cwd.clone(), running: None });
        crate::dev::input::clear_keys(t);
        crate::linux::tty::forget(t);
        MANY.store(true, Ordering::Release);
        let shell = task::spawn_big("shell", 256 << 10, move || {
            SHELLS[t].store(task::current_tid(), Ordering::Release);
            crate::shell::run_tab(t, &cwd);
            ended(t);
        });
        let Some(tid) = shell else {
            TERMS.lock()[t] = None;
            return None;
        };
        // The thread says it too: whoever comes first (it may even have
        // ended already, but only a closed tab's does).
        let _ = SHELLS[t].compare_exchange(0, tid, Ordering::AcqRel, Ordering::Acquire);
    }
    OPEN[t].store(true, Ordering::Release);
    changed();
    Some(t)
}

/// Closes a terminal: what runs in it stops. The first one's shell stays
/// (it is the system's console) and comes back clean with the next tab.
pub fn close(t: usize) {
    if t >= MAX || !OPEN[t].swap(false, Ordering::AcqRel) {
        return;
    }
    if t != 0 {
        CLOSING[t].store(true, Ordering::Release);
    }
    crate::shell::kill_jobs(t);
    crate::user::kill_foreground(t);
    if t == 0 {
        crate::dev::input::clear_keys(0);
        for c in ['c', 'l'] {
            crate::dev::input::type_key(0, c, true);
        }
    } else {
        crate::dev::input::wake_readers();
    }
    changed();
}

/// The shell of `t` ended: its place is free again.
fn ended(t: usize) {
    PROGRAMS.lock().values_mut().filter(|x| **x == t).for_each(|x| *x = NOWHERE);
    let old = TERMS.lock()[t].take();
    drop(old);
    LABELS.lock()[t] = None;
    CLOSING[t].store(false, Ordering::Release);
    SHELLS[t].store(0, Ordering::Release);
    changed();
}
