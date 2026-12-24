//! The pure parts of the RTL8922AE driver: the firmware file, the efuse
//! map, the DMA descriptors, the buffer quotas, the radio tables and the
//! few firmware commands, tested on the build machine.
//!
//! The layouts and the values follow the Linux v6.18 rtw89 driver,
//! Copyright(c) 2019-2024 Realtek Corporation, used under the BSD-3-Clause
//! half of its "GPL-2.0 OR BSD-3-Clause" licence; written again in Rust for
//! justOS. See ../README.md.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod channel;
pub mod desc;
pub mod efuse;
pub mod fw;
pub mod h2c;
pub mod phytbl;
pub mod quota;
#[allow(dead_code)]
pub mod regs;
pub mod rfk;
pub mod txpwr;
