//! What the DMA of the AR9003 family does its own way (ar9003_mac.c):
//! transmit descriptors with a checksum, a separate ring where the hardware
//! reports what became of the frames, and receive buffers that start with
//! their status. Queues, filters and interrupt lines are those of
//! [`crate::mac`].

use super::regs as a;
use crate::mac::{airtime, RxStatus, Series, TxStatus, FCS, QUEUE};
use crate::{ms, sm, Io};

/// Words of a transmit descriptor (`struct ar9003_txc`, padded to a cache
/// line).
pub const TX_WORDS: usize = 32;
/// Words of an entry of the transmit status ring (`struct ar9003_txs`).
pub const TXS_WORDS: usize = 9;
/// Words of the status at the start of a receive buffer (`struct
/// ar9003_rxs`).
pub const RXS_WORDS: usize = 12;
/// Descriptors the hardware's transmit FIFO takes (`ATH_TXFIFO_DEPTH`).
pub const TX_FIFO: usize = 8;
/// Buffers the low and high priority receive FIFOs take.
pub const RX_LP_FIFO: usize = 128;
pub const RX_HP_FIFO: usize = 16;

pub type TxDesc = [u32; TX_WORDS];

/// The id every descriptor and status carries.
const ATHEROS: u32 = 0x168c;

/// The checksum over the first ten words (`ar9003_calc_ptr_chksum`).
fn checksum(d: &TxDesc) -> u32 {
    let sum = d[..10].iter().fold(0u32, |s, &w| s.wrapping_add(w));
    ((sum & 0xffff) + (sum >> 16)) & a::AR_TxPtrChkSum
}

/// A transmit descriptor for one frame (`ar9003_set_txdesc`). `len` is the
/// frame without padding and FCS, `buf_len` the bytes in the buffer; `id`
/// comes back in the status, `words` is [`super::Model::descriptor_words`].
#[allow(clippy::too_many_arguments)]
pub fn tx_descriptor(words: u32, buffer: u32, len: usize, buf_len: usize, series: &[Series; 4], group: bool, chains: u8, id: u16) -> TxDesc {
    let mut d = [0u32; TX_WORDS];
    d[0] = sm(ATHEROS, a::AR_DescId) | a::AR_TxRxDesc | a::AR_CtrlStat | sm(QUEUE, a::AR_TxQcuNum) | words;
    d[2] = buffer;
    d[3] = sm(buf_len as u32, a::AR_BufLen);
    d[10] = checksum(&d) | sm(id as u32, a::AR_TxDescId);
    // Power 63 is the ceiling; the rate registers set the real one.
    d[11] = ((len + FCS) as u32 & a::AR_FrameLen) | sm(a::MAX_RATE_POWER, a::AR_XmitPower0) | a::AR_ClrDestMask;
    d[12] = sm(a::ATH9K_PKT_TYPE_NORMAL, a::AR_FrameType) | if group { a::AR_NoAck } else { 0 };
    let tries = [a::AR_XmitDataTries0, a::AR_XmitDataTries1, a::AR_XmitDataTries2, a::AR_XmitDataTries3];
    let rates = [a::AR_XmitRate0, a::AR_XmitRate1, a::AR_XmitRate2, a::AR_XmitRate3];
    let durations = [a::AR_PacketDur0, a::AR_PacketDur1, a::AR_PacketDur2, a::AR_PacketDur3];
    let chain_sel = [a::AR_ChainSel0, a::AR_ChainSel1, a::AR_ChainSel2, a::AR_ChainSel3];
    // The hardware fills the duration field of the header itself.
    d[13] = a::AR_DurUpdateEna;
    for (i, s) in series.iter().enumerate() {
        if s.tries == 0 {
            continue;
        }
        d[13] |= sm(s.tries as u32, tries[i]);
        d[14] |= sm(s.rate.code as u32, rates[i]);
        d[15 + i / 2] |= sm(airtime(s.rate, len + FCS), durations[i]);
        d[18] |= sm(chains as u32, chain_sel[i]);
    }
    d[19] = a::AR_Not_Sounding;
    for (i, power) in [a::AR_XmitPower1, a::AR_XmitPower2, a::AR_XmitPower3].into_iter().enumerate() {
        d[20 + i] = sm(a::MAX_RATE_POWER, power);
    }
    d
}

/// The id and fate of a sent frame from an entry of the status ring
/// (`ar9003_hw_proc_txdesc`): `None` while the hardware has not written it.
/// The caller zeroes the entry afterwards.
pub fn tx_status(s: &[u32; TXS_WORDS]) -> Option<(u16, TxStatus)> {
    if s[8] & a::AR_TxDone == 0 {
        return None;
    }
    if ms(s[0], a::AR_DescId) != ATHEROS || s[0] & a::AR_TxRxDesc == 0 {
        return None;
    }
    let failed = a::AR_ExcessiveRetries | a::AR_Filtered | a::AR_FIFOUnderrun | a::AR_TxTimerExpired;
    let status = TxStatus { acked: s[3] & failed == 0, series: ms(s[8], a::AR_FinalTxIdx) as usize, failures: ms(s[3], a::AR_DataFailCnt) };
    Some((ms(s[1], a::AR_TxDescId) as u16, status))
}

/// The status at the start of a receive buffer
/// (`ath9k_hw_process_rxdesc_edma`): `None` while the hardware has not
/// written it.
pub fn rx_status(s: &[u32; RXS_WORDS]) -> Option<RxStatus> {
    let last = s[11];
    if last & a::AR_RxDone == 0 || ms(s[0], a::AR_DescId) != ATHEROS || s[0] & (a::AR_TxRxDesc | a::AR_CtrlStat) != 0 {
        return None;
    }
    // Hardware key errors mean nothing with an empty key cache.
    let good = last & a::AR_RxFrameOK != 0 || last & (a::AR_CRCErr | a::AR_PHYErr) == 0;
    Some(RxStatus {
        len: (s[2] & a::AR_DataLen) as usize,
        rssi: ms(s[5], a::AR_RxRSSICombined) as u8 as i8,
        good,
        more: s[2] & a::AR_RxMore != 0,
    })
}

/// Where the hardware writes the transmit status: `entries` zeroed entries
/// at `ring` (`ath9k_hw_reset_txstatus_ring`).
pub fn set_status_ring(io: &impl Io, ring: u32, entries: usize) {
    io.write(a::AR_Q_STATUS_RING_START, ring);
    io.write(a::AR_Q_STATUS_RING_END, ring + (entries * TXS_WORDS * 4) as u32);
}

/// The bytes a receive buffer has after its status.
pub fn set_rx_size(io: &impl Io, size: usize) {
    io.write(a::AR_DATABUF_SIZE, size as u32 & a::AR_DATABUF_SIZE_MASK);
}

/// Gives the hardware a receive buffer (`ath9k_hw_addrxbuf_edma`).
pub fn add_rx(io: &impl Io, buffer: u32, high_priority: bool) {
    io.write(if high_priority { a::AR_HP_RXDP } else { a::AR_LP_RXDP }, buffer);
}

/// Lets the DMA use the buffers it was given (`ath9k_hw_rxena`).
pub fn start_rx(io: &impl Io) {
    io.write(a::AR_CR, 0);
}

/// Stops receiving (`ath9k_hw_abortpcurecv`, `ath9k_hw_stopdmarecv`):
/// whether the DMA stopped.
pub fn stop_rx(io: &impl Io) -> bool {
    crate::set_bit(io, a::AR_DIAG_SW, a::AR_DIAG_RX_ABORT | a::AR_DIAG_RX_DIS);
    io.write(a::AR_RX_FILTER, 0);
    io.write(a::AR_CR, a::AR_CR_RXD);
    crate::wait(io, a::AR_CR, a::AR_CR_RXE, 0)
}

/// [`crate::mac::init_queues`] and the check of the descriptors' checksum.
pub fn init_queues(io: &impl Io) {
    crate::mac::init_queues(io);
    io.write(a::AR_Q_DESC_CRCCHK, a::AR_Q_DESC_CRCCHK_EN);
}

/// Pushes a descriptor in the queue's FIFO; there is no start bit.
pub fn start_tx(io: &impl Io, descriptor: u32) {
    io.write(a::AR_Q0_TXDP + (QUEUE << 2), descriptor);
}

/// The causes of [`crate::mac::init_interrupt_masks`] and the high priority
/// receive queue; the second set of interrupt lines stays off.
pub fn init_interrupt_masks(io: &impl Io) {
    crate::mac::init_interrupt_masks(io);
    crate::set_bit(io, a::AR_IMR, a::AR_IMR_RXOK_HP);
    for reg in [a::AR_INTR_PRIO_ASYNC_ENABLE, a::AR_INTR_PRIO_ASYNC_MASK, a::AR_INTR_PRIO_SYNC_ENABLE, a::AR_INTR_PRIO_SYNC_MASK] {
        io.write(reg, 0);
    }
}
