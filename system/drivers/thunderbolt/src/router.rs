//! Bringing up a router: its adapters, buffers, link and clock.

use alloc::vec;
use alloc::vec::Vec;

use crate::{Adapter, Error, Link, Manager, Space};

pub const LANE: u32 = 1;
pub const DP_IN: u32 = 0x0e_0101;
pub const DP_OUT: u32 = 0x0e_0102;
const PCIE_DOWN: u32 = 0x10_0101;
const PCIE_UP: u32 = 0x10_0102;
pub const USB3_DOWN: u32 = 0x20_0101;
pub const USB3_UP: u32 = 0x20_0102;

/// First hop of a path that is not the control channel's.
pub const FIRST_HOP: u32 = 8;

// Capabilities of an adapter and of a router.
const CAP_PHY: u8 = 1;
const CAP_TIME: u8 = 3;
const CAP_ADAPTER: u8 = 4;
const CAP_VENDOR: u8 = 5;
const CAP_USB4: u8 = 6;
const VENDOR_PLUG: u8 = 1;
const VENDOR_TIME: u8 = 3;
const VENDOR_LINK: u8 = 6;

// Router registers.
const ROUTER_CONTROL: u32 = 5;
const VALID: u32 = 1 << 31;
const USB3_TUNNELS: u32 = 1 << 25;
const NO_THUNDERBOLT_3: u32 = 1 << 23; // in this connection manager
const ROUTER_STATUS: u32 = 6;
const READY: u32 = 1 << 24;
const CONFIGURED: u32 = 1 << 25;
const OP_DATA: u32 = 9;
const OP_META: u32 = 25;
const OP: u32 = 26;
const OP_GO: u32 = 1 << 31;

const QUERY_DP: u32 = 0x10;
const ALLOC_DP: u32 = 0x11;
const FREE_DP: u32 = 0x12;
const BUFFERS: u32 = 0x33;

// USB4 port, from its capability.
const USB4_PORT_CONTROL: u32 = 18;
const BONDING: u32 = 1 << 8;
const TBT3_MODE: u32 = 1 << 9;
const USB4_PORT_RESET: u32 = 19;
const PORT_RESET: u32 = 1 << 0;
const PORT_CONFIGURED: u32 = 1 << 3;

// Lanes, from their capability.
const LANE_CONTROL: u32 = 1;
const LANE_BOND: u32 = 1 << 15;
const WIDTH_DUAL: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Port {
    /// 0 when not implemented.
    pub kind: u32,
    pub phy: u32,
    pub adapter: u32,
    pub(crate) usb4: u32,
    time: u32,
    /// Buffers, and the word that holds those without flow control.
    pub(crate) buffers: u32,
    pub(crate) control_buffers: u32,
    pub(crate) max_in: u32,
    pub(crate) max_out: u32,
    /// The other lane of the link.
    pub pair: Option<u8>,
    pub(crate) second: bool,
    pub remote: Option<Adapter>,
    /// Lanes of the link in use, 1 or 2, and their speed in Gbit/s.
    pub width: u32,
    pub speed: u32,
    /// Hops in use, by number.
    pub(crate) hops_in: Vec<u32>,
    pub(crate) hops_out: Vec<u32>,
    /// A DisplayPort input the graphics card can use.
    pub source: bool,
    /// A monitor that could not be connected; not tried again until it is
    /// plugged in again.
    pub failed: bool,
}

/// Buffers the router asks for, per kind of tunnel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buffers {
    pub usb3: u32,
    pub dp_aux: u32,
    pub dp_main: u32,
}

#[derive(Clone, Debug)]
pub struct Router {
    pub route: u64,
    pub depth: u32,
    pub vendor: u16,
    pub device: u16,
    pub usb4: bool,
    /// Adapter towards the host.
    pub upstream: u8,
    max_port: u8,
    first_cap: u32,
    plug_events: u32,
    /// The link to the host runs in USB4 mode, not in Thunderbolt 3's.
    pub(crate) usb4_link: bool,
    time: u32,
    vendor_time: u32,
    link_control: u32,
    pub buffers: Option<Buffers>,
    /// By number; 0 is the router itself.
    pub ports: Vec<Port>,
}

impl Router {
    /// Thunderbolt generation; DisplayPort is tunnelled from the second on.
    pub(crate) fn generation(&self) -> u32 {
        match (self.usb4, self.vendor, self.device) {
            (true, ..) => 4,
            (_, 0x8086, 0x1576 | 0x1578 | 0x15c0 | 0x15d3 | 0x15da | 0x15e7 | 0x15ea | 0x15ef | 0x8a0d | 0x8a17) => 3,
            (_, 0x8086, 0x156b | 0x156d | 0x157e) => 2,
            _ => 1,
        }
    }

    fn alpine_ridge(&self) -> bool {
        matches!(self.device, 0x1576 | 0x1578 | 0x15c0 | 0x15d3 | 0x15da)
    }

    pub(crate) fn titan_ridge(&self) -> bool {
        self.vendor == 0x8086 && matches!(self.device, 0x15e7 | 0x15ea | 0x15ef)
    }

    fn at(&self, port: usize) -> Adapter {
        Adapter { route: self.route, port: port as u8 }
    }

    /// First lanes of the links that lead away from the host.
    pub(crate) fn downstream(&self) -> Vec<Adapter> {
        let up = Some(self.upstream);
        (1..self.ports.len())
            .filter(|&i| {
                let p = &self.ports[i];
                p.kind == LANE && !p.second && (self.route == 0 || (Some(i as u8) != up && p.pair != up))
            })
            .map(|i| self.at(i))
            .collect()
    }

    /// The USB 3 adapter that belongs to the link of a lane: they come in
    /// the same order.
    pub(crate) fn usb3_down(&self, lane: u8) -> Option<Adapter> {
        let index = self.downstream().iter().position(|a| a.port == lane)?;
        let mut usb3 = (1..self.ports.len()).filter(|&i| self.ports[i].kind == USB3_DOWN);
        usb3.nth(index).map(|i| self.at(i))
    }

    pub(crate) fn find(&self, kind: u32) -> Option<Adapter> {
        self.ports.iter().position(|p| p.kind == kind).map(|i| self.at(i))
    }
}

impl<L: Link> Manager<L> {
    /// Reads who the router is, gives it its place and finds its adapters.
    pub(crate) fn identify(&mut self, route: u64, parent: Option<Adapter>) -> Result<Router, Error> {
        let depth = match parent {
            Some(p) => self.router(p.route).ok_or(Error::Unavailable)?.depth + 1,
            None => 0,
        };
        let (head, upstream) = self.request(crate::packet::READ, route, crate::address(0, Space::Router, 0, 5), &[])?;
        let version = head[4] >> 24;
        let usb4 = version >> 5 != 0;
        let mut router = Router {
            route,
            depth,
            vendor: head[0] as u16,
            device: (head[0] >> 16) as u16,
            usb4,
            upstream,
            max_port: (head[1] >> 14 & 0x3f) as u8,
            first_cap: head[1] & 0xff,
            plug_events: 0,
            usb4_link: false,
            time: 0,
            vendor_time: 0,
            link_control: 0,
            buffers: None,
            ports: Vec::new(),
        };
        let mut place =
            [head[1] & !(0x3f << 8 | 7 << 20) | (upstream as u32) << 8 | depth << 20, route as u32, (route >> 32) as u32 | 1 << 31]
                .to_vec();
        if usb4 {
            // How long to wait before repeating an event, and which version
            // of USB4 this connection manager follows.
            let manager = if version >> 5 < 2 { 0x10 } else { 0x20 };
            place.push(head[4] & !0xffff | manager << 8 | 0xa);
        }
        self.write(route, 0, Space::Router, 1, &place)?;
        self.capabilities(&mut router)?;
        match parent {
            Some(parent) if usb4 => self.prepare(&mut router, parent)?,
            None if usb4 => {}
            _ => self.plug_events(&router, head[4])?,
        }
        router.ports = self.read_ports(&router)?;
        Ok(router)
    }

    fn capabilities(&mut self, r: &mut Router) -> Result<(), Error> {
        let mut at = r.first_cap;
        // A list that loops would never end.
        for _ in 0..64 {
            if at == 0 || at >= 0xffff {
                break;
            }
            let head = self.read(r.route, 0, Space::Router, at, 2)?;
            let mut next = head[0] & 0xff;
            match (head[0] >> 8) as u8 {
                CAP_TIME => r.time = at,
                CAP_VENDOR => {
                    match (head[0] >> 16) as u8 {
                        VENDOR_PLUG => r.plug_events = at,
                        VENDOR_TIME => r.vendor_time = at,
                        VENDOR_LINK => r.link_control = at,
                        _ => {}
                    }
                    // Long ones carry the place of the next in a second word.
                    if head[0] >> 24 == 0 {
                        next = head[1] & 0xffff;
                    }
                }
                _ => {}
            }
            at = next;
        }
        Ok(())
    }

    /// Thunderbolt 3 and before: has the router report plugs.
    fn plug_events(&mut self, r: &Router, word: u32) -> Result<(), Error> {
        if r.plug_events == 0 {
            return Err(Error::Unavailable);
        }
        self.write(r.route, 0, Space::Router, 4, &[word & !0xff | 0xff])?;
        // Off: the reports about its own USB controller, where there is one
        // and it does not need them.
        let first = matches!(r.device, 0x1513 | 0x151a | 0x1549);
        let usb = if first || r.alpine_ridge() { 0 } else { 1 << 2 };
        self.rmw(r.route, 0, Space::Router, r.plug_events + 1, 0x7c, usb)
    }

    /// A USB4 router is told what will be tunnelled to it, before its
    /// adapters are looked at.
    fn prepare(&mut self, r: &mut Router, parent: Adapter) -> Result<(), Error> {
        let above = self.router(parent.route).ok_or(Error::Unavailable)?;
        let usb3 = above.usb3_down(parent.port).is_some();
        let cap = above.ports[parent.port as usize].usb4;
        r.usb4_link = cap != 0 && self.port_read(parent, cap + USB4_PORT_CONTROL)? & TBT3_MODE == 0;
        let set = if r.usb4_link && usb3 { USB3_TUNNELS } else { 0 };
        self.rmw(r.route, 0, Space::Router, ROUTER_CONTROL, NO_THUNDERBOLT_3, set)?;
        self.wait(r.at(0), Space::Router, ROUTER_STATUS, READY, READY, 500)
    }

    /// The router may use its tunnels from here on.
    pub(crate) fn set_valid(&mut self, route: u64) -> Result<(), Error> {
        if !self.router(route).is_some_and(|r| r.usb4) {
            return Ok(());
        }
        self.rmw(route, 0, Space::Router, ROUTER_CONTROL, 0, VALID)?;
        self.wait(Adapter { route, port: 0 }, Space::Router, ROUTER_STATUS, CONFIGURED, CONFIGURED, 500)
    }

    pub(crate) fn read_ports(&mut self, r: &Router) -> Result<Vec<Port>, Error> {
        let mut ports = vec![Port::default(); r.max_port as usize + 1];
        for i in 1..=r.max_port {
            let at = r.at(i as usize);
            let words = match self.read(r.route, i, Space::Port, 0, 8) {
                Ok(w) => w,
                Err(Error::NoSpace) => continue,
                Err(e) => return Err(e),
            };
            let p = &mut ports[i as usize];
            p.kind = words[2] & 0xff_ffff;
            p.buffers = words[4];
            p.max_in = words[5] & 0x7ff;
            p.max_out = words[5] >> 11 & 0x7ff;
            p.width = 1;
            p.control_buffers = 2;
            let mut cap = words[1] & 0xff;
            for _ in 0..32 {
                if cap == 0 || p.kind == 0 {
                    break;
                }
                let head = self.port_read(at, cap)?;
                match (head >> 8) as u8 {
                    CAP_PHY => p.phy = cap,
                    CAP_TIME => p.time = cap,
                    CAP_ADAPTER => p.adapter = cap,
                    CAP_USB4 => p.usb4 = cap,
                    _ => {}
                }
                cap = head & 0xff;
            }
            if p.kind != LANE && p.adapter == 0 {
                // Without its registers there is nothing to tunnel to.
                p.kind = 0;
            }
            if p.kind == LANE && p.usb4 != 0 {
                let hop = self.read(r.route, i, Space::Hops, 0, 2)?;
                p.control_buffers = hop[0] >> 17 & 0x7f;
            }
        }
        // Lanes come in pairs, one after the other.
        let mut i = 1;
        while i + 1 < ports.len() {
            if ports[i].kind == LANE && ports[i + 1].kind == LANE {
                ports[i].pair = Some(i as u8 + 1);
                ports[i + 1].pair = Some(i as u8);
                ports[i + 1].second = true;
                i += 1;
            }
            i += 1;
        }
        Ok(ports)
    }

    /// Adds the router to the known ones, once its buffers are known.
    pub(crate) fn finish(&mut self, mut r: Router) -> Result<(), Error> {
        if r.usb4 {
            r.buffers = match self.buffers(&r) {
                Ok(b) => b,
                Err(Error::Timeout) => return Err(Error::Timeout),
                Err(_) => None,
            };
        }
        self.routers.push(r);
        Ok(())
    }

    fn buffers(&mut self, r: &Router) -> Result<Option<Buffers>, Error> {
        let (status, meta) = self.operation(r.route, BUFFERS, 0)?;
        let count = (meta & 0xff).min(16);
        if status != 0 || count == 0 {
            return Ok(None);
        }
        // By index: USB 3, DisplayPort AUX, DisplayPort video, PCI Express,
        // host to host.
        let mut value = [None; 6];
        for w in self.read(r.route, 0, Space::Router, OP_DATA, count)? {
            if let Some(v) = value.get_mut(w as u16 as usize) {
                *v = Some(w >> 16);
            }
        }
        let has = |kinds: &[u32]| r.ports.iter().any(|p| kinds.contains(&p.kind));
        let lanes = r.ports.iter().filter(|p| p.kind == LANE).count();
        let [_, usb3, aux, main, pcie, host] = value;
        // What it left out can only be done without if it is not used.
        let missing = (r.route == 0 && host.is_none())
            || ((lanes > 2 || has(&[DP_OUT])) && main.is_none())
            || ((lanes > 2 || has(&[DP_IN, DP_OUT])) && aux.is_none())
            || (has(&[USB3_DOWN, USB3_UP]) && usb3.is_none())
            || (has(&[PCIE_DOWN, PCIE_UP]) && pcie.is_none());
        if missing {
            return Ok(None);
        }
        let mut main = main.unwrap_or(0);
        if (r.vendor, r.device) == (0x8087, 0x0b26) && main == 56 {
            // Goshen Ridge asks for more than two monitors would leave.
            main = 18;
        }
        Ok(Some(Buffers { usb3: usb3.unwrap_or(0), dp_aux: aux.unwrap_or(0), dp_main: main }))
    }

    /// Has the router carry out an operation: its status and what it left in
    /// the metadata. `Unavailable` when it does not know the operation.
    fn operation(&mut self, route: u64, op: u32, meta: u32) -> Result<(u32, u32), Error> {
        self.write(route, 0, Space::Router, OP_META, &[meta])?;
        self.write(route, 0, Space::Router, OP, &[op | OP_GO])?;
        self.wait(Adapter { route, port: 0 }, Space::Router, OP, OP_GO, 0, 500)?;
        let done = self.read(route, 0, Space::Router, OP_META, 2)?;
        if done[1] & 1 << 30 != 0 {
            return Err(Error::Unavailable);
        }
        Ok((done[1] >> 24 & 0x3f, done[0]))
    }

    // --- DisplayPort inputs ------------------------------------------------

    /// Notes which inputs of the router the graphics card can reach.
    pub(crate) fn find_dp_sources(&mut self, route: u64) {
        let Some(r) = self.router(route) else { return };
        if !r.usb4 {
            return;
        }
        for i in 1..=r.max_port {
            let at = Adapter { route, port: i };
            if self.port(at).is_some_and(|p| p.kind == DP_IN) {
                let free = self.dp_operation(at, QUERY_DP);
                if let Some(p) = self.port_mut(at) {
                    p.source = free;
                }
            }
        }
    }

    fn dp_operation(&mut self, input: Adapter, op: u32) -> bool {
        match self.operation(input.route, op, input.port as u32) {
            Ok((status, _)) => status == 0,
            // A router that does not know them has nothing to share.
            Err(e) => e == Error::Unavailable,
        }
    }

    pub(crate) fn take_dp_source(&mut self, input: Adapter) -> bool {
        self.dp_operation(input, ALLOC_DP)
    }

    pub(crate) fn free_dp_source(&mut self, input: Adapter) {
        self.dp_operation(input, FREE_DP);
    }

    // --- Links -------------------------------------------------------------

    /// Takes down the tunnels and links the firmware left.
    pub(crate) fn reset_host(&mut self, r: &Router) {
        for (i, p) in r.ports.iter().enumerate() {
            let at = r.at(i);
            let _ = match p.kind {
                LANE if p.usb4 != 0 => self.reset_port(at, p.usb4),
                DP_IN | DP_OUT => self.port_rmw(at, p.adapter, 3 << 30, 0),
                USB3_DOWN | USB3_UP => self.port_rmw(at, p.adapter, 1 << 31, 1 << 30),
                PCIE_DOWN | PCIE_UP => self.port_rmw(at, p.adapter, 1 << 31, 0),
                // The second lane of a link has no paths.
                _ => continue,
            };
            for hop in FIRST_HOP..=p.max_in {
                if self.stop_hop(at, hop).is_err() {
                    break;
                }
            }
        }
    }

    fn reset_port(&mut self, at: Adapter, cap: u32) -> Result<(), Error> {
        self.port_rmw(at, cap + USB4_PORT_RESET, 0, PORT_RESET)?;
        self.link.sleep_ms(10);
        self.port_rmw(at, cap + USB4_PORT_RESET, PORT_RESET, 0)
    }

    /// The registers of a link in the link controller of a Thunderbolt 3
    /// router.
    fn link_registers(&mut self, at: Adapter) -> Result<u32, Error> {
        let lc = self.router(at.route).map_or(0, |r| r.link_control);
        if lc == 0 {
            return Err(Error::Unavailable);
        }
        let layout = self.read1(at.route, 0, Space::Router, lc + 2)?;
        Ok(lc + (layout >> 8 & 0xff) + (layout >> 16 & 0xfff) * ((at.port as u32 - 1) / 2))
    }

    /// Joins the two lanes of a link when both ends can.
    pub(crate) fn widen(&mut self, down: Adapter, up: Adapter) {
        if let Err(e) = self.bond(down, up) {
            self.link.log(format_args!("{down}: lanes not joined: {e:?}"));
        }
        for at in [down, up] {
            if let Err(e) = self.read_link(at) {
                self.link.log(format_args!("{at}: link not read: {e:?}"));
            }
        }
    }

    fn bond(&mut self, down: Adapter, up: Adapter) -> Result<(), Error> {
        let mut lanes = Vec::new();
        for at in [up, down] {
            let Some(p) = self.port(at) else { return Ok(()) };
            let Some(pair) = p.pair else { return Ok(()) };
            let pair = Adapter { route: at.route, port: pair };
            let Some(other) = self.port(pair) else { return Ok(()) };
            lanes.push(((at, p.phy), (pair, other.phy)));
        }
        let r = self.router(up.route).ok_or(Error::Unavailable)?;
        let allowed = if r.usb4 {
            let cap = self.port(up).map_or(0, |p| p.usb4);
            cap != 0 && self.port_read(up, cap + USB4_PORT_CONTROL)? & BONDING != 0
        } else {
            let link = self.link_registers(up)?;
            self.read1(up.route, 0, Space::Router, link + 0x8d)? & 1 << 12 != 0
        };
        if !allowed {
            return Ok(());
        }
        for &((at, phy), _) in &lanes {
            // Links of 40 Gbit/s a lane join by themselves.
            if self.port_read(at, phy)? >> 20 & 2 == 0 || self.speed(at, phy)? == 40 {
                return Ok(());
            }
        }
        let (_, (second, phy)) = lanes[1];
        if !matches!(self.port_read(second, phy + 1)? >> 26 & 0xf, 2..=6) {
            return Ok(());
        }
        let first = lanes[1].0;
        if self.port_read(first.0, first.1 + LANE_CONTROL)? >> 20 & 0x3f == 1 {
            for &(a, b) in &lanes {
                for (at, phy) in [a, b] {
                    self.port_rmw(at, phy + LANE_CONTROL, 0x30, WIDTH_DUAL << 4)?;
                }
            }
            // Asked of the end nearer the host, once both agree.
            self.port_rmw(first.0, first.1 + LANE_CONTROL, 0, LANE_BOND)?;
        }
        for &((at, phy), _) in &lanes {
            self.wait(at, Space::Port, phy + LANE_CONTROL, 0x3f << 20, 2 << 20, 100)?;
        }
        Ok(())
    }

    fn speed(&mut self, at: Adapter, phy: u32) -> Result<u32, Error> {
        Ok(match self.port_read(at, phy + LANE_CONTROL)? >> 16 & 0xf {
            2 => 40,
            4 => 20,
            _ => 10,
        })
    }

    /// Width, speed and buffers of a link as it is now.
    fn read_link(&mut self, at: Adapter) -> Result<(), Error> {
        let phy = self.port(at).map_or(0, |p| p.phy);
        let speed = self.speed(at, phy)?;
        let wide = self.port_read(at, phy + LANE_CONTROL)? >> 20 & 0x3f != 1;
        let buffers = self.port_read(at, 4)?;
        if let Some(p) = self.port_mut(at) {
            p.width = if wide { 2 } else { 1 };
            p.speed = speed;
            p.buffers = buffers;
        }
        Ok(())
    }

    /// Tells both ends that the link is set up, so that it comes back by
    /// itself after sleep.
    pub(crate) fn set_configured(&mut self, down: Adapter, up: Adapter) -> Result<(), Error> {
        for at in [down, up] {
            let cap = self.port(at).map_or(0, |p| p.usb4);
            if cap != 0 {
                self.port_rmw(at, cap + USB4_PORT_RESET, 0, PORT_CONFIGURED)?;
            } else if self.router(at.route).is_some_and(|r| !r.usb4 && r.generation() >= 2) {
                let link = self.link_registers(at)?;
                let lane = if at.port & 1 != 0 { 1 << 16 } else { 1 << 20 };
                let upstream = if at == up { 1 << 30 } else { 0 };
                self.rmw(at.route, 0, Space::Router, link + 0x96, 0, lane | upstream)?;
            }
        }
        Ok(())
    }

    /// The other end is gone: the link goes back to how it starts.
    pub(crate) fn link_down(&mut self, at: Adapter) {
        let Some(p) = self.port(at) else { return };
        let (phy, usb4, time) = (p.phy, p.usb4, p.time);
        let pair = p.pair.map(|port| Adapter { route: at.route, port });
        let _ = self.port_rmw(at, phy + LANE_CONTROL, 0x30 | LANE_BOND, 1 << 4);
        if let Some(pair) = pair {
            let phy = self.port(pair).map_or(0, |p| p.phy);
            if phy != 0 {
                let _ = self.port_rmw(pair, phy + LANE_CONTROL, 0x30, 1 << 4);
            }
        }
        if usb4 != 0 {
            let _ = self.port_rmw(at, usb4 + USB4_PORT_RESET, PORT_CONFIGURED, 0);
        }
        if time != 0 {
            let _ = self.port_rmw(at, time + 6, 0, 1 << 1);
        }
    }

    // --- Time --------------------------------------------------------------

    /// Starts the clock the routers share, which the tunnelled monitors
    /// recover their pixel clock from.
    pub(crate) fn start_time(&mut self, route: u64) -> Result<(), Error> {
        let Some(r) = self.router(route) else { return Ok(()) };
        let (time, usb4, vendor) = (r.time, r.usb4, r.vendor_time);
        if time == 0 {
            return Ok(());
        }
        let up = Adapter { route, port: r.upstream };
        let down = if route == 0 { None } else { self.port(up).and_then(|p| p.remote) };
        if let Some(down) = down {
            self.set_rate(route, time, 0)?;
            for at in [up, down] {
                self.sync(at, false)?;
            }
            if usb4 {
                self.post_time(route, time)?;
            }
            self.disrupt(route, time, usb4, vendor, true)?;
        }
        if usb4 {
            // How the frequency is followed, for a packet every 16 µs.
            self.rmw(route, 0, Space::Router, time, 0x7ff << 16, 800 << 16)?;
            let average = 8 | 8 << 6 | 8 << 12 | 8 << 18;
            self.rmw(route, 0, Space::Router, time + 15, 0xff_ffff, average)?;
        }
        if let Some(down) = down {
            let one_way = self.read1(route, 0, Space::Router, time)? & 1 << 30 != 0;
            for at in [up, down] {
                let cap = self.port(at).map_or(0, |p| p.time);
                if one_way && cap != 0 {
                    self.port_rmw(at, cap + 3, 1 << 29, 0)?;
                }
            }
        }
        self.set_rate(route, time, 16)?;
        if let Some(down) = down {
            for at in [up, down] {
                self.sync(at, true)?;
            }
            self.disrupt(route, time, usb4, vendor, false)?;
        }
        Ok(())
    }

    fn set_rate(&mut self, route: u64, time: u32, rate: u32) -> Result<(), Error> {
        self.rmw(route, 0, Space::Router, time + 3, 0xffff << 16, rate << 16)
    }

    fn sync(&mut self, at: Adapter, on: bool) -> Result<(), Error> {
        let cap = self.port(at).map_or(0, |p| p.time);
        if cap == 0 {
            return Ok(());
        }
        let (clear, set) = if on { (2, 0) } else { (0, 2) };
        self.port_rmw(at, cap + 6, clear, set)
    }

    /// Marks the time as not to be relied on while it changes.
    fn disrupt(&mut self, route: u64, time: u32, usb4: bool, vendor: u32, on: bool) -> Result<(), Error> {
        let (reg, bit) = match (usb4, vendor) {
            (true, _) => (time, 1 << 27),
            (false, 0) => return Ok(()),
            (false, cap) => (cap + 0x1a, 1 << 22),
        };
        let (clear, set) = if on { (0, bit) } else { (bit, 0) };
        self.rmw(route, 0, Space::Router, reg, clear, set)
    }

    /// Gives a new router the time of the host's.
    fn post_time(&mut self, route: u64, time: u32) -> Result<(), Error> {
        let host = self.router(0).map_or(0, |r| r.time);
        if host == 0 {
            return Ok(());
        }
        let now = self.read(0, 0, Space::Router, host + 1, 3)?;
        let local = ((now[2] & 0xffff) as u64) << 48 | (now[1] as u64) << 16 | (now[0] >> 16) as u64;
        self.disrupt(route, time, true, 0, true)?;
        self.write(route, 0, Space::Router, time + 22, &[local as u32, (local >> 32) as u32])?;
        // Any time in the past: the router takes the new one right away,
        // and clears it when done.
        self.write(route, 0, Space::Router, time + 24, &[1, 0xffff_ffff])?;
        self.write(route, 0, Space::Router, time + 25, &[0])?;
        let start = self.link.now_ms();
        let mut done = Ok(());
        while self.read(route, 0, Space::Router, time + 24, 2)? != [0, 0] {
            if self.link.now_ms().saturating_sub(start) > 10 {
                done = Err(Error::Stuck);
                break;
            }
            self.link.relax();
        }
        self.disrupt(route, time, true, 0, false)?;
        done
    }
}
