//! Sound a program makes itself (`SOUND`): streams of stereo frames, mixed
//! with those of the others.

use crate::sys;

/// A stream, stopped at first. Ends when dropped, with what it still had.
pub struct Sound(u64);

fn call(what: u64, id: u64, a: u64, b: u64) -> crate::Result<u64> {
    sys::check(sys::call(sys::SOUND, what, id, a, b, 0))
}

impl Sound {
    /// `rate`: frames per second.
    pub fn open(rate: u32) -> crate::Result<Sound> {
        call(sys::SOUND_OPEN, 0, rate as u64, 0).map(Sound)
    }

    /// Queues frames, as many as fit (two seconds): how many it took.
    pub fn write(&self, frames: &[[i16; 2]]) -> usize {
        call(sys::SOUND_WRITE, self.0, frames.as_ptr() as u64, frames.len() as u64).unwrap_or(0) as usize
    }

    /// Frames heard so far.
    pub fn heard(&self) -> u64 {
        call(sys::SOUND_HEARD, self.0, 0, 0).unwrap_or(0)
    }

    pub fn play(&self, on: bool) {
        let _ = call(sys::SOUND_PLAY, self.0, on as u64, 0);
    }

    /// 0 to 65536.
    pub fn volume(&self, v: u32) {
        let _ = call(sys::SOUND_VOLUME, self.0, v as u64, 0);
    }

    pub fn rate(&self, rate: u32) {
        let _ = call(sys::SOUND_RATE, self.0, rate as u64, 0);
    }

    /// Forgets what is not heard yet: how many frames that was.
    pub fn flush(&self) -> u64 {
        call(sys::SOUND_FLUSH, self.0, 0, 0).unwrap_or(0)
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = call(sys::SOUND_CLOSE, self.0, 0, 0);
    }
}
