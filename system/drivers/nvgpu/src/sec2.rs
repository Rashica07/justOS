//! The processor that loads the graphics engine's other processors from
//! GP102 on. It runs NVIDIA's signed program, which takes commands from one
//! queue in its memory and answers in another (nouveau's
//! `nvkm/engine/sec2/gp102.c`, `nvkm/falcon/cmdq.c`, `msgq.c` and `qmgr.c`).

use crate::acr::{word, words};
use crate::regs::Regs;
use alloc::vec::Vec;

/// Addresses from here on are in the memory shared with the driver.
const SHARED: u32 = 0x100_0000;
/// The longest message.
const LONGEST: u32 = 128;
/// Units of the program that commands go to and messages come from.
const REWIND: u8 = 0;
const INIT: u8 = 1;
const UNLOAD: u8 = 6;
const LOADER: u8 = 8;

/// A ring in the processor's memory, with its two registers.
struct Queue {
    at: u32,
    size: u32,
    head: u32,
    tail: u32,
}

pub struct Sec2 {
    base: u32,
    orders: Queue,
    answers: Queue,
    /// Numbers the commands, so that answers can be told apart.
    number: u8,
}

/// The register that opens the memory at `at`, and the offset in it.
fn place(base: u32, at: u32) -> (u32, u32) {
    match at.checked_sub(SHARED) {
        Some(at) => (base + 0xac0, at),
        None => (base + 0x1c0, at),
    }
}

fn read<R: Regs>(r: &R, base: u32, at: u32, bytes: u32) -> Vec<u8> {
    let (port, at) = place(base, at);
    r.wr(port, 1 << 25 | at);
    (0..bytes.div_ceil(4)).flat_map(|_| r.rd(port + 4).to_le_bytes()).collect()
}

fn write<R: Regs>(r: &R, base: u32, at: u32, bytes: &[u8]) {
    let (port, at) = place(base, at);
    r.wr(port, 1 << 24 | at);
    words(bytes).for_each(|v| r.wr(port + 4, v));
}

impl Queue {
    /// Takes the next message, when there is one.
    fn take<R: Regs>(&self, r: &R, base: u32) -> Result<Option<Vec<u8>>, &'static str> {
        const BAD: &str = "the processor for signed programs sends no proper message";
        let (head, mut at) = (r.rd(self.head), r.rd(self.tail));
        if head == at {
            return Ok(None);
        }
        // The writer started again at the beginning.
        if head < at {
            at = self.at;
        }
        let there = head.saturating_sub(at);
        let size = read(r, base, at, 4).get(1).map_or(0, |&n| n as u32);
        if !(4..=LONGEST).contains(&size) || size > there {
            return Err(BAD);
        }
        let message = read(r, base, at, size);
        r.wr(self.tail, at + size.next_multiple_of(4));
        Ok(Some(message))
    }

    /// Adds a command, when there is room.
    fn add<R: Regs>(&self, r: &R, base: u32, command: &[u8]) -> bool {
        let size = command.len().next_multiple_of(4) as u32;
        let (mut at, tail) = (r.rd(self.head), r.rd(self.tail));
        if at >= tail {
            // Four bytes stay for the command that goes back to the start.
            if size > (self.at + self.size).saturating_sub(at + 4) {
                // The start must not catch up with the reader.
                if size + 1 > tail.saturating_sub(self.at) {
                    return false;
                }
                write(r, base, at, &[REWIND, 4, 0, 0]);
                at = self.at;
            }
        } else if size > tail - at - 1 {
            return false;
        }
        write(r, base, at, command);
        r.wr(self.head, at + size);
        true
    }
}

impl Sec2 {
    /// Starts the program that the checking program left on the processor
    /// and waits for the message that tells where the queues are.
    pub fn start<R: Regs>(r: &R, base: u32) -> Result<Sec2, &'static str> {
        const BAD: &str = "the processor for signed programs tells of no queues";
        r.wr(base + 0x14, u32::MAX);
        let alias = r.rd(base + 0x100) & 0x40 != 0;
        r.wr(base + if alias { 0x130 } else { 0x100 }, 2);
        if !r.wait(base + 8, 0x40, 0x40, 2000) {
            return Err("the processor for signed programs does not start its program");
        }
        r.wr(base + 4, 0x40);
        let (head, tail) = (base + 0xa30, base + 0xa34);
        let first = Queue { at: r.rd(tail), size: 0, head, tail };
        let message = first.take(r, base)?.filter(|m| m[0] == INIT && m.get(4) == Some(&0)).ok_or(BAD)?;
        // Offset, size, register and purpose of each queue.
        let queue = |purpose: u8, regs: u32| {
            (0..*message.get(5)? as usize).find_map(|i| {
                let q = message.get(8 + i * 8..16 + i * 8)?;
                let regs = base + regs + q[6] as u32 * 8;
                let size = u16::from_le_bytes([q[4], q[5]]) as u32;
                (q[7] == purpose && q[6] < 8 && size >= 64).then_some(Queue { at: word(q, 0)?, size, head: regs, tail: regs + 4 })
            })
        };
        Ok(Sec2 { base, orders: queue(0, 0xa00).ok_or(BAD)?, answers: queue(1, 0xa30).ok_or(BAD)?, number: 0 })
    }

    fn send<R: Regs>(&mut self, r: &R, unit: u8, body: &[u8]) -> Result<u8, &'static str> {
        self.number = (self.number + 1) % 16;
        let mut command = alloc::vec![unit, 4 + body.len() as u8, 3, self.number];
        command.extend_from_slice(body);
        let start = r.now_ms();
        while !self.orders.add(r, self.base, &command) {
            if r.now_ms().saturating_sub(start) > 2000 {
                return Err("the processor for signed programs takes no commands");
            }
            r.delay_us(10);
        }
        Ok(self.number)
    }

    /// Has the processor `id` reset and loaded with its checked program.
    pub fn load<R: Regs>(&mut self, r: &R, id: u32) -> Result<(), &'static str> {
        let mut body = [0; 12];
        body[8..].copy_from_slice(&id.to_le_bytes());
        let number = self.send(r, LOADER, &body)?;
        let start = r.now_ms();
        loop {
            match self.answers.take(r, self.base)? {
                Some(m) if m[0] == LOADER && m[3] == number => {
                    let good = word(&m, 8) == Some(0) && word(&m, 12) == Some(id);
                    return good.then_some(()).ok_or("NVIDIA's program refuses the graphics engine's");
                }
                Some(_) => {}
                None if r.now_ms().saturating_sub(start) > 1000 => {
                    return Err("the processor for signed programs does not answer");
                }
                None => r.delay_us(10),
            }
        }
    }

    /// Has the program end, before the processor is used for another.
    pub fn stop<R: Regs>(&mut self, r: &R) {
        if self.send(r, UNLOAD, &[]).is_ok() {
            r.wait(self.base + 0x100, 0x10, 0x10, 2000);
        }
    }
}
