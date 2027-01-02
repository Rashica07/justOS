//! Broadcom BCM4311 / BCM4312 (802.11b/g SoftMAC on SSB) bring-up driver.
//!
//! Runs stages 1-3 (PCI BAR0, SSB enumeration, SPROM check) and checks for
//! firmware in `sys:/system/firmware/b43/`. Returns `E_NODEV` until PHY,
//! radio, and DMA TX/RX are implemented.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use bwi_hw::dma::{self, DmaDesc32, RxHeader, FRAME_BUF_SIZE, RING_DESC_COUNT, RX_HDR_FW4_LEN};
use bwi_hw::fw::{self, FirmwareSet};
use bwi_hw::phy;
use bwi_hw::regs::{
    CC_CAPABILITIES, CC_CLKSTSTR, CC_SYSCLKCTL, CC_SYSCLKCTL_IDLPEN, CC_SYSCLKCTL_PLLEN, CORE_80211, CORE_PCIE, GEN_IRQ_MASK, GEN_IRQ_REASON,
    MAC_CTL, MAC_CTL_AWAKE, MAC_CTL_ENABLED, MAC_CTL_GMODE, MAC_CTL_HWPS, MAC_CTL_IHR_ENABLED, MAC_CTL_PROMISC, MAC_CTL_PSM_RUN,
    MAC_OBJ_CTL, MAC_OBJ_DATA, MAC_OBJ_SHM, PCI_BAR0_WIN, RADIO_HWENABLED_HI, RADIO_HWENABLED_LO, SSB_ENUM_BASE, SSB_TMSLOW,
    SSB_TMSLOW_80211_GMODE, SSB_TMSLOW_80211_PHY_CLKEN, SSB_TMSLOW_80211_PHY_RESET, SSB_TMSLOW_FGC, GEN_IRQ_ALL,
};
use bwi_hw::ssb::Backplane;
use bwi_hw::{sprom, ssb, Io};
use justdrv::{DeviceInfo, Dma, Mmio, Pci, Status, WifiDesc, WifiLink, E_INVAL, E_IO, E_NODEV, E_NOMEM, OK, RES_MEMORY};

justdrv::driver! {
    name: "bwi",
    version: "0.1.0",
    probe: probe,
}

/// BAR0 needs at least the 4 KiB core window plus the 4 KiB SPROM shadow area.
const MIN_BAR0: usize = 0x2000;

struct Bar0<'a> {
    mmio: Mmio,
    pci: &'a Pci,
}

impl Io for Bar0<'_> {
    fn read32(&self, offset: u32) -> u32 {
        self.mmio.read32(offset as usize)
    }

    fn read16(&self, offset: u32) -> u16 {
        self.mmio.read16(offset as usize)
    }

    fn write32(&self, offset: u32, val: u32) {
        self.mmio.write32(offset as usize, val);
    }

    fn write16(&self, offset: u32, val: u16) {
        self.mmio.write16(offset as usize, val);
    }

    fn set_window(&self, addr: u32) {
        self.pci.write32(PCI_BAR0_WIN, addr);
    }

    fn delay_us(&self, us: u32) {
        justdrv::sleep_ms(us.div_ceil(1000).max(1) as u64);
    }
}

struct MmioOnly(Mmio);

impl Io for MmioOnly {
    fn read32(&self, offset: u32) -> u32 {
        self.0.read32(offset as usize)
    }
    fn read16(&self, offset: u32) -> u16 {
        self.0.read16(offset as usize)
    }
    fn write32(&self, offset: u32, val: u32) {
        self.0.write32(offset as usize, val);
    }
    fn write16(&self, offset: u32, val: u16) {
        self.0.write16(offset as usize, val);
    }
    fn set_window(&self, _addr: u32) {}
    fn delay_us(&self, us: u32) {
        justdrv::sleep_ms(us.div_ceil(1000).max(1) as u64);
    }
}

struct BwiRadio {
    io: MmioOnly,
    tx_ring: Dma,
    rx_ring: Dma,
    tx_bufs: Dma,
    rx_bufs: Dma,
    tx_head: AtomicUsize,
    rx_tail: AtomicUsize,
    channel: AtomicU8,
    radio_id: u32,
}

unsafe extern "C" fn wifi_send_cb(ctx: *mut c_void, frame: *const u8, len: usize) -> Status {
    if ctx.is_null() || frame.is_null() || len == 0 || len + dma::TX_HDR_FW4_LEN > FRAME_BUF_SIZE {
        return E_INVAL;
    }
    // SAFETY: `ctx` is a leaked `BwiRadio` for the lifetime of the driver.
    let r = unsafe { &*(ctx as *const BwiRadio) };
    // SAFETY: caller provides a readable slice of `len` bytes.
    let payload = unsafe { core::slice::from_raw_parts(frame, len) };

    let slot = r.tx_head.fetch_add(1, Ordering::SeqCst) % RING_DESC_COUNT;
    let buf_off = slot * FRAME_BUF_SIZE;
    // SAFETY: `tx_bufs` is owned by `BwiRadio` with size `RING_DESC_COUNT * FRAME_BUF_SIZE`.
    let dst = unsafe { core::slice::from_raw_parts_mut(r.tx_bufs.as_ptr().add(buf_off), FRAME_BUF_SIZE) };
    let Some(total) = dma::build_tx_frame_fw4(dst, payload, slot as u16) else {
        return E_INVAL;
    };

    let phys = dma::dma_addr((r.tx_bufs.phys() as u32).wrapping_add(buf_off as u32));
    let desc = DmaDesc32::new(phys, total as u16, true, true, true, slot + 1 == RING_DESC_COUNT);
    // SAFETY: `tx_ring` holds `RING_DESC_COUNT` `DmaDesc32` entries.
    unsafe {
        let ptr = (r.tx_ring.as_ptr() as *mut DmaDesc32).add(slot);
        core::ptr::write_volatile(ptr, desc);
    }
    let next_off = (((slot + 1) % RING_DESC_COUNT) * core::mem::size_of::<DmaDesc32>()) as u32;
    dma::kick_tx(&r.io, 0, next_off);
    OK
}

unsafe extern "C" fn wifi_channel_cb(ctx: *mut c_void, channel: u32) -> Status {
    if ctx.is_null() || !(1..=13).contains(&channel) {
        return E_INVAL;
    }
    // SAFETY: `ctx` is a leaked `BwiRadio`.
    let r = unsafe { &*(ctx as *const BwiRadio) };
    if phy::set_channel(&r.io, channel as u8) {
        r.channel.store(channel as u8, Ordering::Relaxed);
        OK
    } else {
        E_INVAL
    }
}

unsafe extern "C" fn wifi_set_link_cb(ctx: *mut c_void, link: *const WifiLink) -> Status {
    if ctx.is_null() {
        return E_INVAL;
    }
    if !link.is_null() {
        // SAFETY: `ctx` is a leaked `BwiRadio` and `link` is valid for this call.
        let r = unsafe { &*(ctx as *const BwiRadio) };
        let ch = unsafe { (*link).channel };
        if (1..=13).contains(&ch) {
            let _ = phy::set_channel(&r.io, ch);
            r.channel.store(ch, Ordering::Relaxed);
        }
    }
    OK
}

extern "C" fn rx_poll_thread(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is a leaked `BwiRadio`.
    let r = unsafe { &*(ctx as *const BwiRadio) };
    let desc_sz = core::mem::size_of::<DmaDesc32>();
    let mut rx_frames = 0u64;
    let mut ticks = 0u32;
    loop {
        let status = r.io.read32(dma::engine_base(0) + dma::DMA32_RXSTATUS);
        let hw_slot = dma::current_desc_slot(status, RING_DESC_COUNT);
        let mut tail = r.rx_tail.load(Ordering::Relaxed);
        while tail != hw_slot {
            let buf_off = tail * FRAME_BUF_SIZE;
            // SAFETY: `rx_bufs` holds `RING_DESC_COUNT * FRAME_BUF_SIZE` bytes.
            let buf = unsafe { core::slice::from_raw_parts(r.rx_bufs.as_ptr().add(buf_off), FRAME_BUF_SIZE) };
            if let Some(hdr) = RxHeader::parse(buf) {
                let flen = hdr.frame_len as usize;
                if flen >= 10 && RX_HDR_FW4_LEN + flen <= FRAME_BUF_SIZE {
                    let frame = &buf[RX_HDR_FW4_LEN..RX_HDR_FW4_LEN + flen];
                    let ch = if (1..=13).contains(&hdr.channel) { hdr.channel } else { r.channel.load(Ordering::Relaxed) };
                    rx_frames += 1;
                    if rx_frames == 1 || rx_frames.is_multiple_of(50) {
                        justdrv::info!("stage 8: rx frame #{rx_frames} len={flen} ch={ch} rssi={}", hdr.rssi_dbm);
                    }
                    justdrv::wifi_receive(r.radio_id, frame, ch, hdr.rssi_dbm);
                }
            }
            let phys = dma::dma_addr((r.rx_bufs.phys() as u32).wrapping_add(buf_off as u32));
            let desc = DmaDesc32::new(phys, FRAME_BUF_SIZE as u16, true, true, true, tail + 1 == RING_DESC_COUNT);
            // SAFETY: `rx_ring` holds `RING_DESC_COUNT` `DmaDesc32` entries.
            unsafe {
                let ptr = (r.rx_ring.as_ptr() as *mut DmaDesc32).add(tail);
                core::ptr::write_volatile(ptr, desc);
            }
            tail = (tail + 1) % RING_DESC_COUNT;
            r.rx_tail.store(tail, Ordering::Relaxed);
            dma::kick_rx(&r.io, 0, (tail * desc_sz) as u32);
        }
        ticks = ticks.wrapping_add(1);
        if ticks == 400 || ticks == 2000 {
            let mac_ctl = r.io.read32(MAC_CTL);
            let irq = r.io.read32(GEN_IRQ_REASON);
            justdrv::info!("stage 8: poll tick={ticks} rx={rx_frames} rx_status={status:#010x} mac_ctl={mac_ctl:#010x} irq={irq:#010x}");
        }
        justdrv::sleep_ms(5);
    }
}

fn start_stage8(dev_id: u32, bar_base: u64, mac: [u8; 6]) -> Status {
    let ring_bytes = RING_DESC_COUNT * core::mem::size_of::<DmaDesc32>();
    let buf_bytes = RING_DESC_COUNT * FRAME_BUF_SIZE;
    let (Some(tx_ring), Some(rx_ring), Some(tx_bufs), Some(rx_bufs)) =
        (Dma::new(ring_bytes), Dma::new(ring_bytes), Dma::new(buf_bytes), Dma::new(buf_bytes))
    else {
        justdrv::warn!("stage 8: DMA allocation failed");
        return E_NOMEM;
    };
    let max32 = u32::MAX as u64;
    if tx_ring.phys() > max32 || rx_ring.phys() > max32 || tx_bufs.phys() > max32 || rx_bufs.phys() > max32 {
        justdrv::warn!("stage 8: DMA buffer above 4 GiB not supported by DMA32");
        return E_NOMEM;
    }
    let Some(mmio) = Mmio::map(bar_base, MIN_BAR0) else {
        return E_NOMEM;
    };
    let io = MmioOnly(mmio);

    // Arm all RX descriptors.
    for i in 0..RING_DESC_COUNT {
        let phys = dma::dma_addr((rx_bufs.phys() as u32).wrapping_add((i * FRAME_BUF_SIZE) as u32));
        let desc = DmaDesc32::new(phys, FRAME_BUF_SIZE as u16, true, true, true, i + 1 == RING_DESC_COUNT);
        // SAFETY: `rx_ring` has `RING_DESC_COUNT` entries.
        unsafe {
            core::ptr::write_volatile((rx_ring.as_ptr() as *mut DmaDesc32).add(i), desc);
        }
    }

    dma::enable_rx(&io, 0, dma::dma_addr(rx_ring.phys() as u32));
    dma::enable_tx(&io, 0, dma::dma_addr(tx_ring.phys() as u32));
    dma::kick_rx(&io, 0, ((RING_DESC_COUNT - 1) * core::mem::size_of::<DmaDesc32>()) as u32);

    // Clear any stale IRQ flags and enable generic IRQ mask before starting PSM/MAC.
    io.write32(GEN_IRQ_REASON, 0xFFFF_FFFF);
    io.write32(GEN_IRQ_MASK, GEN_IRQ_ALL);

    let mac_ctl = io.read32(MAC_CTL);
    let mac_on = (mac_ctl | MAC_CTL_GMODE | MAC_CTL_IHR_ENABLED | MAC_CTL_AWAKE | MAC_CTL_PROMISC | MAC_CTL_PSM_RUN | MAC_CTL_ENABLED)
        & !MAC_CTL_HWPS;
    io.write32(MAC_CTL, mac_on);
    io.delay_us(2000);
    let mac_on_rb = io.read32(MAC_CTL);
    // Read shared-memory ucode header written by running ucode5.fw (offset 0 = rev, 1 = patch, 2 = date, 3 = time).
    io.write32(MAC_OBJ_CTL, MAC_OBJ_SHM);
    let shm_w0 = io.read32(MAC_OBJ_DATA);
    io.write32(MAC_OBJ_CTL, MAC_OBJ_SHM | 1);
    let shm_w1 = io.read32(MAC_OBJ_DATA);
    let ucode_rev = shm_w0 & 0xFFFF;
    let ucode_patch = (shm_w0 >> 16) & 0xFFFF;
    let ucode_date = shm_w1 & 0xFFFF;
    let ucode_time = (shm_w1 >> 16) & 0xFFFF;
    justdrv::info!(
        "stage 8: mac_ctl={mac_on_rb:#010x} irq_mask={:#010x} ucode_rev={ucode_rev:#06x} patch={ucode_patch:#06x} date={ucode_date:#06x} time={ucode_time:#06x}",
        io.read32(GEN_IRQ_MASK)
    );

    let radio_box = Box::new(BwiRadio {
        io,
        tx_ring,
        rx_ring,
        tx_bufs,
        rx_bufs,
        tx_head: AtomicUsize::new(0),
        rx_tail: AtomicUsize::new(0),
        channel: AtomicU8::new(1),
        radio_id: 0,
    });
    let radio_ptr: *mut BwiRadio = Box::into_raw(radio_box);

    let desc: &'static WifiDesc = Box::leak(Box::new(WifiDesc {
        ctx: radio_ptr as *mut c_void,
        mac,
        _pad: [0; 2],
        channels: phy::CHANNELS_2G.as_ptr(),
        channel_count: phy::CHANNELS_2G.len() as u32,
        flags: 0,
        send: wifi_send_cb,
        set_channel: wifi_channel_cb,
        set_link: wifi_set_link_cb,
        set_key: None,
        set_agreement: None,
    }));

    let id = justdrv::wifi_register(dev_id, desc);
    if id < 0 {
        justdrv::warn!("stage 8: wifi_register failed ({id})");
        return id;
    }
    // SAFETY: `radio_ptr` is uniquely owned here before starting the RX thread.
    unsafe { (*radio_ptr).radio_id = id as u32 };
    let _ = justdrv::spawn("bwi-rx", rx_poll_thread, radio_ptr as *mut c_void);
    justdrv::info!(
        "stage 8: registered wifi{id} (MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}), DMA32 rings active",
        mac[0],
        mac[1],
        mac[2],
        mac[3],
        mac[4],
        mac[5]
    );
    OK
}

fn probe(dev: &DeviceInfo) -> Status {
    justdrv::info!("stage 1: PCI {:04x}:{:04x}, subsystem {:04x}:{:04x}", dev.vendor, dev.device, dev.subsystem_vendor, dev.subsystem);

    let bar = dev.resources[0];
    if bar.kind != RES_MEMORY || (bar.size as usize) < MIN_BAR0 {
        justdrv::warn!("stage 1 failed: BAR0 missing or smaller than {MIN_BAR0:#x}");
        return E_IO;
    }

    let pci = Pci(dev.id);
    pci.enable(false, true, true);
    let Some(mmio) = Mmio::map(bar.base, MIN_BAR0) else {
        return E_NOMEM;
    };
    let io = Bar0 { mmio, pci: &pci };

    let bp = match ssb::enumerate(&io) {
        Ok(bp) => bp,
        Err(err) => {
            justdrv::warn!("stage 2 failed: SSB enumeration error: {err:?}");
            return E_IO;
        }
    };

    justdrv::info!("stage 2: SSB chip {:#06x} rev {} pkg {}, {} cores", bp.chip.chip_id, bp.chip.chip_rev, bp.chip.package, bp.cores.len());
    for core in &bp.cores {
        justdrv::info!("  core {}: id {:#05x} ({}) rev {} base {:#010x}", core.index, core.id, core.name(), core.rev, core.base);
    }

    let dot11 = bp.find(CORE_80211);
    let dot11_rev = dot11.map_or(0, |c| c.rev);
    let fw_name = Backplane::suggested_firmware(dot11_rev);

    let mut sprom_mac: Option<[u8; 6]> = None;
    match sprom::read_and_parse(&io) {
        Ok(s) => match s.il0_mac {
            Some(m) => {
                sprom_mac = Some(m);
                justdrv::info!(
                    "stage 3: SPROM rev {}, MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, boardflags {:#x}",
                    s.revision,
                    m[0],
                    m[1],
                    m[2],
                    m[3],
                    m[4],
                    m[5],
                    s.boardflags_lo.unwrap_or(0)
                );
            }
            None => justdrv::info!("stage 3: SPROM rev {} (CRC ok; MAC offset not mapped yet)", s.revision),
        },
        Err(err) => justdrv::warn!("stage 3 failed: SPROM error: {err:?}"),
    }

    let mut phy_ok = false;

    if let Some(core) = dot11 {
        // Power up ChipCommon rev 17 (pre-PMU, PCTL) fast clock via CC_SYSCLKCTL (0x00C0).
        io.set_window(SSB_ENUM_BASE);
        let cc_caps = io.read32(CC_CAPABILITIES);
        let cc_gpio_in = io.read32(0x0060);
        let cc_gpio_out = io.read32(0x0064);
        let cc_sysclk_before = io.read32(CC_SYSCLKCTL);
        if cc_sysclk_before != u32::MAX {
            let fast = (cc_sysclk_before & !CC_SYSCLKCTL_IDLPEN) | CC_SYSCLKCTL_PLLEN;
            io.write32(CC_SYSCLKCTL, fast);
            let _ = io.read32(CC_SYSCLKCTL);
            io.delay_us(2000);
        }
        let cc_sysclk_after = io.read32(CC_SYSCLKCTL);
        let cc_clkststr = io.read32(CC_CLKSTSTR);
        let pcie_tmslow = if let Some(pcie) = bp.find(CORE_PCIE) {
            io.set_window(pcie.base);
            io.read32(SSB_TMSLOW)
        } else {
            0
        };
        justdrv::info!(
            "stage 4b: cc_caps={:#010x} gpio_in={:#010x} gpio_out={:#010x} sysclk={:#010x}->{:#010x} clkst={:#010x} pcie_tmslow={:#010x}",
            cc_caps,
            cc_gpio_in,
            cc_gpio_out,
            cc_sysclk_before,
            cc_sysclk_after,
            cc_clkststr,
            pcie_tmslow
        );

        // Match Linux b43_ssb_wireless_core_reset + b43_phy_take_out_of_reset:
        // 1. Enable core in G-mode with PHY clock on and PHY held in reset; wait 2 ms for PLL.
        ssb::core_enable(&io, core.base, SSB_TMSLOW_80211_GMODE | SSB_TMSLOW_80211_PHY_CLKEN | SSB_TMSLOW_80211_PHY_RESET);
        io.delay_us(2000);
        // 2. Assert FGC while clearing both PHY_RESET and PHY_CLKEN (0x20030000); wait 1 ms.
        let mut tmslow_on = io.read32(SSB_TMSLOW);
        tmslow_on |= SSB_TMSLOW_FGC;
        tmslow_on &= !(SSB_TMSLOW_80211_PHY_RESET | SSB_TMSLOW_80211_PHY_CLKEN);
        io.write32(SSB_TMSLOW, tmslow_on);
        let _ = io.read32(SSB_TMSLOW);
        io.delay_us(1000);
        // 3. Clear FGC and enable PHY_CLKEN (0x20050000); wait 1 ms.
        tmslow_on &= !SSB_TMSLOW_FGC;
        tmslow_on |= SSB_TMSLOW_80211_PHY_CLKEN;
        io.write32(SSB_TMSLOW, tmslow_on);
        let _ = io.read32(SSB_TMSLOW);
        io.delay_us(1000);

        // Switch BAR0 back to the 802.11 core before reading PHY/Radio registers
        // (sprom::read_and_parse leaves PCI_BAR0_WIN pointing at ChipCommon).
        io.set_window(core.base);
        let win_rb = pci.read32(PCI_BAR0_WIN);
        let tmslow_rb = io.read32(SSB_TMSLOW);

        // Enable G-PHY mode, internal hardware registers (IHR_ENABLED), and wake MAC/PHY before probing PHY_VER.
        let mac_ctl = io.read32(MAC_CTL);
        if mac_ctl != u32::MAX {
            io.write32(MAC_CTL, (mac_ctl | MAC_CTL_GMODE | MAC_CTL_IHR_ENABLED | MAC_CTL_AWAKE) & !MAC_CTL_HWPS);
            io.delay_us(1000);
        }
        let mac_ctl_rb = io.read32(MAC_CTL);
        let phy_ver_raw = io.read16(phy::PHY_VER);
        phy_ok = phy_ver_raw != 0xFFFF && phy_ver_raw != 0;

        let phy_info = phy::probe(&io);
        justdrv::info!(
            "stage 5: 802.11 core rev {} enabled={}, win={:#010x}, tmslow={:#010x}, mac_ctl={:#010x}, phy_ver={:#06x}, PHY type={} rev={}, Radio {:04x} rev {}",
            core.rev,
            ssb::core_is_enabled(&io, core.base),
            win_rb,
            tmslow_rb,
            mac_ctl_rb,
            phy_ver_raw,
            phy_info.phy_type,
            phy_info.phy_rev,
            phy_info.radio_id,
            phy_info.radio_rev
        );
        justdrv::info!(
            "stage 5b: dump [000]={:#010x} [020]={:#010x} [120]={:#010x} [158]={:#010x} [160]={:#010x} [380]={:#010x} [3c0]={:#010x} [3e0]={:#010x} [3f4]={:#010x} [3f8]={:#010x} [498]={:#010x} [f90]={:#010x}",
            io.read32(0x0000),
            io.read32(0x0020),
            io.read32(0x0120),
            io.read32(0x0158),
            io.read32(0x0160),
            io.read32(0x0380),
            io.read32(0x03c0),
            io.read32(0x03e0),
            io.read32(0x03f4),
            io.read32(0x03f8),
            io.read32(0x0498),
            io.read32(0x0f90)
        );
    }

    if let Some(set) = FirmwareSet::for_core_rev(dot11_rev) {
        let files = [set.ucode, set.pcm, set.initvals, set.bsinitvals];
        let mut loaded = [None, None, None, None];
        let mut all_valid = true;
        for (i, path) in files.iter().enumerate() {
            match justdrv::firmware(path) {
                Some(blob) => match fw::parse(&blob) {
                    Ok(parsed) => {
                        justdrv::info!("stage 6: {path} ok ({} bytes)", parsed.payload.len());
                        loaded[i] = Some(blob);
                    }
                    Err(err) => {
                        justdrv::warn!("stage 6: {path} invalid ({err:?})");
                        all_valid = false;
                    }
                },
                None => {
                    justdrv::info!("stage 6: {path} missing");
                    all_valid = false;
                }
            }
        }
        if all_valid {
            // Stage 7: upload PSM microcode/PCM and apply initvals when all 4 blobs are present.
            for blob in loaded.iter().flatten() {
                if let Ok(parsed) = fw::parse(blob) {
                    let res = match parsed.kind {
                        fw::FwKind::Ucode | fw::FwKind::Pcm => fw::upload_psm(&io, &parsed),
                        fw::FwKind::InitVals => fw::apply_initvals(&io, &parsed),
                    };
                    if let Err(err) = res {
                        justdrv::warn!("stage 7: firmware upload error: {err:?}");
                    }
                }
            }
            let _ = phy::set_channel(&io, 1);
            let phy_ver_post = io.read16(phy::PHY_VER);
            let phy_ver32_post = io.read32(phy::PHY_VER);
            let phy_radio_post = io.read16(phy::PHY_RADIO);
            let rf_hi = io.read32(RADIO_HWENABLED_HI);
            let rf_lo = io.read16(RADIO_HWENABLED_LO);
            let rf_lo32 = io.read32(0x0498);
            let irq_reason = io.read32(GEN_IRQ_REASON);
            let phy_post = phy::probe(&io);
            justdrv::info!(
                "stage 7b: post-fw phy_ver={:#06x} phy_ver32={:#010x} phy_radio={:#06x} rf_hi={:#010x} rf_lo={:#06x} rf_lo32={:#010x} irq={:#010x} PHY type={} rev={} Radio {:04x} rev {}",
                phy_ver_post,
                phy_ver32_post,
                phy_radio_post,
                rf_hi,
                rf_lo,
                rf_lo32,
                irq_reason,
                phy_post.phy_type,
                phy_post.phy_rev,
                phy_post.radio_id,
                phy_post.radio_rev
            );
            justdrv::info!("stage 7: PSM microcode & initvals uploaded, tuned ch 1");
            if phy_ok {
                if let Some(mac) = sprom_mac {
                    return start_stage8(dev.id, bar.base, mac);
                }
            }
        }
    } else {
        let fw_status = if justdrv::firmware(fw_name).is_some() { "found" } else { "missing" };
        justdrv::info!("stage 4: expected firmware {fw_name} ({fw_status}); MAC/PHY/DMA TX/RX not implemented yet");
    }

    // Honest return: no Wi-Fi interface is registered yet.
    E_NODEV
}
