//! Transmit power tables of the firmware file, as the words of the MAC's
//! power registers (rtw89_phy_set_txpwr_byrate_be, _offset_be, _limit_be and
//! _limit_ru_be) for a 20 MHz channel.
//!
//! The limits are always those of the worldwide domain (RTW89_WW), the one
//! rtw89 uses when the country is not known.

use crate::channel::Chan;
use crate::fw::{self, le32};
use alloc::vec::Vec;

/// Quarters of a dBm in the tables, halves in the MAC.
fn to_mac(v: i8) -> i8 {
    v >> 1
}

/// RTW89_TXPWR_CONF_DFLT_RFE_TYPE.
const DEFAULT_RFE: u8 = 0;

/// The entries of a power element for this board: the last one of its RFE
/// type, or the last default one.
fn select(file: &[u8], id: u32, rfe: u8) -> Option<Vec<&[u8]>> {
    let all = fw::elements(file);
    let of = |rfe: u8| all.iter().rev().find(|e| e.id == id && file[e.offset - 6] == rfe);
    let e = of(rfe).or_else(|| of(DEFAULT_RFE))?;
    let (size, n) = (file[e.offset - 5] as usize, le32(file, e.offset - 4)? as usize);
    if size == 0 {
        return None;
    }
    Some(file[e.offset..e.offset + e.size].chunks_exact(size).take(n).collect())
}

/// Powers by rate, for one band and bandwidth.
#[derive(Clone, Copy, Default)]
struct ByRate {
    cck: [i8; 4],
    ofdm: [i8; 8],
    /// By OFDMA, streams, MCS.
    mcs: [[[i8; 16]; 2]; 2],
    hedcm: [[[i8; 4]; 2]; 2],
    /// HE, VHT, HT, OFDM, CCK, DLRU EHT, DLRU HE, EHT.
    offset: [i8; 8],
}

impl ByRate {
    fn section(&mut self, rs: u8, nss: usize, ofdma: usize) -> Option<&mut [i8]> {
        Some(match rs {
            0 => &mut self.cck,
            1 => &mut self.ofdm,
            2 => self.mcs.get_mut(ofdma)?.get_mut(nss)?,
            3 => self.hedcm.get_mut(ofdma)?.get_mut(nss)?,
            4 => &mut self.offset,
            _ => return None,
        })
    }
}

const BANDWIDTHS: usize = 5;
/// Bytes of a page of the limits, for one number of transmit paths.
const LIMIT_PAGE: usize = 76;
const RU_PAGE: usize = 80;
const RU_SECTIONS: usize = 16;

/// The words of the power registers for one channel.
#[derive(Debug, PartialEq, Eq)]
pub struct Words {
    /// From R_BE_PWR_BY_RATE.
    pub by_rate: Vec<u32>,
    /// R_BE_PWR_RATE_OFST_CTRL.
    pub offset: u32,
    /// From R_BE_PWR_LMT.
    pub limit: Vec<u32>,
    /// From R_BE_PWR_RU_LMT.
    pub limit_ru: Vec<u32>,
    /// The OFDM spectrum needs the triangular shape.
    pub shape: bool,
}

fn words(v: &[i8]) -> Vec<u32> {
    v.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(c.map(|b| b as u8))).collect()
}

/// rtw89_channel_to_idx.
fn channel_index(num: u8) -> u8 {
    match num {
        ..=14 => num - 1,
        15..=64 => (num - 36) / 2,
        65..=144 => (num - 100) / 2 + 15,
        _ => (num - 149) / 2 + 38,
    }
}

fn by_rate(file: &[u8], rfe: u8, band: u8) -> Option<([ByRate; BANDWIDTHS], u32)> {
    let mut t = [ByRate::default(); BANDWIDTHS];
    for e in select(file, fw::ELEMENT_TXPWR_BYRATE, rfe)? {
        // Older files have no bandwidth and no OFDMA byte: zero.
        let at = |i: usize| e.get(i).copied().unwrap_or(0);
        let (rs, first, len, bw) = (at(2), at(3) as usize, at(4) as usize, at(9) as usize);
        // CCK powers are always those of 2.4 GHz.
        if at(0) != if rs == 0 { 0 } else { band } || bw >= BANDWIDTHS || len > 4 {
            continue;
        }
        let Some(to) = t[bw].section(rs, at(1) as usize, at(10) as usize).and_then(|s| s.get_mut(first..first + len)) else {
            continue;
        };
        for (i, v) in to.iter_mut().enumerate() {
            *v = at(5 + i) as i8;
        }
    }
    let o = t[0].offset.map(|v| to_mac(v) as u32 & 0xF);
    let order = [4, 3, 2, 1, 0, 7, 6, 5];
    let offset = order.iter().enumerate().fold(0, |w, (i, &k)| w | o[k] << (4 * i));
    Some((t, offset))
}

/// rtw89_byr_spec_be over the bandwidths and the streams.
fn by_rate_bytes(t: &[ByRate; BANDWIDTHS]) -> Vec<i8> {
    let mut out = Vec::new();
    for (bw, b) in t.iter().enumerate() {
        for nss in 0..2 {
            if nss == 0 {
                if bw < 2 {
                    out.extend(b.cck);
                }
                out.extend(b.ofdm);
                out.extend(&b.mcs[0][0][14..]);
                out.extend(&b.mcs[1][0][14..]);
            }
            for ofdma in 0..2 {
                out.extend(&b.mcs[ofdma][nss][..14]);
                out.extend(b.hedcm[ofdma][nss]);
            }
        }
    }
    out.iter_mut().for_each(|v| *v = to_mac(*v));
    out
}

/// None when the file lacks a table for this board: do not transmit then.
pub fn channel_words(file: &[u8], rfe: u8, c: Chan) -> Option<Words> {
    let (band, ch) = (c.five_ghz as u8, channel_index(c.num));
    let (lmt, ru) = if c.five_ghz {
        (fw::ELEMENT_TXPWR_LMT_5GHZ, fw::ELEMENT_TXPWR_LMT_RU_5GHZ)
    } else {
        (fw::ELEMENT_TXPWR_LMT_2GHZ, fw::ELEMENT_TXPWR_LMT_RU_2GHZ)
    };

    let mut limit = [0; 2 * LIMIT_PAGE];
    for e in select(file, lmt, rfe)? {
        let &[bw, ntx @ 0..=1, rs, bf @ 0..=1, 0, i, v, ..] = e else { continue };
        if i != ch {
            continue;
        }
        // cck_20m, cck_40m, ofdm, the first of mcs_20m. There is no CCK
        // at 5 GHz, and its entries are absent.
        let field = match (rs, bw) {
            (0, 0) => 0,
            (0, 1) => 2,
            (1, 0) => 4,
            (2, 0) => 6,
            _ => continue,
        };
        limit[ntx as usize * LIMIT_PAGE + field + bf as usize] = to_mac(v as i8);
    }

    let mut limit_ru = [0; 2 * RU_PAGE];
    for e in select(file, ru, rfe)? {
        let &[size @ 0..=4, ntx @ 0..=1, 0, i, v, ..] = e else { continue };
        if i == ch {
            limit_ru[ntx as usize * RU_PAGE + size as usize * RU_SECTIONS] = to_mac(v as i8);
        }
    }

    let shape = select(file, fw::ELEMENT_TX_SHAPE_LMT, rfe)?;
    let shape = shape.iter().rev().find(|e| e.len() >= 4 && e[..3] == [band, 1, 0]).is_some_and(|e| e[3] != 0);

    let (t, offset) = by_rate(file, rfe, band)?;
    Some(Words { by_rate: words(&by_rate_bytes(&t)), offset, limit: words(&limit), limit_ru: words(&limit_ru), shape })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regs::*;

    const FILE: &[u8] = include_bytes!("../firmware/rtw8922a_fw-3.bin");

    fn byte(w: &[u32], at: usize) -> i8 {
        w[at / 4].to_le_bytes()[at % 4] as i8
    }

    #[test]
    fn sizes_fill_the_registers() {
        let w = channel_words(FILE, 1, Chan::new(1).unwrap()).unwrap();
        assert_eq!(R_BE_PWR_BY_RATE + 4 * w.by_rate.len() as u32, R_BE_PWR_LMT);
        assert_eq!(R_BE_PWR_LMT + 4 * w.limit.len() as u32, R_BE_PWR_BY_RATE_END);
        assert_eq!(R_BE_PWR_RU_LMT + 4 * w.limit_ru.len() as u32, R_BE_PWR_RULMT_END + 4);
    }

    /// Every channel has a plausible power for the frames the driver will
    /// send, and never above 23 dBm. Channel 14 is only for CCK, in Japan:
    /// zero for the rest.
    #[test]
    fn plausible_on_every_channel() {
        for c in (1..=177).filter(|&c| c != 14).filter_map(Chan::new) {
            let w = channel_words(FILE, 1, c).unwrap();
            for ntx in 0..2 {
                let page = ntx * LIMIT_PAGE;
                for at in [4, 6] {
                    let v = byte(&w.limit, page + at);
                    assert!((2 * 2..=23 * 2).contains(&v), "channel {} ntx {ntx} field {at}: {v}", c.num);
                }
                assert_eq!(byte(&w.limit, page) != 0, !c.five_ghz, "channel {}", c.num);
                assert!((8..=LIMIT_PAGE - 1).all(|i| byte(&w.limit, page + i) == 0));
            }
            // OFDM by rate, after the four CCK rates.
            assert!((0..8).all(|i| (2 * 2..=30 * 2).contains(&byte(&w.by_rate, 4 + i))), "channel {}", c.num);
        }
    }

    #[test]
    fn channel_indexes() {
        for (ch, i) in [(1, 0), (14, 13), (36, 0), (64, 14), (100, 15), (144, 37), (149, 38), (177, 52)] {
            assert_eq!(channel_index(ch), i);
        }
    }

    #[test]
    fn halves_round_down() {
        assert_eq!((to_mac(81), to_mac(-3)), (40, -2));
    }

    #[test]
    fn without_tables_there_is_no_power() {
        assert_eq!(channel_words(&FILE[..1000], 1, Chan::new(1).unwrap()), None);
    }
}
