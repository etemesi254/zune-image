/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! The CCITT fax compressions: modified Huffman, Group 3 and Group 4.
//!
//! A row is described by where its color changes, starting from white. One
//! dimensional rows give the lengths of the runs, two dimensional ones give
//! changes relative to the row above.

use alloc::vec;
use alloc::vec::Vec;

use super::Stop;

/// Codes for white runs as `(length, bits)`: 0 to 63 pixels, then multiples of
/// 64 up to 1728
const WHITE_CODES: [(u8, u16); 91] = [
    (8, 0x35),
    (6, 0x07),
    (4, 0x07),
    (4, 0x08),
    (4, 0x0B),
    (4, 0x0C),
    (4, 0x0E),
    (4, 0x0F),
    (5, 0x13),
    (5, 0x14),
    (5, 0x07),
    (5, 0x08),
    (6, 0x08),
    (6, 0x03),
    (6, 0x34),
    (6, 0x35),
    (6, 0x2A),
    (6, 0x2B),
    (7, 0x27),
    (7, 0x0C),
    (7, 0x08),
    (7, 0x17),
    (7, 0x03),
    (7, 0x04),
    (7, 0x28),
    (7, 0x2B),
    (7, 0x13),
    (7, 0x24),
    (7, 0x18),
    (8, 0x02),
    (8, 0x03),
    (8, 0x1A),
    (8, 0x1B),
    (8, 0x12),
    (8, 0x13),
    (8, 0x14),
    (8, 0x15),
    (8, 0x16),
    (8, 0x17),
    (8, 0x28),
    (8, 0x29),
    (8, 0x2A),
    (8, 0x2B),
    (8, 0x2C),
    (8, 0x2D),
    (8, 0x04),
    (8, 0x05),
    (8, 0x0A),
    (8, 0x0B),
    (8, 0x52),
    (8, 0x53),
    (8, 0x54),
    (8, 0x55),
    (8, 0x24),
    (8, 0x25),
    (8, 0x58),
    (8, 0x59),
    (8, 0x5A),
    (8, 0x5B),
    (8, 0x4A),
    (8, 0x4B),
    (8, 0x32),
    (8, 0x33),
    (8, 0x34),
    (5, 0x1B),
    (5, 0x12),
    (6, 0x17),
    (7, 0x37),
    (8, 0x36),
    (8, 0x37),
    (8, 0x64),
    (8, 0x65),
    (8, 0x68),
    (8, 0x67),
    (9, 0xCC),
    (9, 0xCD),
    (9, 0xD2),
    (9, 0xD3),
    (9, 0xD4),
    (9, 0xD5),
    (9, 0xD6),
    (9, 0xD7),
    (9, 0xD8),
    (9, 0xD9),
    (9, 0xDA),
    (9, 0xDB),
    (9, 0x98),
    (9, 0x99),
    (9, 0x9A),
    (6, 0x18),
    (9, 0x9B),
];
/// The same for black runs
const BLACK_CODES: [(u8, u16); 91] = [
    (10, 0x37),
    (3, 0x02),
    (2, 0x03),
    (2, 0x02),
    (3, 0x03),
    (4, 0x03),
    (4, 0x02),
    (5, 0x03),
    (6, 0x05),
    (6, 0x04),
    (7, 0x04),
    (7, 0x05),
    (7, 0x07),
    (8, 0x04),
    (8, 0x07),
    (9, 0x18),
    (10, 0x17),
    (10, 0x18),
    (10, 0x08),
    (11, 0x67),
    (11, 0x68),
    (11, 0x6C),
    (11, 0x37),
    (11, 0x28),
    (11, 0x17),
    (11, 0x18),
    (12, 0xCA),
    (12, 0xCB),
    (12, 0xCC),
    (12, 0xCD),
    (12, 0x68),
    (12, 0x69),
    (12, 0x6A),
    (12, 0x6B),
    (12, 0xD2),
    (12, 0xD3),
    (12, 0xD4),
    (12, 0xD5),
    (12, 0xD6),
    (12, 0xD7),
    (12, 0x6C),
    (12, 0x6D),
    (12, 0xDA),
    (12, 0xDB),
    (12, 0x54),
    (12, 0x55),
    (12, 0x56),
    (12, 0x57),
    (12, 0x64),
    (12, 0x65),
    (12, 0x52),
    (12, 0x53),
    (12, 0x24),
    (12, 0x37),
    (12, 0x38),
    (12, 0x27),
    (12, 0x28),
    (12, 0x58),
    (12, 0x59),
    (12, 0x2B),
    (12, 0x2C),
    (12, 0x5A),
    (12, 0x66),
    (12, 0x67),
    (10, 0x0F),
    (12, 0xC8),
    (12, 0xC9),
    (12, 0x5B),
    (12, 0x33),
    (12, 0x34),
    (12, 0x35),
    (13, 0x6C),
    (13, 0x6D),
    (13, 0x4A),
    (13, 0x4B),
    (13, 0x4C),
    (13, 0x4D),
    (13, 0x72),
    (13, 0x73),
    (13, 0x74),
    (13, 0x75),
    (13, 0x76),
    (13, 0x77),
    (13, 0x52),
    (13, 0x53),
    (13, 0x54),
    (13, 0x55),
    (13, 0x5A),
    (13, 0x5B),
    (13, 0x64),
    (13, 0x65),
];
/// Codes for runs of both colors, multiples of 64 from 1792 to 2560
const LONG_CODES: [(u8, u16); 13] = [
    (11, 0x08),
    (11, 0x0C),
    (11, 0x0D),
    (12, 0x12),
    (12, 0x13),
    (12, 0x14),
    (12, 0x15),
    (12, 0x16),
    (12, 0x17),
    (12, 0x1C),
    (12, 0x1D),
    (12, 0x1E),
    (12, 0x1F),
];

/// The longest run code has 13 bits
const RUN_BITS: u32 = 13;
/// An end of line code is at least this many zeros and a one
const EOL_ZEROS: u32 = 11;

/// Which of the compressions, and its options
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum FaxKind {
    /// One dimensional rows that start on a multiple of this many bits
    Aligned(usize),
    /// Group 3. `two_dimensional`: a bit after each end of line code says
    /// which kind of row follows
    Group3 { two_dimensional: bool },
    /// Group 4, two dimensional rows without end of line codes
    Group4,
}

/// Why a row could not be decoded
enum RowError {
    EndOfData,
    Corrupt(&'static str),
}

/// Reads bits, highest first. Reading past the end gives zeros.
struct BitReader<'a> {
    data: &'a [u8],
    /// in bits
    position: usize,
}

impl BitReader<'_> {
    /// The next `count` bits, at most 25, without moving past them
    #[inline(always)]
    fn peek(&self, count: u32) -> u32 {
        let byte = self.position / 8;
        let word = match self.data.get(byte..byte + 4) {
            Some(word) => u32::from_be_bytes(word.try_into().unwrap()),
            None => {
                let mut word = [0; 4];
                let rest = self.data.get(byte..).unwrap_or(&[]);
                word[..rest.len()].copy_from_slice(rest);
                u32::from_be_bytes(word)
            }
        };
        (word << (self.position % 8)) >> (32 - count)
    }

    fn at_end(&self) -> bool {
        self.position >= self.data.len() * 8
    }

    /// Skip an end of line code and the fill before it, if one comes next
    fn skip_end_of_line(&mut self) -> bool {
        let start = self.position;
        let mut zeros = 0;
        while !self.at_end() {
            if self.peek(8) == 0 {
                zeros += 8;
                self.position += 8;
            } else if self.peek(1) == 0 {
                zeros += 1;
                self.position += 1;
            } else {
                break;
            }
        }
        if zeros >= EOL_ZEROS && !self.at_end() {
            self.position += 1;
            return true;
        }
        self.position = start;
        false
    }

    /// Move to just before the next end of line code
    fn find_end_of_line(&mut self) -> bool {
        while !self.at_end() {
            if self.peek(EOL_ZEROS) == 0 {
                return true;
            }
            self.position += 1;
        }
        false
    }
}

/// Fax decoder, reusable across strips
pub(crate) struct FaxDecoder {
    /// For every 13 bits that can come next the run and the length of its
    /// code, as `run << 4 | length`, 0 for invalid codes. White, then black.
    runs: [Vec<u16>; 2],
    /// Where the color changes in the row above, starting with the first black
    /// pixel
    above: Vec<u32>,
    /// The same for the current row
    current: Vec<u32>,
}

impl FaxDecoder {
    pub fn new() -> FaxDecoder {
        let table = |codes: &[(u8, u16)]| {
            let mut table = vec![0_u16; 1 << RUN_BITS];
            let runs = (0..64).chain((1..).map(|i| i * 64));
            let long_runs = (28..).map(|i| i * 64);
            let codes = codes.iter().zip(runs);
            for (&(length, code), run) in codes.chain(LONG_CODES.iter().zip(long_runs)) {
                let free = RUN_BITS - u32::from(length);
                let first = usize::from(code) << free;
                table[first..first + (1 << free)].fill(run << 4 | u16::from(length));
            }
            table
        };
        FaxDecoder {
            runs: [table(&WHITE_CODES), table(&BLACK_CODES)],
            above: Vec::new(),
            current: Vec::new(),
        }
    }

    /// Decode rows of `width` pixels into `out`, one bit per pixel with black
    /// as 1. Returns how many bytes were written and why decoding stopped.
    ///
    /// Damaged Group 3 rows are skipped up to the next end of line code.
    pub fn decode(
        &mut self, kind: FaxKind, data: &[u8], width: usize, out: &mut [u8],
    ) -> (usize, Stop) {
        let row_bytes = width.div_ceil(8);
        let mut reader = BitReader { data, position: 0 };
        let mut written = 0;
        let mut result = Stop::Full;
        self.above.clear();

        for row in out.chunks_exact_mut(row_bytes) {
            let decoded = self.decode_row(kind, &mut reader, width as u32);
            written += row_bytes;
            match decoded {
                Ok(()) => {}
                Err(RowError::EndOfData) => {
                    return (written - row_bytes, Stop::EndOfData);
                }
                Err(RowError::Corrupt(reason)) => {
                    result = Stop::Corrupt(reason);
                    let recovers = matches!(kind, FaxKind::Group3 { .. });
                    if !recovers || !reader.find_end_of_line() {
                        return (written - row_bytes, result);
                    }
                    // a blank row takes the place of the damaged one
                    row.fill(0);
                    continue;
                }
            }
            row.fill(0);
            for run in self.current.chunks(2) {
                let end = run.get(1).map_or(width, |&end| end as usize);
                fill_black(row, run[0] as usize, end.min(width));
            }
            core::mem::swap(&mut self.above, &mut self.current);
        }
        (written, result)
    }

    /// Decode one row into `self.current`
    fn decode_row(
        &mut self, kind: FaxKind, reader: &mut BitReader, width: u32,
    ) -> Result<(), RowError> {
        self.current.clear();
        match kind {
            FaxKind::Aligned(bits) => {
                reader.position = reader.position.next_multiple_of(bits);
                self.one_dimensional(reader, width)
            }
            FaxKind::Group3 { two_dimensional } => {
                if reader.skip_end_of_line() {
                    let one = !two_dimensional || reader.peek(1) == 1;
                    reader.position += usize::from(two_dimensional);
                    // two in a row end the page
                    if reader.peek(EOL_ZEROS) == 0 && reader.skip_end_of_line() {
                        return Err(RowError::EndOfData);
                    }
                    if !one {
                        return self.two_dimensional(reader, width);
                    }
                }
                self.one_dimensional(reader, width)
            }
            FaxKind::Group4 => self.two_dimensional(reader, width),
        }
    }

    /// The length of the next run, `color` 0 for white and 1 for black
    #[inline(always)]
    fn run(&self, reader: &mut BitReader, color: usize) -> Result<u32, RowError> {
        let mut total = 0_u32;
        loop {
            let entry = self.runs[color][reader.peek(RUN_BITS) as usize];
            if entry == 0 {
                return Err(if reader.at_end() {
                    RowError::EndOfData
                } else {
                    RowError::Corrupt("invalid run in fax data")
                });
            }
            reader.position += usize::from(entry & 15);
            let run = u32::from(entry >> 4);
            total = total.saturating_add(run);
            // longer runs are followed by what is missing to the full length
            if run < 64 {
                return Ok(total);
            }
        }
    }

    fn one_dimensional(&mut self, reader: &mut BitReader, width: u32) -> Result<(), RowError> {
        let mut position = 0;
        let mut color = 0;
        while position < width {
            position = self.run(reader, color)?.saturating_add(position).min(width);
            self.current.push(position);
            color ^= 1;
        }
        Ok(())
    }

    fn two_dimensional(&mut self, reader: &mut BitReader, width: u32) -> Result<(), RowError> {
        // past the last change there are more at the end of the row
        self.above.extend([width; 4]);
        let mut color = 0;
        // Decoded up to here. `started` is false while that is just before the
        // first pixel, where a change in the row above on that pixel counts
        let mut position = 0;
        let mut started = false;
        // index of the first change above to the other color after `position`
        let mut above = 0;

        while position < width {
            while self.above[above] < width
                && (self.above[above] < position || (started && self.above[above] == position))
            {
                above += 2;
            }
            let bits = reader.peek(7);
            // the change is this far from the one above, plus 3
            let (length, offset) = match bits {
                0b100_0000.. => (1, 3),
                0b011_0000.. => (3, 4),
                0b010_0000.. => (3, 2),
                0b001_0000.. => {
                    // two runs follow
                    reader.position += 3;
                    for color in [color, color ^ 1] {
                        position = self.run(reader, color)?.saturating_add(position).min(width);
                        self.current.push(position);
                    }
                    started = true;
                    continue;
                }
                0b000_1000.. => {
                    // no change until after the next two above
                    reader.position += 4;
                    position = self.above[above + 1];
                    started = true;
                    continue;
                }
                0b000_0110.. => (6, 5),
                0b000_0100.. => (6, 1),
                0b000_0011 => (7, 6),
                0b000_0010 => (7, 0),
                0b000_0001 => return Err(RowError::Corrupt("fax extensions are not supported")),
                // the end of the data
                _ => return Err(RowError::EndOfData),
            };
            reader.position += length;
            let change = (self.above[above] + offset).saturating_sub(3).min(width);
            if change < position {
                return Err(RowError::Corrupt("a fax row goes backwards"));
            }
            position = change;
            started = true;
            self.current.push(position);
            color ^= 1;
            // the wanted change is of the other kind now, and can be the one
            // before the last one used
            above = if above > 0 { above - 1 } else { 1 };
        }
        Ok(())
    }
}

/// Set the bits from `start` up to `end`
fn fill_black(row: &mut [u8], start: usize, end: usize) {
    if start >= end {
        return;
    }
    let first_mask = 0xFF >> (start % 8);
    let last_mask = !(0xFF_u16 >> (end % 8)) as u8;
    let (first, last) = (start / 8, end / 8);
    if first == last {
        row[first] |= first_mask & last_mask;
        return;
    }
    row[first] |= first_mask;
    row[first + 1..last].fill(0xFF);
    if last_mask != 0 {
        row[last] |= last_mask;
    }
}

#[cfg(test)]
mod tests {
    use super::fill_black;

    #[test]
    fn black_runs_set_their_bits() {
        for start in 0..40 {
            for end in start..=40 {
                let mut row = [0_u8; 5];
                fill_black(&mut row, start, end);
                for bit in 0..40 {
                    let set = row[bit / 8] & (0x80 >> (bit % 8)) != 0;
                    assert_eq!(set, (start..end).contains(&bit), "{start}..{end} {bit}");
                }
            }
        }
    }
}
