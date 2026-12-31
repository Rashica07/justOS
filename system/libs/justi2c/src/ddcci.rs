//! VESA DDC/CI (Display Data Channel Command Interface) over I²C (`0x37`).
//!
//! Implements MCCS VCP feature get/set packets (brightness `0x10`, contrast
//! `0x12`, input source `0x60`, DPMS power mode `0xD6`) with XOR checksum
//! framing over any I²C controller implementing [`Bus`].

use crate::{Clock, Error};

/// Standard 7-bit I²C address for DDC/CI displays (`0x6E` write / `0x6F` read).
pub const ADDR: u8 = 0x37;
/// Host source address byte in DDC/CI packets.
const HOST_ADDR: u8 = 0x51;
/// Monitor reply source address byte.
const REPLY_SRC: u8 = 0x6E;

/// VESA MCCS VCP feature codes.
pub const VCP_BRIGHTNESS: u8 = 0x10;
pub const VCP_CONTRAST: u8 = 0x12;
pub const VCP_INPUT_SOURCE: u8 = 0x60;
pub const VCP_POWER_MODE: u8 = 0xD6;

/// VCP `0xD6` power modes.
pub const POWER_ON: u16 = 0x01;
pub const POWER_STANDBY: u16 = 0x02;
pub const POWER_SUSPEND: u16 = 0x03;
pub const POWER_OFF_DPM: u16 = 0x04;
pub const POWER_OFF: u16 = 0x05;

const CMD_GET_VCP: u8 = 0x01;
const CMD_VCP_REPLY: u8 = 0x02;
const CMD_SET_VCP: u8 = 0x03;

/// Decoded VCP feature value returned by a monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VcpValue {
    pub code: u8,
    pub max: u16,
    pub current: u16,
}

/// Minimal I²C master interface for DDC/CI transactions.
pub trait Bus {
    fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), Error>;
    fn read(&mut self, addr: u8, out: &mut [u8]) -> Result<(), Error>;
}

/// Computes the DDC/CI XOR checksum over `[dest_write_addr, bytes...]`.
pub fn checksum(dest_addr_byte: u8, bytes: &[u8]) -> u8 {
    bytes.iter().fold(dest_addr_byte, |acc, &b| acc ^ b)
}

/// Encodes a DDC/CI Get VCP Feature command (`[0x51, 0x82, 0x01, code, chk]`).
pub fn encode_get_vcp(code: u8) -> [u8; 5] {
    let body = [HOST_ADDR, 0x82, CMD_GET_VCP, code];
    let chk = checksum(ADDR << 1, &body);
    [body[0], body[1], body[2], body[3], chk]
}

/// Encodes a DDC/CI Set VCP Feature command (`[0x51, 0x84, 0x03, code, hi, lo, chk]`).
pub fn encode_set_vcp(code: u8, value: u16) -> [u8; 7] {
    let [hi, lo] = value.to_be_bytes();
    let body = [HOST_ADDR, 0x84, CMD_SET_VCP, code, hi, lo];
    let chk = checksum(ADDR << 1, &body);
    [body[0], body[1], body[2], body[3], body[4], body[5], chk]
}

/// Decodes an 11-byte DDC/CI VCP Feature Reply packet.
pub fn decode_vcp_reply(raw: &[u8]) -> Result<VcpValue, Error> {
    if raw.len() < 11 {
        return Err(Error::Protocol);
    }
    if raw[0] != REPLY_SRC {
        return Err(Error::Protocol);
    }
    let len = (raw[1] & 0x7F) as usize;
    if len < 8 || 2 + len >= raw.len() {
        return Err(Error::Protocol);
    }
    // Checksum covers the virtual host address 0x50 (0x51 & !1) XOR raw[0..2+len].
    let expected = checksum(0x50, &raw[..2 + len]);
    if raw[2 + len] != expected {
        return Err(Error::Protocol);
    }
    if raw[2] != CMD_VCP_REPLY || raw[3] != 0 {
        return Err(Error::Protocol);
    }
    let code = raw[4];
    let max = u16::from_be_bytes([raw[6], raw[7]]);
    let current = u16::from_be_bytes([raw[8], raw[9]]);
    Ok(VcpValue { code, max, current })
}

/// Reads a VCP feature from a monitor on `bus`.
pub fn get_vcp<B: Bus, C: Clock>(bus: &mut B, clock: &C, code: u8) -> Result<VcpValue, Error> {
    let cmd = encode_get_vcp(code);
    bus.write(ADDR, &cmd)?;
    // VESA DDC/CI mandates at least 40 ms between Get VCP request and reply read.
    clock.sleep_ms(40);
    let mut reply = [0u8; 11];
    bus.read(ADDR, &mut reply)?;
    let val = decode_vcp_reply(&reply)?;
    if val.code != code {
        return Err(Error::Protocol);
    }
    Ok(val)
}

/// Writes a VCP feature value to a monitor on `bus`.
pub fn set_vcp<B: Bus, C: Clock>(bus: &mut B, clock: &C, code: u8, value: u16) -> Result<(), Error> {
    let cmd = encode_set_vcp(code, value);
    bus.write(ADDR, &cmd)?;
    // VESA DDC/CI mandates at least 50 ms after a Set VCP write.
    clock.sleep_ms(50);
    Ok(())
}

/// Sets external monitor brightness (`0..=100` percent), scaling to the
/// monitor's reported VCP `0x10` maximum.
pub fn set_brightness<B: Bus, C: Clock>(bus: &mut B, clock: &C, percent: u8) -> Result<(), Error> {
    let pct = u32::from(percent.min(100));
    let max = get_vcp(bus, clock, VCP_BRIGHTNESS).map(|v| v.max).unwrap_or(100).max(1);
    let target = ((pct * u32::from(max)) / 100) as u16;
    set_vcp(bus, clock, VCP_BRIGHTNESS, target)
}

/// Sets external monitor DPMS power state via VCP `0xD6`.
pub fn set_power<B: Bus, C: Clock>(bus: &mut B, clock: &C, on: bool) -> Result<(), Error> {
    set_vcp(bus, clock, VCP_POWER_MODE, if on { POWER_ON } else { POWER_OFF_DPM })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    struct FakeClock;
    impl Clock for FakeClock {
        fn now_ms(&self) -> u64 {
            0
        }
        fn sleep_ms(&self, _: u64) {}
    }

    struct FakeMonitor {
        writes: Vec<Vec<u8>>,
        brightness: u16,
        max_brightness: u16,
        power: u16,
        last_get: u8,
    }

    impl Bus for FakeMonitor {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), Error> {
            assert_eq!(addr, ADDR);
            assert_eq!(checksum(ADDR << 1, &data[..data.len() - 1]), *data.last().unwrap());
            self.writes.push(data.to_vec());
            match data[2] {
                CMD_GET_VCP => self.last_get = data[3],
                CMD_SET_VCP => {
                    let v = u16::from_be_bytes([data[4], data[5]]);
                    match data[3] {
                        VCP_BRIGHTNESS => self.brightness = v,
                        VCP_POWER_MODE => self.power = v,
                        _ => {}
                    }
                }
                _ => {}
            }
            Ok(())
        }

        fn read(&mut self, addr: u8, out: &mut [u8]) -> Result<(), Error> {
            assert_eq!(addr, ADDR);
            let (max, cur) = match self.last_get {
                VCP_BRIGHTNESS => (self.max_brightness, self.brightness),
                VCP_POWER_MODE => (5, self.power),
                _ => (100, 0),
            };
            let [mhi, mlo] = max.to_be_bytes();
            let [chi, clo] = cur.to_be_bytes();
            let body = [REPLY_SRC, 0x88, CMD_VCP_REPLY, 0x00, self.last_get, 0x00, mhi, mlo, chi, clo];
            out[..10].copy_from_slice(&body);
            out[10] = checksum(0x50, &body);
            Ok(())
        }
    }

    #[test]
    fn get_and_set_brightness_and_dpms() {
        let mut mon = FakeMonitor {
            writes: Vec::new(),
            brightness: 120,
            max_brightness: 200,
            power: POWER_ON,
            last_get: 0,
        };
        let v = get_vcp(&mut mon, &FakeClock, VCP_BRIGHTNESS).unwrap();
        assert_eq!(v, VcpValue { code: VCP_BRIGHTNESS, max: 200, current: 120 });

        set_brightness(&mut mon, &FakeClock, 50).unwrap();
        assert_eq!(mon.brightness, 100);

        set_power(&mut mon, &FakeClock, false).unwrap();
        assert_eq!(mon.power, POWER_OFF_DPM);
        set_power(&mut mon, &FakeClock, true).unwrap();
        assert_eq!(mon.power, POWER_ON);
    }

    #[test]
    fn rejects_bad_checksum() {
        let mut bad = [REPLY_SRC, 0x88, CMD_VCP_REPLY, 0x00, VCP_BRIGHTNESS, 0, 0, 100, 0, 50, 0];
        bad[10] = checksum(0x50, &bad[..10]) ^ 0xFF;
        assert_eq!(decode_vcp_reply(&bad), Err(Error::Protocol));
    }
}
