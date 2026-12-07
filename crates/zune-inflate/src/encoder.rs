/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Deflate, zlib and gzip compression.
//!
//! Compression happens in two separate stages:
//!
//! 1. A match finder ([`sequence::MatchFinder`]) reads the input and reports it as
//!    [`sequence::Sequence`]s: runs of literal bytes, each followed by a match
//!    (copy `length` bytes from `offset` back). There are two:
//!    - [`fast_matchfinder`], after zstd's fast strategy: one hash probe per
//!      position, for levels 1 to 3.
//!    - [`hc_matchfinder`], after libdeflate's hash chains with greedy or lazy
//!      parsing, for levels 4 to 9.
//! 2. The block encoder ([`block`]), after libdeflate, splits the sequences into
//!    blocks, builds Huffman codes for each and writes whichever block type is
//!    smallest.
//!
//! The stages only share the `Sequence` type, so a match finder can be changed or
//! replaced without touching the block encoder, and the other way round.

use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::encoder::bitwriter::BitWriter;
use crate::encoder::block::{choose_max_block_end, deflate_bound, write_stored, BlockEncoder};
use crate::encoder::fast_matchfinder::{FastMatchFinder, FastParams};
use crate::encoder::hc_matchfinder::{HcMatchFinder, HcParams};
use crate::encoder::sequence::Sequence;

mod bitwriter;
mod block;
mod fast_matchfinder;
mod hc_matchfinder;
mod huffman;
mod sequence;
mod tables;

/// The highest compression level.
pub const MAX_LEVEL: u8 = 9;

/// Which match finder looks for repeated data.
///
/// Both produce the same kind of output, so they only differ in how much they
/// find and how fast. By default the level decides: [`Fast`](Self::Fast) for
/// levels 1 to 3, [`HashChain`](Self::HashChain) for 4 to 9.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MatchFinder {
    /// One hash table lookup per position, skipping ahead faster through data
    /// with no matches (zstd's fast strategy). The level sets the table size and
    /// the match length looked for.
    Fast,
    /// Hash chains searched up to a depth, with greedy or lazy parsing
    /// (libdeflate's levels 2 to 9). The level sets the search depth and the
    /// parsing.
    HashChain
}

/// Options for [`DeflateEncoder`].
///
/// ```
/// use zune_inflate::{DeflateEncoder, DeflateEncodingOptions, MatchFinder};
///
/// let options = DeflateEncodingOptions::default()
///     .set_level(4)
///     .set_match_finder(MatchFinder::Fast);
/// let compressed = DeflateEncoder::new_with_options(b"some data", options).encode_zlib();
/// ```
#[derive(Copy, Clone, Debug)]
pub struct DeflateEncodingOptions {
    level:        u8,
    match_finder: Option<MatchFinder>
}

impl Default for DeflateEncodingOptions {
    /// Level 6, the usual zlib default.
    fn default() -> Self {
        DeflateEncodingOptions {
            level:        6,
            match_finder: None
        }
    }
}

impl DeflateEncodingOptions {
    /// Set the compression level, from 0 (store without compressing) to 9
    /// (smallest output, slowest). Values above 9 are treated as 9.
    #[must_use]
    pub fn set_level(mut self, level: u8) -> Self {
        self.level = level.min(MAX_LEVEL);
        self
    }
    /// The compression level.
    pub const fn level(&self) -> u8 {
        self.level
    }
    /// Use this match finder instead of the one the level picks. It still uses
    /// the level's settings, and has no effect at level 0.
    #[must_use]
    pub fn set_match_finder(mut self, match_finder: MatchFinder) -> Self {
        self.match_finder = Some(match_finder);
        self
    }
    /// The match finder used at the current level.
    pub fn match_finder(&self) -> MatchFinder {
        self.match_finder.unwrap_or(if self.level <= 3 {
            MatchFinder::Fast
        } else {
            MatchFinder::HashChain
        })
    }
}

/// The match finders behind one interface.
enum AnyMatchFinder {
    Fast(FastMatchFinder),
    HashChain(Box<HcMatchFinder>)
}

impl AnyMatchFinder {
    fn new(options: &DeflateEncodingOptions) -> AnyMatchFinder {
        match options.match_finder() {
            MatchFinder::Fast => AnyMatchFinder::Fast(FastMatchFinder::new(FastParams::for_level(options.level))),
            MatchFinder::HashChain => {
                AnyMatchFinder::HashChain(Box::new(HcMatchFinder::new(HcParams::for_level(options.level))))
            }
        }
    }
    fn find_sequences(&mut self, data: &[u8], start: usize, end: usize, out: &mut Vec<Sequence>) {
        use crate::encoder::sequence::MatchFinder as _;
        match self {
            AnyMatchFinder::Fast(f) => f.find_sequences(data, start, end, out),
            AnyMatchFinder::HashChain(f) => f.find_sequences(data, start, end, out)
        }
    }
}

/// A deflate, zlib and gzip compressor.
///
/// ```
/// use zune_inflate::{DeflateDecoder, DeflateEncoder};
///
/// let data = b"some bytes, some bytes, some more bytes";
/// let zlib = DeflateEncoder::new(data).encode_zlib();
///
/// let decoded = DeflateDecoder::new(&zlib).decode_zlib().unwrap();
/// assert_eq!(decoded, data);
/// ```
///
/// The default level is 6; see [`DeflateEncodingOptions`] to change it.
pub struct DeflateEncoder<'a> {
    data:    &'a [u8],
    options: DeflateEncodingOptions
}

impl<'a> DeflateEncoder<'a> {
    /// Create an encoder for `data`, at level 6.
    pub fn new(data: &'a [u8]) -> DeflateEncoder<'a> {
        DeflateEncoder::new_with_options(data, DeflateEncodingOptions::default())
    }
    /// Create an encoder for `data` with the given options.
    pub fn new_with_options(data: &'a [u8], options: DeflateEncodingOptions) -> DeflateEncoder<'a> {
        DeflateEncoder { data, options }
    }

    /// Compress `data` as a raw deflate stream, with no header or checksum.
    pub fn encode_deflate(&mut self) -> Vec<u8> {
        self.deflate_into(Vec::new())
    }

    /// Compress `data` as a zlib stream: a 2 byte header, the deflate stream and
    /// an Adler-32 checksum.
    #[cfg(feature = "zlib")]
    pub fn encode_zlib(&mut self) -> Vec<u8> {
        const ZLIB_CM_DEFLATE: u16 = 8;
        const ZLIB_CINFO_32K_WINDOW: u16 = 7;
        // the level hint zlib writes: fastest, fast, default, best
        let level_hint: u16 = match self.options.level {
            0 | 1 => 0,
            2..=5 => 1,
            6 => 2,
            _ => 3
        };
        let mut header = (ZLIB_CINFO_32K_WINDOW << 12) | (ZLIB_CM_DEFLATE << 8) | (level_hint << 6);
        header += 31 - header % 31;

        let mut out = Vec::new();
        out.extend_from_slice(&header.to_be_bytes());
        let mut out = self.deflate_into(out);
        out.extend_from_slice(&crate::utils::calc_adler_hash(self.data).to_be_bytes());
        out
    }

    /// Compress `data` as a gzip stream: a 10 byte header with no file name or
    /// time, the deflate stream, a CRC-32 and the input size.
    #[cfg(feature = "gzip")]
    pub fn encode_gzip(&mut self) -> Vec<u8> {
        let extra_flags = match self.options.level {
            0 | 1 => 4,
            9 => 2,
            _ => 0
        };
        // magic, deflate, no flags, no time, extra flags, unknown OS
        let header = [0x1F, 0x8B, 8, 0, 0, 0, 0, 0, extra_flags, 255];
        let mut out = Vec::new();
        out.extend_from_slice(&header);
        let mut out = self.deflate_into(out);
        out.extend_from_slice(&(!crate::crc::crc32(self.data, !0)).to_le_bytes());
        out.extend_from_slice(&(self.data.len() as u32).to_le_bytes());
        out
    }

    /// Append the deflate stream for `data` to `out`.
    fn deflate_into(&mut self, mut out: Vec<u8>) -> Vec<u8> {
        let start = out.len();
        out.resize(start + deflate_bound(self.data.len()), 0);
        let written = match self.deflate_to_slice(&mut out[start..], self.options.level) {
            Some(written) => written,
            // cannot happen with the bound above; store the data if it does
            None => self
                .deflate_to_slice(&mut out[start..], 0)
                .expect("stored blocks fit in deflate_bound")
        };
        out.truncate(start + written);
        // the bound is about the input size; don't keep it all for small output
        if out.capacity() > 2 * out.len() + 64 {
            out.shrink_to_fit();
        }
        out
    }

    /// Write the deflate stream for `data` to `dest`, returning the number of
    /// bytes written, or `None` if `dest` was too small.
    fn deflate_to_slice(&mut self, dest: &mut [u8], level: u8) -> Option<usize> {
        let data = self.data;
        let mut writer = BitWriter::new(dest);
        if level == 0 {
            write_stored(data, true, &mut writer);
        } else {
            let mut finder = AnyMatchFinder::new(&self.options);
            let mut blocks = BlockEncoder::new();
            let mut sequences = Vec::new();
            let mut start = 0;
            loop {
                let end = choose_max_block_end(start, data.len());
                sequences.clear();
                finder.find_sequences(data, start, end, &mut sequences);
                debug_assert_eq!(sequences.iter().map(Sequence::input_len).sum::<usize>(), end - start);
                let is_last = end == data.len();
                blocks.encode_chunk(data, start, &sequences, is_last, &mut writer);
                start = end;
                if is_last || writer.overflowed() {
                    break;
                }
            }
        }
        if writer.overflowed() {
            return None;
        }
        Some(writer.finish())
    }
}
