//! A card that answers as the driver expects, for the tests: it shows that
//! the driver agrees with itself and its source, not that a real card does.

use crate::fw::{self, Firmware};
use crate::hw::*;
use crate::reg::*;
use crate::{Io, Mem};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

const BASE: u64 = 0x1_2345_0000;
const MAC: [u8; 6] = [0, 0x21, 0x5c, 1, 2, 3];
const AP: [u8; 6] = [2, 0xaa, 0, 0, 0, 1];

#[derive(Default)]
struct Sim {
    regs: BTreeMap<u32, u32>,
    prph: BTreeMap<u32, u32>,
    ram: Vec<u8>,
    rom: BTreeMap<u32, u16>,
    text: u8,
    data: u8,
    read_pointers: [usize; 20],
    closed: usize,
    commands: Vec<(u8, Vec<u8>)>,
    frames: Vec<(u8, Vec<u8>)>,
    images: Vec<u8>,
    retries: u8,
    mute: bool,
}

impl Sim {
    fn reg(&self, r: u32) -> u32 {
        self.regs.get(&r).copied().unwrap_or(0)
    }
    fn at(&self, phys: u64, len: usize) -> &[u8] {
        let o = (phys - BASE) as usize;
        &self.ram[o..o + len]
    }
    fn notify(&mut self, kind: u8, index: u8, queue: u8, body: &[u8]) {
        let base = u64::from(self.reg(RX_BASE)) << 8;
        let buffer = u64::from(u32::from_le_bytes(self.at(base + self.closed as u64 * 4, 4).try_into().unwrap())) << 8;
        let o = (buffer - BASE) as usize;
        self.ram[o..o + 4].copy_from_slice(&(body.len() as u32 + 4).to_le_bytes());
        self.ram[o + 4..o + 8].copy_from_slice(&[kind, 0, index, queue]);
        self.ram[o + 8..o + 8 + body.len()].copy_from_slice(body);
        self.closed = (self.closed + 1) % 64;
        let s = ((u64::from(self.reg(STATUS_WPTR)) << 4) - BASE) as usize;
        self.ram[s..s + 2].copy_from_slice(&(self.closed as u16).to_le_bytes());
    }
    /// A frame heard on the air.
    fn hear(&mut self, frame: &[u8]) {
        let mut phy = [0u8; 60];
        phy[24..28].copy_from_slice(&(20u32 << 9).to_le_bytes());
        phy[28] = 14;
        phy[30] = 10;
        self.notify(192, 0, 0x80, &phy);
        let mut b = (frame.len() as u32).to_le_bytes().to_vec();
        b.extend(frame);
        b.extend(3u32.to_le_bytes());
        self.notify(193, 0, 0x80, &b);
    }
    fn queue(&mut self, q: usize, to: usize) {
        while self.read_pointers[q] != to {
            let i = self.read_pointers[q];
            self.read_pointers[q] = (i + 1) % 256;
            let ring = u64::from(self.reg(cbbc_queue(q as u32))) << 8;
            let d = self.at(ring + i as u64 * 128, 128).to_vec();
            let mut bytes = Vec::new();
            for s in 0..usize::from(d[3]) {
                let s = &d[4 + s * 6..10 + s * 6];
                let tail = u16::from_le_bytes([s[4], s[5]]);
                let phys = u64::from(u32::from_le_bytes(s[..4].try_into().unwrap())) | u64::from(tail & 0xf) << 32;
                bytes.extend(self.at(phys, usize::from(tail >> 4)));
            }
            assert_eq!((bytes[2], bytes[3]), (i as u8, q as u8));
            if self.mute {
                continue;
            }
            if bytes[0] == 28 {
                let id = bytes[4 + 16];
                let len = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
                let mut frame = bytes[60..].to_vec();
                if u32::from_le_bytes(bytes[8..12].try_into().unwrap()) & 1 << 20 != 0 {
                    frame.drain(26..28);
                }
                assert_eq!(frame.len(), len);
                self.frames.push((id, frame));
                let mut done = [0u8; 40];
                done[0] = 1;
                done[3] = self.retries;
                done[32] = 1;
                self.notify(28, i as u8, q as u8, &done);
            } else {
                self.commands.push((bytes[0], bytes[4..].to_vec()));
                self.notify(bytes[0], i as u8, q as u8, &[0; 4]);
                if bytes[0] == 101 {
                    for code in [17u8, 9, 8, 16, 11] {
                        self.notify(102, 0, 0x80, &[code, 0, 1, 1, code]);
                    }
                    self.notify(103, 0, 0x80, &[]);
                }
            }
        }
    }
}

#[derive(Clone)]
struct Handle(Rc<RefCell<Sim>>);

impl Io for Handle {
    fn read(&self, reg: u32) -> u32 {
        let s = self.0.borrow();
        match reg {
            PRPH_RDATA => s.prph.get(&(s.reg(PRPH_RADDR) & 0xffffff)).copied().unwrap_or(0),
            EEPROM => u32::from(s.rom.get(&(s.reg(EEPROM) >> 2)).copied().unwrap_or(0)) << 16 | 1,
            EEPROM_GP => 1,
            RESET => s.reg(RESET) | MASTER_DISABLED,
            TX_STATUS | RX_STATUS => u32::MAX,
            GP_CNTRL => s.reg(GP_CNTRL) | if s.reg(GP_CNTRL) & INIT_DONE != 0 { CLOCK_READY } else { 0 },
            _ => s.reg(reg),
        }
    }
    fn write(&self, reg: u32, v: u32) {
        let mut s = self.0.borrow_mut();
        match reg {
            INT | FH_INT => {
                let left = s.reg(reg) & !v;
                s.regs.insert(reg, left);
                return;
            }
            PRPH_WDATA => {
                let a = s.reg(PRPH_WADDR) & 0xffffff;
                s.prph.insert(a, v);
            }
            _ => {}
        }
        s.regs.insert(reg, v);
        if reg == tx_config(9) && v & DMA_ENA != 0 {
            let ctrl1 = s.reg(tfbd_ctrl1(9));
            let phys = u64::from(s.reg(tfbd_ctrl0(9))) | u64::from(ctrl1 >> 28) << 32;
            let first = s.at(phys, (ctrl1 & 0xfffffff) as usize)[0];
            if s.reg(sram_addr(9)) == 0 {
                s.text = first;
            } else {
                s.data = first;
            }
            s.regs.insert(FH_INT, 1);
        }
        if reg == RESET && v == 0 {
            let image = s.text;
            s.images.push(image);
            s.closed = 0;
            s.read_pointers = [0; 20];
            let mut ready = [0u8; 32];
            ready[13] = if image == 0x33 { 9 } else { 0 };
            ready[28] = 1;
            s.notify(1, 0, 0x80, &ready);
        }
        if reg == HBUS_TARG_WRPTR {
            s.queue((v >> 8) as usize, (v & 0xff) as usize);
        }
    }
    fn delay_us(&self, _: u32) {}
}

struct Piece(Handle, usize, usize);

impl Mem for Piece {
    fn phys(&self) -> u64 {
        BASE + self.1 as u64
    }
    fn get(&self, off: usize, out: &mut [u8]) {
        assert!(off + out.len() <= self.2);
        out.copy_from_slice(&self.0 .0.borrow().ram[self.1 + off..][..out.len()]);
    }
    fn put(&self, off: usize, data: &[u8]) {
        assert!(off + data.len() <= self.2);
        self.0 .0.borrow_mut().ram[self.1 + off..][..data.len()].copy_from_slice(data);
    }
    fn clear(&self) {
        self.0 .0.borrow_mut().ram[self.1..self.1 + self.2].fill(0);
    }
}

fn card() -> (Card<Handle, Piece>, Handle) {
    let h = Handle(Rc::new(RefCell::new(Sim::default())));
    {
        let mut s = h.0.borrow_mut();
        s.regs.insert(GP_CNTRL, RADIO_ON);
        for i in 0..3 {
            s.rom.insert(0x15 + i as u32, u16::from_le_bytes([MAC[i * 2], MAC[i * 2 + 1]]));
        }
        s.rom.insert(0x66, 0x100);
        s.rom.insert(0x67, 0x200);
        s.rom.insert(0x328, 0x55);
        s.rom.insert(0x329, 0x66);
        for i in 0..11 {
            s.rom.insert(0x104 + i, 0x0f09);
        }
    }
    let piece = |len: usize| {
        let mut s = h.0.borrow_mut();
        let at = s.ram.len();
        s.ram.resize(at + len.next_multiple_of(4096), 0);
        Piece(h.clone(), at, len)
    };
    let mem = Memory {
        rings: piece(RINGS_BYTES),
        sched: piece(SCHED_BYTES),
        rx_ring: piece(RX_RING_BYTES),
        rx: piece(RX_BYTES),
        status: piece(16),
        keep_warm: piece(4096),
        command: piece(BUFFER),
        tx: piece(TX_BYTES),
        firmware: piece(FIRMWARE_BYTES),
    };
    let mut c = Card::new(h.clone(), mem, Firmware::parse(&fw::tests::file()).unwrap(), 0);
    c.read_rom(true).unwrap();
    (c, h)
}

fn management(kind: u8, from: &[u8; 6], to: &[u8; 6], body: &[u8]) -> Vec<u8> {
    let mut f = alloc::vec![kind, 0, 0, 0];
    f.extend(to);
    f.extend(from);
    f.extend(AP);
    f.extend([0, 0]);
    f.extend(body);
    f
}

fn last(h: &Handle, code: u8) -> Vec<u8> {
    h.0.borrow().commands.iter().rev().find(|c| c.0 == code).unwrap().1.clone()
}

#[test]
fn starts() {
    let (mut c, h) = card();
    assert_eq!((c.rom.mac, c.rom.channels.len(), c.rom.crystal), (MAC, 11, 0x660055));
    c.start().unwrap();
    let s = h.0.borrow();
    assert_eq!(s.images, [0x33, 0x11]);
    assert_eq!(s.data, 0x22);
    let results: Vec<u8> = s.commands.iter().filter(|c| c.0 == 176).map(|c| c.1[0]).collect();
    assert_eq!(results, [15, 15, 9, 11, 17, 16]);
}

#[test]
fn the_receiver_is_set_again_while_no_network_is_joined() {
    let (mut c, h) = card();
    c.start().unwrap();
    let sets = |h: &Handle| h.0.borrow().commands.iter().filter(|c| c.0 == 16).count();
    let before = sets(&h);
    for _ in 0..30 {
        c.service(10).unwrap();
    }
    assert_eq!(sets(&h), before + 3);
    c.set_link(Some(Association { bssid: AP, channel: 3, aid: 1 })).unwrap();
    let before = sets(&h);
    for _ in 0..30 {
        c.service(10).unwrap();
    }
    assert_eq!(sets(&h), before);
}

#[test]
fn joins_scans_and_comes_back() {
    let (mut c, h) = card();
    c.start().unwrap();
    c.set_channel(6).unwrap();
    let mut beacon = alloc::vec![0u8; 12];
    beacon[8] = 200;
    h.0.borrow_mut().hear(&management(0x80, &AP, &[0xff; 6], &beacon));
    let got = c.service(10).unwrap();
    assert_eq!((got.len(), got[0].rssi), (1, 14 - 20 - 44));
    // Something for someone else is not passed on.
    h.0.borrow_mut().hear(&management(0x50, &AP, &[4; 6], &beacon));
    assert!(c.service(10).unwrap().is_empty());

    c.send(&management(0xb0, &MAC, &AP, &[0; 6])).unwrap();
    assert_eq!(last(&h, 16)[8..14], AP);
    h.0.borrow_mut().hear(&management(0x80, &AP, &[0xff; 6], &beacon));
    h.0.borrow_mut().hear(&management(0x10, &AP, &MAC, &[1, 0, 0, 0, 7, 0xc0]));
    assert_eq!(c.service(10).unwrap().len(), 2);
    assert_eq!(last(&h, 16)[30], 7);
    assert_eq!(last(&h, 20)[8], 200);

    let commands = h.0.borrow().commands.len();
    c.set_link(Some(Association { bssid: AP, channel: 6, aid: 7 })).unwrap();
    assert_eq!(h.0.borrow().commands.len(), commands);

    let mut data = management(0x88, &MAC, &AP, &[0; 40]);
    data[1] = 1;
    c.send(&data).unwrap();
    assert_eq!(h.0.borrow().frames.last().unwrap(), &(0, data.clone()));

    c.set_channel(1).unwrap();
    assert_eq!((last(&h, 16)[40], last(&h, 16)[30], last(&h, 16)[8]), (1, 0, 0));
    c.set_channel(6).unwrap();
    assert_eq!((last(&h, 16)[40], last(&h, 16)[30]), (6, 7));
    c.set_link(None).unwrap();
    assert_eq!(last(&h, 16)[8..14], [0; 6]);
}

#[test]
fn many_frames_and_a_slower_rate() {
    let (mut c, h) = card();
    c.start().unwrap();
    c.set_link(Some(Association { bssid: AP, channel: 3, aid: 1 })).unwrap();
    let before = c.rate.index();
    h.0.borrow_mut().retries = 3;
    let data = management(0x08, &MAC, &AP, &[5; 100]);
    for _ in 0..600 {
        assert!(c.can_send());
        c.send(&data).unwrap();
        c.service(1).unwrap();
    }
    assert_eq!((h.0.borrow().frames.len(), c.counters.sent), (600, 600));
    c.adjust_rate().unwrap();
    assert_eq!(c.rate.index(), before - 1);
}

#[test]
fn failures_are_reported() {
    let (mut c, h) = card();
    c.start().unwrap();
    h.0.borrow_mut().mute = true;
    let data = management(0x08, &MAC, &AP, &[5; 100]);
    while c.can_send() {
        c.send(&data).unwrap();
    }
    assert_eq!(c.service(4000).unwrap_err().0, "frames are not sent");
    assert_eq!(c.set_channel(3).unwrap_err().1, 16);
    h.0.borrow_mut().mute = false;
    c.stop();
    c.start().unwrap();
    assert!(c.can_send());
    h.0.borrow_mut().regs.insert(INT, INT_SW_ERR);
    assert_eq!(c.service(1).unwrap_err().0, "the firmware stopped");
}

#[test]
fn a_restart_joins_after_the_rest() {
    let (mut c, h) = card();
    c.start().unwrap();
    c.set_link(Some(Association { bssid: AP, channel: 3, aid: 1 })).unwrap();
    c.stop();
    c.forget_calibration();
    h.0.borrow_mut().commands.clear();
    c.start().unwrap();
    let s = h.0.borrow();
    let sensitivity = s.commands.iter().position(|c| c.0 == 168).unwrap();
    let timing = s.commands.iter().position(|c| c.0 == 20).unwrap();
    assert!(sensitivity < timing);
    assert_eq!(last(&h, 16)[30], 1);
}
