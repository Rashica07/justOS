//! Tunnels: paths through the routers, one per direction and stream.

use alloc::vec;
use alloc::vec::Vec;

use crate::router::{DP_IN, DP_OUT, FIRST_HOP, LANE, USB3_UP};
use crate::{behind, child_route, port_at, Adapter, Error, Link, Manager, Space};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TunnelKind {
    DisplayPort,
    Usb3,
}

/// What a path carries: how the routers queue it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stream {
    Video,
    Aux,
    Usb3,
}

impl Stream {
    fn priority(self) -> u32 {
        match self {
            Stream::Video => 1,
            Stream::Aux => 2,
            Stream::Usb3 => 3,
        }
    }

    fn weight(self) -> u32 {
        if self == Stream::Usb3 {
            2
        } else {
            1
        }
    }
}

/// A step of a path: what comes into `from` as `hop` leaves the same router
/// through `to` as `next`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hop {
    pub from: Adapter,
    pub hop: u32,
    pub to: u8,
    pub next: u32,
    /// Buffers taken from the lane's for a stream without flow control.
    reserved: u32,
    /// Buffers granted to the sender of one with it.
    granted: u32,
}

#[derive(Clone, Debug)]
pub struct Tunnel {
    pub kind: TunnelKind,
    /// DisplayPort input, or USB 3 adapter nearer the host.
    pub from: Adapter,
    pub to: Adapter,
    pub paths: Vec<Vec<Hop>>,
    /// In Mbit/s: what the monitor may use, or what is set aside for USB 3.
    pub bandwidth: u32,
}

impl Tunnel {
    /// Whether the tunnel goes through the lane, whichever way.
    fn crosses(&self, at: Adapter) -> bool {
        self.paths.iter().flatten().any(|h| h.from == at || (h.from.route == at.route && h.to == at.port))
    }
}

// DisplayPort adapter, from its capability.
const DP_HOPS: u32 = 0;
const DP_ENABLE: u32 = 3 << 30; // AUX and video
const DP_PLUGGED: u32 = 2;
const DP_CLEAR: u32 = 3;
const DP_LOCAL: u32 = 4;
const DP_REMOTE: u32 = 5;
const DP_HANDSHAKE: u32 = 6;
const DP_COMMON: u32 = 7;
const LTTPR_NOT_SUPPORTED: u32 = 1 << 27;
const TRAINED: u32 = 1 << 31;

const VIDEO_HOP: u32 = 9;
const AUX_HOP: u32 = 8;

// USB 3 adapter.
const USB3_ENABLE: u32 = 1 << 31;
const USB3_VALID: u32 = 1 << 30;
const USB3_REQUEST: u32 = 1 << 31;
/// Always left to USB 3, for the isochronous traffic of its controller.
const USB3_LEAST: u32 = 900;

/// Rates and lanes a link can be cut down to, fastest first: rate in
/// Mbit/s per lane and its code, lanes and theirs.
const DP_LINKS: [(u32, u32, u32, u32); 12] = [
    (8100, 3, 4, 2),
    (5400, 2, 4, 2),
    (8100, 3, 2, 1),
    (2700, 1, 4, 2),
    (5400, 2, 2, 1),
    (8100, 3, 1, 0),
    (1620, 0, 4, 2),
    (5400, 2, 1, 0),
    (2700, 1, 2, 1),
    (1620, 0, 2, 1),
    (2700, 1, 1, 0),
    (1620, 0, 1, 0),
];

/// Mbit/s of video a link carries: 8 bits out of every 10.
fn dp_bandwidth(rate: u32, lanes: u32) -> u32 {
    rate * lanes * 8 / 10
}

/// Rate and lanes codes of a capability.
fn dp_codes(cap: u32) -> (u32, u32) {
    ((cap >> 8 & 0xf).min(3), (cap >> 12 & 7).min(2))
}

fn dp_cap_bandwidth(cap: u32) -> u32 {
    let (rate, lanes) = dp_codes(cap);
    dp_bandwidth([1620, 2700, 5400, 8100][rate as usize], 1 << lanes)
}

/// `out` cut down to what fits in `available`, `None` when nothing does.
fn dp_fit(input: u32, out: u32, available: u32) -> Option<(u32, u32)> {
    let (a, b) = (dp_codes(input), dp_codes(out));
    let (rate_max, lanes_max) = (a.0.min(b.0), a.1.min(b.1));
    let common = out & !0x7f00 | rate_max << 8 | lanes_max << 12;
    if dp_cap_bandwidth(common) <= available {
        // Both ends work out what they have in common by themselves.
        return Some((out, dp_cap_bandwidth(common)));
    }
    DP_LINKS
        .iter()
        .find(|&&(rate, code, lanes, lanes_code)| code <= rate_max && lanes_code <= lanes_max && dp_bandwidth(rate, lanes) <= available)
        .map(|&(rate, code, lanes, lanes_code)| (out & !0x7f00 | code << 8 | lanes_code << 12, dp_bandwidth(rate, lanes)))
}

impl<L: Link> Manager<L> {
    // --- Paths -------------------------------------------------------------

    /// Finds the way from an adapter to another and a free hop on every
    /// link, without programming anything.
    fn path(&self, from: Adapter, to: Adapter, end: u32, stream: Stream) -> Result<Vec<Hop>, Error> {
        let mut path = Vec::new();
        let mut at = from;
        let mut hop = end;
        // Up to the common router and down again.
        for _ in 0..2 * crate::MAX_DEPTH + 1 {
            let router = self.router(at.route).ok_or(Error::Unavailable)?;
            let input = &router.ports[at.port as usize];
            if input.hops_in.contains(&hop) {
                return Err(Error::Unavailable);
            }
            let (reserved, granted) = self.credits(at, stream)?;
            let mut step = Hop { from: at, hop, to: to.port, next: end, reserved, granted };
            if at.route == to.route {
                path.push(step);
                return Ok(path);
            }
            step.to = if behind(to.route, at.route, router.depth) { port_at(to.route, router.depth) } else { router.upstream };
            let output = router.ports.get(step.to as usize).ok_or(Error::Unavailable)?;
            let next = output.remote.ok_or(Error::Unavailable)?;
            let input = self.port(next).ok_or(Error::Unavailable)?;
            step.next = (FIRST_HOP..=output.max_out.min(input.max_in))
                .find(|h| !output.hops_out.contains(h) && !input.hops_in.contains(h))
                .ok_or(Error::Unavailable)?;
            path.push(step);
            (at, hop) = (next, step.next);
        }
        Err(Error::Unavailable)
    }

    /// Buffers a stream takes where it comes in: reserved and granted.
    fn credits(&self, at: Adapter, stream: Stream) -> Result<(u32, u32), Error> {
        let router = self.router(at.route).ok_or(Error::Unavailable)?;
        let port = &router.ports[at.port as usize];
        let lane = port.kind == LANE;
        let total = port.buffers >> 20 & 0x3ff;
        Ok(match (stream, router.buffers) {
            (Stream::Video, Some(b)) if lane => {
                // The rest of the lane's are for AUX, USB 3 and control.
                let taken = (port.buffers & 0x3ff) + port.control_buffers + b.dp_aux + b.usb3;
                if taken + b.dp_main > total {
                    return Err(Error::Unavailable);
                }
                (b.dp_main, 0)
            }
            (Stream::Video, _) => (total.saturating_sub(2).min(12), 0),
            (Stream::Aux, Some(b)) if lane => (0, b.dp_aux),
            (Stream::Aux, _) => (0, 1),
            (Stream::Usb3, Some(b)) if lane => (0, b.usb3),
            (Stream::Usb3, _) if lane => (0, if port.width == 2 { 32 } else { 16 }),
            (Stream::Usb3, _) => (0, 7),
        })
    }

    /// Marks the hops of a path as taken or free.
    fn reserve(&mut self, path: &[Hop], take: bool) {
        for h in path {
            if let Some(p) = self.port_mut(h.from) {
                p.hops_in.retain(|&x| x != h.hop);
                if take {
                    p.hops_in.push(h.hop);
                }
            }
            if let Some(p) = self.port_mut(Adapter { route: h.from.route, port: h.to }) {
                p.hops_out.retain(|&x| x != h.next);
                if take {
                    p.hops_out.push(h.next);
                }
            }
        }
    }

    /// Takes buffers from the ones with flow control, or gives them back.
    fn set_aside(&mut self, at: Adapter, count: u32, take: bool) -> Result<(), Error> {
        let Some(router) = self.router(at.route) else { return Ok(()) };
        let port = &router.ports[at.port as usize];
        // In USB4 only lanes have any.
        if count == 0 || (router.usb4 && port.kind != LANE) {
            return Ok(());
        }
        let now = port.buffers & 0x3ff;
        let then = if take { now + count } else { now.saturating_sub(count) };
        let word = port.buffers & !0x3ff | then & 0x3ff;
        if let Some(p) = self.port_mut(at) {
            p.buffers = word;
        }
        self.write(at.route, at.port, Space::Port, 4, &[word])
    }

    /// Stops a hop and waits for what was on its way.
    pub(crate) fn stop_hop(&mut self, at: Adapter, hop: u32) -> Result<(), Error> {
        let v = self.read(at.route, at.port, Space::Hops, hop * 2, 2)?;
        if v[0] >> 31 == 0 {
            return Ok(());
        }
        self.write(at.route, at.port, Space::Hops, hop * 2, &[v[0] & !(1 << 31), v[1]])?;
        self.wait(at, Space::Hops, hop * 2 + 1, 1 << 28, 0, 500)
    }

    /// Programs a path, from its end so that nothing gets in before the way
    /// is open.
    fn open(&mut self, path: &[Hop], stream: Stream) -> Result<(), Error> {
        let flow = stream != Stream::Video;
        let last = path.len() - 1;
        for (i, h) in path.iter().enumerate().rev() {
            self.stop_hop(h.from, h.hop)?;
            let old = self.read(h.from.route, h.from.port, Space::Hops, h.hop * 2, 2)?;
            let usb4 = self.router(h.from.route).is_some_and(|r| r.usb4);
            let lane = self.port(h.from).is_some_and(|p| p.kind == LANE);
            let mut route = h.next | (h.to as u32) << 11 | 1 << 31;
            let mut queue = stream.weight() | stream.priority() << 8;
            // What USB4 leaves to the maker of the router stays as it was.
            if lane || !usb4 {
                route |= h.granted << 17;
                queue |= (flow as u32) << 24;
            } else {
                route |= old[0] & 0x7f << 17;
                queue |= old[1] & 5 << 24;
            }
            if flow && i != last {
                queue |= 1 << 25;
            }
            self.write(h.from.route, h.from.port, Space::Hops, h.hop * 2, &[route, queue])?;
        }
        Ok(())
    }

    fn open_all(&mut self, tunnel: &Tunnel, streams: &[Stream]) -> Result<(), Error> {
        for path in &tunnel.paths {
            self.reserve(path, true);
        }
        // All of them, so that closing gives back what was taken.
        let mut done = Ok(());
        for h in tunnel.paths.iter().flatten() {
            done = done.and(self.set_aside(h.from, h.reserved, true));
        }
        done?;
        for (path, &stream) in tunnel.paths.iter().zip(streams) {
            self.open(path, stream)?;
        }
        Ok(())
    }

    /// Takes a tunnel down, in the routers that are still there.
    fn close(&mut self, t: &Tunnel) {
        let here = |m: &Self, at: Adapter| m.port(at).map(|p| p.adapter);
        for at in [t.from, t.to] {
            let Some(cap) = here(self, at) else { continue };
            let _ = match t.kind {
                TunnelKind::Usb3 => self.port_rmw(at, cap, USB3_ENABLE, USB3_VALID),
                TunnelKind::DisplayPort => {
                    if at == t.from {
                        // The graphics card must see the monitor leave.
                        let _ = self.port_rmw(at, cap + DP_CLEAR, 0, 1 << 9);
                    }
                    let _ = self.set_dp_hops(at, 0, 0);
                    self.port_rmw(at, cap, DP_ENABLE, 0)
                }
            };
        }
        for path in &t.paths {
            for h in path {
                if self.router(h.from.route).is_some() {
                    let _ = self.stop_hop(h.from, h.hop);
                    let _ = self.set_aside(h.from, h.reserved, false);
                }
            }
            self.reserve(path, false);
        }
        if t.kind == TunnelKind::DisplayPort && here(self, t.from).is_some() {
            self.free_dp_source(t.from);
        }
    }

    /// Closes the tunnels `which` picks and the ones through a router that
    /// is gone.
    pub(crate) fn drop_tunnels(&mut self, which: impl Fn(&Tunnel) -> bool) {
        let mut kept = Vec::new();
        for t in core::mem::take(&mut self.tunnels) {
            let gone = t.paths.iter().flatten().any(|h| self.router(h.from.route).is_none());
            if gone || which(&t) {
                self.close(&t);
                self.link.log(format_args!("{:?} tunnel to {} closed", t.kind, t.to));
            } else {
                kept.push(t);
            }
        }
        self.tunnels = kept;
    }

    // --- Bandwidth ---------------------------------------------------------

    /// Mbit/s a tunnel uses of the links it crosses.
    fn used(&mut self, t: &Tunnel) -> u32 {
        if t.kind == TunnelKind::DisplayPort {
            // The monitor may have settled for less than it could get.
            let cap = self.port(t.from).map_or(0, |p| p.adapter);
            if let Ok(v) = self.port_read(t.from, cap + DP_COMMON) {
                if v & TRAINED != 0 {
                    return dp_cap_bandwidth(v).min(t.bandwidth);
                }
            }
        }
        t.bandwidth
    }

    /// Mbit/s left on the way from a router to the host.
    fn available(&mut self, path: &[Hop]) -> u32 {
        let tunnels = self.tunnels.clone();
        let mut left = u32::MAX;
        for h in path {
            let to = Adapter { route: h.from.route, port: h.to };
            let Some(p) = self.port(to) else { continue };
            if p.kind != LANE {
                continue;
            }
            // A tenth stays free.
            let total = p.speed * p.width * 900;
            let used: u32 = tunnels.iter().filter(|t| t.crosses(to)).map(|t| self.used(t)).sum();
            left = left.min(total.saturating_sub(used));
        }
        left
    }

    // --- DisplayPort -------------------------------------------------------

    /// Connects every monitor that waits to a free output of the graphics
    /// card.
    pub(crate) fn connect_monitors(&mut self) {
        self.shrink_usb3();
        while let Some((from, to)) = self.next_monitor() {
            match self.connect_dp(from, to) {
                Ok(mbps) => self.link.log(format_args!("monitor on {to}: connected, {mbps} Mbit/s")),
                Err(e) => {
                    self.link.log(format_args!("monitor on {to}: not connected: {e:?}"));
                    if let Some(p) = self.port_mut(to) {
                        p.failed = true;
                    }
                }
            }
        }
        self.grow_usb3();
    }

    fn next_monitor(&mut self) -> Option<(Adapter, Adapter)> {
        let mut sources = Vec::new();
        let mut waiting = Vec::new();
        for r in &self.routers {
            for (i, p) in r.ports.iter().enumerate() {
                let at = Adapter { route: r.route, port: i as u8 };
                if self.tunnels.iter().any(|t| t.from == at || t.to == at) {
                    continue;
                }
                if p.kind == DP_IN && p.source {
                    sources.push(at);
                } else if p.kind == DP_OUT && !p.failed {
                    waiting.push((at, p.adapter, r.generation()));
                }
            }
        }
        for (to, cap, generation) in waiting {
            // An input further down only reaches what hangs from the same
            // port of the host.
            let from = sources.iter().find(|s| s.route != to.route && (s.route == 0 || port_at(s.route, 0) == port_at(to.route, 0)));
            let Some(&from) = from else { continue };
            if generation >= 2 && self.port_read(to, cap + DP_PLUGGED).is_ok_and(|v| v & 1 << 6 != 0) {
                return Some((from, to));
            }
        }
        None
    }

    fn connect_dp(&mut self, from: Adapter, to: Adapter) -> Result<u32, Error> {
        // Worked out one at a time: they share links, not hops.
        let streams = [Stream::Video, Stream::Aux, Stream::Aux];
        let mut paths: Vec<Vec<Hop>> = Vec::new();
        for (a, b, end, stream) in
            [(from, to, VIDEO_HOP, Stream::Video), (from, to, AUX_HOP, Stream::Aux), (to, from, AUX_HOP, Stream::Aux)]
        {
            let path = self.path(a, b, end, stream);
            match path {
                Ok(p) => {
                    self.reserve(&p, true);
                    paths.push(p);
                }
                Err(e) => {
                    paths.iter().for_each(|p| self.reserve(p, false));
                    return Err(e);
                }
            }
        }
        let available = self.available(&paths[0]);
        if !self.take_dp_source(from) {
            paths.iter().for_each(|p| self.reserve(p, false));
            if let Some(p) = self.port_mut(from) {
                p.source = false;
            }
            return Err(Error::Unavailable);
        }
        let bandwidth = match self.exchange_dp(from, to, available) {
            Ok(mbps) => mbps,
            Err(e) => {
                paths.iter().for_each(|p| self.reserve(p, false));
                self.free_dp_source(from);
                return Err(e);
            }
        };
        let tunnel = Tunnel { kind: TunnelKind::DisplayPort, from, to, paths, bandwidth };
        let done = self.open_all(&tunnel, &streams).and_then(|()| {
            for at in [from, to] {
                self.set_dp_hops(at, VIDEO_HOP, AUX_HOP)?;
                let cap = self.port(at).map_or(0, |p| p.adapter);
                self.port_rmw(at, cap, 0, DP_ENABLE)?;
            }
            Ok(bandwidth)
        });
        match done {
            Ok(_) => self.tunnels.push(tunnel),
            Err(_) => self.close(&tunnel),
        }
        done
    }

    /// Lets each end know what the other can do, cut down to what the links
    /// have left; returns the Mbit/s the monitor may use.
    fn exchange_dp(&mut self, from: Adapter, to: Adapter, available: u32) -> Result<u32, Error> {
        let (input, output) = (self.port(from).map_or(0, |p| p.adapter), self.port(to).map_or(0, |p| p.adapter));
        let Some(r) = self.router(to.route) else { return Err(Error::Unavailable) };
        let titan = r.titan_ridge();
        if r.usb4 && self.router(from.route).is_some_and(|r| r.usb4) {
            // The output says when its own capabilities can be read.
            self.port_rmw(to, output + DP_HANDSHAKE, 0, 1 << 25 | 1 << 26)?;
            self.wait(to, Space::Port, output + DP_HANDSHAKE, 1 << 25, 0, 3000)?;
        }
        let input_cap = self.port_read(from, input + DP_LOCAL)?;
        let output_cap = self.port_read(to, output + DP_LOCAL)?;
        self.write(to.route, to.port, Space::Port, output + DP_REMOTE, &[input_cap])?;
        let (mut cap, mbps) = dp_fit(input_cap, output_cap, available).ok_or(Error::Unavailable)?;
        if titan {
            // Its repeaters do not follow the way a source looks for them.
            cap |= LTTPR_NOT_SUPPORTED;
        }
        self.write(from.route, from.port, Space::Port, input + DP_REMOTE, &[cap])?;
        Ok(mbps)
    }

    /// Before USB4 the adapters are told their hops.
    fn set_dp_hops(&mut self, at: Adapter, video: u32, aux: u32) -> Result<(), Error> {
        if self.router(at.route).is_none_or(|r| r.usb4) {
            return Ok(());
        }
        let cap = self.port(at).map_or(0, |p| p.adapter);
        self.port_rmw(at, cap + DP_HOPS, 0x7ff << 16, video << 16)?;
        self.port_rmw(at, cap + DP_HOPS + 1, 0x3f_ffff, aux | aux << 11)
    }

    // --- USB 3 -------------------------------------------------------------

    /// Extends the USB 3 of the host to a new router; false when there is
    /// nothing to extend.
    pub(crate) fn connect_usb3(&mut self, route: u64) -> Result<bool, Error> {
        let Some(r) = self.router(route) else { return Ok(false) };
        let (Some(up), true, depth) = (r.find(USB3_UP), r.usb4_link, r.depth) else { return Ok(false) };
        let Some(lane) = self.port(Adapter { route, port: r.upstream }).and_then(|p| p.remote) else {
            return Ok(false);
        };
        debug_assert_eq!(child_route(lane.route, depth - 1, lane.port), route);
        let Some(parent) = self.router(lane.route) else { return Ok(false) };
        let Some(down) = parent.usb3_down(lane.port) else { return Ok(false) };
        if lane.route != 0 && !self.tunnels.iter().any(|t| t.kind == TunnelKind::Usb3 && t.to.route == lane.route) {
            return Ok(false);
        }
        let there = self.path(down, up, FIRST_HOP, Stream::Usb3)?;
        let back = self.path(up, down, FIRST_HOP, Stream::Usb3)?;
        let left = self.available(&there);
        let mut tunnel = Tunnel { kind: TunnelKind::Usb3, from: down, to: up, paths: vec![there, back], bandwidth: 0 };
        if lane.route == 0 {
            // What the host sets aside covers everything behind it too.
            tunnel.bandwidth = self.usb3_rate(down, up)?.min(left);
            self.set_usb3_bandwidth(down, tunnel.bandwidth, tunnel.bandwidth)?;
        }
        let done = self.open_all(&tunnel, &[Stream::Usb3, Stream::Usb3]).and_then(|()| {
            for at in [down, up] {
                let cap = self.port(at).map_or(0, |p| p.adapter);
                self.port_rmw(at, cap, 0, USB3_ENABLE | USB3_VALID)?;
            }
            Ok(true)
        });
        match done {
            Ok(_) => self.tunnels.push(tunnel),
            Err(_) => self.close(&tunnel),
        }
        done
    }

    /// Mbit/s both ends can do, less what the encoding takes.
    fn usb3_rate(&mut self, down: Adapter, up: Adapter) -> Result<u32, Error> {
        let mut rate = 20_000;
        for at in [down, up] {
            let cap = self.port(at).map_or(0, |p| p.adapter);
            if self.port_read(at, cap + 4)? >> 12 & 0x7f != 1 {
                rate = 10_000;
            }
        }
        // The hosts' adapters cannot be given more than this.
        Ok((rate * 9 / 10).min(16_376))
    }

    /// Sets what is kept for USB 3 on the way up and down. The adapter's own
    /// controller changes the same registers, hence the request.
    fn set_usb3_bandwidth(&mut self, host: Adapter, up: u32, down: u32) -> Result<(), Error> {
        let cap = self.port(host).map_or(0, |p| p.adapter);
        self.usb3_request(host, cap, true)?;
        let done = self.write_usb3_bandwidth(host, cap, up, down);
        self.usb3_request(host, cap, false)?;
        done
    }

    fn usb3_request(&mut self, host: Adapter, cap: u32, on: bool) -> Result<(), Error> {
        let bit = if on { USB3_REQUEST } else { 0 };
        self.port_rmw(host, cap + 2, USB3_REQUEST, bit)?;
        self.wait(host, Space::Port, cap + 1, USB3_REQUEST, bit, 1500)
    }

    fn write_usb3_bandwidth(&mut self, host: Adapter, cap: u32, up: u32, down: u32) -> Result<(), Error> {
        // What a host can be given fits without a coarser scale.
        self.port_rmw(host, cap + 3, 0x3f, 0)?;
        self.port_rmw(host, cap + 2, 0xff_ffff, usb3_units(up) | usb3_units(down) << 12)
    }

    /// Leaves USB 3 what it uses right now, to see what monitors can have.
    fn shrink_usb3(&mut self) {
        self.resize_usb3(|m, t, _| {
            let cap = m.port(t.from).map_or(0, |p| p.adapter);
            let scale = m.port_read(t.from, cap + 3)? & 0x3f;
            let v = m.port_read(t.from, cap + 1)?;
            let used = usb3_mbps((v & 0xfff).max(v >> 12 & 0xfff), scale);
            Ok(used.max(USB3_LEAST).min(t.bandwidth))
        });
    }

    /// Gives USB 3 what the monitors left.
    fn grow_usb3(&mut self) {
        self.resize_usb3(|m, t, left| Ok(m.usb3_rate(t.from, t.to)?.min(left + t.bandwidth)));
    }

    fn resize_usb3(&mut self, want: impl Fn(&mut Self, &Tunnel, u32) -> Result<u32, Error>) {
        for i in 0..self.tunnels.len() {
            let t = self.tunnels[i].clone();
            if t.kind != TunnelKind::Usb3 || t.from.route != 0 {
                continue;
            }
            let left = self.available(&t.paths[0]);
            let done = want(self, &t, left).and_then(|mbps| {
                if mbps != t.bandwidth {
                    self.set_usb3_bandwidth(t.from, mbps, mbps)?;
                    self.tunnels[i].bandwidth = mbps;
                }
                Ok(())
            });
            if let Err(e) = done {
                self.link.log(format_args!("{}: USB 3 bandwidth: {e:?}", t.from));
            }
        }
    }
}

/// Bandwidth as the adapter counts it: 512 bytes a microframe, 8000 of them
/// a second.
fn usb3_units(mbps: u32) -> u32 {
    (mbps * 125).div_ceil(512)
}

/// The other way round, in units `scale` times doubled.
fn usb3_mbps(units: u32, scale: u32) -> u32 {
    (((units as u64) << 9 << scale) / 125) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_cut_to_fit() {
        let hbr3x4 = 3 << 8 | 2 << 12;
        let hbr2x4 = 2 << 8 | 2 << 12 | 0x55;
        assert_eq!(dp_fit(hbr3x4, hbr3x4, 30_000), Some((hbr3x4, 25_920)));
        // The slower end decides, and is told nothing new.
        assert_eq!(dp_fit(hbr3x4, hbr2x4, 17_280), Some((hbr2x4, 17_280)));
        // Two fast lanes before four slower ones that carry less.
        assert_eq!(dp_fit(hbr3x4, hbr3x4, 13_000), Some((3 << 8 | 1 << 12, 12_960)));
        assert_eq!(dp_fit(hbr2x4, hbr3x4, 13_000), Some((1 << 8 | 2 << 12, 8_640)));
        assert_eq!(dp_fit(hbr2x4, hbr2x4, 2_000).map(|x| x.0 & 0xff), Some(0x55));
        assert_eq!(dp_fit(hbr3x4, hbr3x4, 1_000), None);
        // Faster than what is known here counts as the fastest that is.
        assert_eq!(dp_cap_bandwidth(6 << 8 | 2 << 12), 25_920);
    }

    #[test]
    fn usb3_bandwidth() {
        // 900 Mbit/s are 112500 bytes a microframe.
        assert_eq!(usb3_units(900), 220);
        assert_eq!(usb3_units(16_376), 3999);
        assert_eq!(usb3_mbps(220, 0), 901);
        assert_eq!(usb3_mbps(110, 1), 901);
    }
}
