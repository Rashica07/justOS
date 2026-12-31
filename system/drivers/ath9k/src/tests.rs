//! Host tests. Expected values are worked out from the Linux v6.12 headers
//! and formulas, not taken from this code's output; the table counts and
//! sums were computed from ar9002_initvals.h with awk.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;
use std::println;

use crate::calib::{iq_coefficients, nf_register, sign_extend9, NfHistory};
use crate::eeprom::{extent, lower_upper, Eeprom, RatePowers};
use crate::hw::{delta_slope, frequency, pll_control, power_registers, spur_masks, synth_word, Ath};
use crate::mac::{airtime, header_len, padding, rx_descriptor, rx_status, tx_descriptor, tx_status, Series, TxStatus};
use crate::rate::{Control, HT, LEGACY};
use crate::{ms, r, sm, supported, tables, Chip, Io};

/// Registers that read back what was written, plus the fixed answers of an
/// idle chip.
#[derive(Default)]
struct Mock {
    regs: RefCell<BTreeMap<u32, u32>>,
}

impl Io for Mock {
    fn read(&self, reg: u32) -> u32 {
        self.regs.borrow().get(&reg).copied().unwrap_or(0)
    }
    fn write(&self, reg: u32, value: u32) {
        self.regs.borrow_mut().insert(reg, value);
    }
    fn delay_us(&self, _us: u32) {}
}

#[test]
fn tables_match_the_header() {
    fn check<const N: usize>(t: &[[u32; N]], rows: usize, sum: u32) {
        assert_eq!(t.len(), rows);
        assert_eq!(t.iter().flatten().fold(0u32, |a, &v| a.wrapping_add(v)), sum);
    }
    check(&tables::AR9280PCIEPHY_CLKREQ_ALWAYS_ON_L1_9280, 10, 0xf068_e9da);
    check(&tables::AR9285MODES_9285_1_2, 302, 0xcd54_3c4f);
    check(&tables::AR9285COMMON_9285_1_2, 316, 0xc4b4_ea1d);
    check(&tables::AR9285MODES_HIGH_POWER_TX_GAIN_9285_1_2, 37, 0x9257_0836);
    check(&tables::AR9285MODES_ORIGINAL_TX_GAIN_9285_1_2, 37, 0x9ae5_d87e);
    check(&tables::AR9285MODES_XE2_0_NORMAL_POWER, 37, 0x06ba_2f2e);
    check(&tables::AR9285MODES_XE2_0_HIGH_POWER, 37, 0xfe2b_5ee6);
    check(&tables::AR9287MODES_9287_1_1, 43, 0xd494_36ff);
    check(&tables::AR9287COMMON_9287_1_1, 365, 0xcea5_ef73);
    check(&tables::AR9287COMMON_NORMAL_CCK_FIR_COEFF_9287_1_1, 3, 0xb997_430d);
    check(&tables::AR9287COMMON_JAPAN_2484_CCK_FIR_COEFF_9287_1_1, 3, 0xba93_11d7);
    check(&tables::AR9287MODES_TX_GAIN_9287_1_1, 45, 0x2954_9582);
    check(&tables::AR9287MODES_RX_GAIN_9287_1_1, 258, 0x025e_b5dc);
}

#[test]
fn chips_and_revisions() {
    assert_eq!(Chip::from_pci(0x168c, 0x002b), Some(Chip::Ar9285));
    assert_eq!(Chip::from_pci(0x168c, 0x002e), Some(Chip::Ar9287));
    // The AR9003 cards are not handled.
    for id in [0x0030, 0x0032, 0x0034, 0x0036] {
        assert_eq!(Chip::from_pci(0x168c, id), None);
    }
    // The new form of AR_SREV: ID 0xff, revision in bits 8-11, and the
    // version is bits 18 and up shifted down by 12 (hw.c).
    let srev = |version: u32, rev: u32| (version << 12) | (rev << 8) | 0xff;
    assert_eq!(supported(srev(0xc0, 2)), Some((Chip::Ar9285, 2)));
    assert_eq!(supported(srev(0xc0, 1)), None);
    assert_eq!(supported(srev(0x180, 1)), Some((Chip::Ar9287, 1)));
    assert_eq!(supported(srev(0x180, 3)), Some((Chip::Ar9287, 3)));
    assert_eq!(supported(srev(0x180, 0)), None);
    assert_eq!(supported(srev(0x1c0, 2)), None);
    assert_eq!(supported(u32::MAX), None);
}

#[test]
fn fields() {
    assert_eq!(sm(5, 0x3c00), 0x1400);
    assert_eq!(ms(0x1234, 0x00f0), 3);
    assert_eq!(pll_control(), 0x142c);
}

#[test]
fn channel_and_synthesizer() {
    assert_eq!(frequency(1), Some(2412));
    assert_eq!(frequency(13), Some(2472));
    assert_eq!(frequency(14), None);
    assert_eq!(frequency(36), None);
    // 2412 MHz / 15 = 160.8, in 16.16 fixed point, with bMode and fracMode.
    assert_eq!(synth_word(0x0000_1234, 2412), 0x30a0_cccc);
    assert_eq!(synth_word(0xc000_0000, 2412), 0xf0a0_cccc);
}

#[test]
fn delta_slope_keeps_the_value() {
    for freq in [2412u32, 2437, 2472] {
        let coef = 0x6400_0000 / freq;
        let (mantissa, exponent) = delta_slope(coef);
        // coef = mantissa * 2^(24 - e), e = exponent + 16.
        let shift = 24 - (exponent as i32 + 16);
        let back = (mantissa as u64) << shift;
        assert!(back.abs_diff(coef as u64) <= 1 << (shift - 1), "{freq}: {back} {coef}");
    }
}

/// A valid AR9285 EEPROM image as words.
fn image_4k(edit: impl FnOnce(&mut [u8])) -> Vec<u16> {
    let mut b = vec![0u8; 376];
    b[0..2].copy_from_slice(&376u16.to_le_bytes());
    // Version 14.19.
    b[4..6].copy_from_slice(&0xe013u16.to_le_bytes());
    b[6] = 0x02;
    b[12..18].copy_from_slice(&[0x00, 0x11, 0x22, 0x33, 0x44, 0x55]);
    b[18] = 1;
    b[19] = 1;
    // No spurs.
    for i in 0..5 {
        b[52 + 48 + 4 * i..][..2].copy_from_slice(&0x8000u16.to_le_bytes());
    }
    b[52 + 20] = 0b0110;
    b[52 + 24] = 6;
    // Calibration piers 2412, 2437, 2472, two gains, 5 points each.
    b[117..120].copy_from_slice(&[112, 137, 172]);
    for pier in 0..3 {
        let at = 120 + pier * 20;
        for gain in 0..2 {
            b[at + gain * 5..][..5].copy_from_slice(&[0, 10, 20, 30, 40]);
            b[at + 10 + gain * 5..][..5].copy_from_slice(&[10, 20, 30, 40, 50]);
        }
    }
    // Target powers at 2412 and 2472 (the third entry unused).
    for (at, n) in [(183, 4), (198, 4), (213, 8), (240, 8)] {
        let row = n + 1;
        b[at] = 112;
        b[at + 1..at + row].fill(30);
        b[at + row] = 172;
        b[at + row + 1..at + 2 * row].fill(36);
        b[at + 2 * row] = 0xff;
    }
    b[279..375].fill(0xff);
    edit(&mut b);
    let mut words: Vec<u16> = b.chunks(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect();
    let sum = words.iter().enumerate().filter(|(i, _)| *i != 1).fold(0u16, |a, (_, &w)| a ^ w);
    words[1] = sum ^ 0xffff;
    words
}

#[test]
fn eeprom_extents_and_checks() {
    // The packed structures of eeprom.h are 376 and 727 bytes, at words 64
    // and 128.
    assert_eq!(extent(Chip::Ar9285), (64, 188));
    assert_eq!(extent(Chip::Ar9287), (128, 364));
    let good = image_4k(|_| {});
    let e = Eeprom::parse(Chip::Ar9285, 0xa55a, &good).unwrap();
    assert_eq!(e.mac(), [0x00, 0x11, 0x22, 0x33, 0x44, 0x55]);
    assert_eq!(e.minor(), 19);
    assert_eq!(e.chain_masks(), (1, 1));
    assert_eq!(e.op_flags(), 2);
    assert_eq!(e.xpd_gains(), vec![2, 1]);
    assert_eq!(e.spur_offset(2437), None);

    // A byte-swapped part gives the same contents.
    let swapped: Vec<u16> = good.iter().map(|w| w.swap_bytes()).collect();
    assert_eq!(Eeprom::parse(Chip::Ar9285, 0x5aa5, &swapped).unwrap().mac(), e.mac());

    assert!(Eeprom::parse(Chip::Ar9285, 0xffff, &good).is_err());
    let mut bad = good.clone();
    bad[10] ^= 1;
    assert_eq!(Eeprom::parse(Chip::Ar9285, 0xa55a, &bad).unwrap_err().0, "EEPROM checksum wrong");
    let old = image_4k(|b| b[5] = 0xd0);
    assert_eq!(Eeprom::parse(Chip::Ar9285, 0xa55a, &old).unwrap_err().0, "EEPROM version not supported");
    assert!(Eeprom::parse(Chip::Ar9285, 0xa55a, &good[..100]).is_err());
}

#[test]
fn spur_of_the_board() {
    // 24640 is 2464.0 MHz in units of 100 kHz above 2300 MHz.
    let e = image_4k(|b| {
        b[100..102].copy_from_slice(&1640u16.to_le_bytes());
    });
    let e = Eeprom::parse(Chip::Ar9285, 0xa55a, &e).unwrap();
    assert_eq!(e.spur_offset(2462), Some(2));
    assert_eq!(e.spur_offset(2412), None);
}

#[test]
fn piers_around_a_frequency() {
    let list = [112, 137, 172];
    assert_eq!(lower_upper(100, &list), (0, 0, true));
    assert_eq!(lower_upper(137, &list), (1, 1, true));
    assert_eq!(lower_upper(150, &list), (1, 2, false));
    assert_eq!(lower_upper(200, &list), (2, 2, true));
}

#[test]
fn target_powers_and_limits() {
    let plain = Eeprom::parse(Chip::Ar9285, 0xa55a, &image_4k(|_| {})).unwrap();
    // Between 2412 (30) and 2472 (36): 2442 is halfway.
    let p = plain.rate_powers(2442, 1, 63);
    assert_eq!(p, RatePowers { ofdm: [33; 4], cck: [33; 4], ht20: [33; 8] });
    // The regulatory limit of 20 dBm less 2 dB of antenna gain.
    let gain = Eeprom::parse(Chip::Ar9285, 0xa55a, &image_4k(|b| b[60] = 4)).unwrap();
    assert_eq!(gain.rate_powers(2472, 1, 34).ofdm, [30; 4]);

    // A band-edge table for 802.11g (mode 2) with 14 dBm on 2412 (bin 112)
    // and 17 dBm, flagged, up to 2462 (bin 162).
    let ctl = Eeprom::parse(
        Chip::Ar9285,
        0xa55a,
        &image_4k(|b| {
            b[267] = 0x12;
            b[279..283].copy_from_slice(&[112, 28 | 0x40, 162, 34 | 0x40]);
        }),
    )
    .unwrap();
    assert_eq!(ctl.rate_powers(2412, 1, 63).ofdm, [28; 4]);
    assert_eq!(ctl.rate_powers(2437, 1, 63).ofdm, [28; 4]);
    // Other modes are not limited by it.
    assert_eq!(ctl.rate_powers(2412, 1, 63).cck, [30; 4]);
}

#[test]
fn power_detector_table() {
    // One gain, detector voltage 10 + one step per half dBm.
    let e = Eeprom::parse(Chip::Ar9285, 0xa55a, &image_4k(|_| {})).unwrap();
    let (bounds, pdadc) = e.pdadcs(2412, 6, 1);
    assert_eq!(bounds, [20, 58, 58, 58]);
    // The table covers 0..40 half dBm in steps of 2: 21 entries 10, 12.. 50;
    // then 6 entries on the same slope up to boundary + overlap = 26.
    let mut want = [0u8; 128];
    for (i, w) in want.iter_mut().enumerate() {
        *w = 10 + 2 * i.min(26) as u8;
    }
    assert_eq!(pdadc, want);
}

#[test]
fn rate_power_registers() {
    let p = RatePowers { ofdm: [30, 29, 28, 27], cck: [40, 39, 38, 37], ht20: [20, 21, 22, 23, 24, 25, 26, 27] };
    let regs: BTreeMap<u32, u32> = power_registers(&p).into_iter().collect();
    // Every power is written 10 half dB up (the table starts at -5 dBm).
    assert_eq!(regs[&0x9934], 0x2828_2828);
    assert_eq!(regs[&0x9938], 0x2526_2728);
    // 2S, 2L, XR, 1L.
    assert_eq!(regs[&0xa234], 0x3131_2832);
    // 11S, 11L, 5.5S, 5.5L.
    assert_eq!(regs[&0xa238], 0x2f2f_3030);
    assert_eq!(regs[&0xa38c], 0x2120_1f1e);
    assert_eq!(regs[&0xa390], 0x2524_2322);
}

#[test]
fn spur_mask_bins() {
    let io = Mock::default();
    spur_masks(&io, 200);
    // From -6000 in steps of 100, 30 bits a register, skipping 0 after the
    // second: 200 is bit 1 of the third.
    assert_eq!(io.read(r::AR_PHY_TIMING7), 0);
    let third = io.read(r::AR_PHY_PILOT_MASK_01_30);
    assert_eq!(third, io.read(r::AR_PHY_CHANNEL_MASK_01_30));
    assert_eq!(third, 2);
}

#[test]
fn noise_floor() {
    assert_eq!(sign_extend9(0x190), -112);
    assert_eq!(sign_extend9(0x014), 20);
    assert_eq!(nf_register(-112), 0x120);
    let mut h = NfHistory::new(Chip::Ar9285);
    assert_eq!(h.value(0), -118);
    // Above the chip's maximum: the maximum; below its minimum: nominal.
    h.add(0, -50);
    assert_eq!(h.value(0), -108);
    h.add(0, -128);
    assert_eq!(h.value(0), -118);
    // After five readings the median of the last five.
    for v in [-120, -116, -114, -112, -110] {
        h.add(0, v);
    }
    assert_eq!(h.value(0), -114);
}

#[test]
fn iq_correction() {
    // Equal powers: no amplitude correction; correlation 100 over 50.
    assert_eq!(iq_coefficients(6400, 6400, 100), Some((62, 0)));
    assert_eq!(iq_coefficients(6400, 6400, 100u32.wrapping_neg()), Some((2, 0)));
    // Amplitude clamped to -16..15.
    assert_eq!(iq_coefficients(12800, 6400, 0).map(|c| c.1), Some(15));
    assert_eq!(iq_coefficients(0, 6400, 0).map(|c| c.1 as i32), Some(-16));
    assert_eq!(iq_coefficients(0, 0, 0), None);
}

#[test]
fn headers_and_padding() {
    assert_eq!(header_len(0x0080), 24); // beacon
    assert_eq!(header_len(0x0108), 24); // data to the AP
    assert_eq!(header_len(0x0188), 26); // QoS data
    assert_eq!(header_len(0x0388), 32); // four addresses, QoS
    assert_eq!(header_len(0x00d4), 10); // ACK
    assert_eq!(header_len(0x0084), 16); // block ack request
    assert_eq!(padding(26), 2);
    assert_eq!(padding(24), 0);
}

#[test]
fn time_on_air() {
    // 14 bytes at 1 Mbit/s: SIFS 10, preamble and PLCP 192, 112 bits.
    assert_eq!(airtime(LEGACY[0], 14), 314);
    // At 6 Mbit/s: 24 bits a symbol, 134 bits, 6 symbols after SIFS 16 and
    // preamble 20.
    assert_eq!(airtime(LEGACY[4], 14), 60);
    // MCS 7, 1538 bytes: 260 bits a symbol, 48 symbols, preambles 36.
    assert_eq!(airtime(HT[7], 1538), 228);
}

#[test]
fn transmit_descriptor() {
    let series = [
        Series { rate: HT[7], tries: 3 },
        Series { rate: HT[7], tries: 2 },
        Series { rate: HT[6], tries: 3 },
        Series { rate: LEGACY[0], tries: 4 },
    ];
    let d = tx_descriptor(0x1000_0000, 100, 102, &series, false, 1);
    assert_eq!(d[0], 0);
    assert_eq!(d[1], 0x1000_0000);
    // Length with FCS, power 63, interrupt, clear destination mask.
    assert_eq!(d[2], 104 | 63 << 16 | 1 << 29 | 1 << 24);
    // Buffer length, frame type normal (0).
    assert_eq!(d[3], 102);
    assert_eq!(d[4], 3 << 16 | 2 << 20 | 3 << 24 | 4 << 28 | 0x8000);
    assert_eq!(d[5], 0x1b86_8787);
    assert_eq!(d[9], 1 << 2 | 1 << 7 | 1 << 12 | 1 << 17);
    // Group addressed frames expect no ACK.
    let d = tx_descriptor(0, 100, 100, &series, true, 1);
    assert_eq!(d[3], 100 | 1 << 24);
}

#[test]
fn transmit_status() {
    let mut d = [0u32; 24];
    assert_eq!(tx_status(&d), None);
    d[23] = 1 | 2 << 21;
    d[15] = 1 | 3 << 8;
    assert_eq!(tx_status(&d), Some(TxStatus { acked: true, series: 2, failures: 3 }));
    d[15] = 2;
    assert!(!tx_status(&d).unwrap().acked);
}

#[test]
fn receive_descriptor() {
    let mut d = rx_descriptor(0x2000_0000, 3840);
    assert_eq!((d[1], d[3]), (0x2000_0000, 3840));
    assert_eq!(rx_status(&d), None);
    d[12] = 1 | 2;
    d[5] = 128;
    d[8] = 40 << 24;
    let s = rx_status(&d).unwrap();
    assert_eq!((s.len, s.rssi, s.good, s.more), (128, 40, true, false));
    // Weaker than the noise floor: negative, not 253.
    d[8] = 253 << 24;
    assert_eq!(rx_status(&d).unwrap().rssi, -3);
    // CRC error.
    d[12] = 1 | 4;
    assert!(!rx_status(&d).unwrap().good);
    // A decryption error alone: the hardware holds no keys.
    d[12] = 1 | 8;
    assert!(rx_status(&d).unwrap().good);
}

#[test]
fn rate_control_follows_the_status() {
    let mut c = Control::new(Some([0xff, 0]), 1);
    assert_eq!(c.rates().len(), 9);
    // Everything above 26 Mbit/s fails, the rest gets through.
    for _ in 0..600 {
        let series = c.choose();
        let good = series.iter().position(|s| s.rate.kbps <= 26_000).unwrap_or(3);
        c.done(&series, TxStatus { acked: true, series: good, failures: 0 });
    }
    let series = c.choose();
    assert!(series[1].rate.kbps >= 19_500 && series[1].rate.kbps <= 39_000, "{:?}", series[1]);
    assert_eq!(series[3].rate.kbps, 1000);
    println!("{series:?}");
    // Without 802.11n the twelve legacy rates; group frames at 1 Mbit/s.
    let c = Control::new(None, 2);
    assert_eq!(c.rates().len(), 12);
    assert_eq!(c.slow()[0].rate, LEGACY[0]);
    // Two streams only with two chains.
    assert_eq!(Control::new(Some([0xff, 0xff]), 2).rates().len(), 17);
    assert_eq!(Control::new(Some([0xff, 0xff]), 1).rates().len(), 9);
}

/// A mock chip that answers what `attach` and `reset` wait for.
struct Chip9285 {
    regs: Mock,
    eeprom: Vec<u16>,
    latch: RefCell<u16>,
}

impl Io for Chip9285 {
    fn read(&self, reg: u32) -> u32 {
        match reg {
            0x4020 => (0xc0 << 12) | (2 << 8) | 0xff,
            0x7044 => 2,
            0x407c => *self.latch.borrow() as u32,
            0x2000..=0x3ffc => {
                let off = (reg - 0x2000) / 4;
                *self.latch.borrow_mut() = match off {
                    0 => 0xa55a,
                    64.. => self.eeprom.get(off as usize - 64).copied().unwrap_or(0),
                    _ => 0,
                };
                0
            }
            // The baseband grants the bus, calibrations end at once.
            0x9c20 => 1,
            0x9860 => self.regs.read(reg) & !3,
            0x9920 => self.regs.read(reg) & !0x800,
            // Radio revision 0xc0 (AR5133 family) after the nibble swap and
            // bit reversal.
            0x9c00 => 0x30 << 24,
            _ => self.regs.read(reg),
        }
    }
    fn write(&self, reg: u32, value: u32) {
        self.regs.write(reg, value);
    }
    fn delay_us(&self, _us: u32) {}
}

#[test]
fn a_whole_bring_up_against_a_mock() {
    let io = Chip9285 { regs: Mock::default(), eeprom: image_4k(|_| {}), latch: RefCell::new(0) };
    let mut ath = Ath::attach(io, Chip::Ar9285).map_err(|f| (f.0, f.1)).unwrap();
    assert_eq!(ath.mac, [0x00, 0x11, 0x22, 0x33, 0x44, 0x55]);
    ath.reset(2412).map_err(|f| (f.0, f.1)).unwrap();
    assert_eq!(ath.io.read(r::AR_PHY_SYNTH_CONTROL), 0x30a0_cccc);
    assert_eq!(ath.io.read(r::AR_STA_ID0), 0x3322_1100);
    assert_eq!(ath.io.read(r::AR_STA_ID1) & 0xffff, 0x5544);
    ath.change_channel(2437).map_err(|f| (f.0, f.1)).unwrap();
    ath.periodic(true, true).map_err(|f| (f.0, f.1)).unwrap();
    ath.periodic(false, false).map_err(|f| (f.0, f.1)).unwrap();
}
