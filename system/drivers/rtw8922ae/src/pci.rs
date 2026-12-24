//! The PCIe side (pci_be.c, pci.c): the rings (data, management and the
//! firmware commands to send, the receive queue and the release reports),
//! the set-up before the firmware download and after the MAC.

use crate::{Chip, Fail};
use alloc::vec::Vec;
use justdrv::Dma;
use rtw8922a::desc;
use rtw8922a::regs::*;

const H2C_ENTRIES: u32 = 32;
const H2C_BUF: usize = 4096;
const FRAME_ENTRIES: u32 = 64;
const IDLE_ENTRIES: u32 = 16;
/// A frame's buffer: its WD page, then the frame.
const FRAME_BUF: usize = 4096;
const FRAME_AT: usize = desc::WD_PAGE_LEN;
const RXQ_ENTRIES: u32 = 256;
const RPQ_ENTRIES: u32 = 64;
const RX_BUF: usize = 11454 + 40 + 4;

/// A transmit ring: the buffer descriptors, and a buffer for each. A
/// firmware command is over when the card read its descriptor; a frame's
/// buffer stays busy until its release report.
struct TxRing {
    ch: u32,
    bd: Dma,
    len: u32,
    wp: u32,
    bufs: Vec<Dma>,
    busy: Vec<bool>,
}

impl TxRing {
    /// Channel `ch`; `buf` 0 for a channel that is never used.
    fn new(ch: u32, len: u32, buf: usize) -> Option<TxRing> {
        let mut bufs = Vec::new();
        for _ in 0..if buf == 0 { 0 } else { len } {
            bufs.push(Dma::new(buf)?);
        }
        let busy = alloc::vec![false; bufs.len()];
        Some(TxRing { ch, bd: Dma::new(len as usize * 8)?, len, wp: 0, bufs, busy })
    }

    /// The channel's index register: the card's index in bits 27:16.
    fn idx(&self) -> u32 {
        R_BE_CH0_TXBD_IDX_V1 + self.ch * 4
    }

    fn free(&self, chip: &Chip) -> u32 {
        let hw = (chip.r32(self.idx()) & TXBD_HW_IDX_MASK) >> 16;
        if hw < self.len {
            desc::ring_free(self.len, self.wp, hw)
        } else {
            0
        }
    }

    /// Gives the card the first `len` bytes of the next buffer.
    fn push(&mut self, chip: &Chip, len: usize) {
        let at = self.wp as usize * 8;
        let bd = desc::txbd(len, self.bufs[self.wp as usize].phys());
        self.bd.as_mut_slice()[at..at + 8].copy_from_slice(&bd);
        self.wp = (self.wp + 1) % self.len;
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        chip.w16(self.idx(), self.wp);
    }

    fn program(&mut self, chip: &Chip) {
        self.wp = 0;
        self.busy.fill(false);
        chip.w16(R_BE_CH0_TXBD_NUM_V1 + self.ch * 2, self.len);
        chip.w32(R_BE_CH0_TXBD_DESA_L_V1 + self.ch * 8, self.bd.phys() as u32);
        chip.w32(R_BE_CH0_TXBD_DESA_H_V1 + self.ch * 8, (self.bd.phys() >> 32) as u32);
    }
}

struct RxRing {
    num: u32,
    idx: u32,
    desa_l: u32,
    desa_h: u32,
    bd: Dma,
    bufs: Vec<Dma>,
    wp: u32,
    /// The tag of the buffer taken last (0: none since the reset).
    tag: u32,
}

impl RxRing {
    fn new(len: u32, regs: (u32, u32, u32, u32)) -> Option<RxRing> {
        let bd = Dma::new(len as usize * 8)?;
        let mut bufs = Vec::new();
        for i in 0..len as usize {
            let b = Dma::new(RX_BUF)?;
            bd.as_mut_slice()[i * 8..i * 8 + 8].copy_from_slice(&desc::rxbd(RX_BUF, b.phys()));
            bufs.push(b);
        }
        Some(RxRing { num: regs.0, idx: regs.1, desa_l: regs.2, desa_h: regs.3, bd, bufs, wp: len - 1, tag: 0 })
    }

    fn len(&self) -> u32 {
        self.bufs.len() as u32
    }

    /// The card moves its index before the buffer's first word may be seen:
    /// waits for the word with the next tag (rtw89_pci_sync_skb_for_cpu,
    /// rtw89_pci_validate_rx_tag, as many tries).
    fn ready(&mut self, slot: usize) -> bool {
        let want = desc::next_tag(self.tag);
        for _ in 0..1000 {
            self.tag = desc::rx_tag(&self.bufs[slot].read::<[u8; 4]>(0));
            if self.tag == want {
                core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
                return true;
            }
            core::hint::spin_loop();
        }
        // The next one is expected after the tag seen, as rtw89 does.
        false
    }
}

pub struct Rings {
    data: TxRing,
    mgmt: TxRing,
    fwcmd: TxRing,
    /// The channels rtw89 sets up and this driver leaves empty.
    idle: Vec<TxRing>,
    rxq: RxRing,
    rpq: RxRing,
    /// Buffers whose tag never came.
    pub bad_tags: u32,
}

impl Rings {
    pub fn new() -> Option<Rings> {
        let mut idle = Vec::new();
        for ch in (1..12).filter(|&ch| ch != desc::CH_B0MG) {
            idle.push(TxRing::new(ch, IDLE_ENTRIES, 0)?);
        }
        Some(Rings {
            data: TxRing::new(desc::CH_ACH0, FRAME_ENTRIES, FRAME_BUF)?,
            mgmt: TxRing::new(desc::CH_B0MG, FRAME_ENTRIES, FRAME_BUF)?,
            fwcmd: TxRing::new(12, H2C_ENTRIES, H2C_BUF)?,
            idle,
            rxq: RxRing::new(
                RXQ_ENTRIES,
                (R_BE_RXQ0_RXBD_NUM_V1, R_BE_RXQ0_RXBD_IDX_V1, R_BE_RXQ0_RXBD_DESA_L_V1, R_BE_RXQ0_RXBD_DESA_H_V1),
            )?,
            rpq: RxRing::new(
                RPQ_ENTRIES,
                (R_BE_RPQ0_RXBD_NUM_V1, R_BE_RPQ0_RXBD_IDX_V1, R_BE_RPQ0_RXBD_DESA_L_V1, R_BE_RPQ0_RXBD_DESA_H_V1),
            )?,
            bad_tags: 0,
        })
    }

    /// Sends a firmware command (`fwdl` false, `data` starting with the H2C
    /// header) or a piece of firmware on channel 12.
    pub fn send(&mut self, chip: &Chip, data: &[u8], fwdl: bool) -> Result<(), Fail> {
        let r = &mut self.fwcmd;
        let len = desc::FWCMD_DESC_LEN + data.len();
        if len > H2C_BUF {
            return Err(Fail("command too long", data.len() as u32));
        }
        // A full ring would reuse a buffer the card still reads.
        let next = (r.wp + 1) % r.len;
        chip.poll(r.idx(), 500, |v| (v & TXBD_HW_IDX_MASK) >> 16 != next)?;
        let b = r.bufs[r.wp as usize].as_mut_slice();
        b[..desc::FWCMD_DESC_LEN].copy_from_slice(&desc::fwcmd(data.len(), fwdl));
        b[desc::FWCMD_DESC_LEN..len].copy_from_slice(data);
        r.push(chip, len);
        Ok(())
    }

    /// Waits until the card has read every command.
    pub fn flush(&self, chip: &Chip) -> Result<(), Fail> {
        let wp = self.fwcmd.wp;
        chip.poll(self.fwcmd.idx(), 500, |v| (v & TXBD_HW_IDX_MASK) >> 16 == wp)?;
        Ok(())
    }

    /// Queues a frame (rtw89_pci_tx_write); false when the ring is full or
    /// the frame does not fit a buffer. Not called yet: nothing may go on
    /// the air before the transmit power is set.
    #[allow(dead_code)]
    pub fn send_frame(&mut self, chip: &Chip, d: &desc::TxDesc, frame: &[u8]) -> bool {
        let r = if d.ch_dma == desc::CH_B0MG { &mut self.mgmt } else { &mut self.data };
        let slot = r.wp as usize;
        if frame.len() > FRAME_BUF - FRAME_AT || r.busy[slot] || r.free(chip) == 0 {
            return false;
        }
        let at = r.bufs[slot].phys() + FRAME_AT as u64;
        let b = r.bufs[slot].as_mut_slice();
        b[FRAME_AT..FRAME_AT + frame.len()].copy_from_slice(frame);
        let Some(n) = desc::wd_page(&mut b[..FRAME_AT], d, slot as u16, frame.len(), at) else {
            return false;
        };
        r.busy[slot] = true;
        r.push(chip, n);
        true
    }

    /// Takes what the card put in the receive queue and calls `f` with each
    /// packet and its payload; frees the buffers of the frames sent.
    pub fn receive(&mut self, chip: &Chip, mut f: impl FnMut(&desc::RxPacket, &[u8])) {
        let Rings { data, mgmt, rxq, rpq, bad_tags, .. } = self;
        for (which, r) in [rxq, rpq].into_iter().enumerate() {
            let hw = (chip.r32(r.idx) & TXBD_HW_IDX_MASK) >> 16;
            let n = desc::rx_filled(hw, r.wp, r.len());
            for i in 1..=n {
                let slot = ((r.wp + i) % r.len()) as usize;
                if !r.ready(slot) {
                    *bad_tags += 1;
                    continue;
                }
                let buf = r.bufs[slot].as_slice();
                if which == 0 {
                    if let Some(p) = desc::rx(buf) {
                        f(&p, &buf[p.at..p.at + p.len]);
                    }
                    continue;
                }
                for p in desc::rpps(buf) {
                    let ring = match p.qsel {
                        desc::QSEL_B0_MGMT => &mut *mgmt,
                        desc::QSEL_BE => &mut *data,
                        _ => continue,
                    };
                    if let Some(b) = ring.busy.get_mut(p.seq as usize) {
                        *b = false;
                    }
                }
            }
            if n > 0 {
                r.wp = (r.wp + n) % r.len();
                chip.w16(r.idx, r.wp);
            }
        }
    }

    /// rtw89_pci_reset_trx_rings: the rings' size and address, and the
    /// selectors of the frames' high address bits (rtw89_pci_init_wp_16sel).
    fn program(&mut self, chip: &Chip) {
        for r in [&mut self.data, &mut self.mgmt, &mut self.fwcmd].into_iter().chain(&mut self.idle) {
            r.program(chip);
        }
        for r in [&mut self.rxq, &mut self.rpq] {
            r.wp = r.len() - 1;
            r.tag = 0;
            chip.w16(r.num, r.len());
            chip.w32(r.desa_l, r.bd.phys() as u32);
            chip.w32(r.desa_h, (r.bd.phys() >> 32) as u32);
            chip.w16(r.idx, r.wp);
        }
        for i in (0..16).step_by(4) {
            chip.w32(R_BE_WP_ADDR_H_SEL0_3_V1 + i, u32::from_le_bytes([0, 1, 2, 3]) + i * 0x0101_0101);
        }
    }
}

impl Chip {
    /// rtw89_pci_ctrl_trxdma_pcie_be.
    fn trxdma(&self, dma: Option<bool>, io: Option<bool>) {
        let mut v = self.r32(R_BE_HAXI_INIT_CFG1);
        if let Some(on) = dma {
            v = if on { v | B_BE_TXDMA_EN | B_BE_RXDMA_EN } else { v & !(B_BE_TXDMA_EN | B_BE_RXDMA_EN) };
        }
        if let Some(on) = io {
            v = if on { v & !B_BE_STOP_AXI_MST } else { v | B_BE_STOP_AXI_MST };
        }
        self.w32(R_BE_HAXI_INIT_CFG1, v);
        if io == Some(true) {
            self.mask32(R_BE_HAXI_MST_WDT_TIMEOUT_SEL_V1, B_BE_HAXI_MST_WDT_TIMEOUT_SEL_MASK, 4);
        }
    }

    fn clear_ring_indexes(&self) {
        self.w32(
            R_BE_TXBD_RWPTR_CLR1,
            B_BE_CLR_CH0_IDX
                | B_BE_CLR_CH1_IDX
                | B_BE_CLR_CH2_IDX
                | B_BE_CLR_CH3_IDX
                | B_BE_CLR_CH4_IDX
                | B_BE_CLR_CH5_IDX
                | B_BE_CLR_CH6_IDX
                | B_BE_CLR_CH7_IDX
                | B_BE_CLR_CH8_IDX
                | B_BE_CLR_CH9_IDX
                | B_BE_CLR_CH10_IDX
                | B_BE_CLR_CH11_IDX
                | B_BE_CLR_CH12_IDX
                | B_BE_CLR_CH13_IDX
                | B_BE_CLR_CH14_IDX,
        );
        self.w32(R_BE_RXBD_RWPTR_CLR1_V1, B_BE_CLR_RXQ0_IDX | B_BE_CLR_RPQ0_IDX);
    }

    /// The transmit channels other than the firmware's (CH13/14 always
    /// stopped) and the firmware channel.
    fn tx_channels(&self, on: bool) {
        let all = B_BE_STOP_CH0
            | B_BE_STOP_CH1
            | B_BE_STOP_CH2
            | B_BE_STOP_CH3
            | B_BE_STOP_CH4
            | B_BE_STOP_CH5
            | B_BE_STOP_CH6
            | B_BE_STOP_CH7
            | B_BE_STOP_CH8
            | B_BE_STOP_CH9
            | B_BE_STOP_CH10
            | B_BE_STOP_CH11;
        let v = self.r32(R_BE_HAXI_DMA_STOP1) | B_BE_STOP_CH13 | B_BE_STOP_CH14;
        self.w32(R_BE_HAXI_DMA_STOP1, if on { v & !all } else { v | all });
        self.clr32(R_BE_HAXI_DMA_STOP1, B_BE_STOP_CH12);
    }

    /// rtw89_pci_ops_mac_pre_init_be.
    pub fn pci_pre_init(&self, rings: &mut Rings) -> Result<(), Fail> {
        let c = self;
        // set_io_rcy_be.
        c.w32(R_BE_AON_WDT_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_MDIO_WDT_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_LA_MODE_WDT_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_AR_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_AW_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_W_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_B_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WDT_R_TMR, PL0_TMR_ANA_172US / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_WLAN_WDT_TMR, PL0_TMR_MAC_1MS / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_AXIDMA_WDT_TMR, PL0_TMR_MAC_1MS / PL0_TMR_SCALE_ASIC);
        c.w32(R_BE_LOCAL_WDT_TMR, PL0_TMR_AUX_1MS / PL0_TMR_SCALE_ASIC);
        // _patch_pcie_power_wake_be(true).
        c.set32(R_BE_HCI_OPT_CTRL, BIT_WAKE_CTRL_V1);
        // ctrl_wpdma_pcie_be(false), ctrl_trxdma_pcie_be(all off).
        c.set32(R_BE_HAXI_DMA_STOP1, B_BE_STOP_WPDMA);
        c.trxdma(Some(false), Some(false));
        c.clear_ring_indexes();
        // poll_dma_all_idle_be.
        c.poll(R_BE_HAXI_DMA_BUSY1, 1, |v| v & DMA_BUSY1_CHECK_BE == 0)?;
        c.poll(R_BE_HAXI_DMA_BUSY1, 1, |v| v & (B_BE_RXQ0_BUSY_V1 | B_BE_RPQ0_BUSY_V1) == 0)?;
        // mode_op_be with rtw8922a_pci_info: packet RXBDs.
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_RXQ_RXBD_MODE_MASK, PCIE_RXBD_NORM);
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_MAX_TXDMA_MASK, MAC_AX_TX_BURST_V1_256B);
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_MAX_RXDMA_MASK, MAC_AX_RX_BURST_V1_128B);
        c.mask32(R_BE_HAXI_EXP_CTRL_V1, B_BE_MAX_TAG_NUM_MASK, MAC_AX_TAG_NUM_8);
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_CFG_WD_PERIOD_IDLE_MASK, MAC_AX_WD_DMA_INTVL_256NS);
        c.mask32(R_BE_HAXI_INIT_CFG1, B_BE_CFG_WD_PERIOD_ACTIVE_MASK, MAC_AX_WD_DMA_INTVL_256NS);
        rings.program(c);
        // rst_bdram_be.
        c.set32(R_BE_HAXI_INIT_CFG1, B_BE_SET_BDRAM_BOUND);
        c.poll(R_BE_HAXI_INIT_CFG1, 500, |v| v & B_BE_SET_BDRAM_BOUND == 0)?;
        // debounce_be.
        c.mask32(R_BE_SYS_PAGE_CLK_GATED, B_BE_PCIE_PRST_DEBUNC_PERIOD_MASK, 0);
        c.set32(R_BE_SYS_PAGE_CLK_GATED, B_BE_SYM_PRST_DEBUNC_SEL);
        // ldo_low_pwr_be.
        c.set32(R_BE_SYS_PW_CTRL, B_BE_PSUS_OFF_CAPC_EN);
        c.set32(R_BE_SYS_PAGE_CLK_GATED, B_BE_SOP_OFFPOOBS_PC | B_BE_CPHY_AUXCLK_OP | B_BE_CPHY_POWER_READY_CHK);
        c.clr32(R_BE_SYS_SDIO_CTRL, B_BE_PCIE_FORCE_IBX_EN | B_BE_PCIE_DIS_L2_RTK_PERST | B_BE_PCIE_DIS_L2__CTRL_LDO_HCI);
        c.clr32(R_BE_L1_2_CTRL_HCILDO, B_BE_PCIE_DIS_L1_2_CTRL_HCILDO);
        // pcie_setting_be.
        c.set32(R_BE_PCIE_FRZ_CLK, B_BE_PCIE_EN_AUX_CLK);
        c.clr32(R_BE_PCIE_PS_CTRL, B_BE_CMAC_EXIT_L1_EN);
        if c.cv != CHIP_CAV as u8 {
            c.set32(R_BE_EFUSE_CTRL_2_V1, B_BE_R_SYM_AUTOLOAD_WITH_PMC_SEL);
            c.set32(R_BE_PCIE_LAT_CTRL, B_BE_SYM_AUX_CLK_SEL);
        }
        // ser_setting_be.
        c.w32(R_BE_PL1_DBG_INFO, 0);
        c.set32(R_BE_FWS1IMR, B_BE_PCIE_SER_TIMEOUT_INDIC_EN);
        c.set32(R_BE_SER_PL1_CTRL, B_BE_PL1_SER_PL1_EN);
        c.mask32(R_BE_SER_PL1_CTRL, B_BE_PL1_TIMER_UNIT_MASK, 1);
        c.set32(
            R_BE_REG_PL1_MASK,
            B_BE_SER_PMU_IMR
                | B_BE_SER_L1SUB_IMR
                | B_BE_SER_PM_MASTER_IMR
                | B_BE_SER_LTSSM_IMR
                | B_BE_SER_PM_CLK_MASK
                | B_BE_SER_PCLKREQ_ACK_MASK,
        );
        c.tx_channels(false);
        c.trxdma(Some(true), Some(true));
        Ok(())
    }

    /// rtw89_pci_ops_mac_post_init_be. The LTR programming is skipped when
    /// its registers read as errors.
    pub fn pci_post_init(&self) {
        let c = self;
        c.ltr_set();
        c.trxdma(None, Some(true));
        c.clr32(R_BE_HAXI_DMA_STOP1, B_BE_STOP_WPDMA);
        c.tx_channels(true);
        c.configure_mit();
    }

    /// rtw89_pci_ltr_set_v2 (enable).
    fn ltr_set(&self) {
        let c = self;
        let bad = |v: u32| v == u32::MAX || v == 0xEAEA_EAEA;
        let regs = [
            R_BE_LTR_CTRL_0,
            R_BE_LTR_CFG_0,
            R_BE_LTR_CFG_1,
            R_BE_LTR_DECISION_CTRL_V1,
            R_BE_LTR_LATENCY_IDX3_V1,
            R_BE_LTR_LATENCY_IDX1_V1,
            R_BE_LTR_LATENCY_IDX0_V1,
        ];
        if regs.iter().any(|&r| bad(c.r32(r))) {
            justdrv::warn!("PCIe latency reporting registers not readable: not set");
            return;
        }
        let field = |v: u32, mask: u32, x: u32| v & !mask | x << mask.trailing_zeros() & mask;
        let mut dec = c.r32(R_BE_LTR_DECISION_CTRL_V1) | B_BE_ENABLE_LTR_CTL_DECISION | B_BE_LTR_HW_DEC_EN_V1;
        dec = field(dec, B_BE_LTR_SPACE_IDX_MASK, PCI_LTR_SPC_500US);
        dec = field(dec, B_BE_LTR_IDX_DISABLE_V1_MASK, 0);
        let mut cfg0 = field(c.r32(R_BE_LTR_CFG_0), B_BE_LTR_IDLE_TIMER_IDX_MASK, PCI_LTR_IDLE_TIMER_3_2MS);
        cfg0 = field(cfg0, B_BE_LTR_IDX_ACTIVE_MASK, 1);
        cfg0 = field(cfg0, B_BE_LTR_IDX_IDLE_MASK, 3);
        let mut cfg1 = field(c.r32(R_BE_LTR_CFG_1), B_BE_LTR_CMAC0_RX_USE_PG_TH_MASK, 0xC0);
        cfg1 = field(cfg1, B_BE_LTR_CMAC1_RX_USE_PG_TH_MASK, 0xC0);
        let ctrl0 = c.r32(R_BE_LTR_CTRL_0) | B_BE_LTR_HW_EN;
        // The order of rtw89_pci_ltr_set_v2: latencies, then the control.
        c.w32(R_BE_LTR_LATENCY_IDX3_V1, 0x9003_9003);
        c.w32(R_BE_LTR_LATENCY_IDX1_V1, 0x880b_880b);
        c.w32(R_BE_LTR_LATENCY_IDX0_V1, 0);
        c.w32(R_BE_LTR_DECISION_CTRL_V1, dec);
        c.w32(R_BE_LTR_CFG_0, cfg0);
        c.w32(R_BE_LTR_CFG_1, cfg1);
        c.w32(R_BE_LTR_CTRL_0, ctrl0);
    }

    /// rtw89_pci_configure_mit_be: receive interrupt moderation.
    fn configure_mit(&self) {
        self.mask32(R_BE_PCIE_MIT0_TMR, B_BE_PCIE_MIT0_RX_TMR_MASK, BE_MIT0_TMR_UNIT_1MS);
        let cnt = 0xFF.min(RTW89_PCI_RXBD_NUM_MAX / 2);
        self.mask32(R_BE_PCIE_MIT0_CNT, B_BE_PCIE_RX_MIT0_CNT_MASK, cnt);
        self.mask32(R_BE_PCIE_MIT0_CNT, B_BE_PCIE_RX_MIT0_TMR_CNT_MASK, 2);
    }

    /// The DMA stopped before the power goes (mac_pre_deinit_be).
    pub fn pci_stop(&self) {
        self.clr32(R_BE_HCI_OPT_CTRL, BIT_WAKE_CTRL_V1);
        self.trxdma(Some(false), Some(false));
        self.clear_ring_indexes();
    }
}
