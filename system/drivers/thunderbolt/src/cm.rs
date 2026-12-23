//! Software connection manager for Thunderbolt 3 and USB4.
//!
//! A cable carries a fabric of routers, each with adapters: lanes to other
//! routers, and the ends of DisplayPort and USB 3 tunnels. The connection
//! manager finds the routers as they come and go, and programs the paths
//! that make up a tunnel in every router on the way.
//!
//! Everything goes through the control channel ([`Link`]): reads and writes
//! of the routers' configuration spaces, and the events they send.
//!
//! PCI Express is never tunnelled: it would hand the memory of the machine
//! to whatever is plugged in, and the system has no PCI hot-plug.

#![no_std]

extern crate alloc;

use alloc::collections::VecDeque;
use alloc::vec::Vec;

pub mod packet;
mod router;
#[cfg(test)]
mod tests;
mod tunnel;

pub use router::{Buffers, Port, Router};
pub use tunnel::{Hop, Tunnel, TunnelKind};

/// The control channel and the clock.
pub trait Link {
    /// Sends a packet, checksum excluded.
    fn send(&mut self, kind: u8, words: &[u32]);
    /// The next packet received, `None` when there is none yet.
    fn receive(&mut self) -> Option<(u8, Vec<u32>)>;
    fn now_ms(&self) -> u64;
    fn sleep_ms(&self, ms: u64);
    /// A short pause while polling.
    fn relax(&self);
    fn log(&self, line: core::fmt::Arguments<'_>);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No answer.
    Timeout,
    /// Nothing at the end of the route.
    NotConnected,
    /// The adapter is not implemented.
    NoSpace,
    Refused(u8),
    /// The router did not do what it was told in time.
    Stuck,
    /// No hop, credit or bandwidth left, or a needed capability missing.
    Unavailable,
}

/// Configuration spaces of a router.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Hops = 0,
    Port = 1,
    Router = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub route: u64,
    pub port: u8,
    pub unplug: bool,
}

/// First router after the host's, then up to five more.
const MAX_DEPTH: u32 = 6;
const REPLY_MS: u64 = 100;
const TRIES: u32 = 4;

/// Port of the router at `depth` that leads towards `route`.
fn port_at(route: u64, depth: u32) -> u8 {
    (route >> (depth * 8)) as u8 & 0x3f
}

fn child_route(route: u64, depth: u32, port: u8) -> u64 {
    route | (port as u64) << (depth * 8)
}

/// Whether `route` is `above` or behind it.
fn behind(route: u64, above: u64, depth: u32) -> bool {
    route & ((1 << (depth * 8)) - 1) == above
}

pub struct Manager<L: Link> {
    pub link: L,
    pub routers: Vec<Router>,
    pub tunnels: Vec<Tunnel>,
    events: VecDeque<Event>,
    seq: u32,
}

impl<L: Link> Manager<L> {
    pub fn new(link: L) -> Self {
        Manager { link, routers: Vec::new(), tunnels: Vec::new(), events: VecDeque::new(), seq: 0 }
    }

    // --- Control channel ---------------------------------------------------

    /// Handles a packet nobody asked for: events and notifications.
    fn unsolicited(&mut self, kind: u8, words: &[u32]) {
        if words.len() < 3 {
            return;
        }
        let route = route_of(words);
        let head = [(route >> 32) as u32, route as u32];
        if kind == packet::EVENT {
            let port = words[2] & 0x3f;
            let unplug = words[2] >> 31 != 0;
            // The router repeats the event until it is acknowledged.
            self.link.send(packet::ERROR, &[head[0], head[1], 7 | port << 8 | if unplug { 3 } else { 2 } << 30]);
            self.events.push_back(Event { route, port: port as u8, unplug });
        } else if kind == packet::ERROR && notification(words[2] as u8) {
            self.link.send(packet::NOTIFY_ACK, &head);
        }
    }

    /// Sends a read or a write and returns the data and the adapter that
    /// answered (for the router space, the one facing the host).
    fn request(&mut self, kind: u8, route: u64, address: u32, data: &[u32]) -> Result<(Vec<u32>, u8), Error> {
        for _ in 0..TRIES {
            self.seq = (self.seq + 1) & 3;
            let address = address | self.seq << 27;
            let mut words = Vec::with_capacity(3 + data.len());
            words.extend_from_slice(&[(route >> 32) as u32, route as u32, address]);
            words.extend_from_slice(data);
            self.link.send(kind, &words);
            let start = self.link.now_ms();
            loop {
                match self.link.receive() {
                    Some((k, w)) if w.len() >= 3 && route_of(&w) == route => {
                        if k == packet::ERROR && !notification(w[2] as u8) {
                            return Err(match w[2] as u8 {
                                0 => Error::NotConnected,
                                2 => Error::NoSpace,
                                e => Error::Refused(e),
                            });
                        }
                        // The adapter differs: the router tells its own.
                        let same = (w[2] ^ address) & !(0x3f << 19) == 0;
                        let len = if kind == packet::READ { (address >> 13 & 0x3f) as usize } else { 0 };
                        if k == kind && same && w.len() == 3 + len {
                            return Ok((w[3..].to_vec(), (w[2] >> 19 & 0x3f) as u8));
                        }
                        self.unsolicited(k, &w);
                    }
                    Some((k, w)) => self.unsolicited(k, &w),
                    None if self.link.now_ms().saturating_sub(start) >= REPLY_MS => break,
                    None => self.link.relax(),
                }
            }
        }
        Err(Error::Timeout)
    }

    /// Reads `len` words (60 at most).
    pub fn read(&mut self, route: u64, port: u8, space: Space, at: u32, len: u32) -> Result<Vec<u32>, Error> {
        Ok(self.request(packet::READ, route, address(port, space, at, len), &[])?.0)
    }

    pub fn write(&mut self, route: u64, port: u8, space: Space, at: u32, data: &[u32]) -> Result<(), Error> {
        self.request(packet::WRITE, route, address(port, space, at, data.len() as u32), data)?;
        Ok(())
    }

    fn read1(&mut self, route: u64, port: u8, space: Space, at: u32) -> Result<u32, Error> {
        Ok(self.read(route, port, space, at, 1)?[0])
    }

    fn rmw(&mut self, route: u64, port: u8, space: Space, at: u32, clear: u32, set: u32) -> Result<(), Error> {
        let v = self.read1(route, port, space, at)?;
        self.write(route, port, space, at, &[v & !clear | set])
    }

    fn port_read(&mut self, at: Adapter, reg: u32) -> Result<u32, Error> {
        self.read1(at.route, at.port, Space::Port, reg)
    }

    fn port_rmw(&mut self, at: Adapter, reg: u32, clear: u32, set: u32) -> Result<(), Error> {
        self.rmw(at.route, at.port, Space::Port, reg, clear, set)
    }

    /// Waits until `mask` of a register reads `want`.
    fn wait(&mut self, at: Adapter, space: Space, reg: u32, mask: u32, want: u32, ms: u64) -> Result<(), Error> {
        let start = self.link.now_ms();
        loop {
            if self.read1(at.route, at.port, space, reg)? & mask == want {
                return Ok(());
            }
            if self.link.now_ms().saturating_sub(start) >= ms {
                return Err(Error::Stuck);
            }
            self.link.relax();
        }
    }

    // --- Topology ----------------------------------------------------------

    pub fn router(&self, route: u64) -> Option<&Router> {
        self.routers.iter().find(|r| r.route == route)
    }

    fn router_mut(&mut self, route: u64) -> Option<&mut Router> {
        self.routers.iter_mut().find(|r| r.route == route)
    }

    fn port(&self, at: Adapter) -> Option<&Port> {
        self.router(at.route)?.ports.get(at.port as usize)
    }

    fn port_mut(&mut self, at: Adapter) -> Option<&mut Port> {
        self.router_mut(at.route)?.ports.get_mut(at.port as usize)
    }

    /// Takes over the host's router and everything behind it. `reset` when
    /// the host interface could not reset the router by itself: what the
    /// firmware set up is taken down first.
    pub fn start(&mut self, reset: bool) -> Result<(), Error> {
        self.routers.clear();
        self.tunnels.clear();
        let mut root = self.identify(0, None)?;
        if reset && root.usb4 {
            self.reset_host(&root);
            root.ports = self.read_ports(&root)?;
        }
        self.finish(root)?;
        if let Err(e) = self.start_time(0) {
            self.link.log(format_args!("host router: time not started: {e:?}"));
        }
        self.find_dp_sources(0);
        self.scan_router(0);
        self.connect_monitors();
        Ok(())
    }

    /// Handles what has come in; returns whether anything had.
    pub fn poll(&mut self) -> bool {
        while let Some((kind, words)) = self.link.receive() {
            self.unsolicited(kind, &words);
        }
        let mut any = false;
        while let Some(event) = self.events.pop_front() {
            any = true;
            self.plug(event);
        }
        any
    }

    fn plug(&mut self, event: Event) {
        let at = Adapter { route: event.route, port: event.port };
        let Some(port) = self.port(at) else { return };
        let Some(router) = self.router(event.route) else { return };
        if event.route != 0 && (event.port == router.upstream || port.pair == Some(router.upstream)) {
            return;
        }
        let kind = port.kind;
        if event.unplug {
            // What it frees may be enough for a monitor that had to wait.
            self.routers.iter_mut().flat_map(|r| &mut r.ports).for_each(|p| p.failed = false);
        }
        let Some(port) = self.port(at) else { return };
        match kind {
            router::LANE if event.unplug => {
                if let Some(remote) = port.remote {
                    self.unplugged(at, remote.route);
                    self.connect_monitors();
                }
            }
            router::LANE => {
                if port.remote.is_none() {
                    self.scan_port(at);
                    self.connect_monitors();
                }
            }
            router::DP_IN | router::DP_OUT => {
                if event.unplug {
                    self.drop_tunnels(|t| t.kind == TunnelKind::DisplayPort && (t.from == at || t.to == at));
                }
                if let Some(p) = self.port_mut(at) {
                    p.source = p.kind == router::DP_IN && !event.unplug;
                    p.failed = false;
                }
                self.connect_monitors();
            }
            _ => {}
        }
    }

    /// Looks behind every lane of a router that leads away from the host.
    fn scan_router(&mut self, route: u64) {
        let Some(router) = self.router(route) else { return };
        for at in router.downstream() {
            self.scan_port(at);
        }
    }

    fn scan_port(&mut self, at: Adapter) {
        let Some(router) = self.router(at.route) else { return };
        let depth = router.depth;
        let Some(port) = self.port(at) else { return };
        // The second lane of a link leads where the first does.
        if port.second || port.remote.is_some() || depth >= MAX_DEPTH {
            return;
        }
        match self.wait_link(at, port.phy) {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                self.link.log(format_args!("{at}: state of the link: {e:?}"));
                return;
            }
        }
        let route = child_route(at.route, depth, at.port);
        match self.add_router(route, at) {
            Ok(()) => self.scan_router(route),
            Err(e) => {
                self.link.log(format_args!("{at}: router not taken over: {e:?}"));
                // Whatever was made of it goes away.
                self.unplugged(at, route);
            }
        }
    }

    fn wait_link(&mut self, at: Adapter, phy: u32) -> Result<bool, Error> {
        if phy == 0 {
            return Ok(false);
        }
        for _ in 0..10 {
            match self.port_read(at, phy + 1)? >> 26 & 0xf {
                0 | 7 => return Ok(false),
                2..=6 => return Ok(true),
                _ => self.link.sleep_ms(100),
            }
        }
        Ok(false)
    }

    fn add_router(&mut self, route: u64, parent: Adapter) -> Result<(), Error> {
        // The adapter towards a router just plugged in comes up locked.
        if self.router(parent.route).is_some_and(|r| r.usb4) {
            self.port_rmw(parent, 4, 1 << 31, 0)?;
        }
        let router = self.identify(route, Some(parent))?;
        let upstream = Adapter { route, port: router.upstream };
        self.finish(router)?;
        self.join(parent, upstream);
        self.widen(parent, upstream);
        if let Err(e) = self.set_configured(parent, upstream) {
            self.link.log(format_args!("{parent}: link not marked as configured: {e:?}"));
        }
        if let Err(e) = self.start_time(route) {
            self.link.log(format_args!("router {route:x}: time not started: {e:?}"));
        }
        self.set_valid(route)?;
        match self.connect_usb3(route) {
            Ok(_) => {}
            Err(e) => self.link.log(format_args!("router {route:x}: no USB 3 tunnel: {e:?}")),
        }
        self.find_dp_sources(route);
        let r = self.router(route).ok_or(Error::Unavailable)?;
        let (vendor, device, usb4, wide) = (r.vendor, r.device, r.usb4, self.port(parent).is_some_and(|p| p.width == 2));
        self.link.log(format_args!(
            "router {route:x}: {vendor:04x}:{device:04x}, {}, {}",
            if usb4 { "USB4" } else { "Thunderbolt" },
            if wide { "two lanes" } else { "one lane" }
        ));
        Ok(())
    }

    /// The two ends of a link learn of each other, on both lanes.
    fn join(&mut self, down: Adapter, up: Adapter) {
        for (a, b) in [(down, up), (up, down)] {
            if let Some(p) = self.port_mut(a) {
                p.remote = Some(b);
            }
        }
    }

    /// Everything behind `at` is gone.
    fn unplugged(&mut self, at: Adapter, route: u64) {
        let Some(depth) = self.router(at.route).map(|r| r.depth + 1) else { return };
        self.routers.retain(|r| r.depth < depth || !behind(r.route, route, depth));
        self.drop_tunnels(|_| false);
        self.link_down(at);
        if let Some(p) = self.port_mut(at) {
            p.remote = None;
            p.width = 1;
        }
    }
}

/// An adapter of a router.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub route: u64,
    pub port: u8,
}

impl core::fmt::Display for Adapter {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "router {:x} port {}", self.route, self.port)
    }
}

fn address(port: u8, space: Space, at: u32, len: u32) -> u32 {
    at & 0x1fff | len << 13 | (port as u32) << 19 | (space as u32) << 25
}

fn route_of(words: &[u32]) -> u64 {
    ((words[0] & 0x3f_ffff) as u64) << 32 | words[1] as u64
}

/// Error codes that report something by themselves instead of answering.
fn notification(code: u8) -> bool {
    matches!(code, 1 | 12 | 13 | 32..=39)
}
