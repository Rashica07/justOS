//! The digital microphones that the firmware of the PC declares: ACPI's
//! NHLT table (Intel's "Non-HD Audio Link Table") lists what hangs on the
//! audio processor and not on the HD Audio link.

/// The ACPI header, then how many endpoints.
const COUNT: usize = 36;
/// An endpoint: its length, its kind of link, and from byte 19 its
/// configuration, a length and that many bytes.
const LINK: usize = 4;
const CONFIG: usize = 19;
const LINK_DMIC: u8 = 2;
/// A format: a WAVEFORMATEXTENSIBLE, then a configuration.
const FORMAT: usize = 40;
const CHANNELS: usize = 2;
/// The second byte of a configuration, for an array of microphones; the
/// third is which array.
const MIC_ARRAY: u8 = 1;

/// How many digital microphones `table` declares: 0 if there are none, or
/// if the table makes no sense.
pub fn microphones(table: &[u8]) -> u8 {
    endpoints(table).filter(|e| e.get(LINK) == Some(&LINK_DMIC)).filter_map(count).max().unwrap_or(0)
}

fn endpoints(table: &[u8]) -> impl Iterator<Item = &[u8]> {
    let count = table.get(COUNT).copied().unwrap_or(0);
    let mut rest = table.get(COUNT + 1..).unwrap_or(&[]);
    (0..count).map_while(move |_| {
        let (endpoint, after) = rest.split_at_checked(length(rest)?)?;
        rest = after;
        (endpoint.len() >= CONFIG).then_some(endpoint)
    })
}

/// The microphones of an endpoint.
fn count(endpoint: &[u8]) -> Option<u8> {
    let (config, formats) = configuration(endpoint.get(CONFIG..)?)?;
    if config.get(1) == Some(&MIC_ARRAY) {
        match config.get(2)? {
            0xA | 0xB => return Some(2),
            0xC..=0xE => return Some(4),
            // The maker's own: the count follows.
            0xF => return config.get(3).copied(),
            _ => {}
        }
    }
    // Any other: as many as the channels of the widest format.
    let (&count, mut rest) = formats.split_first()?;
    let mut widest = 0;
    for _ in 0..count {
        widest = widest.max(*rest.get(CHANNELS)?);
        rest = configuration(rest.get(FORMAT..)?)?.1;
    }
    Some(widest)
}

/// The configuration at the start of `bytes`, and what follows it.
fn configuration(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    bytes.get(4..)?.split_at_checked(length(bytes)?)
}

fn length(bytes: &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(config: &[u8]) -> Vec<u8> {
        [&(config.len() as u32).to_le_bytes()[..], config].concat()
    }

    fn format(channels: u8) -> Vec<u8> {
        let mut format = vec![0; FORMAT];
        format[CHANNELS] = channels;
        format.extend(sized(&[9; 7]));
        format
    }

    fn endpoint(link: u8, config: &[u8], formats: &[u8]) -> Vec<u8> {
        let mut e = vec![0; CONFIG];
        e[LINK] = link;
        e.extend(sized(config));
        e.push(formats.len() as u8);
        formats.iter().for_each(|&f| e.extend(format(f)));
        let length = e.len() as u32;
        e[..4].copy_from_slice(&length.to_le_bytes());
        e
    }

    fn table(endpoints: &[Vec<u8>]) -> Vec<u8> {
        let mut t = vec![0; COUNT];
        t.push(endpoints.len() as u8);
        endpoints.iter().for_each(|e| t.extend(e));
        t
    }

    #[test]
    fn the_microphones_are_counted() {
        let speaker = endpoint(3, &[0, 0], &[8]);
        for (config, formats, expected) in [
            (&[0, 1, 0xA][..], &[2][..], 2),
            (&[0, 1, 0xD], &[2, 4], 4),
            (&[0, 1, 0xF, 3], &[2], 3),
            // Not an array, or one never heard of: the widest format.
            (&[0, 0], &[2, 4, 2], 4),
            (&[0, 1, 0x20], &[2], 2),
            (&[], &[], 0),
        ] {
            let t = table(&[speaker.clone(), endpoint(LINK_DMIC, config, formats)]);
            assert_eq!(microphones(&t), expected, "{config:?} {formats:?}");
        }
        assert_eq!(microphones(&table(&[speaker])), 0);
    }

    #[test]
    fn a_broken_table_has_none() {
        let whole = table(&[endpoint(LINK_DMIC, &[0, 0], &[2])]);
        (0..whole.len()).for_each(|n| assert_eq!(microphones(&whole[..n]), 0));
        // An endpoint of no length, one longer than the table.
        for length in [0, 5, u32::MAX] {
            let mut t = whole.clone();
            t[COUNT + 1..COUNT + 5].copy_from_slice(&length.to_le_bytes());
            assert_eq!(microphones(&t), 0);
        }
    }
}
