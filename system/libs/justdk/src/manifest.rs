//! Driver manifests.
//!
//! A manifest is a small text file of `key = value` lines (`#` starts a
//! comment). It says what a driver is and which hardware it drives, so the
//! kernel can pick and install the right driver for a device without loading
//! any driver code:
//!
//! ```text
//! name        = ahci
//! version     = 1.0.0
//! class       = storage
//! description = AHCI SATA controllers
//! boot        = yes                 # needed to reach the system disk
//! match       = pci-class 01:06:01  # class:subclass[:prog-if]
//! match       = pci 8086:2922       # vendor:device
//! match       = pci-vendor 10de 03   # every device of a vendor in a class
//! match       = platform ps2-keyboard
//! match       = usb 0781:5567       # USB vendor:product
//! match       = usb-class 08:06:50  # USB interface class:subclass[:protocol]
//! match       = i2c PNP0C50         # a device on an I²C bus, by its id
//! ```
//!
//! Keys can repeat (`match`); unknown keys are ignored so newer manifests
//! still load on older kernels.

use crate::abi::{DeviceInfo, BUS_I2C, BUS_PCI, BUS_PLATFORM, BUS_USB};
use alloc::vec::Vec;

/// A hardware matching rule (`match = ...`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchRule<'a> {
    /// `pci VVVV:DDDD`
    PciId { vendor: u16, device: u16 },
    /// `pci-vendor VVVV CC[:SS]`: every device of a vendor in a class (for
    /// vendors with too many device ids to list).
    PciVendor { vendor: u16, class: u8, subclass: Option<u8> },
    /// `pci-class CC[:SS[:PP]]`
    PciClass { class: u8, subclass: Option<u8>, prog_if: Option<u8> },
    /// `platform <id>`
    Platform(&'a str),
    /// `usb VVVV:PPPP`
    UsbId { vendor: u16, product: u16 },
    /// `usb-class CC[:SS[:PP]]` (of the interface)
    UsbClass { class: u8, subclass: Option<u8>, protocol: Option<u8> },
    /// `i2c <id>`: a device on an I²C bus ("PNP0C50", HID over I²C).
    I2c(&'a str),
}

fn parse_id(rest: &str, what: &'static str) -> Result<(u16, u16), &'static str> {
    let (v, d) = rest.split_once(':').ok_or(what)?;
    let a = u16::from_str_radix(v.trim(), 16).map_err(|_| what)?;
    let b = u16::from_str_radix(d.trim(), 16).map_err(|_| what)?;
    Ok((a, b))
}

fn parse_class(rest: &str, what: &'static str) -> Result<(u8, Option<u8>, Option<u8>), &'static str> {
    let mut parts = rest.split(':');
    let hex = |s: Option<&str>| -> Result<Option<u8>, &'static str> {
        match s {
            None => Ok(None),
            Some(s) => u8::from_str_radix(s.trim(), 16).map(Some).map_err(|_| what),
        }
    };
    let class = hex(parts.next())?.ok_or(what)?;
    let sub = hex(parts.next())?;
    let prog = hex(parts.next())?;
    if parts.next().is_some() {
        return Err(what);
    }
    Ok((class, sub, prog))
}

/// Score of a class rule: 20 for the class, 40 with the subclass, 60 with
/// the programming interface (protocol) too.
fn class_score(dev: (u8, u8, u8), class: u8, sub: Option<u8>, prog: Option<u8>) -> Option<u32> {
    if dev.0 != class {
        return None;
    }
    let mut score = 20;
    if let Some(s) = sub {
        if dev.1 != s {
            return None;
        }
        score = 40;
    }
    if let Some(p) = prog {
        if dev.2 != p {
            return None;
        }
        score = 60;
    }
    Some(score)
}

impl<'a> MatchRule<'a> {
    pub fn parse(text: &'a str) -> Result<MatchRule<'a>, &'static str> {
        let text = text.trim();
        let (kind, rest) = text.split_once(char::is_whitespace).ok_or("match: expected '<kind> <value>'")?;
        let rest = rest.trim();
        match kind {
            "pci" => {
                let (vendor, device) = parse_id(rest, "match pci: expected vendor:device in hex")?;
                Ok(MatchRule::PciId { vendor, device })
            }
            "pci-vendor" => {
                let what = "match pci-vendor: expected VVVV CC[:SS] in hex";
                let (v, c) = rest.split_once(char::is_whitespace).ok_or(what)?;
                let vendor = u16::from_str_radix(v, 16).map_err(|_| what)?;
                let (class, subclass, prog_if) = parse_class(c, what)?;
                if prog_if.is_some() {
                    return Err(what);
                }
                Ok(MatchRule::PciVendor { vendor, class, subclass })
            }
            "pci-class" => {
                let (class, subclass, prog_if) = parse_class(rest, "match pci-class: expected CC[:SS[:PP]] in hex")?;
                Ok(MatchRule::PciClass { class, subclass, prog_if })
            }
            "usb" => {
                let (vendor, product) = parse_id(rest, "match usb: expected vendor:product in hex")?;
                Ok(MatchRule::UsbId { vendor, product })
            }
            "usb-class" => {
                let (class, subclass, protocol) = parse_class(rest, "match usb-class: expected CC[:SS[:PP]] in hex")?;
                Ok(MatchRule::UsbClass { class, subclass, protocol })
            }
            "platform" => {
                if rest.is_empty() || rest.len() > 31 {
                    return Err("match platform: bad id");
                }
                Ok(MatchRule::Platform(rest))
            }
            "i2c" => {
                if rest.is_empty() || rest.len() > 31 {
                    return Err("match i2c: bad id");
                }
                Ok(MatchRule::I2c(rest))
            }
            _ => Err("match: unknown kind (pci, pci-vendor, pci-class, usb, usb-class, platform, i2c)"),
        }
    }

    /// How well the rule fits a device: `None` if it does not, otherwise a
    /// score where more specific rules win (an exact id beats a class).
    pub fn score(&self, dev: &DeviceInfo) -> Option<u32> {
        match *self {
            MatchRule::PciId { vendor, device } => (dev.bus == BUS_PCI && dev.vendor == vendor && dev.device == device).then_some(100),
            // Between a class (20-60) and an exact id (100).
            MatchRule::PciVendor { vendor, class, subclass } => (dev.bus == BUS_PCI
                && dev.vendor == vendor
                && dev.class == class
                && subclass.is_none_or(|s| s == dev.subclass))
                .then_some(80),
            MatchRule::PciClass { class, subclass, prog_if } => {
                if dev.bus != BUS_PCI {
                    return None;
                }
                class_score((dev.class, dev.subclass, dev.prog_if), class, subclass, prog_if)
            }
            MatchRule::UsbId { vendor, product } => (dev.bus == BUS_USB && dev.vendor == vendor && dev.device == product).then_some(100),
            MatchRule::UsbClass { class, subclass, protocol } => {
                if dev.bus != BUS_USB {
                    return None;
                }
                class_score((dev.class, dev.subclass, dev.prog_if), class, subclass, protocol)
            }
            MatchRule::Platform(id) => (dev.bus == BUS_PLATFORM && dev.name() == id).then_some(100),
            MatchRule::I2c(id) => (dev.bus == BUS_I2C && dev.name() == id).then_some(100),
        }
    }
}

/// A parsed view over manifest text.
#[derive(Clone, Copy)]
pub struct Manifest<'a> {
    text: &'a str,
}

impl<'a> Manifest<'a> {
    /// Wraps and validates manifest text.
    pub fn parse(text: &'a str) -> Result<Manifest<'a>, &'static str> {
        let m = Manifest { text };
        for (key, value) in m.entries() {
            if key.is_empty() {
                return Err("manifest: line without a key");
            }
            if key == "match" {
                MatchRule::parse(value)?;
            }
        }
        let name = m.get("name").ok_or("manifest: missing 'name'")?;
        if name.is_empty() || name.len() > 31 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err("manifest: 'name' must be 1-31 characters of a-z, 0-9, '-' or '_'");
        }
        m.get("version").ok_or("manifest: missing 'version'")?;
        Ok(m)
    }

    pub fn text(&self) -> &'a str {
        self.text
    }

    /// Every `key = value` pair, in order.
    pub fn entries(&self) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.text.lines().filter_map(|line| {
            let line = match line.find('#') {
                Some(i) => &line[..i],
                None => line,
            }
            .trim();
            if line.is_empty() {
                return None;
            }
            match line.split_once('=') {
                Some((k, v)) => Some((k.trim(), v.trim())),
                None => Some(("", line)),
            }
        })
    }

    /// The first value of `key`.
    pub fn get(&self, key: &str) -> Option<&'a str> {
        self.entries().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    pub fn name(&self) -> &'a str {
        self.get("name").unwrap_or("")
    }

    pub fn version(&self) -> &'a str {
        self.get("version").unwrap_or("")
    }

    pub fn description(&self) -> &'a str {
        self.get("description").unwrap_or("")
    }

    pub fn class(&self) -> &'a str {
        self.get("class").unwrap_or("other")
    }

    /// `boot = yes`: the driver is needed before the system disk is mounted.
    pub fn is_boot(&self) -> bool {
        matches!(self.get("boot"), Some("yes" | "true" | "1"))
    }

    /// A driver that can lead to a disk (a disk controller, or a bus with one
    /// behind it), by its class. The others wait for the system disk: many
    /// read their card's firmware from it.
    pub fn finds_disks(&self) -> bool {
        matches!(self.class(), "storage" | "usb" | "bus")
    }

    pub fn rules(&self) -> impl Iterator<Item = MatchRule<'a>> + 'a {
        self.entries().filter(|(k, _)| *k == "match").filter_map(|(_, v)| MatchRule::parse(v).ok())
    }

    /// The best score of any rule for `dev`, or `None` if no rule matches.
    pub fn score(&self, dev: &DeviceInfo) -> Option<u32> {
        self.rules().filter_map(|r| r.score(dev)).max()
    }
}

/// What came of giving a device to a driver package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The module did not start: it asks for services this kernel does not
    /// have yet, or it is damaged.
    NotStarted,
    /// The driver looked at the device and did not take it.
    Declined,
    /// It drives the device now.
    Taken,
}

/// Gives a device to `packages` (the driver's name and the package), best
/// first, until one takes it; returns whether one did. Older versions of a
/// driver get their turn only as long as the newer ones do not start: once
/// a driver has looked at the device, the others of its name are skipped.
pub fn first_taker<'n, T>(packages: impl IntoIterator<Item = (&'n str, T)>, mut give: impl FnMut(T) -> Outcome) -> bool {
    let mut declined: Vec<&str> = Vec::new();
    for (name, package) in packages {
        if declined.iter().any(|d| d.eq_ignore_ascii_case(name)) {
            continue;
        }
        match give(package) {
            Outcome::Taken => return true,
            Outcome::Declined => declined.push(name),
            Outcome::NotStarted => {}
        }
    }
    false
}

/// Compares two `major.minor.patch` versions numerically.
pub fn compare_versions(a: &str, b: &str) -> core::cmp::Ordering {
    let mut a = a.split('.');
    let mut b = b.split('.');
    loop {
        match (a.next(), b.next()) {
            (None, None) => return core::cmp::Ordering::Equal,
            (x, y) => {
                let x: u64 = x.and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                let y: u64 = y.and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                if x != y {
                    return x.cmp(&y);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "name = ahci\nversion = 1.2.0 # comment\nmatch = pci-class 01:06:01\nmatch = pci 8086:2922\n";

    #[test]
    fn parses_and_scores() {
        let m = Manifest::parse(TEXT).unwrap();
        assert_eq!(m.name(), "ahci");
        assert_eq!(m.version(), "1.2.0");
        let mut dev = DeviceInfo::empty();
        dev.bus = BUS_PCI;
        dev.class = 1;
        dev.subclass = 6;
        dev.prog_if = 1;
        assert_eq!(m.score(&dev), Some(60));
        dev.vendor = 0x8086;
        dev.device = 0x2922;
        assert_eq!(m.score(&dev), Some(100));
        dev.class = 2;
        dev.vendor = 0;
        assert_eq!(m.score(&dev), None);
    }

    #[test]
    fn only_storage_and_buses_find_disks() {
        let of = |class: &str| {
            let text = std::format!("name = x\nversion = 1.0.0\nclass = {class}\n");
            Manifest::parse(&text).unwrap().finds_disks()
        };
        assert!(of("storage") && of("usb") && of("bus"));
        // These read their firmware from the system disk.
        assert!(!of("network") && !of("display") && !of("audio") && !of("camera") && !of("input"));
        assert!(!Manifest::parse(TEXT).unwrap().finds_disks());
    }

    #[test]
    fn rejects_bad_manifests() {
        assert!(Manifest::parse("version = 1").is_err());
        assert!(Manifest::parse("name = a b\nversion = 1").is_err());
        assert!(Manifest::parse("name = x\nversion = 1\nmatch = pci zz:00").is_err());
        assert!(Manifest::parse("name = x\nversion = 1\nmatch = usb-class 1:2:3:4").is_err());
        assert!(Manifest::parse("name = x\nversion = 1\nmatch = pci-vendor 10de").is_err());
        assert!(Manifest::parse("name = x\nversion = 1\nmatch = pci-vendor 10de 03:00:00").is_err());
    }

    #[test]
    fn vendor_rules() {
        let m = Manifest::parse("name = nvgpu\nversion = 1\nmatch = pci-vendor 10de 03").unwrap();
        let mut dev = DeviceInfo::empty();
        dev.bus = BUS_PCI;
        dev.vendor = 0x10de;
        dev.class = 3;
        dev.subclass = 2;
        assert_eq!(m.score(&dev), Some(80));
        dev.class = 4;
        assert_eq!(m.score(&dev), None);
        dev.class = 3;
        dev.vendor = 0x1002;
        assert_eq!(m.score(&dev), None);
        let m = Manifest::parse("name = x\nversion = 1\nmatch = pci-vendor 10de 03:00").unwrap();
        dev.vendor = 0x10de;
        assert_eq!(m.score(&dev), None);
    }

    #[test]
    fn usb_rules() {
        let m =
            Manifest::parse("name = usbhid\nversion = 1\nmatch = usb-class 03\nmatch = usb-class 03:01:01\nmatch = usb 046d:c077").unwrap();
        let mut dev = DeviceInfo::empty();
        dev.bus = BUS_USB;
        dev.class = 3;
        assert_eq!(m.score(&dev), Some(20));
        dev.subclass = 1;
        dev.prog_if = 1;
        assert_eq!(m.score(&dev), Some(60));
        dev.vendor = 0x046d;
        dev.device = 0xc077;
        assert_eq!(m.score(&dev), Some(100));
        dev.bus = BUS_PCI;
        assert_eq!(m.score(&dev), None);
    }

    #[test]
    fn versions() {
        use core::cmp::Ordering::*;
        assert_eq!(compare_versions("1.10.0", "1.9.3"), Greater);
        assert_eq!(compare_versions("1.0", "1.0.0"), Equal);
        assert_eq!(compare_versions("0.9", "1"), Less);
    }

    /// Gives a device to `packages` and says in which order they got it.
    fn turns(packages: &[(&str, &str, Outcome)]) -> (std::vec::Vec<std::string::String>, bool) {
        let mut asked = std::vec::Vec::new();
        let taken = first_taker(packages.iter().map(|p| (p.0, p)), |(name, version, outcome)| {
            asked.push(std::format!("{name} {version}"));
            *outcome
        });
        (asked, taken)
    }

    #[test]
    fn an_older_version_gets_its_turn_when_the_newer_does_not_start() {
        use Outcome::*;
        // A newer driver in the store asks for a newer kernel: the copy that
        // came with this system drives the device.
        let (asked, taken) = turns(&[("ahci", "1.3.0", NotStarted), ("ahci", "1.2.0", Taken), ("ahci", "1.1.0", Taken)]);
        assert_eq!(asked, ["ahci 1.3.0", "ahci 1.2.0"]);
        assert!(taken);
        // None of them starts: another driver still gets its turn.
        let (asked, taken) = turns(&[("ahci", "1.3.0", NotStarted), ("AHCI", "1.2.0", NotStarted), ("other", "1.0.0", Taken)]);
        assert_eq!(asked, ["ahci 1.3.0", "AHCI 1.2.0", "other 1.0.0"]);
        assert!(taken);
    }

    #[test]
    fn a_driver_that_declined_is_not_asked_again() {
        use Outcome::*;
        let (asked, taken) =
            turns(&[("bwi", "0.2.0", Declined), ("b43", "1.0.0", Declined), ("BWI", "0.1.0", Taken), ("bwi", "0.1.0", Taken)]);
        assert_eq!(asked, ["bwi 0.2.0", "b43 1.0.0"]);
        assert!(!taken);
        assert_eq!(turns(&[]), (std::vec::Vec::new(), false));
    }
}
