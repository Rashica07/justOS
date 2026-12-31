//! Reading bits, from the highest of each byte.

#[derive(Clone)]
pub struct Bits<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(d: &'a [u8]) -> Bits<'a> {
        Bits { d, at: 0 }
    }

    /// The next 32 bits, zeros past the end.
    #[inline]
    pub fn peek32(&self) -> u32 {
        let i = self.at >> 3;
        let v = match self.d.get(i..i + 8) {
            Some(b) => u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
            None => {
                let mut b = [0u8; 8];
                let rest = self.d.get(i..).unwrap_or(&[]);
                b[..rest.len()].copy_from_slice(rest);
                u64::from_be_bytes(b)
            }
        };
        ((v << (self.at & 7)) >> 32) as u32
    }

    /// The next `n` bits (1 to 32).
    #[inline]
    pub fn peek(&self, n: u32) -> u32 {
        self.peek32() >> (32 - n)
    }

    #[inline]
    pub fn skip(&mut self, n: u32) {
        self.at += n as usize;
    }

    /// `n` bits, 0 to 32.
    #[inline]
    pub fn take(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek(n);
        self.skip(n);
        v
    }

    #[inline]
    pub fn flag(&mut self) -> bool {
        self.take(1) != 0
    }

    /// An Exp-Golomb number.
    #[inline]
    pub fn ue(&mut self) -> u32 {
        let z = self.peek32().leading_zeros();
        if z > 16 {
            // Longer than anything a picture has, but for a damaged one.
            self.skip(z.min(31));
            return self.take(z.min(31) + 1).wrapping_sub(1);
        }
        self.take(2 * z + 1) - 1
    }

    /// The same with a sign.
    #[inline]
    pub fn se(&mut self) -> i32 {
        let v = self.ue();
        let half = (v / 2 + (v & 1)) as i32;
        if v & 1 == 1 { half } else { -half }
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }

    /// Bits left, below 0 when it read past the end.
    pub fn left(&self) -> isize {
        self.d.len() as isize * 8 - self.at as isize
    }

    /// The bytes from here on (whole ones).
    pub fn rest(&self) -> &'a [u8] {
        self.d.get(self.at.div_ceil(8)..).unwrap_or(&[])
    }
}
