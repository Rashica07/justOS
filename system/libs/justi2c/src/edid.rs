//! What a monitor says of itself (its EDID, which it gives over the same two
//! wires as DDC/CI), as much as the UEFI loader needs of it: the size of its
//! panel, to start in a mode that is not stretched on it.

/// Width and height in pixels.
pub type Size = (u32, u32);

/// The mode to start in when nothing is known of the monitor.
const USUAL: Size = (1024, 768);
/// The desktop needs this much.
const SMALLEST: Size = (800, 600);
/// A mode smaller than the monitor has to leave this much room.
const ROOM: Size = (1024, 720);
/// Until a driver for the card takes over the processor draws every pixel:
/// larger modes are kept when the firmware chose them, not looked for.
const LARGEST: Size = (1920, 1200);

fn holds(outer: Size, inner: Size) -> bool {
    outer.0 >= inner.0 && outer.1 >= inner.1
}

/// Whether two sizes have the same shape, give or take 2% (1366x768 counts
/// as 16:9).
fn same_shape(a: Size, b: Size) -> bool {
    let (x, y) = (a.0 as u64 * b.1 as u64, b.0 as u64 * a.1 as u64);
    x.abs_diff(y) * 50 <= x.max(y)
}

/// The resolution a monitor prefers, which on a flat panel is its own: the
/// first detailed timing of its EDID. `None` if the EDID is damaged or says
/// nothing the desktop can use.
pub fn native_size(edid: &[u8]) -> Option<Size> {
    let base = edid.get(..128)?;
    if base[..8] != [0, 255, 255, 255, 255, 255, 255, 0] || base.iter().fold(0u8, |a, &b| a.wrapping_add(b)) != 0 {
        return None;
    }
    let timing = &base[54..72];
    // Without a pixel clock it is a text and not a timing; an interlaced one
    // gives half the height.
    if timing[..2] == [0, 0] || timing[17] & 0x80 != 0 {
        return None;
    }
    let wide = |low: u8, high: u8| low as u32 | (high as u32 & 0xF0) << 4;
    let size = (wide(timing[2], timing[4]), wide(timing[5], timing[7]));
    holds(size, SMALLEST).then_some(size)
}

/// Which of `modes` (number and size) the screen should change to, or `None`
/// to stay in the `current` one (`None` if it cannot be drawn on).
///
/// On a `monitor` of known size: the largest mode of its shape up to
/// 1920x1200, or the monitor's own size if that is the only one. Otherwise, or
/// if there is none, a large current mode stays and a small one leaves its
/// place to 1024x768.
pub fn choose_mode(monitor: Option<Size>, current: Option<Size>, modes: impl Iterator<Item = (u32, Size)>) -> Option<u32> {
    let area = |size: Size| size.0 as u64 * size.1 as u64;
    let large = current.is_some_and(|c| holds(c, USUAL));
    // The current mode is not stretched: only a larger one is better.
    let fitting = current.filter(|&c| monitor.is_some_and(|m| c == m || large && same_shape(c, m)));
    let suits = |m: Size, size: Size| holds(m, size) && holds(LARGEST, size) && same_shape(m, size) && (size == m || holds(size, ROOM));
    let (mut best, mut most, mut own, mut usual) = (None, fitting.map_or(0, area), None, None);
    for (number, size) in modes {
        if size == USUAL {
            usual = usual.or(Some(number));
        }
        if monitor == Some(size) {
            own = own.or(Some(number));
        }
        if monitor.is_some_and(|m| suits(m, size)) && area(size) > most {
            (best, most) = (Some(number), area(size));
        }
    }
    if fitting.is_some() {
        return best;
    }
    best.or(own).or(if large { None } else { usual })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An EDID whose first detailed timing shows `w` x `h` pixels.
    fn edid(w: u32, h: u32) -> [u8; 128] {
        let mut e = [0u8; 128];
        e[1..7].fill(255);
        e[54..56].copy_from_slice(&7100u16.to_le_bytes());
        // The blanking is in the low halves of the shared bytes.
        (e[56], e[57], e[58]) = (w as u8, 0xA0, (w >> 8 << 4) as u8 | 0x1);
        (e[59], e[60], e[61]) = (h as u8, 0x17, (h >> 8 << 4) as u8 | 0x2);
        seal(&mut e);
        e
    }

    fn seal(e: &mut [u8; 128]) {
        e[127] = 0;
        e[127] = e.iter().fold(0u8, |a, &b| a.wrapping_sub(b));
    }

    const MODES: [Size; 8] = [(640, 480), (800, 600), (1024, 768), (1280, 720), (1280, 800), (1280, 1024), (1366, 768), (1920, 1080)];

    /// The size the screen ends up with.
    fn screen(monitor: Option<Size>, current: Size, modes: &[Size]) -> Size {
        choose_mode(monitor, Some(current), modes.iter().enumerate().map(|(n, &s)| (n as u32, s))).map_or(current, |n| modes[n as usize])
    }

    #[test]
    fn reads_the_size_of_the_panel() {
        for size in [(1280, 800), (1366, 768), (1920, 1080), (2560, 1440), (3840, 2160), (800, 1280)] {
            assert_eq!(native_size(&edid(size.0, size.1)), Some(size));
        }
        // With the extension blocks that may follow.
        let mut long = [0u8; 256];
        long[..128].copy_from_slice(&edid(1920, 1080));
        assert_eq!(native_size(&long), Some((1920, 1080)));
    }

    #[test]
    fn leaves_out_what_is_not_a_size() {
        let good = edid(1920, 1080);
        assert_eq!(native_size(&[]), None);
        assert_eq!(native_size(&good[..127]), None);
        assert_eq!(native_size(&[0xFF; 128]), None);
        let mut damaged = good;
        damaged[56] ^= 1;
        assert_eq!(native_size(&damaged), None);
        let mut text = good;
        text[54..56].fill(0);
        seal(&mut text);
        assert_eq!(native_size(&text), None);
        let mut interlaced = good;
        interlaced[71] = 0x80;
        seal(&mut interlaced);
        assert_eq!(native_size(&interlaced), None);
        assert_eq!(native_size(&edid(640, 480)), None);
    }

    #[test]
    fn a_wide_monitor_is_not_left_in_a_stretched_mode() {
        for native in [(1280, 800), (1366, 768), (1920, 1080)] {
            for current in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
                assert_eq!(screen(Some(native), current, &MODES), native, "{native:?} from {current:?}");
            }
        }
        // Its own size is missing: the largest of the same shape, never one
        // it cannot show.
        assert_eq!(screen(Some((1600, 900)), (1024, 768), &MODES), (1366, 768));
        assert_eq!(screen(Some((1366, 768)), (1024, 768), &[(1024, 768), (1280, 720), (1920, 1080)]), (1280, 720));
    }

    #[test]
    fn a_mode_of_the_right_shape_only_grows() {
        assert_eq!(screen(Some((1920, 1080)), (1920, 1080), &MODES), (1920, 1080));
        assert_eq!(screen(Some((1920, 1080)), (1366, 768), &MODES), (1920, 1080));
        // The firmware keeps a 4K monitor at 1080p: four times fewer pixels
        // for the processor to draw.
        let modes = [(1024, 768), (1920, 1080), (2560, 1440), (3840, 2160)];
        assert_eq!(screen(Some((3840, 2160)), (1920, 1080), &modes), (1920, 1080));
        assert_eq!(screen(Some((3840, 2160)), (3840, 2160), &modes), (3840, 2160));
        assert_eq!(screen(Some((3840, 2160)), (1024, 768), &modes), (1920, 1080));
        // A netbook's panel is lower than 768 lines and still the right one.
        assert_eq!(screen(Some((1024, 600)), (1024, 600), &MODES), (1024, 600));
    }

    #[test]
    fn a_very_large_monitor_gets_its_own_size_if_no_smaller_one_fits() {
        for native in [(2560, 1600), (2560, 1440), (3840, 2160)] {
            let modes = [(640, 480), (800, 600), (1024, 768), native];
            assert_eq!(screen(Some(native), (1024, 768), &modes), native);
            assert_eq!(screen(Some(native), (800, 600), &modes), native);
        }
    }

    #[test]
    fn nothing_changes_when_no_mode_fits_the_monitor() {
        let square = [(800, 600), (1024, 768), (1280, 1024)];
        assert_eq!(screen(Some((1366, 768)), (1280, 1024), &square), (1280, 1024));
        assert_eq!(screen(Some((1366, 768)), (800, 600), &square), (1024, 768));
        // Right shape, no room for the desktop.
        assert_eq!(screen(Some((1280, 800)), (1024, 768), &[(960, 600), (1024, 768)]), (1024, 768));
    }

    #[test]
    fn an_unknown_monitor_works_as_before() {
        assert_eq!(screen(None, (1920, 1080), &MODES), (1920, 1080));
        assert_eq!(screen(None, (1280, 1024), &MODES), (1280, 1024));
        assert_eq!(screen(None, (800, 600), &MODES), (1024, 768));
        assert_eq!(screen(None, (1280, 720), &MODES), (1024, 768));
        assert_eq!(screen(None, (800, 600), &[(800, 600)]), (800, 600));
        // A current mode without a framebuffer is always left.
        assert_eq!(choose_mode(None, None, [(3, (1024, 768))].into_iter()), Some(3));
        assert_eq!(choose_mode(Some((1280, 800)), None, [(3, (1024, 768)), (7, (1280, 800))].into_iter()), Some(7));
    }
}
