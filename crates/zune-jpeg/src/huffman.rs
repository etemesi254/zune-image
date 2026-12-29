/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! This file contains a single struct `HuffmanTable` that
//! stores Huffman tables needed during `BitStream` decoding.
#![allow(clippy::similar_names, clippy::module_name_repetitions)]

use alloc::string::ToString;

use crate::errors::DecodeErrors;

/// Determines how many bits of lookahead we have for our bitstream decoder.
pub const HUFF_LOOKAHEAD: u8 = 10;

/// A struct which contains necessary tables for decoding a JPEG
/// huffman encoded bitstream
#[derive(Clone)]
pub struct HuffmanTable {
    // element `[0]` of each array is unused
    /// largest code of length k
    pub(crate) maxcode: [i32; 18],
    /// offset for codes of length k
    /// Answers the question, where do code-lengths of length k end
    /// Element 0 is unused
    pub(crate) offset:  [i32; 18],
    /// lookup table for fast decoding
    ///
    /// top  bits above HUFF_LOOKAHEAD contain the code length.
    ///
    /// Lower (8) bits contain the symbol in order of increasing code length.
    pub(crate) lookup:  [i32; 1 << HUFF_LOOKAHEAD],

    /// A table which can be used to decode small AC coefficients and
    /// do an equivalent of receive_extend
    pub(crate) ac_lookup: Option<[i16; 1 << HUFF_LOOKAHEAD]>,

    /// Directly represent contents of a JPEG DHT marker
    ///
    /// \# number of symbols with codes of length `k` bits
    // bits[0] is unused
    /// Symbols in order of increasing code length
    pub(crate) values: [u8; 256]
}

impl HuffmanTable {
    pub fn new(
        codes: &[u8; 17], values: [u8; 256], is_dc: bool, is_progressive: bool
    ) -> Result<HuffmanTable, DecodeErrors> {
        Self::new_with_dc_symbol_limit(codes, values, is_dc, is_progressive, 15)
    }

    pub(crate) fn new_lossless(
        codes: &[u8; 17], values: [u8; 256]
    ) -> Result<HuffmanTable, DecodeErrors> {
        Self::new_with_dc_symbol_limit(codes, values, true, false, 16)
    }

    pub(crate) fn validate_dc_symbol_limit(&self, limit: u8) -> Result<(), DecodeErrors> {
        if self.values.iter().any(|&symbol| symbol > limit) {
            return Err(DecodeErrors::HuffmanDecode("Bad Huffman Table".to_string()));
        }
        Ok(())
    }

    fn new_with_dc_symbol_limit(
        codes: &[u8; 17], values: [u8; 256], is_dc: bool, is_progressive: bool,
        dc_symbol_limit: u8
    ) -> Result<HuffmanTable, DecodeErrors> {
        let too_long_code = (i32::from(HUFF_LOOKAHEAD) + 1) << HUFF_LOOKAHEAD;
        let mut p = HuffmanTable {
            maxcode: [0; 18],
            offset: [0; 18],
            lookup: [too_long_code; 1 << HUFF_LOOKAHEAD],
            values,
            ac_lookup: None
        };

        p.make_derived_table(is_dc, is_progressive, codes, dc_symbol_limit)?;

        Ok(p)
    }

    /// Create a new huffman tables with values that aren't fixed
    /// used by fill_mjpeg_tables
    pub fn new_unfilled(
        codes: &[u8; 17], values: &[u8], is_dc: bool, is_progressive: bool
    ) -> Result<HuffmanTable, DecodeErrors> {
        let mut buf = [0; 256];
        buf[..values.len()].copy_from_slice(values);
        HuffmanTable::new(codes, buf, is_dc, is_progressive)
    }

    /// Compute derived values for a Huffman table
    ///
    /// This routine performs some validation checks on the table
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        clippy::too_many_lines,
        clippy::needless_range_loop,
        clippy::explicit_counter_loop,
    )]
    fn make_derived_table(
        &mut self, is_dc: bool, _is_progressive: bool, bits: &[u8; 17], dc_symbol_limit: u8
    ) -> Result<(), DecodeErrors> {
        // build a list of code size
        let mut huff_size = [0; 257];
        // Huffman code lengths
        let mut huff_code: [u32; 257] = [0; 257];
        // figure C.1 make table of Huffman code length for each symbol
        let mut p = 0;

        for l in 1..=16 {
            let mut i = i32::from(bits[l]);
            // table overrun is checked before ,so we dont need to check
            while i != 0 {
                huff_size[p] = l as u8;
                p += 1;
                i -= 1;
            }
        }

        huff_size[p] = 0;

        let num_symbols = p;
        // Generate the codes themselves
        // We also validate that the counts represent a legal Huffman code tree
        let mut code = 0;
        let mut si = i32::from(huff_size[0]);

        p = 0;

        while huff_size[p] != 0 {
            while i32::from(huff_size[p]) == si {
                huff_code[p] = code;
                code += 1;
                p += 1;
            }
            // maximum code of length si, pre-shifted by 16-k bits
            self.maxcode[si as usize] = (code << (16 - si)) as i32;
            // code is now 1 more than the last code used for code-length si; but
            // it must still fit in si bits, since no code is allowed to be all ones.
            if (code as i32) >= (1 << si) {
                return Err(DecodeErrors::HuffmanDecode("Bad Huffman Table".to_string()));
            }

            code <<= 1;
            si += 1;
        }

        // Figure F.15 generate decoding tables for bit-sequential decoding
        p = 0;

        for l in 0..=16 {
            if bits[l] == 0 {
                // -1 if no codes of this length
                self.maxcode[l] = -1;
            } else {
                // offset[l]=codes[index of 1st symbol of code length l
                // minus minimum code of length l]
                self.offset[l] = (p as i32) - (huff_code[p]) as i32;
                p += usize::from(bits[l]);
            }
        }

        self.offset[17] = 0;
        // we ensure that decode terminates
        self.maxcode[17] = 0x000F_FFFF;

        /*
         * Compute lookahead tables to speed up decoding.
         * First we set all the table entries to 0(left justified), indicating "too long";
         * (Note too long was set during initialization)
         * then we iterate through the Huffman codes that are short enough and
         * fill in all the entries that correspond to bit sequences starting
         * with that code.
         */

        p = 0;

        for l in 1..=HUFF_LOOKAHEAD {
            for _ in 1..=i32::from(bits[usize::from(l)]) {
                // l -> Current code length,
                // p => Its index in self.code and self.values
                // Generate left justified code followed by all possible bit sequences
                let look_bits = (huff_code[p] as usize) << (HUFF_LOOKAHEAD - l);
                let entry = (i32::from(l) << HUFF_LOOKAHEAD) | i32::from(self.values[p]);

                self.lookup[look_bits..look_bits + (1 << (HUFF_LOOKAHEAD - l))].fill(entry);

                p += 1;
            }
        }
        // build an ac table that does an equivalent of decode and receive_extend
        if !is_dc {
            // One entry decodes both the magnitude and the value of a small AC coefficient.
            // All entries that start with the same code and the same magnitude bits hold the
            // same value, so each (symbol, magnitude bits) pair is one fill.
            let mut fast_ac = [0_i16; 1 << HUFF_LOOKAHEAD];

            for i in 0..num_symbols {
                // code length of this symbol
                let len = huff_size[i];

                if len > HUFF_LOOKAHEAD {
                    // lengths never decrease
                    break;
                }
                let rs = self.values[i];
                // run length in the upper 4 bits, number of magnitude bits in the lower 4
                let run = i16::from(rs >> 4);
                let mag_bits = rs & 15;
                let total = len + mag_bits;

                if mag_bits == 0 || total > HUFF_LOOKAHEAD {
                    continue;
                }
                let base = (huff_code[i] as usize) << (HUFF_LOOKAHEAD - len);
                // number of entries that share one value of the magnitude bits
                let repeat = 1_usize << (HUFF_LOOKAHEAD - total);
                let m = 1_i16 << (mag_bits - 1);

                for v in 0..(1_i16 << mag_bits) {
                    // receive_extend
                    let k = if v < m { v + (!0_i16 << mag_bits) + 1 } else { v };

                    // if result is small enough fit into fast ac table
                    if (-128..=127).contains(&k) {
                        let at = base + (v as usize) * repeat;

                        fast_ac[at..at + repeat].fill((k << 8) + (run << 4) + i16::from(total));
                    }
                }
            }
            self.ac_lookup = Some(fast_ac);
        }

        // Validate symbols as being reasonable
        // For AC tables, we make no check, but accept all byte values 0..255
        // For DC tables, we require symbols to be in range 0..15
        if is_dc {
            for i in 0..num_symbols {
                let sym = self.values[i];

                if sym > dc_symbol_limit {
                    return Err(DecodeErrors::HuffmanDecode("Bad Huffman Table".to_string()));
                }
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{HuffmanTable, HUFF_LOOKAHEAD};

    #[test]
    fn lookup_tables_match_decoding_bit_by_bit() {
        // Code counts for lengths 1 to 16: the luminance AC table of T.81 Annex K, one code of
        // each length, and 256 symbols with codes of 8 and 9 bits.
        let mut dense = [0; 17];
        dense[8] = 255;
        dense[9] = 1;
        let counts = [
            [0, 0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125],
            [0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
            dense
        ];
        // Every run and size appears early, with a short code.
        let mut values = [0; 256];
        for (value, index) in values.iter_mut().zip(0_u8..=255) {
            *value = index.wrapping_mul(37).wrapping_add(1);
        }
        for codes in counts {
            let table = HuffmanTable::new(&codes, values, false, false).unwrap();
            let fast_ac = table.ac_lookup.unwrap();

            for (bits, (&entry, &fast)) in table.lookup.iter().zip(&fast_ac).enumerate() {
                let take = |start: u8, len: u8| {
                    (bits as i32 >> (HUFF_LOOKAHEAD - start - len)) & ((1 << len) - 1)
                };
                // Figure F.16: read one more bit until the code is in the range of its length.
                let (mut first_code, mut index) = (0, 0);
                let mut expected = (i32::from(HUFF_LOOKAHEAD) + 1) << HUFF_LOOKAHEAD;
                let mut expected_fast = 0;
                for len in 1..=HUFF_LOOKAHEAD {
                    let count = i32::from(codes[usize::from(len)]);
                    let code = take(0, len) - first_code;
                    if code < count {
                        let symbol = values[(index + code) as usize];
                        let (run, size) = (i32::from(symbol >> 4), symbol & 15);
                        expected = (i32::from(len) << HUFF_LOOKAHEAD) | i32::from(symbol);
                        if size != 0 && len + size <= HUFF_LOOKAHEAD {
                            let mut value = take(len, size);
                            if value < 1 << (size - 1) {
                                value -= (1 << size) - 1;
                            }
                            if (-128..=127).contains(&value) {
                                expected_fast = (value << 8) + (run << 4) + i32::from(len + size);
                            }
                        }
                        break;
                    }
                    index += count;
                    first_code = (first_code + count) << 1;
                }
                assert_eq!(entry, expected, "{bits:010b}");
                assert_eq!(i32::from(fast), expected_fast, "{bits:010b}");
            }
        }
    }
}
