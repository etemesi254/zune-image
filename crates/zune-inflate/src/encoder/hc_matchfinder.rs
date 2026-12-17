/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! A hash chain match finder with greedy and lazy parsing, after libdeflate's
//! `hc_matchfinder.h` and `deflate_compress_{greedy,lazy,lazy2}`.
//!
//! Positions are chained by a hash of their next 4 bytes, and a separate table
//! remembers the last position for each 3 byte hash. Finding a match walks the
//! chain, newest first, up to `max_search_depth` candidates or until a match of
//! `nice_len` is found.
//!
//! Lazy parsing looks one position ahead (two for lazy2) before taking a match,
//! and takes the later match instead if it is enough longer.

use alloc::vec;
use alloc::vec::Vec;

use crate::encoder::fast_matchfinder::match_length;
use crate::encoder::sequence::{MatchFinder, Sequence, SequenceWriter};
use crate::encoder::tables::{MAX_MATCH_LEN, MIN_MATCH_LEN};

const HASH3_ORDER: u32 = 15;
const HASH4_ORDER: u32 = 16;
/// Matches are only looked for less than this far back. 32768 itself is allowed
/// by the format, but its chain slot is the current position's.
const WINDOW_SIZE: usize = 32768;
const WINDOW_MASK: usize = WINDOW_SIZE - 1;
/// Positions are stored `pos - base + WINDOW_SIZE`. An entry is in the window
/// exactly when it is above `pos - base`, chains always go back in time, and the
/// zeroed tables hold nothing in the window.
const REBASE_AT: usize = 1 << 31;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// Take the longest match at each position
    Greedy,
    /// Look one position ahead for a better match
    Lazy,
    /// Look up to two positions ahead
    Lazy2
}

/// Settings for one compression level.
#[derive(Copy, Clone, Debug)]
pub struct HcParams {
    pub strategy:         Strategy,
    /// Most chain entries looked at per position
    pub max_search_depth: u32,
    /// Stop searching once a match this long is found
    pub nice_len:         u32
}

impl HcParams {
    /// libdeflate's settings for levels 4 to 9, and lighter greedy ones below.
    pub fn for_level(level: u8) -> HcParams {
        let (strategy, max_search_depth, nice_len) = match level {
            0 | 1 => (Strategy::Greedy, 4, 8),
            2 => (Strategy::Greedy, 6, 10),
            3 => (Strategy::Greedy, 12, 14),
            4 => (Strategy::Greedy, 16, 30),
            5 => (Strategy::Lazy, 16, 30),
            6 => (Strategy::Lazy, 35, 65),
            7 => (Strategy::Lazy, 100, 130),
            8 => (Strategy::Lazy2, 300, MAX_MATCH_LEN as u32),
            _ => (Strategy::Lazy2, 600, MAX_MATCH_LEN as u32)
        };
        HcParams {
            strategy,
            max_search_depth,
            nice_len
        }
    }
}

pub struct HcMatchFinder {
    params:    HcParams,
    base:      usize,
    hash3_tab: Vec<u32>,
    hash4_tab: Vec<u32>,
    next_tab:  Vec<u32>,
    /// Literals chosen so far in this chunk, for the minimum match length
    lit_freqs: [u32; 256]
}

#[inline(always)]
fn lz_hash(seq: u32, order: u32) -> usize {
    (seq.wrapping_mul(0x1E35_A7BD) >> (32 - order)) as usize
}

#[inline(always)]
fn read_u32(data: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap())
}


#[inline(always)]
fn bsr32(x: usize) -> i32 {
    31 - (x as u32).leading_zeros() as i32
}

/// The shortest match worth taking, from how many distinct literals the data
/// has: with few, literals are cheap and short matches are not worth it.
fn choose_min_match_len(num_used_literals: usize, max_search_depth: u32) -> usize {
    const MIN_LENS: [u8; 80] = [
        9, 9, 9, 9, 9, 9, 8, 8, 7, 7, 6, 6, 6, 6, 6, 6, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5,
        5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4,
        4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4
    ];
    if num_used_literals >= MIN_LENS.len() {
        return MIN_MATCH_LEN;
    }
    let mut min_len = usize::from(MIN_LENS[num_used_literals]);
    // with a shallow search, long matches are hard to find
    if max_search_depth < 16 {
        min_len = min_len.min(if max_search_depth < 5 {
            4
        } else if max_search_depth < 10 {
            5
        } else {
            7
        });
    }
    min_len
}

fn calculate_min_match_len(data: &[u8], max_search_depth: u32) -> usize {
    if data.len() < 512 {
        return MIN_MATCH_LEN;
    }
    let mut used = [false; 256];
    for &b in &data[..data.len().min(4096)] {
        used[usize::from(b)] = true;
    }
    choose_min_match_len(used.iter().filter(|&&u| u).count(), max_search_depth)
}

fn recalculate_min_match_len(lit_freqs: &[u32; 256], max_search_depth: u32) -> usize {
    let total: u32 = lit_freqs.iter().sum();
    // ignore literals used very rarely
    let cutoff = total >> 10;
    let used = lit_freqs.iter().filter(|&&f| f > cutoff).count();
    choose_min_match_len(used, max_search_depth)
}

impl HcMatchFinder {
    pub fn new(params: HcParams) -> HcMatchFinder {
        HcMatchFinder {
            params,
            base: 0,
            hash3_tab: vec![0; 1 << HASH3_ORDER],
            hash4_tab: vec![0; 1 << HASH4_ORDER],
            next_tab: vec![0; WINDOW_SIZE],
            lit_freqs: [0; 256]
        }
    }

    /// Add `pos` to the tables, returning the previous heads of its 3 and 4 byte
    /// hash buckets.
    #[inline(always)]
    fn insert(&mut self, data: &[u8], pos: usize) -> (u32, usize, usize) {
        let seq4 = read_u32(data, pos);
        let h3 = lz_hash(seq4 & 0x00FF_FFFF, HASH3_ORDER);
        let h4 = lz_hash(seq4, HASH4_ORDER);
        let cur = (pos - self.base + WINDOW_SIZE) as u32;
        let node3 = self.hash3_tab[h3];
        let node4 = self.hash4_tab[h4];
        self.hash3_tab[h3] = cur;
        self.hash4_tab[h4] = cur;
        self.next_tab[cur as usize & WINDOW_MASK] = node4;
        (seq4, node3 as usize, node4 as usize)
    }

    /// Keep stored positions small, by moving the base up a multiple of the
    /// window. Entries that fall out of the window become 0.
    fn rebase(&mut self, pos: usize) {
        if pos - self.base < REBASE_AT {
            return;
        }
        let shift = ((pos - self.base) / WINDOW_SIZE - 1) * WINDOW_SIZE;
        for table in [&mut self.hash3_tab, &mut self.hash4_tab, &mut self.next_tab] {
            for entry in table.iter_mut() {
                *entry = entry.saturating_sub(shift as u32);
            }
        }
        self.base += shift;
    }

    /// Add `pos .. pos + count` to the tables without searching.
    #[inline(always)]
    fn skip_bytes(&mut self, data: &[u8], pos: usize, count: usize) {
        let end = (pos + count).min(data.len().saturating_sub(3));
        for p in pos..end {
            self.insert(data, p);
        }
    }

    /// The longest match at `pos` that is longer than `best_len`, as
    /// `(length, offset)`. Returns `best_len` (and offset 0) if there is none.
    /// `pos` is added to the tables.
    #[inline(always)]
    fn longest_match(
        &mut self, data: &[u8], pos: usize, mut best_len: usize, max_len: usize, nice_len: usize,
        max_search_depth: u32
    ) -> (usize, usize) {
        let mut best_offset = 0;
        // reading 4 bytes at `pos` needs them to be in the data
        if max_len < 4 || pos + 4 > data.len() {
            return (best_len, 0);
        }
        let mut depth_remaining = max_search_depth;
        let (seq4, node3, mut node) = self.insert(data, pos);
        // stored positions above `cutoff` are in the window, and a stored
        // position `node` is data index `node + from_stored`
        let cutoff = pos - self.base;
        let from_stored = self.base.wrapping_sub(WINDOW_SIZE);

        // The 3 byte table holds the newest position whose first 3 bytes hash
        // the same; if that is out of the window, so is any 4 byte match.
        if node3 <= cutoff {
            return (best_len, 0);
        }
        if best_len < 3 {
            let m = node3.wrapping_add(from_stored);
            if data[m..m + 3] == data[pos..pos + 3] {
                best_len = 3;
                best_offset = pos - m;
            }
        }
        if node <= cutoff {
            return (best_len, best_offset);
        }

        if best_len < 4 {
            // find the first 4 byte match
            loop {
                if read_u32(data, node.wrapping_add(from_stored)) == seq4 {
                    break;
                }
                node = self.next_tab[node & WINDOW_MASK] as usize;
                depth_remaining -= 1;
                if node <= cutoff || depth_remaining == 0 {
                    return (best_len, best_offset);
                }
            }
            let m = node.wrapping_add(from_stored);
            best_len = 4 + match_length(data, pos + 4, m + 4, max_len - 4);
            best_offset = pos - m;
            if best_len >= nice_len {
                return (best_len, best_offset);
            }
            node = self.next_tab[node & WINDOW_MASK] as usize;
            depth_remaining -= 1;
            if node <= cutoff || depth_remaining == 0 {
                return (best_len, best_offset);
            }
        } else if best_len >= nice_len {
            return (best_len, best_offset);
        }

        // Look for longer matches. A longer match must agree on the 4 bytes
        // ending one past the best length, and on the first 4.
        let mut best_tail = read_u32(data, pos + best_len - 3);
        loop {
            let m = node.wrapping_add(from_stored);
            if read_u32(data, m + best_len - 3) == best_tail && read_u32(data, m) == seq4 {
                let len = 4 + match_length(data, pos + 4, m + 4, max_len - 4);
                if len > best_len {
                    best_len = len;
                    best_offset = pos - m;
                    if best_len >= nice_len {
                        break;
                    }
                    best_tail = read_u32(data, pos + best_len - 3);
                }
            }
            node = self.next_tab[node & WINDOW_MASK] as usize;
            depth_remaining -= 1;
            if node <= cutoff || depth_remaining == 0 {
                break;
            }
        }
        (best_len, best_offset)
    }

    fn parse(&mut self, data: &[u8], start: usize, end: usize, writer: &mut SequenceWriter) {
        let depth = self.params.max_search_depth;
        let lazy = self.params.strategy != Strategy::Greedy;
        let lazy2 = self.params.strategy == Strategy::Lazy2;
        self.lit_freqs = [0; 256];

        let mut min_len = calculate_min_match_len(&data[start..end], depth);
        let mut next_recalc = start + (end - start).min(10000);
        let mut pos = start;

        macro_rules! literal {
            ($p:expr) => {{
                self.lit_freqs[usize::from(data[$p])] += 1;
                writer.literals(1);
            }};
        }

        while pos < end {
            if pos >= next_recalc {
                min_len = recalculate_min_match_len(&self.lit_freqs, depth);
                next_recalc += (end - next_recalc).min(pos - start);
            }
            let max_len = (end - pos).min(MAX_MATCH_LEN);
            let nice_len = (self.params.nice_len as usize).min(max_len);
            let (mut cur_len, mut cur_offset) =
                self.longest_match(data, pos, min_len - 1, max_len, nice_len, depth);
            if cur_len < min_len || (cur_len == MIN_MATCH_LEN && cur_offset > 8192) {
                literal!(pos);
                pos += 1;
                continue;
            }
            if !lazy || cur_len >= nice_len {
                writer.add_match(cur_len, cur_offset);
                self.skip_bytes(data, pos + 1, cur_len - 1);
                pos += cur_len;
                continue;
            }
            // `pos` is now one past the start of the current match
            pos += 1;
            loop {
                if cur_len >= (self.params.nice_len as usize).min(end - (pos - 1)) {
                    writer.add_match(cur_len, cur_offset);
                    self.skip_bytes(data, pos, cur_len - 1);
                    pos += cur_len - 1;
                    break;
                }
                // is the match one byte later better?
                let max_len = (end - pos).min(MAX_MATCH_LEN);
                let nice_len = (self.params.nice_len as usize).min(max_len);
                let (next_len, next_offset) =
                    self.longest_match(data, pos, cur_len - 1, max_len, nice_len, depth >> 1);
                pos += 1;
                if next_len >= cur_len
                    && 4 * (next_len as i32 - cur_len as i32) + (bsr32(cur_offset) - bsr32(next_offset)) > 2
                {
                    literal!(pos - 2);
                    cur_len = next_len;
                    cur_offset = next_offset;
                    continue;
                }
                if lazy2 {
                    // or two bytes later?
                    let max_len = (end - pos).min(MAX_MATCH_LEN);
                    let nice_len = (self.params.nice_len as usize).min(max_len);
                    let (next_len, next_offset) =
                        self.longest_match(data, pos, cur_len - 1, max_len, nice_len, depth >> 2);
                    pos += 1;
                    if next_len >= cur_len
                        && 4 * (next_len as i32 - cur_len as i32) + (bsr32(cur_offset) - bsr32(next_offset))
                            > 6
                    {
                        literal!(pos - 3);
                        literal!(pos - 2);
                        cur_len = next_len;
                        cur_offset = next_offset;
                        continue;
                    }
                    writer.add_match(cur_len, cur_offset);
                    // the match started at pos - 3
                    if cur_len > 3 {
                        self.skip_bytes(data, pos, cur_len - 3);
                        pos += cur_len - 3;
                    }
                } else {
                    writer.add_match(cur_len, cur_offset);
                    // the match started at pos - 2
                    self.skip_bytes(data, pos, cur_len - 2);
                    pos += cur_len - 2;
                }
                break;
            }
        }
    }
}

impl MatchFinder for HcMatchFinder {
    fn find_sequences(&mut self, data: &[u8], start: usize, end: usize, out: &mut Vec<Sequence>) {
        self.rebase(start);
        let mut writer = SequenceWriter::new(out);
        self.parse(data, start, end, &mut writer);
        writer.finish();
    }
}
