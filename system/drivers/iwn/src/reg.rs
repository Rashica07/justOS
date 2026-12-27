//! Registers (BAR 0) and their bits.

pub const HW_IF_CONFIG: u32 = 0x000;
pub const INT_COALESCING: u32 = 0x004;
pub const INT: u32 = 0x008;
pub const INT_MASK: u32 = 0x00c;
pub const FH_INT: u32 = 0x010;
pub const RESET: u32 = 0x020;
pub const GP_CNTRL: u32 = 0x024;
pub const HW_REV: u32 = 0x028;
pub const EEPROM: u32 = 0x02c;
pub const EEPROM_GP: u32 = 0x030;
pub const GIO: u32 = 0x03c;
pub const UCODE_GP1_CLR: u32 = 0x05c;
pub const GIO_CHICKEN: u32 = 0x100;
pub const ANA_PLL: u32 = 0x20c;
pub const DBG_HPET_MEM: u32 = 0x240;
pub const MEM_RADDR: u32 = 0x40c;
pub const MEM_WADDR: u32 = 0x410;
pub const MEM_WDATA: u32 = 0x418;
pub const MEM_RDATA: u32 = 0x41c;
pub const PRPH_WADDR: u32 = 0x444;
pub const PRPH_RADDR: u32 = 0x448;
pub const PRPH_WDATA: u32 = 0x44c;
pub const PRPH_RDATA: u32 = 0x450;
pub const HBUS_TARG_WRPTR: u32 = 0x460;

// The DMA engine ("flow handler").
pub const KW_ADDR: u32 = 0x197c;
pub const STATUS_WPTR: u32 = 0x1bc0;
pub const RX_BASE: u32 = 0x1bc4;
pub const RX_WPTR: u32 = 0x1bc8;
pub const RX_CONFIG: u32 = 0x1c00;
pub const RX_STATUS: u32 = 0x1c44;
pub const TX_CHICKEN: u32 = 0x1e98;
pub const TX_STATUS: u32 = 0x1eb0;

pub const fn tfbd_ctrl0(ch: u32) -> u32 {
    0x1900 + ch * 8
}
pub const fn tfbd_ctrl1(ch: u32) -> u32 {
    0x1904 + ch * 8
}
pub const fn sram_addr(ch: u32) -> u32 {
    0x19a4 + ch * 4
}
pub const fn cbbc_queue(q: u32) -> u32 {
    if q < 16 {
        0x19d0 + q * 4
    } else {
        0x1bf0 + (q - 16) * 4
    }
}
pub const fn tx_config(ch: u32) -> u32 {
    0x1d00 + ch * 32
}
pub const fn txbuf_status(ch: u32) -> u32 {
    0x1d08 + ch * 32
}

// Peripheral registers, reached through PRPH_*.
pub const APMG_CLK_EN: u32 = 0x3004;
pub const APMG_CLK_DIS: u32 = 0x3008;
pub const APMG_PS: u32 = 0x300c;
pub const APMG_PCI_STT: u32 = 0x3010;
pub const SCHED: u32 = 0xa02c00;
pub const SCHED_SRAM_ADDR: u32 = SCHED;
pub const SCHED_DRAM_ADDR: u32 = SCHED + 0x008;
pub const SCHED_TXFACT: u32 = SCHED + 0x010;
pub const SCHED_QCHAIN_SEL: u32 = SCHED + 0x0e8;
pub const SCHED_INTR_MASK: u32 = SCHED + 0x108;
pub const SCHED_CHAINEXT_EN: u32 = SCHED + 0x244;
pub const SCHED_AGGR_SEL: u32 = SCHED + 0x248;
pub const fn sched_rdptr(q: u32) -> u32 {
    SCHED + 0x68 + q * 4
}
pub const fn sched_status(q: u32) -> u32 {
    SCHED + 0x10c + q * 4
}

// HW_IF_CONFIG
pub const MAC_SI: u32 = 1 << 8;
pub const RADIO_SI: u32 = 1 << 9;
pub const EEPROM_LOCKED: u32 = 1 << 21;
pub const NIC_READY: u32 = 1 << 22;
pub const HAP_WAKE_L1A: u32 = 1 << 23;
pub const PREPARE_DONE: u32 = 1 << 25;
pub const PREPARE: u32 = 1 << 27;
// RESET
pub const RESET_NEVO: u32 = 1 << 0;
pub const RESET_SW: u32 = 1 << 7;
pub const MASTER_DISABLED: u32 = 1 << 8;
pub const STOP_MASTER: u32 = 1 << 9;
// GP_CNTRL
pub const CLOCK_READY: u32 = 1 << 0;
pub const INIT_DONE: u32 = 1 << 2;
pub const ACCESS_REQ: u32 = 1 << 3;
pub const SLEEPING: u32 = 1 << 4;
/// Set while the radio is allowed (the kill switch does not hold it).
pub const RADIO_ON: u32 = 1 << 27;
// UCODE_GP1
pub const GP1_RFKILL: u32 = 1 << 1;
pub const GP1_CMD_BLOCKED: u32 = 1 << 2;
pub const GP1_CTEMP_STOP_RF: u32 = 1 << 3;
// INT
pub const INT_ALIVE: u32 = 1 << 0;
pub const INT_WAKEUP: u32 = 1 << 1;
pub const INT_SW_RX: u32 = 1 << 3;
pub const INT_CT_REACHED: u32 = 1 << 6;
pub const INT_RF_TOGGLED: u32 = 1 << 7;
pub const INT_SW_ERR: u32 = 1 << 25;
pub const INT_FH_TX: u32 = 1 << 27;
pub const INT_HW_ERR: u32 = 1 << 29;
pub const INT_FH_RX: u32 = 1 << 31;
pub const INT_ERRORS: u32 = INT_SW_ERR | INT_HW_ERR;
pub const INT_DEFAULT: u32 = INT_ERRORS
    | INT_FH_TX
    | INT_FH_RX
    | INT_ALIVE
    | INT_WAKEUP
    | INT_SW_RX
    | INT_CT_REACHED
    | INT_RF_TOGGLED;
/// FH_INT: a transfer to the card ended.
pub const FH_INT_TX: u32 = 0b11;
// TX_CONFIG, TXBUF_STATUS, RX_CONFIG
pub const DMA_ENA: u32 = 1 << 31;
pub const CREDIT_ENA: u32 = 1 << 3;
pub const CIRQ_HOST_ENDTFD: u32 = 1 << 20;
pub const TXBUF_ONE_VALID: u32 = 1 << 20 | 1 << 12 | 3;
pub const RX_SINGLE_FRAME: u32 = 1 << 15;
pub const RX_IRQ_HOST: u32 = 1 << 12;
pub const RX_IGN_RXF_EMPTY: u32 = 1 << 2;
pub const RX_IDLE: u32 = 1 << 24;
