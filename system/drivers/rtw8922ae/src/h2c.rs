//! The few firmware commands of the bring-up (fw.c, fw.h): each is an 8-byte
//! header (category, class, function, sequence, length) and a body.

use crate::regs::*;
use alloc::vec::Vec;

pub const HDR_LEN: usize = 8;

/// rtw89_h2c_pkt_set_hdr: FWCMD_TYPE_H2C, with the total length and the
/// receive / done acknowledgements asked for.
pub fn header(cat: u32, class: u32, func: u32, seq: u8, body: usize, rack: bool, dack: bool) -> [u8; HDR_LEN] {
    let w0 = FWCMD_TYPE_H2C << 16 | (cat & 0x3) | (class & 0x3F) << 2 | (func & 0xFF) << 8 | (seq as u32) << 24;
    let w1 = ((body + HDR_LEN) as u32 & 0x3FFF) | (rack as u32) << 14 | (dack as u32) << 15;
    let mut h = [0; HDR_LEN];
    h[..4].copy_from_slice(&w0.to_le_bytes());
    h[4..].copy_from_slice(&w1.to_le_bytes());
    h
}

/// The sequence number of the commands (rtw89_h2c_pkt_set_hdr: every fourth
/// one asks for a receive acknowledgement).
#[derive(Default)]
pub struct Seq(pub u8);

impl Seq {
    pub fn next(&mut self, c: &Cmd) -> Vec<u8> {
        let mut p = header(c.cat, c.class, c.func, self.0, c.body.len(), self.0.is_multiple_of(4), c.dack).to_vec();
        p.extend_from_slice(&c.body);
        self.0 = self.0.wrapping_add(1);
        p
    }
}

/// The header of the firmware header download (rtw89_h2c_pkt_set_hdr_fwdl):
/// no acknowledgements, the sequence not moved.
pub fn fwdl_header(seq: u8, body: &[u8]) -> Vec<u8> {
    let mut p = header(H2C_CAT_MAC, H2C_CL_MAC_FWDL, H2C_FUNC_MAC_FWHDR_DL, seq, body.len(), false, false).to_vec();
    p.extend_from_slice(body);
    p
}

pub struct Cmd {
    pub cat: u32,
    pub class: u32,
    pub func: u32,
    pub dack: bool,
    pub body: Vec<u8>,
}

fn mac_cmd(class: u32, func: u32, w: u32) -> Cmd {
    Cmd { cat: H2C_CAT_MAC, class, func, dack: true, body: w.to_le_bytes().to_vec() }
}

/// rtw89_fw_h2c_init_ba_cam_users.
pub fn ba_cam_init(users: u32, offset: u32, band: u32) -> Cmd {
    mac_cmd(H2C_CL_BA_CAM, H2C_FUNC_MAC_BA_CAM_INIT, (users & 0xFF) | (offset & 0xFF) << 12 | (band & 1) << 24)
}

/// rtw89_fw_h2c_notify_dbcc.
pub fn notify_dbcc(on: bool) -> Cmd {
    mac_cmd(H2C_CL_MAC_MEDIA_RPT, H2C_FUNC_NOTIFY_DBCC, on as u32)
}

/// rtw89_fw_h2c_set_ofld_cfg: its eight fixed bytes.
pub fn ofld_cfg() -> Cmd {
    Cmd { cat: H2C_CAT_MAC, class: H2C_CL_MAC_FW_OFLD, func: H2C_FUNC_OFLD_CFG, dack: true, body: [9, 0, 0, 0, 0x5E, 0, 0, 0].to_vec() }
}

/// RTW89_H2C_RF_PAGE_SIZE entries per command, RTW89_H2C_RF_PAGE_NUM.
const RF_PAGE_SIZE: usize = 500;
const RF_PAGE_NUM: usize = 3;

/// The radio table entries the firmware keeps (rtw89_fw_h2c_rf_reg): every
/// register from 0x100 up, address in bits 27:20 and value in 19:0.
pub fn rf_reg_pages(path: u8, regs: &[(u32, u32)]) -> Result<Vec<Cmd>, &'static str> {
    let kept: Vec<u32> = regs.iter().filter(|r| r.0 >= 0x100).map(|&(a, d)| a << 20 | d).collect();
    if kept.len() > RF_PAGE_SIZE * RF_PAGE_NUM {
        return Err("radio table longer than the firmware keeps");
    }
    let class = if path == 0 { H2C_CL_OUTSRC_RF_REG_A } else { H2C_CL_OUTSRC_RF_REG_B };
    Ok(kept
        .chunks(RF_PAGE_SIZE)
        .enumerate()
        .map(|(page, c)| Cmd {
            cat: H2C_CAT_OUTSRC,
            class,
            func: page as u32,
            dack: false,
            body: c.iter().flat_map(|w| w.to_le_bytes()).collect(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers() {
        let mut s = Seq::default();
        let c = ba_cam_init(1, 4, 1);
        let p = s.next(&c);
        // H2C type 0, MAC category, BA CAM class 0xC, function 2, sequence
        // 0; 12 bytes, receive and done acknowledgements.
        assert_eq!(p, [0x31, 0x02, 0, 0, 12, 0xC0, 0, 0, 0x01, 0x40, 0, 0x01]);
        assert_eq!(s.next(&c)[3], 1);
        assert_eq!(fwdl_header(2, &[0; 4])[..5], [0x0D, 0, 0, 2, 12]);
    }

    #[test]
    fn radio_pages() {
        let regs: Vec<(u32, u32)> = (0..1100).map(|i| (0x100 + i % 0xFF, i)).chain([(0x10, 1)]).collect();
        let p = rf_reg_pages(1, &regs).unwrap();
        assert_eq!((p.len(), p[0].body.len(), p[2].body.len()), (3, 2000, 400));
        assert_eq!((p[1].func, p[1].class), (1, H2C_CL_OUTSRC_RF_REG_B));
    }
}
