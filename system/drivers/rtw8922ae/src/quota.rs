//! The packet buffer split (DLE: WD and payload pages and their quotas) and
//! the host flow control (HFC) of the 8922A on PCIe (mac.c rtw89_mac_size,
//! rtw8922a.c rtw8922a_dle_mem_pcie and rtw8922a_hfc_*).

/// rtw8922a: fifo_size.
pub const FIFO_SIZE: u32 = 589_824;

#[derive(Clone, Copy, Debug)]
pub struct DleSize {
    /// Bytes of a page.
    pub page: u32,
    pub linked: u32,
    pub unlinked: u32,
    pub start: u32,
}

/// hif, wcpu, packet in, CPU I/O.
pub type WdeQuota = [u32; 4];
/// cma0/1 tx, c2h, h2c, wcpu, mpdu proc, cma0/1 dma, bb rpt, wd release,
/// cpu i/o, tx rpt, h2d: queues 0 to 12.
pub type PleQuota = [u32; 13];

#[derive(Clone, Copy, Debug)]
pub struct Dle {
    pub wde: DleSize,
    pub ple: DleSize,
    pub wde_quota: WdeQuota,
    pub ple_min: PleQuota,
    pub ple_max: PleQuota,
    /// Pages set aside at the end of the payload buffer: MPDU info, CSI and
    /// the rest.
    pub rsvd1: u32,
}

/// RTW89_QTA_DBCC (and SCC: the same numbers).
pub const RUN: Dle = Dle {
    wde: DleSize { page: 64, linked: 3328, unlinked: 0, start: 0 },
    ple: DleSize { page: 128, linked: 2688, unlinked: 240, start: 212_992 },
    wde_quota: [3302, 6, 0, 20],
    ple_min: [320, 320, 32, 16, 13, 13, 292, 292, 64, 18, 1, 4, 0],
    ple_max: [320, 320, 32, 16, 1316, 1316, 1595, 1595, 1367, 1321, 1, 1307, 0],
    rsvd1: 2048,
};

/// RTW89_QTA_DLFW: while the firmware is loaded.
pub const DLFW: Dle = Dle {
    wde: DleSize { page: 64, linked: 0, unlinked: 3328, start: 0 },
    ple: DleSize { page: 128, linked: 2928, unlinked: 0, start: 212_992 },
    wde_quota: [0; 4],
    ple_min: [0, 0, 32, 256, 0, 0, 0, 0, 0, 0, 1, 0, 0],
    ple_max: [0, 0, 32, 256, 0, 0, 0, 0, 0, 0, 1, 0, 0],
    rsvd1: 2048,
};

/// Pages the run time setup keeps for the MPDU info, and for each band's CSI
/// (ple_rsvd_qt0): where the reserved pages of a kind start and how many.
pub const RSVD_MPDU_INFO: u32 = 2;
pub const RSVD_CSI: u32 = 107;

impl Dle {
    /// dle_used_size.
    pub const fn used(&self) -> u32 {
        self.wde.page * (self.wde.linked + self.wde.unlinked) + self.ple.page * (self.ple.linked + self.ple.unlinked) + self.rsvd1
    }
}

/// One queue of the host flow control (ACH0-7, then the management and high
/// queues of band 0 and 1): minimum, maximum, group.
pub const HFC_CHANNELS: [(u32, u32, u32); 12] = [
    (2, 1641, 0),
    (2, 1641, 0),
    (2, 1641, 0),
    (2, 1641, 0),
    (2, 1641, 1),
    (2, 1641, 1),
    (2, 1641, 1),
    (2, 1641, 1),
    (2, 1641, 0),
    (2, 1641, 0),
    (2, 1641, 1),
    (2, 1641, 1),
];
/// rtw8922a_hfc_pubcfg_pcie: group 0, group 1, public maximum, WP threshold.
pub const HFC_PUB: (u32, u32, u32, u32) = (1651, 1651, 3302, 0);
/// rtw8922a_hfc_preccfg_pcie: pages of CH0-11 and of CH12 (H2C) reserved
/// for preloading.
pub const HFC_PREC_CH011: u32 = 2;
pub const HFC_PREC_H2C: u32 = 32;
/// The H2C reservation while the firmware is loaded (hfc_prec_cfg_c2).
pub const HFC_PREC_H2C_DLFW: u32 = 256;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_the_buffer() {
        assert_eq!(RUN.used(), FIFO_SIZE);
        assert_eq!(DLFW.used(), FIFO_SIZE);
        // The WD buffer ends where the payload buffer starts.
        for d in [RUN, DLFW] {
            assert_eq!(d.wde.page * (d.wde.linked + d.wde.unlinked), d.ple.start);
        }
    }
}
