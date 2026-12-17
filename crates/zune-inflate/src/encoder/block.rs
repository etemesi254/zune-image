/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Turns sequences into deflate blocks, after libdeflate's `deflate_flush_block`.
//!
//! The sequences are split into blocks where the data changes character, each
//! block gets its own Huffman codes, and is written as whichever of a dynamic
//! Huffman block, a static Huffman block or stored blocks is smallest.

use alloc::vec::Vec;

use crate::encoder::bitwriter::BitWriter;
use crate::encoder::huffman::{codewords_from_lens, make_huffman_code, precode_items};
use crate::encoder::sequence::Sequence;
use crate::encoder::tables::*;

/// A block is not ended until it has at least this many bytes, and not if fewer
/// than this many bytes of input are left.
pub const MIN_BLOCK_LENGTH: usize = 5000;
/// The match finder is given up to this many bytes at once, which also bounds the
/// block length.
pub const SOFT_MAX_BLOCK_LENGTH: usize = 300_000;

const NUM_LITERAL_OBSERVATION_TYPES: usize = 8;
const NUM_MATCH_OBSERVATION_TYPES: usize = 2;
const NUM_OBSERVATION_TYPES: usize = NUM_LITERAL_OBSERVATION_TYPES + NUM_MATCH_OBSERVATION_TYPES;
const NUM_OBSERVATIONS_PER_BLOCK_CHECK: u32 = 512;

/// The most bytes the deflate stream for `len` input bytes can take, plus the 8
/// bytes of slack the bit writer needs.
///
/// Every block is written as whichever of its encodings is smallest, so it is at
/// most the size of storing it: its bytes, plus at most 6 bytes of header and
/// padding per stored block of up to 65535 bytes. Blocks end at least
/// `MIN_BLOCK_LENGTH` bytes apart, or at a chunk end, and an empty final block can
/// follow.
pub fn deflate_bound(len: usize) -> usize {
    let max_blocks = len / MIN_BLOCK_LENGTH + len / SOFT_MAX_BLOCK_LENGTH + 3;
    let max_stored_blocks = len / 0xFFFF + max_blocks;
    len + 6 * max_stored_blocks + 8
}

/// Where the next chunk given to the match finder ends.
pub fn choose_max_block_end(block_start: usize, input_end: usize) -> usize {
    if input_end - block_start < SOFT_MAX_BLOCK_LENGTH + MIN_BLOCK_LENGTH {
        input_end
    } else {
        block_start + SOFT_MAX_BLOCK_LENGTH
    }
}

/// libdeflate's block splitting heuristic: compare the distribution of recent
/// literals and matches with the block so far, and end the block when they
/// differ enough.
struct BlockSplitStats {
    new_observations: [u32; NUM_OBSERVATION_TYPES],
    observations:     [u32; NUM_OBSERVATION_TYPES],
    num_new:          u32,
    num:              u32
}

impl BlockSplitStats {
    fn new() -> Self {
        BlockSplitStats {
            new_observations: [0; NUM_OBSERVATION_TYPES],
            observations:     [0; NUM_OBSERVATION_TYPES],
            num_new:          0,
            num:              0
        }
    }
    #[inline(always)]
    fn observe_literal(&mut self, lit: u8) {
        self.new_observations[usize::from(((lit >> 5) & 0x6) | (lit & 1))] += 1;
        self.num_new += 1;
    }
    #[inline(always)]
    fn observe_match(&mut self, length: usize) {
        self.new_observations[NUM_LITERAL_OBSERVATION_TYPES + usize::from(length >= 9)] += 1;
        self.num_new += 1;
    }
    #[inline(always)]
    fn ready_to_check(&self, block_start: usize, pos: usize, input_end: usize) -> bool {
        self.num_new >= NUM_OBSERVATIONS_PER_BLOCK_CHECK
            && pos - block_start >= MIN_BLOCK_LENGTH
            && input_end - pos >= MIN_BLOCK_LENGTH
    }
    /// The first position after `pos` where `ready_to_check` can be true, when
    /// every byte up to it is a literal (one observation each).
    #[inline(always)]
    fn next_check(&self, block_start: usize, pos: usize) -> usize {
        let enough_observations =
            pos + NUM_OBSERVATIONS_PER_BLOCK_CHECK.saturating_sub(self.num_new) as usize;
        enough_observations.max(block_start + MIN_BLOCK_LENGTH).max(pos + 1)
    }
    fn merge(&mut self) {
        for i in 0..NUM_OBSERVATION_TYPES {
            self.observations[i] += self.new_observations[i];
            self.new_observations[i] = 0;
        }
        self.num += self.num_new;
        self.num_new = 0;
    }
    /// True if the block should end here. Otherwise the new observations are
    /// merged into the block's.
    fn should_end_block(&mut self, block_length: usize) -> bool {
        if self.num > 0 {
            let mut total_delta: u64 = 0;
            for i in 0..NUM_OBSERVATION_TYPES {
                let expected = u64::from(self.observations[i]) * u64::from(self.num_new);
                let actual = u64::from(self.new_observations[i]) * u64::from(self.num);
                total_delta += expected.abs_diff(actual);
            }
            let num_items = u64::from(self.num + self.num_new);
            let mut cutoff = u64::from(self.num_new) * 200 / 512 * u64::from(self.num);
            // be more willing to end short blocks with few items
            if block_length < 10000 && num_items < 8192 {
                cutoff += cutoff * (8192 - num_items) / 8192;
            }
            if total_delta + (block_length as u64 / 4096) * u64::from(self.num) >= cutoff {
                return true;
            }
        }
        self.merge();
        false
    }
}

/// A Huffman code for both alphabets of a block.
struct Codes {
    litlen_lens:      [u8; NUM_LITLEN_SYMS],
    litlen_codewords: [u32; NUM_LITLEN_SYMS],
    offset_lens:      [u8; NUM_OFFSET_SYMS],
    offset_codewords: [u32; NUM_OFFSET_SYMS]
}

/// Codewords packed for writing: `(bits << 8) | number of bits`, so a symbol
/// is one table load.
struct WriteTables {
    literals: [u32; 256],
    /// The length codeword with its extra bits, for every match length
    lengths:  [u32; MAX_MATCH_LEN + 1],
    /// The offset slot codewords; their extra bits are added when writing
    offsets:  [u32; NUM_OFFSET_SYMS],
    end:      u32
}

impl WriteTables {
    fn new() -> WriteTables {
        WriteTables {
            literals: [0; 256],
            lengths:  [0; MAX_MATCH_LEN + 1],
            offsets:  [0; NUM_OFFSET_SYMS],
            end:      0
        }
    }
    fn fill(&mut self, codes: &Codes) {
        let entry = |bits: u32, len: u8| (bits << 8) | u32::from(len);
        for lit in 0..256 {
            self.literals[lit] = entry(codes.litlen_codewords[lit], codes.litlen_lens[lit]);
        }
        for (length, &slot) in LENGTH_SLOT.iter().enumerate().skip(MIN_MATCH_LEN) {
            let slot = usize::from(slot);
            let sym = FIRST_LENGTH_SYM + slot;
            let extra = (length - usize::from(LENGTH_SLOT_BASE[slot])) as u32;
            self.lengths[length] = entry(
                codes.litlen_codewords[sym] | (extra << codes.litlen_lens[sym]),
                codes.litlen_lens[sym] + LENGTH_EXTRA_BITS[slot]
            );
        }
        for slot in 0..NUM_OFFSET_SYMS {
            self.offsets[slot] = entry(codes.offset_codewords[slot], codes.offset_lens[slot]);
        }
        self.end = entry(codes.litlen_codewords[END_OF_BLOCK], codes.litlen_lens[END_OF_BLOCK]);
    }
}

impl Codes {
    fn empty() -> Codes {
        Codes {
            litlen_lens:      [0; NUM_LITLEN_SYMS],
            litlen_codewords: [0; NUM_LITLEN_SYMS],
            offset_lens:      [0; NUM_OFFSET_SYMS],
            offset_codewords: [0; NUM_OFFSET_SYMS]
        }
    }
    fn fixed() -> Codes {
        let mut codes = Codes::empty();
        codes.litlen_lens = static_litlen_lens();
        codes.offset_lens = [5; NUM_OFFSET_SYMS];
        codewords_from_lens(&codes.litlen_lens, &mut codes.litlen_codewords);
        codewords_from_lens(&codes.offset_lens, &mut codes.offset_codewords);
        codes
    }
}

/// Encodes sequences as deflate blocks. Kept between chunks so its buffers are
/// reused.
pub struct BlockEncoder {
    litlen_freqs:  [u32; NUM_LITLEN_SYMS],
    offset_freqs:  [u32; NUM_OFFSET_SYMS],
    split_stats:   BlockSplitStats,
    dynamic:       Codes,
    fixed:         Codes,
    tables:        WriteTables,
    /// Sequences of the block being built
    block:         Vec<Sequence>,
    precode_items: Vec<u32>
}

impl BlockEncoder {
    pub fn new() -> BlockEncoder {
        BlockEncoder {
            litlen_freqs:  [0; NUM_LITLEN_SYMS],
            offset_freqs:  [0; NUM_OFFSET_SYMS],
            split_stats:   BlockSplitStats::new(),
            dynamic:       Codes::empty(),
            fixed:         Codes::fixed(),
            tables:        WriteTables::new(),
            block:         Vec::new(),
            precode_items: Vec::new()
        }
    }

    fn reset_block(&mut self) {
        self.litlen_freqs = [0; NUM_LITLEN_SYMS];
        self.offset_freqs = [0; NUM_OFFSET_SYMS];
        self.split_stats = BlockSplitStats::new();
        self.block.clear();
    }

    /// Encode the sequences for `data[start..]`, which cover the bytes up to the
    /// end of the chunk given to the match finder. `is_last` marks the last chunk,
    /// whose last block gets the final block flag.
    pub fn encode_chunk(
        &mut self, data: &[u8], start: usize, sequences: &[Sequence], is_last: bool,
        out: &mut BitWriter
    ) {
        let input_end = data.len();
        let mut block_start = start;
        let mut pos = start;
        self.reset_block();

        for seq in sequences {
            let mut seq = *seq;
            let mut lit_start = pos;
            let lit_end = pos + seq.literals as usize;

            // Count the literals, and check for a block end every so often. A
            // block can end inside a run of literals.
            while pos < lit_end {
                let run_end = lit_end.min(self.split_stats.next_check(block_start, pos));
                for &lit in &data[pos..run_end] {
                    self.litlen_freqs[usize::from(lit)] += 1;
                    self.split_stats.observe_literal(lit);
                }
                pos = run_end;
                if self.split_stats.ready_to_check(block_start, pos, input_end)
                    && self.split_stats.should_end_block(pos - block_start)
                {
                    let taken = (pos - lit_start) as u32;
                    self.block.push(Sequence {
                        literals: taken,
                        length:   0,
                        offset:   0
                    });
                    self.flush_block(data, block_start, pos, false, out);
                    self.reset_block();
                    block_start = pos;
                    seq.literals -= taken;
                    lit_start = pos;
                }
            }
            if seq.length != 0 {
                let length = usize::from(seq.length);
                self.litlen_freqs[FIRST_LENGTH_SYM + usize::from(LENGTH_SLOT[length])] += 1;
                self.offset_freqs[offset_slot(u32::from(seq.offset))] += 1;
                self.split_stats.observe_match(length);
                pos += length;
            }
            self.block.push(seq);

            if self.split_stats.ready_to_check(block_start, pos, input_end)
                && self.split_stats.should_end_block(pos - block_start)
            {
                self.flush_block(data, block_start, pos, false, out);
                self.reset_block();
                block_start = pos;
            }
        }
        if pos > block_start || (is_last && pos == start) {
            self.flush_block(data, block_start, pos, is_last, out);
        } else if is_last {
            // the last block ended exactly at a split; deflate needs a final
            // block, so add an empty one
            self.flush_block(data, pos, pos, true, out);
        }
    }

    /// Write `data[block_start..block_end]`, made of `self.block`.
    fn flush_block(
        &mut self, data: &[u8], block_start: usize, block_end: usize, is_final: bool,
        out: &mut BitWriter
    ) {
        let block_length = block_end - block_start;
        self.litlen_freqs[END_OF_BLOCK] += 1;

        make_huffman_code(
            &self.litlen_freqs,
            MAX_LITLEN_CODEWORD_LEN,
            &mut self.dynamic.litlen_lens,
            &mut self.dynamic.litlen_codewords
        );
        make_huffman_code(
            &self.offset_freqs,
            MAX_OFFSET_CODEWORD_LEN,
            &mut self.dynamic.offset_lens,
            &mut self.dynamic.offset_codewords
        );

        // the header: how many codeword lengths are sent, then those lengths
        // run-length encoded with the precode
        let num_litlen_syms = 257 + self.dynamic.litlen_lens[257..]
            .iter()
            .rposition(|&l| l != 0)
            .map_or(0, |p| p + 1);
        let num_offset_syms = 1 + self.dynamic.offset_lens[1..]
            .iter()
            .rposition(|&l| l != 0)
            .map_or(0, |p| p + 1);
        let mut all_lens = [0_u8; NUM_LITLEN_SYMS + NUM_OFFSET_SYMS];
        all_lens[..num_litlen_syms].copy_from_slice(&self.dynamic.litlen_lens[..num_litlen_syms]);
        all_lens[num_litlen_syms..num_litlen_syms + num_offset_syms]
            .copy_from_slice(&self.dynamic.offset_lens[..num_offset_syms]);
        let precode_freqs = precode_items(
            &all_lens[..num_litlen_syms + num_offset_syms],
            &mut self.precode_items
        );
        let mut precode_lens = [0_u8; NUM_PRECODE_SYMS];
        let mut precode_codewords = [0_u32; NUM_PRECODE_SYMS];
        make_huffman_code(
            &precode_freqs,
            MAX_PRECODE_CODEWORD_LEN,
            &mut precode_lens,
            &mut precode_codewords
        );
        let num_explicit_lens = 4 + PRECODE_LENS_PERMUTATION[4..]
            .iter()
            .rposition(|&sym| precode_lens[usize::from(sym)] != 0)
            .map_or(0, |p| p + 1);

        // Cost of each block type in bits.
        let mut dynamic_cost: u64 = 3 + 5 + 5 + 4 + 3 * num_explicit_lens as u64;
        for sym in 0..NUM_PRECODE_SYMS {
            dynamic_cost += u64::from(precode_freqs[sym])
                * u64::from(PRECODE_EXTRA_BITS[sym] + precode_lens[sym]);
        }
        let mut static_cost: u64 = 3;
        for sym in 0..FIRST_LENGTH_SYM {
            let freq = u64::from(self.litlen_freqs[sym]);
            dynamic_cost += freq * u64::from(self.dynamic.litlen_lens[sym]);
            static_cost += freq * u64::from(self.fixed.litlen_lens[sym]);
        }
        for (slot, &extra) in LENGTH_EXTRA_BITS.iter().enumerate() {
            let sym = FIRST_LENGTH_SYM + slot;
            let freq = u64::from(self.litlen_freqs[sym]);
            let extra = u64::from(extra);
            dynamic_cost += freq * (extra + u64::from(self.dynamic.litlen_lens[sym]));
            static_cost += freq * (extra + u64::from(self.fixed.litlen_lens[sym]));
        }
        for (slot, &extra) in OFFSET_EXTRA_BITS.iter().enumerate() {
            let freq = u64::from(self.offset_freqs[slot]);
            let extra = u64::from(extra);
            dynamic_cost += freq * (extra + u64::from(self.dynamic.offset_lens[slot]));
            static_cost += freq * (extra + 5);
        }
        // header bits, padding to a byte, LEN and NLEN, then the bytes; a stored
        // block holds at most 65535 bytes
        let num_stored_blocks = block_length.div_ceil(0xFFFF).max(1) as u64;
        let padding = u64::from((8 - (out.buffered_bits() + 3) % 8) % 8);
        let stored_cost =
            3 + padding + 32 + 40 * (num_stored_blocks - 1) + 8 * block_length as u64;

        if stored_cost <= dynamic_cost.min(static_cost) {
            write_stored(&data[block_start..block_end], is_final, out);
            return;
        }

        let use_static = static_cost <= dynamic_cost;
        out.add_bits(u32::from(is_final), 1);
        if use_static {
            out.add_bits(1, 2);
        } else {
            out.add_bits(2, 2);
            out.add_bits((num_litlen_syms - 257) as u32, 5);
            out.add_bits((num_offset_syms - 1) as u32, 5);
            out.add_bits((num_explicit_lens - 4) as u32, 4);
            out.flush();
            for &sym in &PRECODE_LENS_PERMUTATION[..num_explicit_lens] {
                out.add_bits(u32::from(precode_lens[usize::from(sym)]), 3);
                out.flush();
            }
            for &item in &self.precode_items {
                let sym = (item & 0x1F) as usize;
                out.add_bits(precode_codewords[sym], u32::from(precode_lens[sym]));
                out.add_bits(item >> 5, u32::from(PRECODE_EXTRA_BITS[sym]));
                out.flush();
            }
        }
        out.flush();

        self.tables
            .fill(if use_static { &self.fixed } else { &self.dynamic });
        write_sequences(data, block_start, &self.block, &self.tables, out);
        add_entry(out, self.tables.end);
        out.flush();
    }
}

#[inline(always)]
fn add_entry(out: &mut BitWriter, entry: u32) {
    out.add_bits(entry >> 8, entry & 0xFF);
}

fn write_sequences(data: &[u8], start: usize, sequences: &[Sequence], tables: &WriteTables, out: &mut BitWriter) {
    let mut pos = start;
    for seq in sequences {
        let literals = &data[pos..pos + seq.literals as usize];
        // four literals are at most 56 bits, which fit between flushes
        let mut quads = literals.chunks_exact(4);
        for quad in &mut quads {
            add_entry(out, tables.literals[usize::from(quad[0])]);
            add_entry(out, tables.literals[usize::from(quad[1])]);
            add_entry(out, tables.literals[usize::from(quad[2])]);
            add_entry(out, tables.literals[usize::from(quad[3])]);
            out.flush();
        }
        for &lit in quads.remainder() {
            add_entry(out, tables.literals[usize::from(lit)]);
        }
        out.flush();
        pos += literals.len();

        if seq.length != 0 {
            // the length (at most 19 bits) and offset (at most 28) fit together
            let length = usize::from(seq.length);
            add_entry(out, tables.lengths[length]);
            let offset = u32::from(seq.offset);
            let slot = offset_slot(offset);
            let entry = tables.offsets[slot];
            let code_len = entry & 0xFF;
            let extra = offset - u32::from(OFFSET_SLOT_BASE[slot]);
            out.add_bits(
                (entry >> 8) | (extra << code_len),
                code_len + u32::from(OFFSET_EXTRA_BITS[slot])
            );
            out.flush();
            pos += length;
        }
    }
}

/// Write `bytes` as stored blocks of at most 65535 bytes each.
pub fn write_stored(bytes: &[u8], is_final: bool, out: &mut BitWriter) {
    let mut chunks = bytes.chunks(0xFFFF).peekable();
    if bytes.is_empty() {
        out.add_bits(u32::from(is_final), 1);
        out.add_bits(0, 2);
        out.align_to_byte();
        out.write_bytes(&[0, 0, 0xFF, 0xFF]);
        return;
    }
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        out.add_bits(u32::from(is_final && last), 1);
        out.add_bits(0, 2);
        out.align_to_byte();
        let len = chunk.len() as u16;
        out.add_bits(u32::from(len), 16);
        out.add_bits(u32::from(!len), 16);
        out.flush();
        out.write_bytes(chunk);
    }
}

#[cfg(test)]
mod tests {
    use nanorand::{Rng, WyRand};

    use super::deflate_bound;
    use crate::{DeflateEncoder, DeflateEncodingOptions};

    /// Random data cannot be compressed, so it is the worst case for the bound.
    #[test]
    fn output_stays_within_the_bound() {
        let mut rng = WyRand::new_seed(3);
        for len in [0, 1, 100, 4999, 5000, 65535, 65536, 300_000, 700_001] {
            let data: Vec<u8> = (0..len).map(|_| rng.generate()).collect();
            for level in 0..=9 {
                let options = DeflateEncodingOptions::default().set_level(level);
                let out = DeflateEncoder::new_with_options(&data, options).encode_deflate();
                assert!(out.len() + 8 <= deflate_bound(len), "len {len} level {level}: {}", out.len());
            }
        }
    }
}
