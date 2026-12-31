//! PS/2 mouse driver: three-byte packets, plus the wheel when the mouse
//! speaks the IntelliMouse protocol, and the horizontal wheel when it
//! speaks the IntelliMouse Explorer one.

#![no_std]
#![no_main]

mod synaptics;

use justdrv::{port, DeviceInfo, IrqLock, Status, AXIS_WHEEL, AXIS_X, AXIS_Y, E_IO, E_NODEV, INPUT_BUTTON, INPUT_REL, OK};
use core::ffi::c_void;

justdrv::driver! {
    name: "ps2mouse",
    version: "1.3.0",
    probe: probe,
    remove: remove,
}

const DATA: u16 = 0x60;
const STATUS: u16 = 0x64;

struct State {
    device: u32,
    packet: [u8; 6],
    len: usize,
    size: usize,
    /// The fourth byte is the IntelliMouse Explorer's (id 4).
    explorer: bool,
    /// True when the port is a Synaptics TouchPad in 6-byte absolute W-mode.
    synaptics: bool,
    tracker: synaptics::Tracker,
    buttons: u8,
}

static STATE: IrqLock<State> = IrqLock::new(State {
    device: 0,
    packet: [0; 6],
    len: 0,
    size: 3,
    explorer: false,
    synaptics: false,
    tracker: synaptics::Tracker::new(),
    buttons: 0,
});

/// The wheels in an IntelliMouse Explorer's fourth byte: (vertical,
/// horizontal), both as the PS/2 mouse counts them (positive: towards the
/// user, and left). Bits 6 and 7 say which wheel a six-bit count is for
/// (as QEMU and Linux have them); otherwise the low four bits are the
/// vertical wheel.
pub fn explorer_wheels(b: u8) -> (i32, i32) {
    let six = ((b & 0x3F) as i32) - if b & 0x20 != 0 { 64 } else { 0 };
    match b & 0xC0 {
        0x80 => (six, 0),
        0x40 => (0, six),
        _ => (((b & 0x0F) as i32) - if b & 0x08 != 0 { 16 } else { 0 }, 0),
    }
}

fn write_mouse(byte: u8) -> Option<u8> {
    justdrv::wait_until(50, || port::inb(STATUS) & 2 == 0);
    port::outb(STATUS, 0xD4); // next data byte goes to the second port
    justdrv::wait_until(50, || port::inb(STATUS) & 2 == 0);
    port::outb(DATA, byte);
    read_byte(100)
}

/// The next byte from the mouse; the keyboard's meanwhile are dropped.
fn read_byte(timeout_ms: u64) -> Option<u8> {
    let mut got = None;
    justdrv::wait_until(timeout_ms, || {
        let status = port::inb(STATUS);
        if status & 1 != 0 {
            let byte = port::inb(DATA);
            if status & 0x20 != 0 {
                got = Some(byte);
            }
        }
        got.is_some()
    });
    got
}

/// Resets the mouse: a touchpad the firmware left in its own protocol goes
/// back to being a plain mouse. It answers 0xFA, then after its self-test
/// (up to a second or two on touchpads) 0xAA and its id.
fn reset() {
    if write_mouse(0xFF) == Some(0xFA) && read_byte(2500) == Some(0xAA) {
        read_byte(100);
    }
}

fn packet(s: &mut State) {
    if s.synaptics {
        let Some(pkt) = synaptics::decode(&s.packet) else {
            return;
        };
        let out = s.tracker.feed(pkt);
        let dev = s.device;
        if out.dx != 0 {
            justdrv::input_event(dev, INPUT_REL, AXIS_X, out.dx);
        }
        if out.dy != 0 {
            justdrv::input_event(dev, INPUT_REL, AXIS_Y, out.dy);
        }
        if out.wheel != 0 {
            justdrv::input_event(dev, INPUT_REL, AXIS_WHEEL, out.wheel);
        }
        if out.hwheel != 0 {
            justdrv::input_event(dev, INPUT_REL, justdrv::AXIS_HWHEEL, out.hwheel);
        }
        let buttons = out.buttons & 3;
        for (bit, code) in [(1u8, 0u32), (2, 1)] {
            if (buttons ^ s.buttons) & bit != 0 {
                justdrv::input_event(dev, INPUT_BUTTON, code, (buttons & bit != 0) as i32);
            }
        }
        s.buttons = buttons;
        return;
    }
    let p = s.packet;
    if p[0] & 0xC0 != 0 {
        return; // overflow: drop the packet
    }
    let dx = p[1] as i32 - if p[0] & 0x10 != 0 { 256 } else { 0 };
    let dy = p[2] as i32 - if p[0] & 0x20 != 0 { 256 } else { 0 };
    let dev = s.device;
    if dx != 0 {
        justdrv::input_event(dev, INPUT_REL, AXIS_X, dx);
    }
    if dy != 0 {
        justdrv::input_event(dev, INPUT_REL, AXIS_Y, -dy); // PS/2 counts up, screens count down
    }
    if s.size == 4 && s.explorer {
        let (v, h) = explorer_wheels(p[3]);
        if v != 0 {
            justdrv::input_event(dev, INPUT_REL, AXIS_WHEEL, v);
        }
        if h != 0 {
            // Counted to the left; the ABI's horizontal wheel to the right.
            justdrv::input_event(dev, INPUT_REL, justdrv::AXIS_HWHEEL, -h);
        }
    } else if s.size == 4 && p[3] != 0 {
        justdrv::input_event(dev, INPUT_REL, AXIS_WHEEL, (p[3] as i8 as i32).clamp(-8, 7));
    }
    let buttons = p[0] & 7;
    for (bit, code) in [(1u8, 0u32), (2, 1), (4, 2)] {
        if (buttons ^ s.buttons) & bit != 0 {
            justdrv::input_event(dev, INPUT_BUTTON, code, (buttons & bit != 0) as i32);
        }
    }
    s.buttons = buttons;
}

unsafe extern "C" fn irq(_: *mut c_void) {
    for _ in 0..16 {
        let status = port::inb(STATUS);
        if status & 1 == 0 {
            break;
        }
        let byte = port::inb(DATA);
        if status & 0x20 == 0 {
            continue; // keyboard data
        }
        let mut s = STATE.lock();
        if s.synaptics {
            if s.len == 0 && (byte & 0xC8) != 0x80 {
                continue;
            }
            if s.len == 3 && (byte & 0xC8) != 0xC0 {
                s.len = 0;
                continue;
            }
        } else if s.len == 0 && byte & 0x08 == 0 {
            continue; // out of sync: the first byte always has bit 3 set
        }
        let n = s.len;
        s.packet[n] = byte;
        s.len += 1;
        if s.len == s.size {
            s.len = 0;
            packet(&mut s);
        }
    }
}

/// A byte that came before the interrupt was attached holds its line up,
/// and no new edge would ever come: it is read here.
fn drain() {
    // SAFETY: the handler does not use its context.
    unsafe { irq(core::ptr::null_mut()) };
}

/// Sample rates `rates`, then the id the mouse gives.
fn knock(rates: [u8; 3]) -> Option<u8> {
    if rates.iter().all(|&r| write_mouse(0xF3) == Some(0xFA) && write_mouse(r) == Some(0xFA)) && write_mouse(0xF2) == Some(0xFA) {
        read_byte(100)
    } else {
        None
    }
}

/// Sends a Synaptics "sliced" command byte (four 2-bit resolution writes).
fn synaptics_slice(cmd: u8) -> bool {
    if write_mouse(0xE6) != Some(0xFA) {
        return false;
    }
    for shift in [6u8, 4, 2, 0] {
        let arg = (cmd >> shift) & 3;
        if write_mouse(0xE8) != Some(0xFA) || write_mouse(arg) != Some(0xFA) {
            return false;
        }
    }
    true
}

/// Sends a Synaptics information query (`cmd`) and reads the 3-byte status reply.
fn synaptics_query(cmd: u8) -> Option<[u8; 3]> {
    if !synaptics_slice(cmd) || write_mouse(0xE9) != Some(0xFA) {
        return None;
    }
    Some([read_byte(100)?, read_byte(100)?, read_byte(100)?])
}

/// Probes for a Synaptics PS/2 TouchPad and switches it to 6-byte absolute W-mode.
/// Returns `Some(w_mode)` on success.
fn try_synaptics() -> Option<bool> {
    let ident = synaptics_query(0x00)?;
    if ident[1] != 0x47 {
        return None;
    }
    let caps = synaptics_query(0x02).unwrap_or([0, 0, 0]);
    // A pad that passes a pointing stick on (ThinkPads) stays a plain mouse:
    // the stick's packets would have to be unpacked.
    if caps[2] & 0x80 != 0 {
        return None;
    }
    let w_mode = (caps[0] & 0x80) != 0;
    // Mode byte: bit 7 = absolute mode, bit 6 = high rate (80/s), bit 0 = W-mode.
    let mode = 0xC0 | u8::from(w_mode);
    if !synaptics_slice(mode) || write_mouse(0xF3) != Some(0xFA) || write_mouse(20) != Some(0xFA) {
        return None;
    }
    Some(w_mode)
}

/// Defaults, Synaptics absolute mode or IntelliMouse wheels, reporting on.
/// Returns `(packet_size, explorer, synaptics, w_mode)`.
fn setup() -> Option<(usize, bool, bool, bool)> {
    while port::inb(STATUS) & 1 != 0 {
        port::inb(DATA);
    }
    reset();
    if write_mouse(0xF6) != Some(0xFA) {
        return None;
    }
    if let Some(w_mode) = try_synaptics() {
        write_mouse(0xF4); // start reporting
        return Some((6, false, true, w_mode));
    }
    // IntelliMouse detection: sample rates 200, 100, 80, then read the id;
    // then the Explorer's: 200, 200, 80.
    let mut size = 3;
    let mut explorer = false;
    if knock([200, 100, 80]) == Some(3) {
        size = 4;
        explorer = knock([200, 200, 80]) == Some(4);
    }
    write_mouse(0xF4); // start reporting
    Some((size, explorer, false, false))
}

fn probe(dev: &DeviceInfo) -> Status {
    if dev.name() != "ps2-mouse" {
        return E_NODEV;
    }
    let Some((size, explorer, synaptics, w_mode)) = setup() else {
        return E_IO; // no mouse answers on the port
    };
    {
        let mut s = STATE.lock();
        s.device = dev.id;
        s.size = size;
        s.explorer = explorer;
        s.synaptics = synaptics;
        s.tracker.w_mode = w_mode;
        s.tracker.reset();
    }
    let st = justdrv::irq_attach(dev.id, dev.irq, irq, core::ptr::null_mut());
    if st != OK {
        return st;
    }
    drain();
    justdrv::power_hooks(dev.id, core::ptr::null_mut(), None, resume);
    let kind = match (synaptics, w_mode, size, explorer) {
        (true, true, _, _) => ", Synaptics touchpad (two-finger + edge scroll)",
        (true, false, _, _) => ", Synaptics touchpad (edge scroll)",
        (false, _, 4, true) => ", with two wheels",
        (false, _, 4, false) => ", with wheel",
        _ => "",
    };
    justdrv::info!("mouse ready on IRQ {}{kind}", dev.irq);
    OK
}

/// After sleep (the kernel has set up the controller again): the mouse is
/// set up as at the start, with its interrupt off meanwhile so the answers
/// come here.
unsafe extern "C" fn resume(_: *mut c_void) -> Status {
    let device = STATE.lock().device;
    justdrv::irq_detach(device, 12);
    let cfg = setup();
    {
        let mut s = STATE.lock();
        s.len = 0;
        s.tracker.reset();
        if let Some((size, explorer, synaptics, w_mode)) = cfg {
            s.size = size;
            s.explorer = explorer;
            s.synaptics = synaptics;
            s.tracker.w_mode = w_mode;
        }
        if s.buttons != 0 {
            for (bit, code) in [(1u8, 0u32), (2, 1), (4, 2)] {
                if s.buttons & bit != 0 {
                    justdrv::input_event(device, INPUT_BUTTON, code, 0);
                }
            }
            s.buttons = 0;
        }
    }
    justdrv::irq_attach(device, 12, irq, core::ptr::null_mut());
    drain();
    if cfg.is_some() {
        OK
    } else {
        E_IO
    }
}

fn remove(device: u32) {
    write_mouse(0xF5); // stop reporting
    justdrv::irq_detach(device, 12);
}

#[cfg(test)]
mod tests {
    use super::explorer_wheels;

    #[test]
    fn wheels() {
        assert_eq!(explorer_wheels(0x01), (1, 0));
        assert_eq!(explorer_wheels(0x0F), (-1, 0));
        // Buttons 4 and 5 (bits 4 and 5) do not move the wheel.
        assert_eq!(explorer_wheels(0x10), (0, 0));
        assert_eq!(explorer_wheels(0x3F | 0x40), (0, -1));
        assert_eq!(explorer_wheels(0x41), (0, 1));
        assert_eq!(explorer_wheels(0x82), (2, 0));
    }
}
