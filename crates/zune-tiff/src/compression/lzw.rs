/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! LZW as used in TIFF: codes of 9 to 12 bits over bytes.
//!
//! Both directions work like the ones in zune-gif: a code is decoded by
//! copying its string from where it was last written in the output, and the
//! encoder keeps its strings in a hash table. TIFF stores codes with the
//! highest bit first, and switches to longer codes one code earlier than GIF.

use alloc::vec;
use alloc::vec::Vec;

use super::Stop;

const MAX_CODES: usize = 4096;
/// Bits of a code after a clear code
const MIN_CODE_BITS: u32 = 9;
const MAX_CODE_BITS: u32 = 12;
/// Empties the table
const CLEAR: u32 = 256;
const END: u32 = 257;
/// First code that stands for a string
const FIRST_FREE: u32 = 258;
/// Marks that there is no previous code
const NONE: usize = usize::MAX;
/// Strings are copied this many bytes at a time where there is room
const COPY_SIZE: usize = 16;

/// Reads codes of changing size
trait CodeReader {
    /// How many codes before the table needs longer codes the size changes
    const EARLY_CHANGE: u32;
    fn new(data: &[u8]) -> Self;
    /// The next code, `None` at the end of the data
    fn next(&mut self, data: &[u8], bits: u32) -> Option<u32>;
}

/// Highest bit first
struct MsbReader {
    buffer: u64,
    available: u32,
    position: usize,
}

impl CodeReader for MsbReader {
    const EARLY_CHANGE: u32 = 1;

    fn new(_: &[u8]) -> Self {
        MsbReader {
            buffer: 0,
            available: 0,
            position: 0,
        }
    }

    #[inline(always)]
    fn next(&mut self, data: &[u8], bits: u32) -> Option<u32> {
        if self.available < bits {
            if let Some(word) = data.get(self.position..self.position + 4) {
                let word = u32::from_be_bytes(word.try_into().unwrap());
                self.buffer |= u64::from(word) << (32 - self.available);
                self.available += 32;
                self.position += 4;
            } else {
                while self.available < bits {
                    let byte = *data.get(self.position)?;
                    self.buffer |= u64::from(byte) << (56 - self.available);
                    self.available += 8;
                    self.position += 1;
                }
            }
        }
        let code = (self.buffer >> (64 - bits)) as u32;
        self.buffer <<= bits;
        self.available -= bits;
        Some(code)
    }
}

/// Lowest bit first, as written before TIFF 6.0
struct LsbReader {
    buffer: u64,
    available: u32,
    position: usize,
}

impl CodeReader for LsbReader {
    const EARLY_CHANGE: u32 = 0;

    fn new(_: &[u8]) -> Self {
        LsbReader {
            buffer: 0,
            available: 0,
            position: 0,
        }
    }

    fn next(&mut self, data: &[u8], bits: u32) -> Option<u32> {
        while self.available < bits {
            let byte = *data.get(self.position)?;
            self.buffer |= u64::from(byte) << self.available;
            self.available += 8;
            self.position += 1;
        }
        let code = (self.buffer & ((1 << bits) - 1)) as u32;
        self.buffer >>= bits;
        self.available -= bits;
        Some(code)
    }
}

/// LZW decoder, reusable across strips
pub(crate) struct LzwDecoder {
    /// Where each code's string starts in the output
    start: Vec<u32>,
    /// The length of each code's string
    length: Vec<u32>,
}

impl LzwDecoder {
    pub fn new() -> LzwDecoder {
        LzwDecoder {
            start: vec![0; MAX_CODES],
            length: vec![0; MAX_CODES],
        }
    }

    /// Decode `data` until `out` is full. Returns how much was written and why
    /// decoding stopped.
    pub fn decode(&mut self, data: &[u8], out: &mut [u8]) -> (usize, Stop) {
        // Streams start with a clear code, 256 in 9 bits. With the highest bit
        // first that is the byte 0x80, in the old order 0x00 and an odd byte.
        // Nothing else tells the two apart, libtiff looks at this as well
        if out.len() > u32::MAX as usize {
            return (0, Stop::Corrupt("an LZW strip is larger than 4 GB"));
        }
        let old = matches!(data, [0, second, ..] if second & 1 == 1);
        if old {
            self.decode_with::<LsbReader>(data, out)
        } else {
            self.decode_with::<MsbReader>(data, out)
        }
    }

    fn decode_with<R: CodeReader>(&mut self, data: &[u8], out: &mut [u8]) -> (usize, Stop) {
        let start: &mut [u32; MAX_CODES] = self.start.as_mut_slice().try_into().unwrap();
        let length: &mut [u32; MAX_CODES] = self.length.as_mut_slice().try_into().unwrap();

        let mut reader = R::new(data);
        let mut bits = MIN_CODE_BITS;
        let mut next = FIRST_FREE;
        // where the string of the previous code starts
        let mut previous = NONE;
        let mut position = 0;

        while position < out.len() {
            let Some(code) = reader.next(data, bits) else {
                return (position, Stop::EndOfData);
            };
            let this = position;

            if code < CLEAR {
                out[position] = code as u8;
                position += 1;
            } else if code == CLEAR {
                bits = MIN_CODE_BITS;
                next = FIRST_FREE;
                previous = NONE;
                continue;
            } else if code == END {
                return (position, Stop::EndOfData);
            } else {
                let (from, len) = if code < next {
                    let code = code as usize % MAX_CODES;
                    (start[code] as usize, length[code] as usize)
                } else if code == next && previous != NONE {
                    // the previous string and its own first byte, which is the
                    // first byte written now
                    (previous, this - previous + 1)
                } else {
                    return (position, Stop::Corrupt("an LZW code is not in the table"));
                };
                copy_string(out, from, position, len);
                position += len;
            }

            // the previous string and the first byte of this one, which follows
            // it in the output
            if previous != NONE && (next as usize) < MAX_CODES {
                start[next as usize % MAX_CODES] = previous as u32;
                length[next as usize % MAX_CODES] = (this - previous + 1) as u32;
                next += 1;
                if next + R::EARLY_CHANGE >= (1 << bits) && bits < MAX_CODE_BITS {
                    bits += 1;
                }
            }
            previous = this;
        }
        (out.len(), Stop::Full)
    }
}

/// Copy `len` bytes from `out[from..]` to `out[to..]`, stopping at the end of
/// `out`. May write past `to + len`, later strings overwrite that.
#[inline(always)]
fn copy_string(out: &mut [u8], from: usize, to: usize, len: usize) {
    if to - from >= COPY_SIZE && to + len + COPY_SIZE <= out.len() {
        let (written, rest) = out.split_at_mut(to);
        let source = &written[from..];
        let mut i = 0;
        while i < len {
            if i + COPY_SIZE > source.len() {
                // the string runs into itself by one byte
                break;
            }
            rest[i..i + COPY_SIZE].copy_from_slice(&source[i..i + COPY_SIZE]);
            i += COPY_SIZE;
        }
        for j in i..len {
            out[to + j] = out[from + j];
        }
    } else {
        for i in 0..len.min(out.len() - to) {
            out[to + i] = out[from + i];
        }
    }
}

/// log2 of the size of the encoder's hash table
const HASH_BITS: u32 = 14;
/// 2^32 divided by the golden ratio, spreads keys over the table
const GOLDEN_RATIO_HASH: u32 = 0x9E37_79B9;

/// LZW encoder, reusable across strips
pub(crate) struct LzwEncoder {
    /// `(prefix << 8 | byte) + 1` of each slot, 0 for empty
    keys: Vec<u32>,
    codes: Vec<u16>,
}

impl LzwEncoder {
    pub fn new() -> LzwEncoder {
        LzwEncoder {
            keys: vec![0; 1 << HASH_BITS],
            codes: vec![0; 1 << HASH_BITS],
        }
    }

    /// Compress `data`, appending to `out`
    pub fn encode(&mut self, data: &[u8], out: &mut Vec<u8>) {
        let mut writer = MsbWriter {
            out,
            buffer: 0,
            used: 0,
        };
        let mut bits = MIN_CODE_BITS;
        let mut next = FIRST_FREE;

        writer.write(CLEAR, bits);
        self.keys.fill(0);

        let Some((&first, rest)) = data.split_first() else {
            writer.write(END, bits);
            writer.finish();
            return;
        };
        let mut prefix = u32::from(first);
        for &byte in rest {
            let key = ((prefix << 8) | u32::from(byte)) + 1;
            let mut slot = (key.wrapping_mul(GOLDEN_RATIO_HASH) >> (32 - HASH_BITS)) as usize;
            while self.keys[slot] != 0 && self.keys[slot] != key {
                slot = (slot + 1) % self.keys.len();
            }
            if self.keys[slot] == key {
                prefix = u32::from(self.codes[slot]);
                continue;
            }
            writer.write(prefix, bits);
            self.keys[slot] = key;
            self.codes[slot] = next as u16;
            next += 1;
            // the decoder is one string behind and switches one code early,
            // that cancels out
            if next == (1 << bits) && bits < MAX_CODE_BITS {
                bits += 1;
            }
            if next as usize == MAX_CODES - 1 {
                // clear before the last code, as every TIFF writer does
                writer.write(CLEAR, bits);
                self.keys.fill(0);
                bits = MIN_CODE_BITS;
                next = FIRST_FREE;
            }
            prefix = u32::from(byte);
        }
        writer.write(prefix, bits);
        // the decoder adds a string for that code too
        if next + 1 == (1 << bits) && bits < MAX_CODE_BITS {
            bits += 1;
        }
        writer.write(END, bits);
        writer.finish();
    }
}

struct MsbWriter<'a> {
    out: &'a mut Vec<u8>,
    buffer: u32,
    used: u32,
}

impl MsbWriter<'_> {
    #[inline(always)]
    fn write(&mut self, code: u32, bits: u32) {
        self.buffer |= code << (32 - bits - self.used);
        self.used += bits;
        while self.used >= 8 {
            self.out.push((self.buffer >> 24) as u8);
            self.buffer <<= 8;
            self.used -= 8;
        }
    }

    fn finish(self) {
        if self.used > 0 {
            self.out.push((self.buffer >> 24) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::{LzwDecoder, LzwEncoder};
    use crate::compression::Stop;

    fn round_trip(data: &[u8]) {
        let mut encoded = Vec::new();
        LzwEncoder::new().encode(data, &mut encoded);
        let mut out = vec![0; data.len()];
        let (written, stop) = LzwDecoder::new().decode(&encoded, &mut out);
        assert_eq!((written, stop), (data.len(), Stop::Full));
        assert!(out == data);
        // with room to spare the end code is reached at the right size
        let mut out = vec![0; data.len() + 100];
        let (written, stop) = LzwDecoder::new().decode(&encoded, &mut out);
        assert_eq!((written, stop), (data.len(), Stop::EndOfData));
    }

    #[test]
    fn encoded_data_decodes() {
        // every length passes through all the points where codes get longer
        let mut state = 1_u32;
        let noise: Vec<u8> = (0..20_000)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (state >> 16) as u8
            })
            .collect();
        for length in (0..5000).chain([20_000]) {
            round_trip(&noise[..length]);
        }
        let steps: Vec<u8> = noise.iter().map(|b| b / 64).collect();
        for length in (0..20_000).step_by(37) {
            round_trip(&steps[..length]);
            round_trip(&vec![7; length]);
        }
    }

    #[test]
    fn bad_codes_stop_decoding() {
        // clear, then code 300 which no string has
        let data = [0x80, 0x4B, 0, 0];
        let mut out = [0; 8];
        let (written, stop) = LzwDecoder::new().decode(&data, &mut out);
        assert_eq!(written, 0);
        assert!(matches!(stop, Stop::Corrupt(_)));
    }
}
