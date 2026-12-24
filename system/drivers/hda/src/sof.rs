//! Sound Open Firmware, the firmware of the audio processor in Intel's
//! chipsets from Cannon Lake to Raptor Lake: what its file holds.
//!
//! Written from the headers of the SOF project (`GPL-2.0-only OR
//! BSD-3-Clause`, used under the latter).

/// "XMan": the file starts with a list about the firmware, for the driver.
const MAGIC: u32 = 0x6E61_4D58;
const MAJOR: u32 = 1;
/// "$CPD": the signed firmware itself, which goes to the processor.
const PAYLOAD: u32 = 0x4450_4324;
/// The element with the windows, and where in it their count and the first
/// are.
const WINDOWS: u32 = 1;
const WINDOW_COUNT: usize = 20;
const FIRST_WINDOW: usize = 24;
const WINDOW: usize = 24;
/// The firmware's memory in the processor's registers: 128 KiB a window.
const MEMORY: u32 = 0x8_0000;
const MEMORY_STEP: u32 = 0x2_0000;

/// A piece of the firmware's memory that the driver sees, in the
/// processor's registers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub at: u32,
    pub size: u32,
}

/// A firmware file.
#[derive(Debug, PartialEq, Eq)]
pub struct Firmware<'a> {
    /// What the processor is given.
    pub payload: &'a [u8],
    /// Where the driver writes its messages and reads the answers.
    pub host_box: Region,
    /// Where the firmware writes its own messages.
    pub dsp_box: Region,
}

impl<'a> Firmware<'a> {
    pub fn parse(file: &'a [u8]) -> Option<Self> {
        let (size, mut at) = (word(file, 4)? as usize, word(file, 8)? as usize);
        if word(file, 0)? != MAGIC || word(file, 12)? >> 24 != MAJOR {
            return None;
        }
        let (list, payload) = file.split_at_checked(size)?;
        if word(payload, 0)? != PAYLOAD {
            return None;
        }
        let (mut host_box, mut dsp_box) = (None, None);
        while at < size {
            let length = word(list, at + 4)? as usize;
            let element = list.get(at..)?.get(..length)?;
            if length < 8 {
                return None;
            }
            if word(element, 0)? == WINDOWS {
                for n in 0..word(element, WINDOW_COUNT)? as usize {
                    let window = element.get(FIRST_WINDOW + n * WINDOW..)?;
                    let region = || region(window);
                    match word(window, 4)? {
                        0 => host_box = Some(region()?),
                        1 => dsp_box = Some(region()?),
                        _ => {}
                    }
                }
            }
            at += length;
        }
        Some(Self { payload, host_box: host_box?, dsp_box: dsp_box? })
    }
}

fn region(window: &[u8]) -> Option<Region> {
    let (id, size, offset) = (word(window, 8)?, word(window, 16)?, word(window, 20)?);
    let inside = id < 4 && offset.checked_add(size)? <= MEMORY_STEP;
    inside.then_some(Region { at: MEMORY + id * MEMORY_STEP + offset, size })
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..)?.get(..4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file as Intel's signed ones: another element, the windows (kind,
    /// memory, size, offset), the payload.
    fn file(windows: &[[u32; 4]]) -> Vec<u8> {
        let mut w = vec![MAGIC, 0, 16, MAJOR << 24, 6, 16, 2, 0x1000];
        let length = FIRST_WINDOW + windows.len() * WINDOW;
        w.extend([WINDOWS, length as u32, 0, 0, 1, windows.len() as u32]);
        for &[kind, id, size, offset] in windows {
            w.extend([0, kind, id, 0, size, offset]);
        }
        w[1] = w.len() as u32 * 4;
        w.extend([PAYLOAD, 0x1234_5678]);
        w.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    const BOXES: [[u32; 4]; 3] = [[5, 0, 0x1000, 0], [1, 0, 0x1000, 0x1000], [0, 1, 0x2000, 0]];

    #[test]
    fn a_file_is_read() {
        let bytes = file(&BOXES);
        let firmware = Firmware::parse(&bytes).unwrap();
        assert_eq!(firmware.payload, &bytes[bytes.len() - 8..]);
        assert_eq!(firmware.dsp_box, Region { at: 0x8_1000, size: 0x1000 });
        assert_eq!(firmware.host_box, Region { at: 0xA_0000, size: 0x2000 });
    }

    #[test]
    fn a_broken_file_is_refused() {
        let whole = file(&BOXES);
        (0..whole.len() - 4).for_each(|n| assert_eq!(Firmware::parse(&whole[..n]), None));
        // No box for the driver, one outside its window.
        assert_eq!(Firmware::parse(&file(&BOXES[..2])), None);
        assert_eq!(Firmware::parse(&file(&[BOXES[1], [0, 1, 0x2000, 0x1_F000]])), None);
        // Another version, an element of no length.
        for (at, value) in [(15, 2), (20, 0)] {
            let mut bytes = whole.clone();
            bytes[at] = value;
            assert_eq!(Firmware::parse(&bytes), None);
        }
    }
}
