//! The connection manager against routers made of registers, which answer
//! as the specification says and carry packets as they were programmed.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use crate::packet::{ERROR, EVENT, NOTIFY_ACK, READ, WRITE};
use crate::router::*;
use crate::*;

// Where the fake keeps its capabilities.
const TIME: usize = 0x40;
const PLUG: usize = 0x30;
const VENDOR_TIME: usize = 0x70;
const LC: usize = 0x90;
const PHY: usize = 0x10;
const PORT_TIME: usize = 0x14;
const PORT_USB4: usize = 0x20;
const ADAPTER: usize = 0x10;

/// Start of an adapter's capability, in the word that also enables it.
const HEAD: u32 = 4 << 8;

const HBR3X4: u32 = 3 << 8 | 2 << 12;

/// USB 3, AUX, video, PCI Express, host to host.
const TABLE: [u32; 5] = [1 | 20 << 16, 2 | 1 << 16, 3 | 18 << 16, 4 | 10 << 16, 5 | 8 << 16];

struct FakeRouter {
    upstream: usize,
    usb4: bool,
    regs: Vec<u32>,
    ports: Vec<Vec<u32>>,
    hops: Vec<Vec<u32>>,
    /// DisplayPort inputs taken, by number.
    taken: Vec<u32>,
    ops: Vec<(u32, u32)>,
    /// Buffers it asks for, and how that request ends.
    table: [u32; 5],
    table_status: u32,
}

impl FakeRouter {
    fn new(id: u32, usb4: bool, upstream: usize, kinds: &[u32]) -> Self {
        let mut regs = vec![0; 0x800];
        regs[0] = id;
        regs[1] = PLUG as u32 | (kinds.len() as u32) << 14 | 5 << 8;
        regs[4] = if usb4 { 0x20 << 24 } else { 0x10 << 24 };
        regs[PLUG] = TIME as u32 | 5 << 8 | 1 << 16 | 8 << 24;
        regs[PLUG + 1] = 0x7c;
        regs[TIME] = VENDOR_TIME as u32 | 3 << 8 | 1 << 30;
        regs[VENDOR_TIME] = LC as u32 | 5 << 8 | 3 << 16 | 8 << 24;
        // The long form, last in the list.
        regs[LC] = 0x33 | 5 << 8 | 6 << 16;
        regs[LC + 1] = 0xffff;
        regs[LC + 2] = 0x10 << 8 | 0x100 << 16;
        let mut ports = vec![vec![0; 64]];
        let mut lanes = 0;
        for &kind in kinds {
            let mut p = vec![0; 64];
            p[1] = PHY as u32;
            p[2] = kind | 0x5a << 24;
            p[4] = 60 << 20;
            p[5] = 12 | 12 << 11;
            if kind == LANE {
                lanes += 1;
                p[PHY] = PORT_TIME as u32 | 1 << 8 | 3 << 20;
                p[PHY + 1] = 1 << 4 | 4 << 16 | 1 << 20 | 7 << 26;
                p[PORT_TIME] = 3 << 8;
                p[PORT_TIME + 3] = 1 << 29;
                if usb4 && lanes % 2 == 1 {
                    p[PORT_TIME] |= PORT_USB4 as u32;
                    p[PORT_USB4] = 6 << 8;
                    p[PORT_USB4 + 18] = 1 << 8;
                }
            } else {
                p[ADAPTER] = HEAD;
                if kind == DP_IN || kind == DP_OUT {
                    p[ADAPTER + 4] = HBR3X4;
                } else {
                    p[ADAPTER + 4] = 1 << 12;
                }
            }
            ports.push(p);
        }
        let hops = ports.iter().map(|_| vec![0; 26]).collect::<Vec<Vec<u32>>>();
        let mut r = FakeRouter { upstream, usb4, regs, ports, hops, taken: Vec::new(), ops: Vec::new(), table: TABLE, table_status: 0 };
        for h in &mut r.hops {
            h[0] = 2 << 17 | 1 << 31;
        }
        r
    }

    fn operation(&mut self, op: u32) -> u32 {
        let meta = self.regs[25];
        self.ops.push((op, meta));
        match op {
            0x33 => {
                self.regs[25] = 5;
                self.regs[9..14].copy_from_slice(&self.table);
                self.table_status
            }
            0x10 => self.taken.contains(&meta) as u32,
            0x11 if self.taken.contains(&meta) => 1,
            0x11 => {
                self.taken.push(meta);
                0
            }
            0x12 => {
                self.taken.retain(|&x| x != meta);
                0
            }
            _ => 1 << 6, // not known: bit 30 of the register
        }
    }
}

#[derive(Default)]
struct Fabric {
    routers: BTreeMap<u64, FakeRouter>,
    /// Both ways: router and adapter to router and adapter.
    links: Vec<((u64, usize), (u64, usize))>,
    replies: VecDeque<(u8, Vec<u32>)>,
    acks: Vec<Vec<u32>>,
    now: Cell<u64>,
    log: RefCell<Vec<String>>,
    /// Answers to swallow.
    lose: u32,
    /// Lane that is still training, and until when.
    training: Option<((u64, usize), u64)>,
    requests: u32,
}

impl Fabric {
    fn link(&mut self, a: (u64, usize), b: (u64, usize)) {
        self.links.push((a, b));
        self.links.push((b, a));
        for (r, p) in [a, b, (a.0, a.1 + 1), (b.0, b.1 + 1)] {
            let lane = &mut self.routers.get_mut(&r).unwrap().ports[p];
            lane[PHY + 1] = lane[PHY + 1] & !(0xf << 26) | 2 << 26;
        }
        let r = self.routers.get_mut(&a.0).unwrap();
        if r.usb4 {
            r.ports[a.1][4] |= 1 << 31;
        }
    }

    fn unlink(&mut self, a: (u64, usize)) {
        let b = self.peer(a).unwrap();
        self.links.retain(|&(x, y)| x != a && y != a);
        self.routers.remove(&b.0);
        for p in [a.1, a.1 + 1] {
            self.routers.get_mut(&a.0).unwrap().ports[p][PHY + 1] = 1 << 4 | 4 << 16 | 1 << 20 | 7 << 26;
        }
    }

    fn peer(&self, a: (u64, usize)) -> Option<(u64, usize)> {
        self.links.iter().find(|l| l.0 == a).map(|l| l.1)
    }

    /// What a request to a router runs into on its way.
    fn reach(&self, route: u64) -> Result<(), u32> {
        let mut at = 0;
        let mut depth = 0;
        while at != route {
            let port = port_at(route, depth) as usize;
            let next = self.peer((at, port)).ok_or(0u32)?;
            if self.routers[&at].ports[port][4] >> 31 != 0 {
                return Err(15);
            }
            at = next.0;
            depth += 1;
        }
        self.routers.get(&route).map(|_| ()).ok_or(0)
    }

    fn wrote_port(&mut self, route: u64, port: usize, reg: usize) {
        let peer = self.peer((route, port));
        let r = self.routers.get_mut(&route).unwrap();
        let p = &mut r.ports[port];
        let kind = p[2] & 0xff_ffff;
        if kind == DP_OUT && reg == ADAPTER + 6 {
            p[reg] &= !(1 << 25);
        }
        if kind == USB3_DOWN && reg == ADAPTER + 2 {
            p[ADAPTER + 1] = p[ADAPTER + 1] & !(1 << 31) | p[reg] & 1 << 31;
        }
        if kind == LANE && reg == PORT_USB4 + 19 && p[reg] & 1 != 0 {
            p[4] &= !0x3ff;
        }
        if kind == LANE && reg == PHY + 1 && p[reg] & 1 << 15 != 0 {
            p[reg] &= !(1 << 15);
            let Some(peer) = peer else { return };
            let ends = [(route, port), (route, port + 1), peer, (peer.0, peer.1 + 1)];
            let ready = ends.iter().all(|e| self.routers[&e.0].ports[e.1][PHY + 1] >> 4 & 3 == 3);
            assert!(ready, "lanes joined before all of them were told");
            for e in ends {
                let p = &mut self.routers.get_mut(&e.0).unwrap().ports[e.1];
                p[PHY + 1] = p[PHY + 1] & !(0x3f << 20) | 2 << 20;
                // The buffers of the second go to the first.
                p[4] = p[4] & !(0x3ff << 20) | 120 << 20;
            }
        }
    }

    fn wrote_router(&mut self, route: u64, reg: usize) {
        let r = self.routers.get_mut(&route).unwrap();
        match reg {
            5 => r.regs[6] = 1 << 24 | (r.regs[5] >> 31) << 25,
            26 if r.regs[26] >> 31 != 0 => {
                let status = r.operation(r.regs[26] & 0xffff);
                r.regs[26] = r.regs[26] & 0xffff | status << 24;
            }
            _ if reg == TIME + 25 && r.regs[reg] == 0 => r.regs[TIME + 24] = 0,
            _ => {}
        }
    }

    fn answer(&mut self, kind: u8, words: &[u32]) -> Result<Vec<u32>, u32> {
        let route = route_of(words);
        if let Some(((r, p), until)) = self.training {
            let state = if self.now.get() < until { 1 } else { 2 };
            let v = &mut self.routers.get_mut(&r).unwrap().ports[p][PHY + 1];
            *v = *v & !(0xf << 26) | state << 26;
        }
        self.reach(route)?;
        let a = words[2];
        let (at, len) = ((a & 0x1fff) as usize, (a >> 13 & 0x3f) as usize);
        let (port, space) = ((a >> 19 & 0x3f) as usize, a >> 25 & 3);
        let r = self.routers.get_mut(&route).unwrap();
        let mut head = a;
        let regs = match space {
            2 => {
                head |= (r.upstream as u32) << 19;
                &mut r.regs
            }
            _ if port >= r.ports.len() => return Err(4),
            _ if r.ports[port][2] & 0xff_ffff == 0 => return Err(2),
            1 => &mut r.ports[port],
            _ => &mut r.hops[port],
        };
        let regs = regs.get_mut(at..at + len).ok_or(2u32)?;
        let mut out = vec![words[0] | 1 << 31, words[1], head];
        if kind == READ {
            out.extend_from_slice(regs);
            return Ok(out);
        }
        regs.copy_from_slice(&words[3..]);
        for reg in at..at + len {
            match space {
                1 => self.wrote_port(route, port, reg),
                2 => self.wrote_router(route, reg),
                _ => {}
            }
        }
        Ok(out)
    }

    /// Follows a packet from where it comes in; where it ends.
    fn trace(&self, route: u64, port: usize, hop: usize) -> Option<(u64, usize, usize)> {
        let (mut at, mut hop) = ((route, port), hop);
        for _ in 0..20 {
            let word = self.routers.get(&at.0)?.hops[at.1][hop * 2];
            if word >> 31 == 0 {
                return None;
            }
            let out = (word >> 11 & 0x3f) as usize;
            hop = (word & 0x7ff) as usize;
            match self.peer((at.0, out)) {
                Some(next) => at = next,
                None => return Some((at.0, out, hop)),
            }
        }
        None
    }
}

impl Link for Fabric {
    fn send(&mut self, kind: u8, words: &[u32]) {
        if kind != READ && kind != WRITE {
            assert!(kind == ERROR || kind == NOTIFY_ACK);
            self.acks.push(words.to_vec());
            return;
        }
        self.requests += 1;
        let reply = match self.answer(kind, words) {
            Ok(w) => (kind, w),
            Err(code) => (ERROR, vec![words[0] | 1 << 31, words[1], code]),
        };
        if self.lose > 0 {
            self.lose -= 1;
            return;
        }
        self.replies.push_back(reply);
    }
    fn receive(&mut self) -> Option<(u8, Vec<u32>)> {
        self.replies.pop_front()
    }
    fn now_ms(&self) -> u64 {
        self.now.get()
    }
    fn sleep_ms(&self, ms: u64) {
        self.now.set(self.now.get() + ms);
    }
    fn relax(&self) {
        self.sleep_ms(1);
    }
    fn log(&self, line: core::fmt::Arguments<'_>) {
        self.log.borrow_mut().push(line.to_string());
    }
}

const HOST: [u32; 9] = [LANE, LANE, LANE, LANE, DP_IN, DP_IN, 0x10_0101, USB3_DOWN, USB3_DOWN];
/// Lanes up 1-2, lanes down 3-4, two monitors, USB 3 up and down, a gap.
const DOCK: [u32; 9] = [LANE, LANE, LANE, LANE, DP_OUT, DP_OUT, USB3_UP, USB3_DOWN, 0];

fn fabric() -> Fabric {
    let mut f = Fabric::default();
    f.routers.insert(0, FakeRouter::new(0x7ec2_8086, true, 7, &HOST));
    f
}

fn dock(f: &mut Fabric, above: (u64, usize), depth: u32, usb4: bool) -> u64 {
    let route = above.0 | (above.1 as u64) << (8 * depth);
    let id = if usb4 { 0x0b26_8087 } else { 0x15ef_8086 };
    let mut r = FakeRouter::new(id, usb4, 1, &DOCK);
    // Thunderbolt 3's link controller lets the lanes be joined.
    r.regs[LC + 0x10 + 0x8d] = 1 << 12;
    f.routers.insert(route, r);
    f.link(above, (route, 1));
    route
}

fn plug_monitor(m: &mut Manager<Fabric>, route: u64, port: usize) {
    m.link.routers.get_mut(&route).unwrap().ports[port][ADAPTER + 2] = 1 << 6;
    event(m, route, port, false);
}

fn unplug_monitor(m: &mut Manager<Fabric>, route: u64, port: usize) {
    m.link.routers.get_mut(&route).unwrap().ports[port][ADAPTER + 2] = 0;
    event(m, route, port, true);
}

fn event(m: &mut Manager<Fabric>, route: u64, port: usize, unplug: bool) {
    let word = port as u32 | (unplug as u32) << 31;
    m.link.replies.push_back((EVENT, vec![(route >> 32) as u32 | 1 << 31, route as u32, word]));
    assert!(m.poll());
    assert!(!m.poll());
}

fn started(f: Fabric) -> Manager<Fabric> {
    let mut m = Manager::new(f);
    m.start(false).unwrap();
    m
}

fn reg(m: &Manager<Fabric>, route: u64, port: usize, at: usize) -> u32 {
    m.link.routers[&route].ports[port][at]
}

#[test]
fn a_dock_is_taken_over() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    let m = started(f);
    assert_eq!(m.routers.len(), 2);
    let host = &m.link.routers[&0];
    assert_eq!(host.regs[1] >> 8 & 0x3f, 7);
    assert_eq!(host.regs[3], 1 << 31);
    let r = &m.link.routers[&d];
    assert_eq!((r.regs[1] >> 8 & 0x3f, r.regs[1] >> 20 & 7), (1, 1));
    assert_eq!((r.regs[2], r.regs[3], r.regs[4]), (1, 1 << 31, 0x2000_100a));
    // USB 3 will be tunnelled, and the router is in use.
    assert_eq!(r.regs[5], 1 << 31 | 1 << 25);
    let me = m.router(d).unwrap();
    assert_eq!((me.usb4, me.depth, me.upstream, me.usb4_link), (true, 1, 1, true));
    assert_eq!(me.buffers, Some(Buffers { usb3: 20, dp_aux: 1, dp_main: 18 }));
    assert_eq!(me.ports[9].kind, 0);
    assert_eq!(me.ports[1].remote, Some(Adapter { route: 0, port: 1 }));
    assert_eq!((me.ports[1].width, me.ports[1].speed, me.ports[1].buffers >> 20), (2, 20, 120));
    for (route, port) in [(0, 1), (d, 1)] {
        assert_eq!(reg(&m, route, port, PORT_USB4 + 19), 1 << 3);
        assert_eq!(reg(&m, route, port, 4) >> 31, 0);
        assert_eq!(reg(&m, route, port, PORT_TIME + 6), 0);
        assert_eq!(reg(&m, route, port, PORT_TIME + 3), 0);
    }
    assert!(m.link.log.borrow().iter().any(|l| l == "router 1: 8087:0b26, USB4, two lanes"), "{:?}", m.link.log);
}

#[test]
fn time_is_handed_on() {
    let mut f = fabric();
    f.routers.get_mut(&0).unwrap().regs[TIME + 1..TIME + 4].copy_from_slice(&[0x1234_0000, 0x9abc_5678, 0xdef0]);
    let d = dock(&mut f, (0, 1), 0, true);
    let m = started(f);
    for route in [0, d] {
        let t = &m.link.routers[&route].regs[TIME..];
        assert_eq!(t[0], VENDOR_TIME as u32 | 3 << 8 | 1 << 30 | 800 << 16);
        assert_eq!(t[3] >> 16, 16);
        assert_eq!(t[15], 0x20_8208);
    }
    let t = &m.link.routers[&d].regs[TIME..];
    assert_eq!((t[22], t[23]), (0x5678_1234, 0xdef0_9abc));
    assert_eq!((t[24], t[25]), (0, 0));
}

#[test]
fn monitors_get_a_way() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    let mut m = started(f);
    plug_monitor(&mut m, d, 6);
    // The router repeats the event until told.
    assert_eq!(m.link.acks, [[0, 1, 7 | 6 << 8 | 2 << 30]]);
    let t = m.tunnels.iter().find(|t| t.kind == TunnelKind::DisplayPort).unwrap();
    assert_eq!((t.from, t.to), (Adapter { route: 0, port: 5 }, Adapter { route: d, port: 6 }));
    assert_eq!(t.bandwidth, 25_920);
    assert_eq!(m.link.trace(0, 5, 9), Some((d, 6, 9)));
    assert_eq!(m.link.trace(0, 5, 8), Some((d, 6, 8)));
    assert_eq!(m.link.trace(d, 6, 8), Some((0, 5, 8)));
    assert_eq!(m.link.routers[&0].taken, [5]);
    for (route, port) in [(0, 5), (d, 6)] {
        assert_eq!(reg(&m, route, port, ADAPTER), 3 << 30 | HEAD);
        assert_eq!(reg(&m, route, port, ADAPTER + 5), HBR3X4);
    }
    assert_eq!(reg(&m, d, 6, ADAPTER + 6), 1 << 26);
    // On the lane: video without flow control in its own buffers, AUX with.
    let r = &m.link.routers[&d];
    assert_eq!(r.ports[1][4], 120 << 20 | 18);
    let video = m.tunnels[1].paths[0][1];
    let aux = m.tunnels[1].paths[1][1];
    let q = |h: Hop| (r.hops[1][h.hop as usize * 2] >> 17 & 0x7f, r.hops[1][h.hop as usize * 2 + 1]);
    assert_eq!(q(video), (0, 1 | 1 << 8));
    assert_eq!(q(aux), (1, 1 | 2 << 8 | 1 << 24));
    // Into the first router the sender is the graphics card.
    let first = m.link.routers[&0].hops[5][8 * 2 + 1];
    assert_eq!(first, 1 | 2 << 8 | 1 << 25);

    // The monitor goes: nothing of it stays.
    unplug_monitor(&mut m, d, 6);
    assert_eq!(m.tunnels.len(), 1);
    assert_eq!(m.link.trace(0, 5, 9), None);
    assert_eq!(m.link.trace(d, 6, 8), None);
    assert_eq!(reg(&m, d, 1, 4), 120 << 20);
    assert_eq!(reg(&m, 0, 5, ADAPTER), HEAD);
    assert_eq!(reg(&m, 0, 5, ADAPTER + 3), 1 << 9);
    assert!(m.link.routers[&0].taken.is_empty());
}

#[test]
fn two_monitors_share_the_link() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    let mut m = started(f);
    plug_monitor(&mut m, d, 5);
    // It settles for less than it could have: 2 lanes of 5.4 Gbit/s.
    m.link.routers.get_mut(&0).unwrap().ports[5][ADAPTER + 7] = 1 << 31 | 2 << 8 | 1 << 12;
    plug_monitor(&mut m, d, 6);
    let dp: Vec<u32> = m.tunnels.iter().filter(|t| t.kind == TunnelKind::DisplayPort).map(|t| t.bandwidth).collect();
    // 36000 less 900 for USB 3 less 8640.
    assert_eq!(dp, [25_920, 25_920]);
    assert_eq!(m.link.trace(0, 5, 9), Some((d, 5, 9)));
    assert_eq!(m.link.trace(0, 6, 9), Some((d, 6, 9)));
    assert_eq!(reg(&m, d, 1, 4) & 0x3ff, 36);

    // At full rate the second has to do with what is left: 9180.
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    let mut m = started(f);
    plug_monitor(&mut m, d, 5);
    plug_monitor(&mut m, d, 6);
    assert_eq!(m.tunnels[2].bandwidth, 8_640);
    assert_eq!(reg(&m, 0, 6, ADAPTER + 5), 1 << 8 | 2 << 12);
    assert_eq!(reg(&m, d, 6, ADAPTER + 5), HBR3X4);
}

#[test]
fn usb3_is_extended() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    let e = dock(&mut f, (d, 3), 1, true);
    let mut m = started(f);
    assert_eq!(e, 0x301);
    assert_eq!(m.tunnels.len(), 2);
    assert_eq!(m.link.trace(0, 8, 8), Some((d, 7, 8)));
    assert_eq!(m.link.trace(d, 7, 8), Some((0, 8, 8)));
    assert_eq!(m.link.trace(d, 8, 8), Some((e, 7, 8)));
    for (route, port) in [(0, 8), (d, 7), (d, 8), (e, 7)] {
        assert_eq!(reg(&m, route, port, ADAPTER), 3 << 30 | HEAD);
    }
    let lane = m.tunnels[0].paths[0][1];
    assert_eq!(m.link.routers[&d].hops[1][lane.hop as usize * 2] >> 17 & 0x7f, 20);
    // 16376 Mbit/s: 3999 units at scale 0.
    let units = reg(&m, 0, 8, ADAPTER + 2);
    assert_eq!((units & 0xfff, units >> 12, reg(&m, 0, 8, ADAPTER + 3)), (3999, 3999, 0));
    // The second one adds nothing: the first covers what is behind it.
    assert_eq!(m.tunnels[1].bandwidth, 0);

    // A monitor takes what USB 3 does not use, and leaves it the rest.
    plug_monitor(&mut m, e, 5);
    assert_eq!(m.link.trace(0, 5, 9), Some((e, 5, 9)));
    assert_eq!(m.link.trace(e, 5, 8), Some((0, 5, 8)));
    assert_eq!(m.tunnels[2].bandwidth, 25_920);
    assert_eq!(m.tunnels[0].bandwidth, 36_000 - 25_920);
    assert_eq!(reg(&m, 0, 8, ADAPTER + 2) >> 31, 0);
}

#[test]
fn plugged_and_unplugged() {
    let mut m = started(fabric());
    assert_eq!(m.routers.len(), 1);
    let d = dock(&mut m.link, (0, 3), 0, true);
    let e = dock(&mut m.link, (d, 3), 1, true);
    // The second lane says so too, and changes nothing.
    let before = m.link.requests;
    event(&mut m, 0, 4, false);
    assert_eq!(m.link.requests, before);
    assert_eq!(m.routers.len(), 1);
    event(&mut m, 0, 3, false);
    assert_eq!(m.routers.len(), 3);
    plug_monitor(&mut m, e, 5);
    assert_eq!(m.tunnels.len(), 3);
    // The adapter towards the host tells nothing new.
    event(&mut m, d, 1, true);
    assert_eq!(m.routers.len(), 3);

    m.link.routers.remove(&e);
    m.link.unlink((0, 3));
    event(&mut m, 0, 3, true);
    assert_eq!((m.routers.len(), m.tunnels.len()), (1, 0));
    assert_eq!(m.routers[0].ports[3].width, 1);
    assert_eq!(m.link.trace(0, 5, 9), None);
    assert!(m.link.routers[&0].taken.is_empty());
    assert_eq!(reg(&m, 0, 3, PORT_USB4 + 19), 0);
    assert_eq!(reg(&m, 0, 3, PORT_TIME + 6), 2);
    assert_eq!(reg(&m, 0, 3, PHY + 1) >> 4 & 3, 1);
    assert!(m.routers[0].ports.iter().all(|p| p.hops_in.is_empty() && p.hops_out.is_empty()));

    // And again, as the first time.
    let d = dock(&mut m.link, (0, 3), 0, true);
    event(&mut m, 0, 3, false);
    plug_monitor(&mut m, d, 5);
    assert_eq!(m.link.trace(0, 5, 9), Some((d, 5, 9)));
    // The dock hangs from the second link: the second USB 3 adapter.
    assert_eq!(m.link.trace(0, 9, 8), Some((d, 7, 8)));
}

#[test]
fn thunderbolt_3_docks() {
    let mut f = fabric();
    f.routers.get_mut(&0).unwrap().ports[1][PORT_USB4 + 18] |= 1 << 9;
    let d = dock(&mut f, (0, 1), 0, false);
    let mut m = started(f);
    let r = m.router(d).unwrap();
    assert_eq!((r.usb4, r.usb4_link, r.generation(), r.ports[1].width), (false, false, 3, 2));
    let regs = &m.link.routers[&d].regs;
    assert_eq!(regs[4], 0x1000_00ff);
    assert_eq!(regs[PLUG + 1], 1 << 2);
    // The end towards the host, on an odd adapter.
    assert_eq!(regs[LC + 0x10 + 0x96], 1 << 30 | 1 << 16);
    assert_eq!(regs[VENDOR_TIME + 0x1a], 0);
    // No USB 3 tunnel over a Thunderbolt 3 link.
    assert!(m.tunnels.is_empty());
    plug_monitor(&mut m, d, 5);
    assert_eq!(m.link.trace(0, 5, 9), Some((d, 5, 9)));
    let p = &m.link.routers[&d].ports[5];
    assert_eq!((p[ADAPTER], p[ADAPTER + 1]), (3 << 30 | 9 << 16 | HEAD, 8 | 8 << 11));
    // Titan Ridge's repeaters are not to be looked for.
    assert_eq!(reg(&m, 0, 5, ADAPTER + 5), HBR3X4 | 1 << 27);
    // Without an allocation of its own: 12 buffers.
    assert_eq!(reg(&m, d, 1, 4) & 0x3ff, 12);
    unplug_monitor(&mut m, d, 5);
    let p = &m.link.routers[&d].ports[5];
    assert_eq!((p[ADAPTER], p[ADAPTER + 1]), (HEAD, 0));
    // Two of the lane's are always left.
    m.routers[1].ports[1].buffers = 8 << 20;
    plug_monitor(&mut m, d, 5);
    assert_eq!(reg(&m, d, 1, 4) & 0x3ff, 6);

    // Alpine Ridge is left to report about its USB controller.
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, false);
    f.routers.get_mut(&d).unwrap().regs[0] = 0x1578_8086;
    assert_eq!(started(f).link.routers[&d].regs[PLUG + 1], 0);
}

#[test]
fn a_usb4_dock_in_thunderbolt_3_mode() {
    let mut f = fabric();
    f.routers.get_mut(&0).unwrap().ports[1][PORT_USB4 + 18] |= 1 << 9;
    let d = dock(&mut f, (0, 1), 0, true);
    let m = started(f);
    assert_eq!((m.routers[1].usb4, m.routers[1].usb4_link), (true, false));
    assert_eq!(m.link.routers[&d].regs[5], 1 << 31);
    assert!(m.tunnels.is_empty());
}

#[test]
fn buffers_are_counted() {
    // Control 3, USB 3 20, AUX 1, video 18.
    for (total, fits) in [(41, false), (42, true)] {
        let mut f = fabric();
        let d = dock(&mut f, (0, 1), 0, true);
        f.routers.get_mut(&d).unwrap().hops[1][0] = 3 << 17 | 1 << 31;
        let mut m = started(f);
        m.routers[1].ports[1].buffers = total << 20;
        plug_monitor(&mut m, d, 5);
        assert_eq!(m.tunnels.len() == 2, fits, "{total}");
    }
    // Goshen Ridge asks for too many for video.
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    f.routers.get_mut(&d).unwrap().table[2] = 3 | 56 << 16;
    assert_eq!(started(f).routers[1].buffers, Some(Buffers { usb3: 20, dp_aux: 1, dp_main: 18 }));
    // A router that does not say gets what is usual.
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    f.routers.get_mut(&d).unwrap().table_status = 1;
    let mut m = started(f);
    assert_eq!(m.routers[1].buffers, None);
    let lane = m.tunnels[0].paths[0][1];
    assert_eq!(m.link.routers[&d].hops[1][lane.hop as usize * 2] >> 17 & 0x7f, 32);
    plug_monitor(&mut m, d, 5);
    assert_eq!(reg(&m, d, 1, 4) & 0x3ff, 12);
}

#[test]
fn each_end_learns_of_the_other() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    let hbr2 = 2 << 8 | 2 << 12 | 0x55;
    f.routers.get_mut(&d).unwrap().ports[5][ADAPTER + 4] = hbr2;
    let host = f.routers.get_mut(&0).unwrap();
    // The maker's own bits in the graphics card's hop, and USB 3 at 10 Gbit/s.
    host.hops[5][18..20].copy_from_slice(&[0x2a << 17, 5 << 24]);
    host.ports[8][ADAPTER + 4] = 2 << 12;
    let mut m = started(f);
    assert_eq!(m.tunnels[0].bandwidth, 9_000);
    plug_monitor(&mut m, d, 5);
    assert_eq!((reg(&m, d, 5, ADAPTER + 5), reg(&m, 0, 5, ADAPTER + 5)), (HBR3X4, hbr2));
    let hop = &m.link.routers[&0].hops[5][18..20];
    assert_eq!((hop[0] >> 17 & 0x7f, hop[1]), (0x2a, 5 << 24 | 1 | 1 << 8));
}

#[test]
fn inputs_come_and_go() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    let e = dock(&mut f, (0, 3), 0, true);
    f.routers.get_mut(&0).unwrap().taken.push(5);
    let mut m = started(f);
    // Taken by whoever set it up before.
    assert!(!m.routers[0].ports[5].source && m.routers[0].ports[6].source);
    m.link.routers.get_mut(&0).unwrap().taken.clear();
    event(&mut m, 0, 5, false);
    plug_monitor(&mut m, d, 5);
    plug_monitor(&mut m, d, 6);
    plug_monitor(&mut m, e, 5);
    assert_eq!(m.link.trace(0, 5, 9), Some((d, 5, 9)));
    assert_eq!(m.link.trace(0, 6, 9), Some((d, 6, 9)));
    // The first dock goes, the monitor on the other gets an input.
    m.link.unlink((0, 1));
    event(&mut m, 0, 1, true);
    assert_eq!(m.link.trace(0, 5, 9), Some((e, 5, 9)));
    // The input goes: the other one takes over.
    event(&mut m, 0, 5, true);
    assert_eq!(m.link.trace(0, 5, 9), None);
    assert_eq!(m.link.trace(0, 6, 9), Some((e, 5, 9)));
}

#[test]
fn an_input_further_down_reaches_its_own_branch() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    let e = dock(&mut f, (d, 3), 1, true);
    let g = dock(&mut f, (0, 3), 0, true);
    for i in [5, 6] {
        f.routers.get_mut(&0).unwrap().ports[i][2] = 0;
    }
    f.routers.get_mut(&d).unwrap().ports[5][2] = DP_IN;
    let mut m = started(f);
    plug_monitor(&mut m, g, 5);
    assert!(m.tunnels.iter().all(|t| t.kind == TunnelKind::Usb3));
    plug_monitor(&mut m, e, 5);
    assert_eq!(m.link.trace(d, 5, 9), Some((e, 5, 9)));
}

#[test]
fn a_chain_ends_and_a_link_takes_its_time() {
    let mut f = fabric();
    let mut above = dock(&mut f, (0, 1), 0, true);
    for depth in 1..=crate::MAX_DEPTH {
        above = dock(&mut f, (above, 3), depth, true);
    }
    f.training = Some(((0, 1), 300));
    let m = started(f);
    assert_eq!(m.routers.len(), crate::MAX_DEPTH as usize + 1);
    assert!(m.link.now.get() >= 300);
}

#[test]
fn a_monitor_that_does_not_fit_waits() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    // One lane at 10 Gbit/s, which cannot be joined to the other.
    for r in [0, d] {
        let p = &mut f.routers.get_mut(&r).unwrap().ports[1];
        p[PHY + 1] = p[PHY + 1] & !(0xf << 16) | 8 << 16;
        p[PORT_USB4 + 18] = 0;
    }
    let mut m = started(f);
    assert_eq!(m.routers[1].ports[1].width, 1);
    plug_monitor(&mut m, d, 5);
    assert_eq!(m.tunnels[1].bandwidth, 6_480);
    // 1620 left: 1296 is what one slow lane needs.
    plug_monitor(&mut m, d, 6);
    assert_eq!(m.tunnels[2].bandwidth, 1_296);
    unplug_monitor(&mut m, d, 6);
    // Now the first asks for everything there is.
    m.tunnels[1].bandwidth = 7_900;
    plug_monitor(&mut m, d, 6);
    assert_eq!(m.tunnels.len(), 2);
    assert!(m.routers[1].ports[6].failed);
    assert!(m.link.routers[&0].taken == [5]);
    assert_eq!(reg(&m, d, 1, 4) & 0x3ff, 18);
    // The first one leaves: the other takes its place.
    unplug_monitor(&mut m, d, 5);
    assert_eq!(m.link.trace(0, 5, 9), Some((d, 6, 9)));
}

#[test]
fn what_the_firmware_left_is_taken_down() {
    let mut f = fabric();
    let r = f.routers.get_mut(&0).unwrap();
    r.ports[5][ADAPTER] |= 3 << 30 | 9 << 16;
    r.ports[7][ADAPTER] |= 1 << 31;
    r.ports[8][ADAPTER] |= 1 << 31;
    r.ports[1][4] |= 30;
    r.hops[1][9 * 2] = 1 << 31 | 9;
    r.hops[5][12 * 2] = 1 << 31 | 9;
    let mut m = Manager::new(f);
    m.start(true).unwrap();
    let r = &m.link.routers[&0];
    assert_eq!((r.ports[5][ADAPTER], r.ports[7][ADAPTER], r.ports[8][ADAPTER]), (9 << 16 | HEAD, HEAD, 1 << 30 | HEAD));
    assert_eq!((r.hops[1][18], r.hops[5][24]), (9, 9));
    // The control channel's hop stays.
    assert_eq!(r.hops[1][0] >> 31, 1);
    assert_eq!(r.ports[1][PORT_USB4 + 19], 0);
    assert_eq!(m.routers[0].ports[1].buffers, 60 << 20);
    assert!(m.link.now.get() >= 20);
}

#[test]
fn answers_lost_and_errors() {
    let mut f = fabric();
    f.lose = 2;
    let mut m = started(f);
    assert!(m.link.now.get() >= 200);
    m.link.lose = 4;
    assert_eq!(m.read(0, 1, Space::Port, 0, 1), Err(Error::Timeout));
    assert_eq!(m.read(1, 0, Space::Router, 0, 1), Err(Error::NotConnected));
    assert_eq!(m.read(0, 40, Space::Port, 0, 1), Err(Error::Refused(4)));
    // An answer to an older request is not taken for this one's.
    m.link.replies.push_back((READ, vec![1 << 31, 0, address(1, Space::Port, 2, 1) | (m.seq & 3) << 27, 0xdead]));
    assert_eq!(m.read(0, 1, Space::Port, 2, 1).unwrap(), [LANE | 0x5a << 24]);
    // A notification in between is acknowledged.
    m.link.replies.push_back((ERROR, vec![1 << 31, 0, 13]));
    assert!(m.read(0, 1, Space::Port, 2, 1).is_ok());
    assert_eq!(m.link.acks, [[0, 0]]);
}

#[test]
fn a_router_that_leaves_half_way() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    // It does not say what it is made of.
    f.routers.get_mut(&d).unwrap().ports.truncate(3);
    let mut m = started(f);
    assert_eq!(m.routers.len(), 1);
    m.link.unlink((0, 1));
    event(&mut m, 0, 1, true);
    assert_eq!(m.routers.len(), 1);
}

#[test]
fn an_adapter_without_registers_is_left_alone() {
    let mut f = fabric();
    let d = dock(&mut f, (0, 1), 0, true);
    f.routers.get_mut(&d).unwrap().ports[5][ADAPTER] = 0;
    let m = started(f);
    assert_eq!(m.router(d).unwrap().ports[5].kind, 0);
    assert!(m.tunnels.iter().all(|t| t.to.port != 5));
}
