/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

#![cfg(feature = "gzip")]

use crate::crc::crc_tables::{CRC32_SLICE1_TABLE, CRC32_SLICE8_TABLE};

mod crc_tables;

/// Number of 8-byte words that are processed in parallel. Each word has its
/// own CRC, so the table lookups of one word do not wait for the other words.
const BRAID_WORDS: usize = 4;

/// `CRC32_BRAID_TABLE[k][b]` is the CRC of byte `b` at position `k` of a word,
/// followed by zero bytes up to the start of the same word in the next block.
static CRC32_BRAID_TABLE: [[u32; 256]; 8] = make_braid_table();

const fn make_braid_table() -> [[u32; 256]; 8] {
    let mut table = [[0; 256]; 8];
    let mut k = 0;

    while k < 8 {
        let mut b = 0;

        while b < 256 {
            let mut crc = CRC32_SLICE1_TABLE[b];
            let mut zeros = 0;

            while zeros < BRAID_WORDS * 8 - k - 1 {
                crc = (crc >> 8) ^ CRC32_SLICE1_TABLE[(crc & 0xFF) as usize];
                zeros += 1;
            }
            table[k][b] = crc;
            b += 1;
        }
        k += 1;
    }
    table
}

/// Calculate crc for a data and an initial crc value
pub fn crc32(data: &[u8], crc: u32) -> u32 {
    if data.len() < 2 * BRAID_WORDS * 8 {
        return crc32_slice8(data, crc);
    }
    crc32_braid(data, crc)
}

#[inline(never)]
fn crc32_braid(data: &[u8], crc: u32) -> u32 {
    let mut blocks = data.chunks_exact(BRAID_WORDS * 8);
    let mut words = [0_u64; BRAID_WORDS];
    words[0] = u64::from(crc);

    let count = blocks.len() - 1;

    for block in blocks.by_ref().take(count) {
        for (word, bytes) in words.iter_mut().zip(block.chunks_exact(8)) {
            let value = *word ^ u64::from_le_bytes(bytes.try_into().unwrap());

            *word = u64::from((0..8).fold(0, |acc, k| {
                acc ^ CRC32_BRAID_TABLE[k][((value >> (8 * k)) & 0xFF) as usize]
            }));
        }
    }
    // combine the words with the bytes of the last block
    let mut crc = 0;

    for (word, bytes) in words.iter().zip(blocks.next().unwrap().chunks_exact(8)) {
        let value = *word ^ u64::from_le_bytes(bytes.try_into().unwrap());

        crc = crc32_slice8(&value.to_le_bytes(), crc);
    }
    crc32_slice8(blocks.remainder(), crc)
}

#[inline(always)]
#[allow(clippy::identity_op, clippy::zero_prefixed_literal)]
fn crc32_slice8(data: &[u8], mut crc: u32) -> u32 {
    // main loop
    for chunk in data.chunks_exact(8) {
        let chunk_loaded = u64::from_le_bytes(chunk.try_into().unwrap());

        let v1 = (chunk_loaded & u64::from(u32::MAX)) as u32;
        let v2 = (chunk_loaded >> 32) as u32;

        crc = CRC32_SLICE8_TABLE[0x700 + (((crc ^ v1) >> 00) & 0xFF) as usize]
            ^ CRC32_SLICE8_TABLE[0x600 + (((crc ^ v1) >> 08) & 0xFF) as usize]
            ^ CRC32_SLICE8_TABLE[0x500 + (((crc ^ v1) >> 16) & 0xFF) as usize]
            ^ CRC32_SLICE8_TABLE[0x400 + (((crc ^ v1) >> 24) & 0xFF) as usize]
            ^ CRC32_SLICE8_TABLE[0x300 + (((v2 >> 00) & 0xFF) as usize)]
            ^ CRC32_SLICE8_TABLE[0x200 + (((v2 >> 08) & 0xFF) as usize)]
            ^ CRC32_SLICE8_TABLE[0x100 + (((v2 >> 16) & 0xFF) as usize)]
            ^ CRC32_SLICE8_TABLE[0x000 + (((v2 >> 24) & 0xFF) as usize)];
    }
    // handle remainder
    for remainder in data.chunks_exact(8).remainder() {
        crc = (crc >> 8) ^ CRC32_SLICE1_TABLE[((crc & 0xFF) ^ u32::from(*remainder)) as usize];
    }

    crc
}

#[cfg(test)]
mod tests {
    use super::crc32;

    fn crc32_bitwise(data: &[u8], mut crc: u32) -> u32 {
        for &byte in data {
            crc ^= u32::from(byte);

            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
        }
        crc
    }

    #[test]
    fn crc32_matches_bitwise_for_all_lengths() {
        let data: Vec<u8> = (0..1000_u32).map(|i| (i * 7 + i / 3) as u8).collect();

        for len in 0..data.len() {
            for start in [0, 3] {
                let data = &data[start..start + len.min(data.len() - start)];

                assert_eq!(crc32(data, !0), crc32_bitwise(data, !0), "length {len}");
            }
        }
    }
}
