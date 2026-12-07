/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! A fast single-probe match finder, after zstd's `ZSTD_compressBlock_fast`.
//!
//! One hash table maps a hash of the next few bytes to the last position they
//! were seen at. Each position is looked up once; a miss moves on, faster the
//! longer it has been since the last match. Before the table, the last offset is
//! tried one byte ahead, and after a match the second-last offset, which catches
//! runs and repeated rows cheaply.

use alloc::vec;
use alloc::vec::Vec;

use crate::encoder::sequence::{MatchFinder, Sequence, SequenceWriter};
use crate::encoder::tables::{MAX_MATCH_LEN, MAX_OFFSET};

/// Settings for one compression level.
#[derive(Copy, Clone, Debug)]
pub struct FastParams {
    /// log2 of the number of hash table entries
    pub hash_log: u32,
    /// Bytes hashed, 4 to 7. Matches are still at least 4 bytes.
    pub hash_len: usize,
    /// Bytes to move on after a miss, before acceleration
    pub step: usize,
    /// The step grows by one every `1 << search_strength` bytes without a match
    pub search_strength: u32,
    /// Index every position inside a match, not just two
    pub index_matches: bool,
}

impl FastParams {
    pub fn for_level(level: u8) -> FastParams {
        match level {
            0 | 1 => FastParams {
                hash_log: 14,
                hash_len: 6,
                step: 1,
                search_strength: 6,
                index_matches: false,
            },
            2 => FastParams {
                hash_log: 16,
                hash_len: 6,
                step: 1,
                search_strength: 8,
                index_matches: false,
            },
            _ => FastParams {
                hash_log: 16,
                hash_len: 6,
                step: 1,
                search_strength: 8,
                index_matches: true,
            },
        }
    }
}

/// Positions are stored `pos - base + BIAS`, so a table entry is in the window
/// exactly when it is at least `cur - MAX_OFFSET`, and the zeroed table holds
/// nothing in the window.
const BIAS: usize = MAX_OFFSET + 1;
/// Rebase before stored positions get near `u32::MAX`.
const REBASE_AT: usize = 1 << 31;

pub struct FastMatchFinder {
    params: FastParams,
    table: Vec<u32>,
    mask: usize,
    base: usize,
    /// Offsets of the last two matches
    reps: [u32; 2],
}

#[inline(always)]
fn read_u32(data: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap())
}

#[inline(always)]
fn read_u64(data: &[u8], pos: usize) -> u64 {
    u64::from_le_bytes(data[pos..pos + 8].try_into().unwrap())
}

/// Length of the common prefix of `data[a..]` and `data[b..]`, at most `limit`
/// bytes.
#[inline(always)]
pub fn match_length(data: &[u8], a: usize, b: usize, limit: usize) -> usize {
    let a_bytes = &data[a..a + limit];
    let b_bytes = &data[b..b + limit];
    let mut len = 0;
    let mut a_words = a_bytes.chunks_exact(8);
    let mut b_words = b_bytes.chunks_exact(8);
    for (x, y) in (&mut a_words).zip(&mut b_words) {
        let diff =
            u64::from_le_bytes(x.try_into().unwrap()) ^ u64::from_le_bytes(y.try_into().unwrap());
        if diff != 0 {
            return len + (diff.trailing_zeros() / 8) as usize;
        }
        len += 8;
    }
    for (x, y) in a_words.remainder().iter().zip(b_words.remainder()) {
        if x != y {
            return len;
        }
        len += 1;
    }
    len
}

impl FastMatchFinder {
    pub fn new(params: FastParams) -> FastMatchFinder {
        assert!((4..=7).contains(&params.hash_len));
        FastMatchFinder {
            params,
            table: vec![0; 1 << params.hash_log],
            mask: (1 << params.hash_log) - 1,
            base: 0,
            reps: [0; 2],
        }
    }

    #[inline(always)]
    fn hash<const HASH_LEN: usize>(&self, data: &[u8], pos: usize) -> usize {
        let v = read_u64(data, pos);
        let h = match HASH_LEN {
            4 => u64::from((v as u32).wrapping_mul(2_654_435_761)) << 32,
            5 => (v << 24).wrapping_mul(889_523_592_379),
            6 => (v << 16).wrapping_mul(227_718_039_650_203),
            _ => (v << 8).wrapping_mul(58_295_818_150_454_627),
        };
        (h >> (64 - self.params.hash_log)) as usize & self.mask
    }

    #[inline(always)]
    fn stored(&self, pos: usize) -> u32 {
        (pos - self.base + BIAS) as u32
    }

    #[inline(always)]
    fn insert<const HASH_LEN: usize>(&mut self, data: &[u8], pos: usize) {
        let h = self.hash::<HASH_LEN>(data, pos);
        self.table[h] = self.stored(pos);
    }

    /// Keep stored positions small, by moving the base up a multiple of the
    /// window. Entries that fall out of the window become 0.
    fn rebase(&mut self, pos: usize) {
        if pos - self.base < REBASE_AT {
            return;
        }
        let shift = (pos - self.base) / MAX_OFFSET * MAX_OFFSET - MAX_OFFSET;
        for entry in self.table.iter_mut() {
            *entry = entry.saturating_sub(shift as u32);
        }
        self.base += shift;
    }
}

impl MatchFinder for FastMatchFinder {
    fn find_sequences(&mut self, data: &[u8], start: usize, end: usize, out: &mut Vec<Sequence>) {
        match self.params.hash_len {
            4 => self.parse::<4>(data, start, end, out),
            5 => self.parse::<5>(data, start, end, out),
            6 => self.parse::<6>(data, start, end, out),
            _ => self.parse::<7>(data, start, end, out),
        }
    }
}

impl FastMatchFinder {
    fn parse<const HASH_LEN: usize>(
        &mut self, data: &[u8], start: usize, end: usize, out: &mut Vec<Sequence>,
    ) {
        self.rebase(start);
        // nothing past `end` is read, which also lets the compiler drop bounds
        // checks below
        let data = &data[..end];
        let mut writer = SequenceWriter::new(out);
        let mut anchor = start;
        let mut pos = start;
        let [mut rep1, mut rep2] = self.reps;
        let step = self.params.step;
        let strength = self.params.search_strength;

        // a position needs 8 bytes for its hash
        let limit = end.saturating_sub(8);
        while pos < limit {
            let max_len_at = |p: usize| (end - p).min(MAX_MATCH_LEN);

            let h = self.hash::<HASH_LEN>(data, pos);
            let candidate = self.table[h] as usize;
            let cur = self.stored(pos) as usize;
            self.table[h] = cur as u32;

            let match_start;
            let length;
            let offset;

            let r = rep1 as usize;
            if r != 0 && r <= pos && read_u32(data, pos + 1 - r) == read_u32(data, pos + 1) {
                // the last offset, one byte ahead
                match_start = pos + 1;
                length = 4 + match_length(data, pos + 5, pos + 5 - r, max_len_at(pos + 1) - 4);
                offset = r;
            } else if candidate + MAX_OFFSET >= cur
                && read_u32(data, pos - (cur - candidate)) == read_u32(data, pos)
            {
                let dist = cur - candidate;
                let mut s = pos;
                let mut len = 4 + match_length(data, pos + 4, pos + 4 - dist, max_len_at(pos) - 4);
                // extend backwards over bytes not yet emitted
                while s > anchor
                    && s > dist
                    && len < MAX_MATCH_LEN
                    && data[s - 1] == data[s - 1 - dist]
                {
                    s -= 1;
                    len += 1;
                }
                match_start = s;
                length = len;
                offset = dist;
                rep2 = rep1;
                rep1 = dist as u32;
            } else {
                // miss: move on, faster the longer since the last match
                pos += ((pos - anchor) >> strength) + step;
                continue;
            }

            writer.literals(match_start - anchor);
            writer.add_match(length, offset);
            pos = match_start + length;
            anchor = pos;

            if pos < limit {
                if self.params.index_matches {
                    for p in match_start + 1..pos {
                        self.insert::<HASH_LEN>(data, p);
                    }
                } else {
                    self.insert::<HASH_LEN>(data, match_start + 2);
                    self.insert::<HASH_LEN>(data, pos - 2);
                }
                // the second-last offset, right after the match
                while pos < limit {
                    let r = rep2 as usize;
                    if r == 0 || r > pos || read_u32(data, pos - r) != read_u32(data, pos) {
                        break;
                    }
                    let len = 4 + match_length(data, pos + 4, pos + 4 - r, max_len_at(pos) - 4);
                    core::mem::swap(&mut rep1, &mut rep2);
                    self.insert::<HASH_LEN>(data, pos);
                    writer.add_match(len, r);
                    pos += len;
                    anchor = pos;
                }
            }
        }
        writer.literals(end - anchor);
        writer.finish();
        self.reps = [rep1, rep2];
    }
}
