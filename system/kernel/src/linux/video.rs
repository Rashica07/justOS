//! /dev/video0, /dev/video1...: the cameras, as Video4Linux2 capture
//! devices. Only the read() method is served: VIDIOC_QUERYCAP, ENUM_FMT,
//! G/S/TRY_FMT, STREAMON/OFF and G/S_INPUT. Programs that insist on
//! memory-mapped buffers (REQBUFS answers EINVAL) do not work yet. The
//! picture is always packed YUYV, converted from what the camera sent.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use super::fd::Kind;
use super::{err, user_bytes_mut};
use crate::dev::camera;

pub const RDEV: u64 = 0x5100; // major 81 (video4linux), minor 0
const YUYV: u32 = 0x5659_5559; // 'YUYV'
const CAP_CAPTURE: u32 = 1;
const CAP_READWRITE: u32 = 0x0100_0000;
const CAP_DEVICE_CAPS: u32 = 0x8000_0000;
const TYPE_CAPTURE: u32 = 1;
/// Used until the camera has sent a picture.
const DEFAULT: (u32, u32) = (640, 480);

pub struct Video {
    id: u32,
    seen: AtomicU64,
}

/// /dev/videoN: the Nth camera, if there is one.
pub fn file(text: &str) -> Option<Kind> {
    let n: usize = text.strip_prefix("/dev/video")?.parse().ok()?;
    let cam = camera::list().into_iter().nth(n)?;
    Some(Kind::Video(Arc::new(Video { id: cam.id, seen: AtomicU64::new(0) })))
}

/// The picture as YUYV: BT.601 full range, two pixels in four bytes.
fn yuyv(px: &[u32], w: usize) -> Vec<u8> {
    let yuv = |p: u32| {
        let (r, g, b) = (((p >> 16) & 255) as i32, ((p >> 8) & 255) as i32, (p & 255) as i32);
        let y = (77 * r + 150 * g + 29 * b) >> 8;
        let u = ((-43 * r - 85 * g + 128 * b) >> 8) + 128;
        let v = ((128 * r - 107 * g - 21 * b) >> 8) + 128;
        (y.clamp(0, 255), u.clamp(0, 255), v.clamp(0, 255))
    };
    let mut out = Vec::with_capacity(px.len() * 2);
    for row in px.chunks_exact(w.max(1)) {
        for pair in row.chunks(2) {
            let (y0, u0, v0) = yuv(pair[0]);
            let (y1, u1, v1) = pair.get(1).map_or((y0, u0, v0), |&p| yuv(p));
            out.extend_from_slice(&[y0 as u8, ((u0 + u1) / 2) as u8, y1 as u8, ((v0 + v1) / 2) as u8]);
        }
    }
    out
}

impl Video {
    /// Size of the pictures: the last one's, else a default.
    fn size(&self) -> (u32, u32) {
        let (w, h) = camera::latest(self.id, 0).map_or(DEFAULT, |(w, h, ..)| (w, h));
        (w & !1, h)
    }

    /// Waits for a picture newer than the last one read.
    pub fn read(&self, nonblock: bool, buf: &mut [u8]) -> i64 {
        let mut waited = 0;
        loop {
            if let Some((w, _, px, n)) = camera::latest(self.id, self.seen.load(Ordering::Relaxed)) {
                self.seen.store(n, Ordering::Relaxed);
                let data = yuyv(&px, w as usize);
                let k = data.len().min(buf.len());
                buf[..k].copy_from_slice(&data[..k]);
                return k as i64;
            }
            if nonblock {
                return -err::EAGAIN;
            }
            if waited >= 3000 {
                return -err::ETIMEDOUT;
            }
            crate::task::sleep_ms(10);
            waited += 10;
        }
    }
}

fn put(arg: u64, n: usize) -> Result<&'static mut [u8], i64> {
    user_bytes_mut(arg, n as u64)
}

fn text(dst: &mut [u8], s: &str) {
    let n = s.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&s.as_bytes()[..n]);
}

fn u32_at(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Fills a v4l2_format's pix member (offset 8) for the picture size.
fn fill_fmt(b: &mut [u8], (w, h): (u32, u32)) {
    u32_at(b, 0, TYPE_CAPTURE);
    u32_at(b, 8, w);
    u32_at(b, 12, h);
    u32_at(b, 16, YUYV);
    u32_at(b, 20, 1); // V4L2_FIELD_NONE
    u32_at(b, 24, w * 2); // bytesperline
    u32_at(b, 28, w * h * 2); // sizeimage
    u32_at(b, 32, 8); // V4L2_COLORSPACE_SRGB
}

pub fn ioctl(v: &Video, req: u64, arg: u64) -> i64 {
    match req {
        // VIDIOC_QUERYCAP
        0x8068_5600 => {
            let Ok(b) = put(arg, 104) else { return -err::EFAULT };
            b.fill(0);
            text(&mut b[0..16], "justos-camera");
            let name = camera::list().into_iter().find(|c| c.id == v.id).map(|c| c.name).unwrap_or_else(|| String::from("camera"));
            text(&mut b[16..48], &name);
            text(&mut b[48..80], "usb");
            u32_at(b, 80, 0x0006_0000);
            u32_at(b, 84, CAP_CAPTURE | CAP_READWRITE | CAP_DEVICE_CAPS);
            u32_at(b, 88, CAP_CAPTURE | CAP_READWRITE);
            0
        }
        // VIDIOC_ENUM_FMT: one format, YUYV.
        0xc040_5602 => {
            let Ok(b) = put(arg, 64) else { return -err::EFAULT };
            let index = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            if index != 0 || u32::from_le_bytes([b[4], b[5], b[6], b[7]]) != TYPE_CAPTURE {
                return -err::EINVAL;
            }
            b[8..].fill(0);
            text(&mut b[12..44], "YUYV 4:2:2");
            u32_at(b, 44, YUYV);
            0
        }
        // VIDIOC_G_FMT, S_FMT, TRY_FMT: the camera's size, whatever is asked.
        0xc0d0_5604 | 0xc0d0_5605 | 0xc0d0_5640 => {
            let Ok(b) = put(arg, 208) else { return -err::EFAULT };
            if u32::from_le_bytes([b[0], b[1], b[2], b[3]]) != TYPE_CAPTURE {
                return -err::EINVAL;
            }
            b[4..].fill(0);
            fill_fmt(b, v.size());
            0
        }
        // VIDIOC_STREAMON, STREAMOFF (the camera runs while it is read),
        // G_INPUT, S_INPUT (one input).
        0x4004_5612 | 0x4004_5613 | 0x4004_5627 | 0xc004_5627 => 0,
        0x8004_5626 => match put(arg, 4) {
            Ok(b) => {
                b.fill(0);
                0
            }
            Err(e) => e,
        },
        // No memory-mapped buffers.
        0xc014_5608 => -err::EINVAL,
        _ => -err::ENOTTY,
    }
}
