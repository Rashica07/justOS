//! DMA descriptors, the transmit queue, the receive engine, interrupts and
//! airtime (mac.c, ar9002_mac.c, hw.c, xmit.c).

use crate::rate::{Phy, Rate};
use crate::{clr_bit, ms, r, set_bit, sm, wait, Io};

/// Words of a descriptor (`struct ar5416_desc`): link, buffer, two control
/// words, then eight receive status words or ten transmit control and ten
/// status words.
pub const DESC_WORDS: usize = 24;
pub type Desc = [u32; DESC_WORDS];

/// Word indices.
pub const DS_LINK: usize = 0;
const TX_STATUS: usize = 14;
const RX_STATUS: usize = 4;

/// The frame check sequence, counted in the length on air.
pub const FCS: usize = 4;

/// The one transmit queue: data and management frames go through it.
pub const QUEUE: u32 = 0;

// Per queue registers (reg.h macros).
const fn qtxdp(q: u32) -> u32 {
    r::AR_Q0_TXDP + (q << 2)
}
const fn qsts(q: u32) -> u32 {
    r::AR_Q0_STS + (q << 2)
}
const fn qmisc(q: u32) -> u32 {
    r::AR_Q0_MISC + (q << 2)
}
const fn dqcumask(q: u32) -> u32 {
    r::AR_D0_QCUMASK + (q << 2)
}
const fn dlcl_ifs(q: u32) -> u32 {
    r::AR_D0_LCL_IFS + (q << 2)
}
const fn dretry_limit(q: u32) -> u32 {
    r::AR_D0_RETRY_LIMIT + (q << 2)
}
const fn dchntime(q: u32) -> u32 {
    r::AR_D0_CHNTIME + (q << 2)
}
const fn dmisc(q: u32) -> u32 {
    r::AR_D0_MISC + (q << 2)
}

/// How long the 802.11 header is, from the frame control field.
pub fn header_len(fc: u16) -> usize {
    match (fc >> 2) & 3 {
        // Control: ACK and CTS have one address, the others two.
        1 => match (fc >> 4) & 15 {
            12 | 13 => 10,
            _ => 16,
        },
        2 => {
            let mut n = 24;
            if fc & 0x0300 == 0x0300 {
                n += 6;
            }
            if fc & 0x0080 != 0 {
                n += 2;
                if fc & 0x8000 != 0 {
                    n += 4;
                }
            }
            n
        }
        _ => 24,
    }
}

/// The hardware wants the frame body on a 4-byte boundary: filler bytes
/// after the header, which it does not send or count.
pub fn padding(header: usize) -> usize {
    header & 3
}

/// Time on air in microseconds of `len` bytes (FCS included) at `rate`, with
/// the preamble (`ath9k_hw_computetxtime`, `ath_pkt_duration`); 20 MHz,
/// long guard interval.
pub fn airtime(rate: Rate, len: usize) -> u32 {
    let bits = (len as u32) * 8;
    match rate.phy {
        // Long preamble and PLCP, plus the SIFS ath9k counts.
        Phy::Cck => 10 + 144 + 48 + bits * 1000 / rate.kbps,
        Phy::Ofdm => {
            let per_symbol = rate.kbps * 4 / 1000;
            16 + 20 + (22 + bits).div_ceil(per_symbol) * 4
        }
        Phy::Ht => {
            let streams = (rate.code as u32 & 0x7f) / 8 + 1;
            const BITS: [u32; 8] = [26, 52, 78, 104, 156, 208, 234, 260];
            let per_symbol = BITS[(rate.code & 7) as usize] * streams;
            // L-STF, L-LTF, L-SIG, HT-SIG, HT-STF, one HT-LTF per stream.
            (22 + bits).div_ceil(per_symbol) * 4 + 8 + 8 + 4 + 8 + 4 + 4 * streams
        }
    }
}

/// One step of the multi-rate retry chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Series {
    pub rate: Rate,
    pub tries: u8,
}

/// A transmit descriptor for one frame (`ar9002_set_txdesc`). `len` is the
/// frame without padding and FCS, `buf_len` the bytes in the buffer.
pub fn tx_descriptor(buffer: u32, len: usize, buf_len: usize, series: &[Series; 4], group: bool, chains: u8) -> Desc {
    let mut d = [0u32; DESC_WORDS];
    d[1] = buffer;
    // Power 63 is the ceiling; the rate registers set the real one.
    d[2] = ((len + FCS) as u32 & r::AR_FrameLen) | sm(r::MAX_RATE_POWER, r::AR_XmitPower0) | r::AR_TxIntrReq | r::AR_ClrDestMask;
    d[3] = (buf_len as u32 & r::AR_BufLen) | sm(r::ATH9K_PKT_TYPE_NORMAL, r::AR_FrameType) | if group { r::AR_NoAck } else { 0 };
    let tries = [r::AR_XmitDataTries0, r::AR_XmitDataTries1, r::AR_XmitDataTries2, r::AR_XmitDataTries3];
    let rates = [r::AR_XmitRate0, r::AR_XmitRate1, r::AR_XmitRate2, r::AR_XmitRate3];
    let durations = [r::AR_PacketDur0, r::AR_PacketDur1, r::AR_PacketDur2, r::AR_PacketDur3];
    let chain_sel = [r::AR_ChainSel0, r::AR_ChainSel1, r::AR_ChainSel2, r::AR_ChainSel3];
    // The hardware fills the duration field of the header itself.
    d[4] = r::AR_DurUpdateEna;
    for (i, s) in series.iter().enumerate() {
        if s.tries == 0 {
            continue;
        }
        d[4] |= sm(s.tries as u32, tries[i]);
        d[5] |= sm(s.rate.code as u32, rates[i]);
        d[6 + i / 2] |= sm(airtime(s.rate, len + FCS), durations[i]);
        d[9] |= sm(chains as u32, chain_sel[i]);
    }
    d
}

/// What became of a sent frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxStatus {
    pub acked: bool,
    /// Which of the four series ended the frame.
    pub series: usize,
    /// Failed attempts in that series.
    pub failures: u32,
}

/// `ar9002_hw_proc_txdesc`: `None` while the hardware has not finished.
pub fn tx_status(d: &Desc) -> Option<TxStatus> {
    let last = d[TX_STATUS + 9];
    if last & r::AR_TxDone == 0 {
        return None;
    }
    let status = d[TX_STATUS + 1];
    Some(TxStatus {
        acked: status & r::AR_FrmXmitOK != 0,
        series: ms(last, r::AR_FinalTxIdx) as usize,
        failures: ms(status, r::AR_DataFailCnt),
    })
}

/// An empty receive descriptor for a buffer of `size` bytes
/// (`ath9k_hw_setuprxdesc`).
pub fn rx_descriptor(buffer: u32, size: usize) -> Desc {
    let mut d = [0u32; DESC_WORDS];
    d[1] = buffer;
    d[3] = size as u32 & r::AR_BufLen;
    d
}

/// A received buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RxStatus {
    /// Bytes in the buffer, FCS included.
    pub len: usize,
    /// Signal above the noise floor, in dB; below zero for the weakest
    /// frames, -128 when the hardware has no value.
    pub rssi: i8,
    /// The frame passed its CRC (decryption errors are the software's
    /// business).
    pub good: bool,
    /// The frame continues in the next buffer.
    pub more: bool,
}

/// `ath9k_hw_rxprocdesc`: `None` while the descriptor is empty.
pub fn rx_status(d: &Desc) -> Option<RxStatus> {
    let last = d[RX_STATUS + 8];
    if last & r::AR_RxDone == 0 {
        return None;
    }
    let len = ms(d[RX_STATUS + 1], r::AR_DataLen) as usize;
    // Hardware key errors mean nothing with an empty key cache.
    let good = last & r::AR_RxFrameOK != 0 || last & (r::AR_CRCErr | r::AR_PHYErr) == 0;
    Some(RxStatus { len, rssi: ms(d[RX_STATUS + 4], r::AR_RxRSSICombined) as u8 as i8, good, more: d[RX_STATUS + 1] & r::AR_RxMore != 0 })
}

// ----------------------------------------------------------------------------
// Queues

/// The DCU masks and the settings of the one queue
/// (`ath9k_hw_init_queues`, `ath9k_hw_resettxqueue`).
pub fn init_queues(io: &impl Io) {
    for i in 0..r::AR_NUM_DCU {
        io.write(dqcumask(i), 1 << i);
    }
    let q = QUEUE;
    io.write(dlcl_ifs(q), sm(15, r::AR_D_LCL_IFS_CWMIN) | sm(1023, r::AR_D_LCL_IFS_CWMAX) | sm(2, r::AR_D_LCL_IFS_AIFS));
    io.write(dretry_limit(q), sm(32, r::AR_D_RETRY_LIMIT_STA_SH) | sm(32, r::AR_D_RETRY_LIMIT_STA_LG) | sm(10, r::AR_D_RETRY_LIMIT_FR_SH));
    io.write(qmisc(q), r::AR_Q_MISC_DCU_EARLY_TERM_REQ);
    io.write(dmisc(q), r::AR_D_MISC_CW_BKOFF_EN | r::AR_D_MISC_FRAG_WAIT_EN | 0x2);
    io.write(dchntime(q), 0);
}

/// Hands the queue a descriptor.
pub fn start_tx(io: &impl Io, descriptor: u32) {
    io.write(qtxdp(QUEUE), descriptor);
    io.write(r::AR_Q_TXE, 1 << QUEUE);
}

/// Frames the queue still has to send.
pub fn tx_pending(io: &impl Io) -> u32 {
    let n = io.read(qsts(QUEUE)) & r::AR_Q_STS_PEND_FR_CNT;
    if n == 0 && io.read(r::AR_Q_TXE) & (1 << QUEUE) != 0 {
        1
    } else {
        n
    }
}

/// `ath9k_hw_stop_dma_queue`: whether the queue emptied.
pub fn stop_tx(io: &impl Io) -> bool {
    io.write(r::AR_Q_TXD, 1 << QUEUE);
    let mut empty = false;
    for _ in 0..100 {
        if tx_pending(io) == 0 {
            empty = true;
            break;
        }
        io.delay_us(100);
    }
    io.write(r::AR_Q_TXD, 0);
    empty
}

// ----------------------------------------------------------------------------
// Receive

/// Starts receiving at `descriptor` (`ath9k_hw_putrxbuf`, `rx_enable`).
pub fn start_rx(io: &impl Io, descriptor: u32) {
    io.write(r::AR_RXDP, descriptor);
    io.write(r::AR_CR, r::AR_CR_RXE);
}

/// Goes on after descriptors were added to the chain: at its end the DMA
/// reads the last link again (`ath9k_hw_rxena`).
pub fn resume_rx(io: &impl Io) {
    io.write(r::AR_CR, r::AR_CR_RXE);
}

/// Sets the filters and lets the MAC take frames (`ath_opmode_init`,
/// `ath9k_hw_startpcureceive`).
pub fn start_pcu(io: &impl Io, filter: u32) {
    io.write(r::AR_RX_FILTER, filter);
    io.write(r::AR_PHY_ERR, 0);
    clr_bit(io, r::AR_RXCFG, r::AR_RXCFG_ZLFDMA);
    io.write(r::AR_MCAST_FIL0, u32::MAX);
    io.write(r::AR_MCAST_FIL1, u32::MAX);
    clr_bit(io, r::AR_DIAG_SW, r::AR_DIAG_RX_DIS | r::AR_DIAG_RX_ABORT);
}

/// Stops receiving (`ath9k_hw_abortpcurecv`, `ath9k_hw_stopdmarecv`):
/// whether the DMA stopped.
pub fn stop_rx(io: &impl Io) -> bool {
    set_bit(io, r::AR_DIAG_SW, r::AR_DIAG_RX_ABORT | r::AR_DIAG_RX_DIS);
    io.write(r::AR_RX_FILTER, 0);
    io.write(r::AR_CR, r::AR_CR_RXD);
    wait(io, r::AR_CR, r::AR_CR_RXE, 0)
}

// ----------------------------------------------------------------------------
// Interrupts

/// Which causes raise the line (`ath9k_hw_init_interrupt_masks`,
/// `ath9k_hw_set_txq_interrupts`).
pub fn init_interrupt_masks(io: &impl Io) {
    io.write(
        r::AR_IMR,
        r::AR_IMR_TXERR
            | r::AR_IMR_TXURN
            | r::AR_IMR_RXERR
            | r::AR_IMR_RXORN
            | r::AR_IMR_BCNMISC
            | r::AR_IMR_RXINTM
            | r::AR_IMR_RXMINTR
            | r::AR_IMR_TXOK,
    );
    io.write(r::AR_IMR_S0, sm(1 << QUEUE, r::AR_IMR_S0_QCU_TXOK));
    io.write(r::AR_IMR_S1, sm(1 << QUEUE, r::AR_IMR_S1_QCU_TXERR));
    set_bit(io, r::AR_IMR_S2, r::AR_IMR_S2_GTT);
    io.write(r::AR_INTR_SYNC_CAUSE, u32::MAX);
    io.write(r::AR_INTR_SYNC_ENABLE, r::AR_INTR_SYNC_DEFAULT);
    io.write(r::AR_INTR_SYNC_MASK, 0);
}

/// `__ath9k_hw_enable_interrupts`.
pub fn enable_interrupts(io: &impl Io) {
    io.write(r::AR_IER, r::AR_IER_ENABLE);
    io.write(r::AR_INTR_ASYNC_ENABLE, r::AR_INTR_MAC_IRQ);
    io.write(r::AR_INTR_ASYNC_MASK, r::AR_INTR_MAC_IRQ);
    io.write(r::AR_INTR_SYNC_ENABLE, r::AR_INTR_SYNC_DEFAULT);
    io.write(r::AR_INTR_SYNC_MASK, r::AR_INTR_SYNC_DEFAULT);
}

/// `ath9k_hw_kill_interrupts`; safe in an interrupt handler.
pub fn disable_interrupts(io: &impl Io) {
    io.write(r::AR_IER, r::AR_IER_DISABLE);
    let _ = io.read(r::AR_IER);
    io.write(r::AR_INTR_ASYNC_ENABLE, 0);
    let _ = io.read(r::AR_INTR_ASYNC_ENABLE);
    io.write(r::AR_INTR_SYNC_ENABLE, 0);
    let _ = io.read(r::AR_INTR_SYNC_ENABLE);
}

/// Whether the card is the source of a (shared) interrupt
/// (`ath9k_hw_intrpend`).
pub fn interrupt_pending(io: &impl Io) -> bool {
    let cause = io.read(r::AR_INTR_ASYNC_CAUSE);
    if cause == u32::MAX {
        return false;
    }
    if cause & r::AR_INTR_MAC_IRQ != 0 {
        return true;
    }
    let sync = io.read(r::AR_INTR_SYNC_CAUSE);
    sync != u32::MAX && sync & r::AR_INTR_SYNC_DEFAULT != 0
}

/// Reads and clears the causes (`ar9002_hw_get_isr`). True if the bus or the
/// MAC reported an error that only a reset clears.
pub fn acknowledge(io: &impl Io) -> bool {
    let mut fatal = false;
    if io.read(r::AR_INTR_ASYNC_CAUSE) & r::AR_INTR_MAC_IRQ != 0 && io.read(r::AR_RTC_STATUS) & r::AR_RTC_STATUS_M == r::AR_RTC_STATUS_ON {
        let isr = io.read(r::AR_ISR);
        if isr != u32::MAX && isr != 0 {
            for reg in [r::AR_ISR_S2, r::AR_ISR_S0, r::AR_ISR_S1] {
                let v = io.read(reg);
                io.write(reg, v);
            }
            io.write(r::AR_ISR, isr);
        }
    }
    let sync = io.read(r::AR_INTR_SYNC_CAUSE) & r::AR_INTR_SYNC_DEFAULT;
    if sync != 0 {
        fatal = sync & (r::AR_INTR_SYNC_HOST1_FATAL | r::AR_INTR_SYNC_HOST1_PERR | r::AR_INTR_SYNC_RADM_CPL_TIMEOUT) != 0;
        if sync & r::AR_INTR_SYNC_RADM_CPL_TIMEOUT != 0 {
            io.write(r::AR_RC, r::AR_RC_HOSTIF);
            io.write(r::AR_RC, 0);
        }
        io.write(r::AR_INTR_SYNC_CAUSE, sync);
        let _ = io.read(r::AR_INTR_SYNC_CAUSE);
    }
    fatal
}
