/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Writes bits least significant first, as deflate requires, into a buffer the
//! caller owns.
//!
//! Like zstd's `BIT_CStream` and libdeflate's output bitstream: bits collect in
//! a 64 bit container, and [`flush`](BitWriter::flush) stores the whole container
//! as 8 bytes at the current position, then advances by the whole bytes it held.
//! Up to 56 bits can be added between flushes.
//!
//! The buffer must be large enough for the output plus 8 bytes, the most one
//! store writes past the last whole byte. If it is not, nothing is written past
//! its end and [`overflowed`](BitWriter::overflowed) reports it.

pub struct BitWriter<'a> {
    dest:     &'a mut [u8],
    position: usize,
    bitbuf:   u64,
    bitcount: u32,
    overflow: bool
}

impl<'a> BitWriter<'a> {
    pub fn new(dest: &'a mut [u8]) -> BitWriter<'a> {
        BitWriter {
            dest,
            position: 0,
            bitbuf: 0,
            bitcount: 0,
            overflow: false
        }
    }

    /// Add the low `count` bits of `bits`. At most 56 bits may be added between
    /// calls to [`flush`](Self::flush).
    #[inline(always)]
    pub fn add_bits(&mut self, bits: u32, count: u32) {
        debug_assert!(count <= 32);
        debug_assert!(count == 32 || bits >> count == 0, "{bits:#x} has more than {count} bits");
        debug_assert!(self.bitcount + count <= 63);
        self.bitbuf |= u64::from(bits) << self.bitcount;
        self.bitcount += count;
    }

    /// Store the container and advance past the whole bytes it held, leaving at
    /// most 7 bits.
    #[inline(always)]
    pub fn flush(&mut self) {
        match self.dest.get_mut(self.position..self.position + 8) {
            Some(word) => word.copy_from_slice(&self.bitbuf.to_le_bytes()),
            None => {
                self.overflow = true;
                self.bitbuf = 0;
                self.bitcount = 0;
                return;
            }
        }
        let written = self.bitcount & 56;
        self.position += (written >> 3) as usize;
        // at most 56, since bitcount is at most 63
        self.bitbuf >>= written;
        self.bitcount &= 7;
    }

    /// Pad with zero bits to a byte boundary and store everything.
    pub fn align_to_byte(&mut self) {
        self.bitcount = (self.bitcount + 7) & !7;
        self.flush();
    }

    /// Copy bytes in. The writer must be at a byte boundary.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        debug_assert_eq!(self.bitcount, 0);
        match self.dest.get_mut(self.position..self.position + bytes.len()) {
            Some(dest) => {
                dest.copy_from_slice(bytes);
                self.position += bytes.len();
            }
            None => self.overflow = true
        }
    }

    /// Bits added but not yet stored as a whole byte (0 to 7 after a flush).
    pub fn buffered_bits(&self) -> u32 {
        self.bitcount
    }

    /// True if the buffer was too small for something written to it.
    pub fn overflowed(&self) -> bool {
        self.overflow
    }

    /// Pad to a byte boundary and return the number of bytes written.
    pub fn finish(mut self) -> usize {
        self.align_to_byte();
        self.position
    }
}

#[cfg(test)]
mod tests {
    use super::BitWriter;

    #[test]
    fn bits_come_out_lsb_first() {
        let mut buf = [0_u8; 16];
        let mut w = BitWriter::new(&mut buf);
        w.add_bits(0b1, 1);
        w.add_bits(0b10, 2);
        w.add_bits(0xABC, 12);
        w.flush();
        w.add_bits(0x3, 2);
        let n = w.finish();
        let bits = 0b1 | (0b10 << 1) | (0xABC << 3) | (0x3 << 15);
        assert_eq!(n, 3);
        assert_eq!(&buf[..3], &(bits as u32).to_le_bytes()[..3]);
    }

    #[test]
    fn a_small_buffer_overflows_without_writing_past_it() {
        let mut buf = [0_u8; 10];
        let mut w = BitWriter::new(&mut buf);
        for _ in 0..10 {
            w.add_bits(0xFFFF, 16);
            w.flush();
        }
        assert!(w.overflowed());
        let mut buf = [0_u8; 4];
        let mut w = BitWriter::new(&mut buf);
        w.write_bytes(&[1, 2, 3, 4, 5]);
        assert!(w.overflowed());
    }
}
