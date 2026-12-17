/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! GIF flavoured LZW: variable code width from `min_code_size + 1` up to 12
//! bits, least significant bit first, with clear and end codes.
//!
//! # Decoding
//! Every dictionary entry other than the roots is the previous code's string
//! plus one byte. That string was written to the output just before, so each
//! entry is a run that already exists in the output: the decoder keeps only
//! where it starts and how long it is, and decoding a code is a copy from
//! earlier output instead of a walk along a chain of prefixes.
//!
//! # Encoding
//! A hashed dictionary from `(prefix code, next byte)` to code. When the
//! dictionary is full a clear code is written and it starts again.

use alloc::vec;
use alloc::vec::Vec;

use crate::constants::{
    BLOCK_TERMINATOR, GOLDEN_RATIO_HASH, MAX_LENIENT_LZW_CODE_SIZE, MAX_LZW_CODE_SIZE,
    MIN_LZW_CODE_SIZE,
};

/// Largest data sub-block, its length is one byte
const MAX_SUB_BLOCK_LEN: usize = 255;

/// Largest number of codes a GIF LZW stream can have
const MAX_CODES: usize = 4096;

/// Bytes past the end of the output the decoder may write while copying.
///
/// A copy is done 8 bytes at a time and a string is at most 4096 bytes long.
pub(crate) const OUTPUT_SLACK: usize = MAX_CODES + 16;

/// Why the decoder stopped
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum LzwEnd {
    /// Every pixel was written
    Complete,
    /// The end code was read before every pixel was written
    EndCode,
    /// The data ran out before every pixel was written
    OutOfData,
    /// A code that cannot appear at this point, the stream is corrupt
    InvalidCode,
}

/// LZW decoder, reusable across frames
pub(crate) struct LzwDecoder {
    /// Where each code's string starts in the output
    start: Vec<u32>,
    /// The length of each code's string
    len: Vec<u16>,
}

impl LzwDecoder {
    pub(crate) fn new() -> LzwDecoder {
        LzwDecoder {
            start: vec![0; MAX_CODES],
            len: vec![0; MAX_CODES],
        }
    }

    /// Decode `num_pixels` indices from `data` into `out[..num_pixels]`.
    ///
    /// `data` is the concatenated data sub-blocks of one image followed by at
    /// least 8 bytes of padding, `data_len` is the length without the padding.
    /// `out` must be at least `num_pixels + OUTPUT_SLACK` long.
    ///
    /// Returns how many pixels were written and why decoding stopped.
    pub(crate) fn decode(
        &mut self, min_code_size: u8, data: &[u8], data_len: usize, out: &mut [u8],
        num_pixels: usize,
    ) -> (usize, LzwEnd) {
        debug_assert!((1..=MAX_LENIENT_LZW_CODE_SIZE).contains(&min_code_size));
        debug_assert!(data.len() >= data_len + 8);
        debug_assert!(out.len() >= num_pixels + OUTPUT_SLACK);

        let min_size = u32::from(min_code_size) + 1;
        let clear = 1_u32 << min_code_size;
        let end = clear + 1;

        let mut size = min_size;
        let mut mask = (1_u32 << size) - 1;
        let mut next = clear + 2;
        // no previous code: start of stream or just after a clear code
        let mut prev = u32::MAX;
        let mut pos = 0_usize;

        let start = &mut self.start[..];
        let len = &mut self.len[..];

        let mut bits: u64 = 0;
        let mut num_bits: u32 = 0;
        let mut byte_pos = 0_usize;

        while pos < num_pixels {
            if num_bits < size {
                // refill 32 bits, the padding keeps this in bounds
                if byte_pos >= data_len {
                    return (pos, LzwEnd::OutOfData);
                }
                let word = u32::from_le_bytes([
                    data[byte_pos],
                    data[byte_pos + 1],
                    data[byte_pos + 2],
                    data[byte_pos + 3],
                ]);
                bits |= u64::from(word) << num_bits;
                // only count real bytes, so running out is detected
                let real = (data_len - byte_pos).min(4) as u32;
                num_bits += real * 8;
                byte_pos += 4;
                if num_bits < size {
                    return (pos, LzwEnd::OutOfData);
                }
            }
            let code = (bits as u32) & mask;
            bits >>= size;
            num_bits -= size;

            if code == clear {
                size = min_size;
                mask = (1 << size) - 1;
                next = clear + 2;
                prev = u32::MAX;
                continue;
            }
            if code == end {
                return (pos, LzwEnd::EndCode);
            }

            let this_start = pos;

            if code < clear {
                out[pos] = code as u8;
                pos += 1;
            } else if prev == u32::MAX {
                // only a root can follow a clear code
                return (pos, LzwEnd::InvalidCode);
            } else if code < next {
                let s = start[code as usize] as usize;
                let l = usize::from(len[code as usize]);
                copy_run(out, s, pos, l);
                pos += l;
            } else if code == next {
                // the string of the previous code plus its own first byte
                if prev < clear {
                    out[pos] = prev as u8;
                    out[pos + 1] = prev as u8;
                    pos += 2;
                } else {
                    let s = start[prev as usize] as usize;
                    let l = usize::from(len[prev as usize]);
                    copy_run(out, s, pos, l);
                    out[pos + l] = out[s];
                    pos += l + 1;
                }
            } else {
                return (pos, LzwEnd::InvalidCode);
            }

            // add the previous string plus this one's first byte; it is the run
            // that starts where the previous string was written
            if prev != u32::MAX && (next as usize) < MAX_CODES {
                let prev_len = if prev < clear { 1 } else { usize::from(len[prev as usize]) };

                start[next as usize] = (this_start - prev_len) as u32;
                len[next as usize] = (prev_len + 1) as u16;
                next += 1;

                if next == (1 << size) && size < 12 {
                    size += 1;
                    mask = (1 << size) - 1;
                }
            }
            prev = code;
        }
        (num_pixels, LzwEnd::Complete)
    }
}

/// Copy `len` bytes from `out[src..]` to `out[dst..]`, where `src + len <= dst`.
///
/// Copies 8 bytes at a time and may write up to 7 bytes past `dst + len`;
/// those bytes are overwritten by later codes or lie in the slack.
#[inline(always)]
fn copy_run(out: &mut [u8], src: usize, dst: usize, len: usize) {
    let mut i = 0;
    while i < len {
        let chunk: [u8; 8] = out[src + i..src + i + 8].try_into().unwrap();
        out[dst + i..dst + i + 8].copy_from_slice(&chunk);
        i += 8;
    }
}

/// log2 of the size of the encoder's hash table
const HASH_BITS: u32 = 14;
/// Size of the encoder's hash table
const HASH_SIZE: usize = 1 << HASH_BITS;

/// LZW encoder, reusable across frames
pub(crate) struct LzwEncoder {
    /// `(prefix << 8 | byte) + 1` of each slot, 0 for empty
    keys: Vec<u32>,
    codes: Vec<u16>,
}

impl LzwEncoder {
    pub(crate) fn new() -> LzwEncoder {
        LzwEncoder {
            keys: vec![0; HASH_SIZE],
            codes: vec![0; HASH_SIZE],
        }
    }

    /// Encode `indices`, every one below `1 << min_code_size`, as a GIF image
    /// data block: the minimum code size byte, the data sub-blocks and the
    /// block terminator, appended to `out`.
    pub(crate) fn encode(&mut self, indices: &[u8], min_code_size: u8, out: &mut Vec<u8>) {
        debug_assert!((MIN_LZW_CODE_SIZE..=MAX_LZW_CODE_SIZE).contains(&min_code_size));
        out.push(min_code_size);

        let mut writer = SubBlockWriter::new(out);
        let clear = 1_u32 << min_code_size;
        let end = clear + 1;
        let min_size = u32::from(min_code_size) + 1;

        let mut size = min_size;
        let mut next = clear + 2;

        writer.write(clear, size);
        self.keys.fill(0);

        let Some((&first, rest)) = indices.split_first() else {
            writer.write(end, size);
            writer.finish();
            return;
        };
        let mut prefix = u32::from(first);

        for &byte in rest {
            let key = (prefix << 8) | u32::from(byte);
            let mut slot = hash(key);
            loop {
                let stored = self.keys[slot];
                if stored == key + 1 {
                    prefix = u32::from(self.codes[slot]);
                    break;
                }
                if stored == 0 {
                    // not in the dictionary: write the prefix and add the string
                    writer.write(prefix, size);
                    if (next as usize) < MAX_CODES {
                        self.keys[slot] = key + 1;
                        self.codes[slot] = next as u16;
                        next += 1;
                        // the decoder lags one code behind, so widen one later
                        if next > (1 << size) && size < 12 {
                            size += 1;
                        }
                    } else {
                        // dictionary full, start again
                        writer.write(clear, size);
                        self.keys.fill(0);
                        size = min_size;
                        next = clear + 2;
                    }
                    prefix = u32::from(byte);
                    break;
                }
                slot = (slot + 1) & (HASH_SIZE - 1);
            }
        }
        writer.write(prefix, size);
        // the decoder adds an entry for the last code before reading the end
        // code, and may widen for it
        if (next as usize) < MAX_CODES && next + 1 > (1 << size) && size < 12 {
            size += 1;
        }
        writer.write(end, size);
        writer.finish();
    }
}

#[inline(always)]
fn hash(key: u32) -> usize {
    (key.wrapping_mul(GOLDEN_RATIO_HASH) >> (32 - HASH_BITS)) as usize
}

/// Packs codes least significant bit first into data sub-blocks of at most
/// 255 bytes
struct SubBlockWriter<'a> {
    out: &'a mut Vec<u8>,
    bits: u64,
    num_bits: u32,
    /// Position of the current sub-block's length byte in `out`
    block_pos: usize,
}

impl<'a> SubBlockWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> SubBlockWriter<'a> {
        let block_pos = out.len();
        out.push(0);
        SubBlockWriter {
            out,
            bits: 0,
            num_bits: 0,
            block_pos,
        }
    }

    #[inline(always)]
    fn write(&mut self, code: u32, size: u32) {
        self.bits |= u64::from(code) << self.num_bits;
        self.num_bits += size;
        while self.num_bits >= 8 {
            self.push_byte(self.bits as u8);
            self.bits >>= 8;
            self.num_bits -= 8;
        }
    }

    #[inline(always)]
    fn push_byte(&mut self, byte: u8) {
        if self.out.len() - self.block_pos == MAX_SUB_BLOCK_LEN + 1 {
            // sub-block full: close it and open the next one
            self.out[self.block_pos] = MAX_SUB_BLOCK_LEN as u8;
            self.block_pos = self.out.len();
            self.out.push(0);
        }
        self.out.push(byte);
    }

    fn finish(mut self) {
        if self.num_bits > 0 {
            self.push_byte(self.bits as u8);
        }
        let block_len = self.out.len() - self.block_pos - 1;
        if block_len == 0 {
            // an empty block would read as the terminator
            self.out.pop();
        } else {
            self.out[self.block_pos] = block_len as u8;
        }
        self.out.push(BLOCK_TERMINATOR);
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    /// Strip the code size byte and sub-block framing
    fn unframe(block: &[u8]) -> (u8, Vec<u8>) {
        let min = block[0];
        let mut data = Vec::new();
        let mut p = 1;
        loop {
            let n = usize::from(block[p]);
            p += 1;
            if n == 0 {
                break;
            }
            data.extend_from_slice(&block[p..p + n]);
            p += n;
        }
        assert_eq!(p, block.len(), "trailing bytes after the terminator");
        (min, data)
    }

    fn round_trip(indices: &[u8], min_code_size: u8) {
        let mut encoded = Vec::new();
        LzwEncoder::new().encode(indices, min_code_size, &mut encoded);
        let (min, mut data) = unframe(&encoded);
        assert_eq!(min, min_code_size);
        let data_len = data.len();
        data.extend_from_slice(&[0; 8]);
        let mut out = vec![0; indices.len() + OUTPUT_SLACK];
        let (written, end) =
            LzwDecoder::new().decode(min, &data, data_len, &mut out, indices.len());
        assert_eq!(written, indices.len());
        assert_eq!(end, LzwEnd::Complete);
        assert_eq!(&out[..indices.len()], indices);
    }

    fn xorshift(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    #[test]
    fn round_trips_random_data_for_every_code_size() {
        let mut state = 0x1234_5678_9ABC_DEF0;
        for min_code_size in 2..=8_u8 {
            for &len in &[0_usize, 1, 2, 3, 255, 256, 4096, 70_000] {
                let max = 1_u64 << min_code_size;
                let data: Vec<u8> = (0..len)
                    .map(|_| (xorshift(&mut state) % max) as u8)
                    .collect();
                round_trip(&data, min_code_size);
            }
        }
    }

    #[test]
    fn round_trips_runs_and_repeats() {
        // long runs exercise the code == next case and full dictionaries
        let mut data = vec![0_u8; 200_000];
        for (i, v) in data.iter_mut().enumerate() {
            *v = ((i / 977) % 3) as u8;
        }
        round_trip(&data, 2);
        let pattern: Vec<u8> = (0..300_000_u64).map(|i| ((i * i) >> 7) as u8).collect();
        round_trip(&pattern, 8);
    }

    #[test]
    fn truncated_data_stops_cleanly() {
        let data: Vec<u8> = (0..5000).map(|i| (i % 7) as u8).collect();
        let mut encoded = Vec::new();
        LzwEncoder::new().encode(&data, 3, &mut encoded);
        let (min, full) = unframe(&encoded);
        for cut in [0, 1, 5, full.len() / 2] {
            let mut part = full[..cut].to_vec();
            part.extend_from_slice(&[0; 8]);
            let mut out = vec![0; data.len() + OUTPUT_SLACK];
            let (written, end) = LzwDecoder::new().decode(min, &part, cut, &mut out, data.len());
            assert_eq!(end, LzwEnd::OutOfData);
            assert!(written < data.len());
            assert_eq!(&out[..written], &data[..written]);
        }
    }
}
