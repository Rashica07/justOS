//! 3D graphics: the GPU a driver offers to programs (a virtio GPU with
//! virgl/venus contexts). One device is kept, the first registered; the
//! Linux layer shows it as /dev/dri/renderD128 and talks to it through the
//! driver's submit call (see `linux::drm`).

use crate::sync::IrqLock;
use justdk::{DeviceInfo, GpuDesc, Status, E_BUSY, OK};

/// The GPU: its device and the driver's descriptor.
#[derive(Clone, Copy)]
pub struct Gpu {
    pub info: DeviceInfo,
    pub desc: &'static GpuDesc,
}

static GPU: IrqLock<Option<Gpu>> = IrqLock::new(None);

/// A driver registered its GPU (`gpu_register`).
pub fn register(device: u32, desc: *const GpuDesc) -> Status {
    let Some(info) = super::info(device) else { return justdk::E_INVAL };
    let mut g = GPU.lock();
    if g.is_some() {
        return E_BUSY;
    }
    // SAFETY: the driver leaks the descriptor.
    let desc = unsafe { &*desc };
    crate::info!("gpu", "3D GPU {:04x}:{:04x}, {} capsets, host memory {} MiB", info.vendor, info.device, desc.capsets, desc.shm_size >> 20);
    *g = Some(Gpu { info, desc });
    OK
}

/// The GPU, if a driver registered one.
pub fn get() -> Option<Gpu> {
    *GPU.lock()
}
