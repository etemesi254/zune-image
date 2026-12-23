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
use core::ops::Range;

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

/// Bits read from the data that are not part of a code yet, and where in the
/// data the next ones are
#[derive(Copy, Clone)]
struct BitBuffer {
    buffer: u64,
    available: u32,
    position: usize,
}

/// Reads codes of changing size
trait CodeReader {
    /// How many codes before the table needs longer codes the size changes
    const EARLY_CHANGE: u32;
    /// The next code, `None` at the end of the data. The bits of a code that is
    /// cut off there stay in `reader`, for when there is more data
    fn next(reader: &mut BitBuffer, data: &[u8], bits: u32) -> Option<u32>;
}

/// Highest bit first
struct MsbReader;

impl CodeReader for MsbReader {
    const EARLY_CHANGE: u32 = 1;

    #[inline(always)]
    fn next(reader: &mut BitBuffer, data: &[u8], bits: u32) -> Option<u32> {
        if reader.available < bits {
            if let Some(word) = data.get(reader.position..reader.position + 4) {
                let word = u32::from_be_bytes(word.try_into().unwrap());
                reader.buffer |= u64::from(word) << (32 - reader.available);
                reader.available += 32;
                reader.position += 4;
            } else {
                while reader.available < bits {
                    let byte = *data.get(reader.position)?;
                    reader.buffer |= u64::from(byte) << (56 - reader.available);
                    reader.available += 8;
                    reader.position += 1;
                }
            }
        }
        let code = (reader.buffer >> (64 - bits)) as u32;
        reader.buffer <<= bits;
        reader.available -= bits;
        Some(code)
    }
}

/// Lowest bit first, as written before TIFF 6.0
struct LsbReader;

impl CodeReader for LsbReader {
    const EARLY_CHANGE: u32 = 0;

    fn next(reader: &mut BitBuffer, data: &[u8], bits: u32) -> Option<u32> {
        while reader.available < bits {
            let byte = *data.get(reader.position)?;
            reader.buffer |= u64::from(byte) << reader.available;
            reader.available += 8;
            reader.position += 1;
        }
        let code = (reader.buffer & ((1 << bits) - 1)) as u32;
        reader.buffer >>= bits;
        reader.available -= bits;
        Some(code)
    }
}

/// Where in a strip the decoder is
#[derive(Copy, Clone)]
struct Progress {
    reader: BitBuffer,
    /// Bits of the next code
    bits: u32,
    /// The code that the next string gets
    next: u32,
    /// Where the string of the previous code starts in the output
    previous: usize,
    /// Where the next string goes in the output
    position: usize,
    /// Where the output since the last clear code starts, and so the first
    /// string of the table
    cleared: usize,
}

impl Progress {
    const START: Progress = Progress {
        reader: BitBuffer {
            buffer: 0,
            available: 0,
            position: 0,
        },
        bits: MIN_CODE_BITS,
        next: FIRST_FREE,
        previous: NONE,
        position: 0,
        cleared: 0,
    };
}

/// LZW decoder, reusable across strips
pub(crate) struct LzwDecoder {
    /// Where each code's string starts in the output
    start: Vec<u32>,
    /// The length of each code's string
    length: Vec<u32>,
    /// The codes of the strip have the lowest bit first, see [`is_old`]
    old: bool,
    progress: Progress,
}

impl LzwDecoder {
    /// No string is longer than this. Each is one byte longer than an earlier
    /// one at most, and the table has fewer than this many
    pub const MAX_STRING: usize = MAX_CODES;

    pub fn new() -> LzwDecoder {
        LzwDecoder {
            start: vec![0; MAX_CODES],
            length: vec![0; MAX_CODES],
            old: false,
            progress: Progress::START,
        }
    }

    /// Decode `data` until `out` is full. Returns how much was written and why
    /// decoding stopped.
    pub fn decode(&mut self, data: &[u8], out: &mut [u8]) -> (usize, Stop) {
        if out.len() > u32::MAX as usize {
            return (0, Stop::Corrupt("an LZW strip is larger than 4 GB"));
        }
        self.restart(data);
        let stop = self.decode_part(data, out, out.len(), false);
        (self.position().min(out.len()), stop.unwrap_or(Stop::EndOfData))
    }

    /// Begin a new strip, which starts with `data`
    pub fn restart(&mut self, data: &[u8]) {
        self.old = is_old(data);
        self.progress = Progress::START;
    }

    /// Where the next string goes in the output
    pub fn position(&self) -> usize {
        self.progress.position
    }

    /// Go on with a strip until the output is `until` bytes long or longer.
    ///
    /// `data` is the part of the strip that follows the one before, or the same
    /// part if that was not used up. `out` has what later strings copy, see
    /// [`move_strings`](Self::move_strings). It needs
    /// [`MAX_STRING`](Self::MAX_STRING) bytes after `until`, or the last string
    /// is cut off at its end.
    ///
    /// With `pause_at_clear`, a clear code stops decoding like a full output, see
    /// [`is_cleared`](Self::is_cleared).
    ///
    /// Returns why decoding stopped, `None` if `data` is used up.
    pub fn decode_part(
        &mut self, data: &[u8], out: &mut [u8], until: usize, pause_at_clear: bool,
    ) -> Option<Stop> {
        if self.old {
            self.decode_with::<LsbReader>(data, out, until, pause_at_clear)
        } else {
            self.decode_with::<MsbReader>(data, out, until, pause_at_clear)
        }
    }

    /// Whether the table is empty and there is no previous string, so that the
    /// next strings copy nothing from the output there is
    pub fn is_cleared(&self) -> bool {
        let progress = &self.progress;
        progress.next == FIRST_FREE
            && progress.previous == NONE
            && progress.cleared == progress.position
    }

    /// Put the next string at `position` of another output. The decoder must be
    /// [cleared](Self::is_cleared)
    pub fn move_to(&mut self, position: usize) {
        debug_assert!(self.is_cleared());
        self.progress.position = position;
        self.progress.cleared = position;
    }

    /// The next part of the data is a new slice
    pub fn next_data(&mut self) {
        self.progress.reader.position = 0;
    }

    /// The part of the output that has all strings of the table, and the
    /// previous one if the next string of the table starts with it.
    ///
    /// It has at most 7.4 MB: that is what the codes until the table is full
    /// stand for, if each is one byte longer than the one before.
    fn strings(&self) -> Range<usize> {
        let end = if self.progress.next as usize == MAX_CODES {
            // a full table takes no more strings
            (self.start[MAX_CODES - 1] + self.length[MAX_CODES - 1]) as usize
        } else {
            self.progress.position
        };
        self.progress.cleared..end
    }

    /// Returns the [`strings`](Self::strings), which the caller moves to the
    /// start of the output. The next string goes right after them
    pub fn move_strings(&mut self) -> Range<usize> {
        let strings = self.strings();
        let Range { start: moved, end } = strings;
        let progress = &mut self.progress;
        for start in &mut self.start[FIRST_FREE as usize..progress.next as usize] {
            *start -= moved as u32;
        }
        if progress.next as usize == MAX_CODES {
            // only a string of the table would start there
            progress.previous = NONE;
        } else if progress.previous != NONE {
            progress.previous -= moved;
        }
        progress.position = end - moved;
        progress.cleared = 0;
        strings
    }

    fn decode_with<R: CodeReader>(
        &mut self, data: &[u8], out: &mut [u8], until: usize, pause_at_clear: bool,
    ) -> Option<Stop> {
        let start: &mut [u32; MAX_CODES] = self.start.as_mut_slice().try_into().unwrap();
        let length: &mut [u32; MAX_CODES] = self.length.as_mut_slice().try_into().unwrap();

        let Progress {
            mut reader,
            mut bits,
            mut next,
            mut previous,
            mut position,
            mut cleared,
        } = self.progress;

        let stop = loop {
            if position >= until {
                break Some(Stop::Full);
            }
            let Some(code) = R::next(&mut reader, data, bits) else {
                break None;
            };
            let this = position;

            if code < CLEAR {
                out[position] = code as u8;
                position += 1;
            } else if code == CLEAR {
                bits = MIN_CODE_BITS;
                next = FIRST_FREE;
                previous = NONE;
                cleared = position;
                if pause_at_clear {
                    break Some(Stop::Full);
                }
                continue;
            } else if code == END {
                break Some(Stop::EndOfData);
            } else {
                let (from, len) = if code < next {
                    let code = code as usize % MAX_CODES;
                    (start[code] as usize, length[code] as usize)
                } else if code == next && previous != NONE {
                    // the previous string and its own first byte, which is the
                    // first byte written now
                    (previous, this - previous + 1)
                } else {
                    break Some(Stop::Corrupt("an LZW code is not in the table"));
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
        };
        self.progress = Progress {
            reader,
            bits,
            next,
            previous,
            position,
            cleared,
        };
        stop
    }
}

/// Whether the strip that starts with `data` has the lowest bit first, as
/// written before TIFF 6.0.
///
/// Streams start with a clear code, 256 in 9 bits. With the highest bit first
/// that is the byte 0x80, in the old order 0x00 and an odd byte. Nothing else
/// tells the two apart, libtiff looks at this as well
fn is_old(data: &[u8]) -> bool {
    matches!(data, [0, second, ..] if second & 1 == 1)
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

    use super::{
        LzwDecoder, LzwEncoder, MsbWriter, CLEAR, FIRST_FREE, MAX_CODES, MAX_CODE_BITS,
        MIN_CODE_BITS,
    };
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

    /// Codes of 9 bits or more, the highest bit first
    fn write_codes(codes: impl Iterator<Item = u32>, data: &mut Vec<u8>) {
        let mut writer = MsbWriter {
            out: data,
            buffer: 0,
            used: 0,
        };
        let mut bits = MIN_CODE_BITS;
        let mut next = FIRST_FREE - 1;
        for code in codes {
            writer.write(code, bits);
            if code == CLEAR {
                bits = MIN_CODE_BITS;
                next = FIRST_FREE - 1;
            } else if (next as usize) < MAX_CODES {
                next += 1;
                if next + 1 >= (1 << bits) && bits < MAX_CODE_BITS {
                    bits += 1;
                }
            }
        }
        writer.finish();
    }

    /// Decode `data` in parts of `step` bytes, keeping only the strings of the
    /// table in the output between them
    fn decode_in_parts(data: &[u8], size: usize, step: usize) -> Vec<u8> {
        let mut decoder = LzwDecoder::new();
        decoder.restart(data);
        let mut parts = data.chunks(step);
        let mut part = parts.next().unwrap();
        let mut all = Vec::new();
        let mut out = vec![0; 3 * LzwDecoder::MAX_STRING];
        loop {
            let given = decoder.position();
            let until = out.len() - LzwDecoder::MAX_STRING;
            let stop = decoder.decode_part(part, &mut out, until, false);
            all.extend_from_slice(&out[given..decoder.position()]);
            match stop {
                None => match parts.next() {
                    Some(next) => {
                        part = next;
                        decoder.next_data();
                    }
                    None => break,
                },
                Some(Stop::Full) => {
                    let strings = decoder.move_strings();
                    out.copy_within(strings.clone(), 0);
                    let size = 2 * strings.len() + LzwDecoder::MAX_STRING;
                    out.resize(size.max(out.len()), 0);
                }
                Some(_) => break,
            }
        }
        assert!(all.len() >= size);
        all.truncate(size);
        all
    }

    /// The strings of the table stay where the decoder finds them when the
    /// output before and after them is dropped
    #[test]
    fn parts_decode_like_the_whole() {
        let mut state = 1_u32;
        let mut random = move || {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            state >> 16
        };
        let noise: Vec<u8> = (0..200_000).map(|_| (random() / 64) as u8 / 32).collect();
        let mut encoded = Vec::new();
        LzwEncoder::new().encode(&noise, &mut encoded);
        // the longest strings there can be
        let mut same = Vec::new();
        LzwEncoder::new().encode(&vec![7; 9_000_000], &mut same);
        // a table that stays full, with strings from everywhere in it after
        // that, and then a new one
        let mut full = Vec::new();
        let used = (0..60_000).map(|i| match i {
            0 | 50_000 => CLEAR,
            1..4_000 | 50_001.. => random() % 256,
            _ => FIRST_FREE + random() % 3_800,
        });
        write_codes(used, &mut full);
        for data in [&encoded, &same, &full] {
            let mut whole = vec![0; 10_000_000];
            let (written, _) = LzwDecoder::new().decode(data, &mut whole);
            whole.truncate(written);
            for step in [1, 7, 4096, data.len()] {
                assert!(decode_in_parts(data, written, step) == whole, "{step}");
            }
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
