//! Intel's controllers from Skylake (2015) on, which share the device with
//! an audio processor (DSP).
//!
//! With the processor off, or not needed, they say they are HD Audio (PCI
//! class 04:03). On the laptops whose firmware turned it on (for the digital
//! microphones, usually) they say 04:01, "multimedia audio", as AC'97
//! controllers do: so the driver asks for them one by one. Either way the
//! codecs work as on any other HD Audio controller, without the processor.
//!
//! The devices are those of Linux's `sound/hda/controllers/intel.c`
//! (`AZX_DRIVER_SKL`), read as a description of the hardware.

/// The devices, of vendor 8086. The manifest has the same ones.
pub const DEVICES: [u16; 49] = [
    0xA170, 0x9D70, 0xA171, 0x9D71, 0xA2F0, 0x5A98, 0x3198, // Skylake, Kaby Lake, Apollo and Gemini Lake
    0xA348, 0x9DC8, 0x02C8, 0x06C8, 0xF1C8, 0xA3F0, 0xF0C8, // Cannon, Comet and Rocket Lake
    0x34C8, 0x3DC8, 0x38C8, 0x4DC8, 0x4B55, 0x4B58, 0xA0C8, 0x43C8, // Ice, Jasper, Elkhart and Tiger Lake
    0x7AD0, 0x51C8, 0x51C9, 0x51CD, 0x51CC, 0x54C8, 0x7A50, 0x51CA, 0x51CB, 0x51CE, 0x51CF, // Alder and Raptor Lake
    0x7E28, 0x7F50, 0x7728, 0xA828, 0xE428, 0xE328, 0x4D28, 0xD328, 0x6E50, // Core Ultra
    0x490D, 0x4F90, 0x4F91, 0x4F92, 0xE2F7, // Intel's graphics cards
    0xA1F0, 0xA270, // Lewisburg
];

/// Whether `device`, of Intel's, is one of these.
pub fn is_skylake(device: u16) -> bool {
    DEVICES.contains(&device)
}

/// Where the list of the controller's capabilities starts (LLCH).
const LIST: usize = 0x14;
/// The capability with the links to the codecs.
const LINKS: u32 = 2;
/// The first link's registers, from the capability's.
const FIRST_LINK: usize = 0x40;

/// Where the first link's registers (LCAP, then LCTL) are, among the first
/// `size` bytes of the controller's.
pub fn first_link(size: usize, read: impl Fn(usize) -> u32) -> Option<usize> {
    capability(size, read, LINKS).map(|at| at + FIRST_LINK)
}

/// Where the registers of the capability `id` are.
pub fn capability(size: usize, read: impl Fn(usize) -> u32, id: u32) -> Option<usize> {
    let mut at = (read(LIST) & 0xFFFF) as usize;
    for _ in 0..10 {
        if at == 0 || !at.is_multiple_of(4) || at + FIRST_LINK + 8 > size {
            return None;
        }
        let header = read(at);
        if header == u32::MAX {
            return None;
        }
        if header >> 16 & 0xFFF == id {
            return Some(at);
        }
        at = (header & 0xFFFF) as usize;
    }
    None
}

/// The clock for a link that can do those of `lcap`: 24 MHz, else the
/// nearest. The value is the one for LCTL.
pub fn link_clock(lcap: u32) -> u32 {
    [2, 3, 1, 4, 5].into_iter().find(|c| lcap & 1 << c != 0).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_has_the_same_devices() {
        let mut listed: Vec<u16> = include_str!("../driver.manifest")
            .lines()
            .filter_map(|l| l.split_once("= pci 8086:"))
            .map(|(_, id)| u16::from_str_radix(&id[..4], 16).unwrap())
            .collect();
        let mut ours = DEVICES.to_vec();
        listed.sort_unstable();
        ours.sort_unstable();
        assert_eq!(listed, ours);
        ours.dedup();
        assert_eq!(ours.len(), DEVICES.len());
        // An AC'97 controller of the same class is not ours.
        assert!(!is_skylake(0x2415));
    }

    #[test]
    fn the_links_are_found_in_the_list() {
        // Processor (3) at 800h, links (2) at C00h.
        let regs = |at| match at {
            0x14 => 0x800,
            0x800 => 3 << 16 | 0xC00,
            0xC00 => 2 << 16,
            _ => 0,
        };
        assert_eq!(first_link(0x4000, regs), Some(0xC40));
        assert_eq!(first_link(0xC00, regs), None);
        // No list, a list that turns round, a device that is gone.
        assert_eq!(first_link(0x4000, |_| 0), None);
        assert_eq!(first_link(0x4000, |at| if at == 0x14 { 0x800 } else { 3 << 16 | 0x800 }), None);
        assert_eq!(first_link(0x4000, |_| u32::MAX), None);
    }

    #[test]
    fn a_link_runs_at_24_mhz_if_it_can() {
        assert_eq!(link_clock(0b111), 2);
        assert_eq!(link_clock(0b1011), 3);
        assert_eq!(link_clock(0b11), 1);
        assert_eq!(link_clock(0b1), 0);
    }
}
