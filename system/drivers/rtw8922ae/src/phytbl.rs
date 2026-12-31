//! The conditional register tables of the baseband and the radio (the
//! firmware file's elements): the headline that fits the board and the
//! IF/ELSE branches (phy.c, rtw89_phy_sel_headline and rtw89_phy_init_reg),
//! as in the rtw8852be driver.

use alloc::vec::Vec;

const COND_IF: u32 = 0x8;
const COND_ELIF: u32 = 0x9;
const COND_ELSE: u32 = 0xA;
const COND_END: u32 = 0xB;
const COND_CHECK: u32 = 0x4;
const HEADLINE: u32 = 0xF;
const DONT_CARE: u32 = 0xFF;

fn cond(addr: u32) -> u32 {
    addr >> 28
}

fn rfe_of(t: u32) -> u32 {
    (t >> 16) & 0xFF
}

fn cv_of(t: u32) -> u32 {
    t & 0xFF
}

/// The headline that fits the board (rtw89_phy_sel_headline): the exact
/// RFE type and cut; else that RFE type for any cut; else that RFE type
/// at its highest cut; else any RFE type at the highest cut.
fn headline(heads: &[(u32, u32)], rfe: u8, cv: u8) -> Option<u32> {
    let targets: Vec<u32> = heads.iter().map(|&(a, _)| a & 0x0FFF_FFFF).collect();
    let (rfe, cv) = (rfe as u32, cv as u32);
    let want = rfe << 16 | cv;
    if let Some(&t) = targets.iter().find(|&&t| t == want) {
        return Some(t);
    }
    if let Some(&t) = targets.iter().find(|&&t| t == (rfe << 16 | DONT_CARE)) {
        return Some(t);
    }
    if let Some(&t) = targets.iter().filter(|&&t| rfe_of(t) == rfe).max_by_key(|&&t| cv_of(t)) {
        return Some(t);
    }
    targets.iter().filter(|&&t| rfe_of(t) == DONT_CARE).max_by_key(|&&t| cv_of(t)).copied()
}

/// The entries of `regs` meant for a board with RFE type `rfe` and chip
/// cut `cv`, in table order, markers and headlines left out. Err when no
/// headline fits.
pub fn select(regs: &[(u32, u32)], rfe: u8, cv: u8) -> Result<Vec<(u32, u32)>, &'static str> {
    let nheads = regs.iter().take_while(|&&(a, _)| cond(a) == HEADLINE).count();
    let cfg = if nheads > 0 { headline(&regs[..nheads], rfe, cv).ok_or("no headline fits the RFE type and cut")? } else { 0 };
    let mut out = Vec::with_capacity(regs.len());
    let mut matched = true;
    let mut found = false;
    let mut target = 0;
    for &(a, d) in &regs[nheads..] {
        match cond(a) {
            COND_IF | COND_ELIF => target = a & 0x0FFF_FFFF,
            COND_ELSE => {
                matched = false;
                if !found {
                    return Err("an ELSE with no branch taken");
                }
            }
            COND_END => {
                matched = true;
                found = false;
            }
            COND_CHECK => {
                if found {
                    matched = false;
                } else {
                    matched = target == cfg;
                    found = matched;
                }
            }
            _ => {
                if matched {
                    out.push((a, d));
                }
            }
        }
    }
    Ok(out)
}

/// What a baseband table entry asks for (rtw89_phy_config_bb_reg).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BbOp {
    /// A pause of so many microseconds.
    Delay(u32),
    /// Nothing ("0xBABECAFE").
    Skip,
    /// The value into the register at this offset from the baseband's base.
    Write(u32, u32),
}

pub fn bb_op(addr: u32, data: u32) -> BbOp {
    match addr {
        0xFE => BbOp::Delay(50_000),
        0xFD => BbOp::Delay(5_000),
        0xFC => BbOp::Delay(1_000),
        0xFB => BbOp::Delay(50),
        0xFA => BbOp::Delay(5),
        0xF9 => BbOp::Delay(1),
        _ if data == 0xBABE_CAFE => BbOp::Skip,
        _ => BbOp::Write(addr, data),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fw;

    const FILE: &[u8] = include_bytes!("../firmware/rtw8922a_fw-3.bin");

    #[test]
    fn branches() {
        let t = [
            (0xF000_0001, 0),
            (0xF002_0001, 0),
            (0x8002_0001, 0),
            (0x4000_0000, 0),
            (0x10, 1),
            (0xA000_0000, 0),
            (0x10, 2),
            (0xB000_0000, 0),
            (0x20, 3),
        ];
        assert_eq!(select(&t, 2, 1).unwrap(), [(0x10, 1), (0x20, 3)]);
        assert!(select(&t, 7, 0).is_err());
        assert_eq!(bb_op(0xFE, 0), BbOp::Delay(50_000));
        assert_eq!(bb_op(0x704, 5), BbOp::Write(0x704, 5));
    }

    #[test]
    fn shipped_tables_resolve() {
        for id in [fw::ELEMENT_BB_REG, fw::ELEMENT_RADIO_A, fw::ELEMENT_RADIO_B, fw::ELEMENT_RF_NCTL] {
            let t = fw::table(FILE, id).unwrap();
            // At least one RFE type the table names works for cut 1.
            let rfes: Vec<u8> = t.iter().take_while(|e| e.0 >> 28 == 0xF).map(|e| (e.0 >> 16) as u8).collect();
            let rfe = rfes.first().copied().unwrap_or(1);
            let n = select(&t, rfe, 1).unwrap().len();
            assert!(n > 0 && n <= t.len(), "element {id}: {n}");
        }
    }
}
