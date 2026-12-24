//! Receive: the packets in a receive buffer (command responses,
//! notifications, received frames), and what the driver reads in them.

use alloc::vec::Vec;

/// A receive buffer is 4 KiB.
pub const RB_SIZE: usize = 4096;
/// Written by the card after the last packet of a buffer.
const FRAME_INVALID: u32 = 0x5555_0000;

/// Notifications and responses the driver looks at: (group, command).
pub const RX_MPDU: (u8, u8) = (0, 0xC1);
pub const TX_RESPONSE: (u8, u8) = (0, 0x1C);
pub const BA_NOTIF: (u8, u8) = (0, 0xC5);
pub const ALIVE: (u8, u8) = (0, 0x01);
pub const INIT_COMPLETE: (u8, u8) = (0, 0x04);
pub const PNVM_INIT_COMPLETE: (u8, u8) = (0xC, 0xFE);
pub const SESSION_PROTECTION_NOTIF: (u8, u8) = (3, 0xFB);
pub const MCC_CHUB_UPDATE: (u8, u8) = (0, 0xC9);
/// A firmware error the card reports while it still runs.
pub const FW_ERROR: (u8, u8) = (0, 0x02);

/// One packet of a receive buffer.
#[derive(Clone, Copy, Debug)]
pub struct Packet<'a> {
    pub cmd: u8,
    pub group: u8,
    pub seq: u16,
    /// The payload after the 8-byte packet header.
    pub data: &'a [u8],
}

impl Packet<'_> {
    pub fn id(&self) -> (u8, u8) {
        (self.group, self.cmd)
    }

    /// The answer to a host command sent on queue `cmd_queue`: (index in
    /// the queue). Received frames and notifications have bit 15 set.
    pub fn response_index(&self, cmd_queue: u16) -> Option<u16> {
        if self.seq & 0x8000 != 0 || (self.seq >> 8) & 0x1F != cmd_queue {
            return None;
        }
        Some(self.seq & 0xFF)
    }
}

/// The packets in a receive buffer (the AX210 family puts only one in
/// each).
pub fn packets(buf: &[u8], one: bool) -> Vec<Packet<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= buf.len() {
        let len_n_flags = u32::from_le_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]]);
        if len_n_flags == FRAME_INVALID || len_n_flags == 0 {
            break;
        }
        // The length counts the 4-byte command header and the payload.
        let len = (len_n_flags & 0x3FFF) as usize;
        if len < 4 || at + 4 + len > buf.len() {
            break;
        }
        out.push(Packet {
            cmd: buf[at + 4],
            group: buf[at + 5],
            seq: u16::from_le_bytes([buf[at + 6], buf[at + 7]]),
            data: &buf[at + 8..at + 4 + len],
        });
        if one {
            break;
        }
        at += (len + 4).next_multiple_of(64);
    }
    out
}

/// A received 802.11 frame.
pub struct Frame {
    pub data: Vec<u8>,
    pub rssi: i8,
    pub channel: u8,
}

/// The frame in an RX_MPDU notification (descriptor of 48 bytes, 64 on the
/// AX210 family), without the 2-byte pad the card may put after the
/// header and without the FCS. None for frames that failed their CRC.
pub fn mpdu(data: &[u8], ax210: bool) -> Option<Frame> {
    let desc = if ax210 { 64 } else { 48 };
    if data.len() < desc {
        return None;
    }
    let mut len = u16::from_le_bytes([data[0], data[1]]) as usize;
    let flags1 = data[2];
    let flags2 = data[3];
    let status = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
    if status & 3 != 3 {
        return None;
    }
    let (ea, eb, ch) = if ax210 { (data[40], data[41], data[42]) } else { (data[32], data[33], data[34]) };
    let frame = &data[desc..];
    len = len.min(frame.len());
    let mic_crc = ((flags1 & 0xF0) >> 4) as usize * 2;
    let pad = flags2 & 0x20 != 0;
    let hdr = crate::tx::hdr_len(frame);
    if len < hdr + if pad { 2 } else { 0 } {
        return None;
    }
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&frame[..hdr]);
    let body_at = hdr + if pad { 2 } else { 0 };
    out.extend_from_slice(&frame[body_at..len]);
    if out.len() > mic_crc + hdr {
        out.truncate(out.len() - mic_crc);
    }
    // The energy is a positive dBm loss; 0 means the chain did not hear.
    let e = [ea, eb].into_iter().filter(|&e| e != 0).min().unwrap_or(100);
    Some(Frame { data: out, rssi: -(e.min(127) as i8), channel: ch })
}

/// What an ALIVE notification says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alive {
    pub ok: bool,
    pub lmac_major: u32,
    pub lmac_minor: u32,
    pub umac_major: u32,
    pub sku: [u32; 3],
}

pub fn alive(data: &[u8]) -> Option<Alive> {
    if data.len() < 100 {
        return None;
    }
    let w = |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    let sku = if data.len() >= 128 { [w(116), w(120), w(124)] } else { [0; 3] };
    Some(Alive { ok: u16::from_le_bytes([data[0], data[1]]) == 0xCAFE, lmac_major: w(4), lmac_minor: w(8), umac_major: w(100), sku })
}

/// A TX response: (success, the queue's next index to reclaim). Frames that
/// went in an aggregate wait for the BA notification.
pub fn tx_response(data: &[u8]) -> Option<(bool, u16, u16)> {
    if data.len() < 44 {
        return None;
    }
    let frames = data[0].max(1) as usize;
    let queue = u16::from_le_bytes([data[36], data[37]]);
    let status = u16::from_le_bytes([data[40], data[41]]) & 0xFF;
    let at = 40 + frames * 4;
    let ssn = if frames == 1 && data.len() >= at + 2 { u16::from_le_bytes([data[at], data[at + 1]]) } else { u16::MAX };
    Some((status == 1 || status == 2, queue, ssn))
}

/// What happened to an aggregate: (frames sent, frames acknowledged, the
/// queues' next indexes to reclaim).
pub fn ba_notif(data: &[u8]) -> Option<(u16, u16, Vec<(u16, u16)>)> {
    let u16_at = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
    if data.len() < 32 {
        return None;
    }
    let tfds = u16_at(28) as usize;
    if data.len() < 32 + tfds * 8 {
        return None;
    }
    Some((u16_at(14), u16_at(16), (0..tfds).map(|i| (u16_at(32 + i * 8), u16_at(34 + i * 8))).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_in_a_buffer() {
        let mut b = [0u8; 256];
        // A 12-byte packet (4 of header + 8), then one at 64.
        b[0..4].copy_from_slice(&12u32.to_le_bytes());
        b[4] = 0xC1;
        b[6..8].copy_from_slice(&0x8000u16.to_le_bytes());
        b[64..68].copy_from_slice(&8u32.to_le_bytes());
        b[68] = 0x01;
        b[69] = 3;
        b[70..72].copy_from_slice(&5u16.to_le_bytes());
        b[128..132].copy_from_slice(&FRAME_INVALID.to_le_bytes());
        let p = packets(&b, false);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].id(), RX_MPDU);
        assert_eq!(p[0].data.len(), 8);
        assert_eq!(p[0].response_index(0), None);
        assert_eq!(p[1].id(), (3, 1));
        assert_eq!(p[1].response_index(0), Some(5));
        assert_eq!(packets(&b, true).len(), 1);
    }

    #[test]
    fn received_frame() {
        let mut d = alloc::vec![0u8; 48 + 26 + 2 + 10 + 4];
        d[0..2].copy_from_slice(&(26u16 + 2 + 10 + 4).to_le_bytes());
        d[2] = 2 << 4;
        d[3] = 0x20;
        d[12] = 3;
        d[32] = 60;
        d[33] = 0;
        d[34] = 36;
        d[48] = 0x88;
        d[48 + 26 + 2] = 0xAA;
        let f = mpdu(&d, false).unwrap();
        assert_eq!(f.data.len(), 26 + 10);
        assert_eq!(f.data[26], 0xAA);
        assert_eq!((f.rssi, f.channel), (-60, 36));
        d[12] = 1;
        assert!(mpdu(&d, false).is_none());
    }

    #[test]
    fn alive_and_tx_response() {
        let mut a = [0u8; 136];
        a[0..2].copy_from_slice(&0xCAFEu16.to_le_bytes());
        a[116..120].copy_from_slice(&7u32.to_le_bytes());
        let al = alive(&a).unwrap();
        assert!(al.ok);
        assert_eq!(al.sku, [7, 0, 0]);
        let mut t = [0u8; 48];
        t[0] = 1;
        t[36] = 4;
        t[40] = 1;
        t[44] = 9;
        assert_eq!(tx_response(&t), Some((true, 4, 9)));
    }

    #[test]
    fn aggregates() {
        let mut d = [0u8; 48];
        (d[14], d[16], d[28]) = (12, 11, 2);
        d[32..36].copy_from_slice(&[5, 0, 0x34, 0x01]);
        d[40..44].copy_from_slice(&[6, 0, 7, 0]);
        assert_eq!(ba_notif(&d), Some((12, 11, vec![(5, 0x134), (6, 7)])));
        assert_eq!(ba_notif(&d[..47]), None);
        assert_eq!(ba_notif(&d[..31]), None);
        // Two frames of an aggregate answer: nothing to reclaim yet.
        let mut t = [0u8; 64];
        (t[0], t[36], t[40], t[44]) = (1, 5, 1, 9);
        assert_eq!(tx_response(&t), Some((true, 5, 9)));
        t[0] = 2;
        assert_eq!(tx_response(&t), Some((true, 5, u16::MAX)));
    }
}
