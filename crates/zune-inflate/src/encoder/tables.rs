/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Deflate symbol tables used by the encoder (RFC 1951, section 3.2.5).

/// Number of literal/length symbols, including the two that are never used.
pub const NUM_LITLEN_SYMS: usize = 288;
/// Number of offset symbols, including the two that are never used.
pub const NUM_OFFSET_SYMS: usize = 32;
/// Number of precode (code length code) symbols.
pub const NUM_PRECODE_SYMS: usize = 19;

pub const END_OF_BLOCK: usize = 256;
pub const FIRST_LENGTH_SYM: usize = 257;

pub const MIN_MATCH_LEN: usize = 3;
pub const MAX_MATCH_LEN: usize = 258;
/// The largest distance a match can copy from.
pub const MAX_OFFSET: usize = 32768;

/// Longest codeword allowed for each code.
///
/// The format allows 15 bits for literals and lengths; like libdeflate we stop at
/// 14 so that a length codeword and its extra bits always fit in 19 bits.
pub const MAX_LITLEN_CODEWORD_LEN: u32 = 14;
pub const MAX_OFFSET_CODEWORD_LEN: u32 = 15;
pub const MAX_PRECODE_CODEWORD_LEN: u32 = 7;

/// The order the precode lengths are written in.
pub const PRECODE_LENS_PERMUTATION: [u8; NUM_PRECODE_SYMS] =
    [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Extra bits after each precode symbol.
pub const PRECODE_EXTRA_BITS: [u8; NUM_PRECODE_SYMS] =
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 7];

/// The first length of each length slot (symbol 257 + slot).
pub const LENGTH_SLOT_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258
];
/// Extra bits after each length slot.
pub const LENGTH_EXTRA_BITS: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0
];

/// The first offset of each offset slot.
pub const OFFSET_SLOT_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577
];
/// Extra bits after each offset slot.
pub const OFFSET_EXTRA_BITS: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13
];

/// Length slot of every match length (index = length, 3..=258).
pub static LENGTH_SLOT: [u8; MAX_MATCH_LEN + 1] = make_length_slot_table();

const fn make_length_slot_table() -> [u8; MAX_MATCH_LEN + 1] {
    let mut table = [0_u8; MAX_MATCH_LEN + 1];
    let mut slot = 0;
    let mut len = MIN_MATCH_LEN;
    while len <= MAX_MATCH_LEN {
        while slot + 1 < LENGTH_SLOT_BASE.len() && LENGTH_SLOT_BASE[slot + 1] as usize <= len {
            slot += 1;
        }
        table[len] = slot as u8;
        len += 1;
    }
    table
}

/// The offset slot of `offset` (1..=32768).
#[inline(always)]
pub fn offset_slot(offset: u32) -> usize {
    debug_assert!((1..=MAX_OFFSET as u32).contains(&offset));
    let x = offset - 1;
    if x < 4 {
        return x as usize;
    }
    // slots come in pairs per power of two: the bit below the top one picks
    // which of the pair
    let top = 31 - x.leading_zeros();
    (2 * top + ((x >> (top - 1)) & 1)) as usize
}

/// Codeword lengths of the static Huffman codes (RFC 1951, section 3.2.6).
pub const fn static_litlen_lens() -> [u8; NUM_LITLEN_SYMS] {
    let mut lens = [0_u8; NUM_LITLEN_SYMS];
    let mut i = 0;
    while i < NUM_LITLEN_SYMS {
        lens[i] = if i < 144 {
            8
        } else if i < 256 {
            9
        } else if i < 280 {
            7
        } else {
            8
        };
        i += 1;
    }
    lens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_slots_match_the_bases() {
        for offset in 1..=MAX_OFFSET as u32 {
            let slot = offset_slot(offset);
            let base = u32::from(OFFSET_SLOT_BASE[slot]);
            let extra = u32::from(OFFSET_EXTRA_BITS[slot]);
            assert!(offset >= base && offset - base < (1 << extra), "offset {offset}");
        }
    }

    #[test]
    fn length_slots_match_the_bases() {
        for (len, &slot) in LENGTH_SLOT.iter().enumerate().skip(MIN_MATCH_LEN) {
            let slot = usize::from(slot);
            let base = usize::from(LENGTH_SLOT_BASE[slot]);
            let extra = LENGTH_EXTRA_BITS[slot];
            assert!(len >= base && len - base < (1 << extra), "length {len}");
        }
        // 258 has its own symbol, not 227 + 31
        assert_eq!(LENGTH_SLOT[258], 28);
    }
}
