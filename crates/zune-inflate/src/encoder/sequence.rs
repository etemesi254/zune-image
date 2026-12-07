/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! The tokens that connect the match finders to the block encoder.

use alloc::vec::Vec;

/// A run of literal bytes followed by an optional match.
///
/// The literal bytes are not stored: they are the next `literals` bytes of the
/// input. A `length` of 0 means there is no match, which is how trailing literals
/// are represented.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Sequence {
    /// How many literal bytes come before the match
    pub literals: u32,
    /// Match length, 3..=258, or 0 for no match
    pub length:   u16,
    /// How far back the match copies from, 1..=32768 (unused without a match)
    pub offset:   u16
}

impl Sequence {
    /// Number of input bytes this sequence covers.
    #[inline(always)]
    pub fn input_len(&self) -> usize {
        self.literals as usize + usize::from(self.length)
    }
}

/// Collects the output of a match finder.
///
/// Literals are accumulated until a match is added, so a finder only reports what
/// it decided at each position.
pub struct SequenceWriter<'a> {
    out:      &'a mut Vec<Sequence>,
    literals: u32
}

impl<'a> SequenceWriter<'a> {
    pub fn new(out: &'a mut Vec<Sequence>) -> SequenceWriter<'a> {
        SequenceWriter { out, literals: 0 }
    }
    /// The next `count` input bytes are literals.
    #[inline(always)]
    pub fn literals(&mut self, count: usize) {
        self.literals += count as u32;
    }
    /// The literals added so far are followed by this match.
    #[inline(always)]
    pub fn add_match(&mut self, length: usize, offset: usize) {
        debug_assert!((3..=258).contains(&length), "length {length}");
        debug_assert!((1..=32768).contains(&offset), "offset {offset}");
        self.out.push(Sequence {
            literals: self.literals,
            length:   length as u16,
            // 32768 does not fit in an i16 but does in a u16
            offset:   offset as u16
        });
        self.literals = 0;
    }
    /// Finish: any literals not followed by a match become a final sequence.
    pub fn finish(self) {
        if self.literals > 0 {
            self.out.push(Sequence {
                literals: self.literals,
                length:   0,
                offset:   0
            });
        }
    }
}

/// Finds repeated data in the input and reports it as [`Sequence`]s.
///
/// Every match finder produces the same kind of output, so the block encoder does
/// not depend on which one is used.
pub trait MatchFinder {
    /// Parse `data[start..end]` into sequences, appended to `out`.
    ///
    /// The sequences cover exactly `end - start` bytes. Matches may copy from up to
    /// 32 KiB before `start`, and never extend past `end`. The finder is called
    /// with consecutive ranges of the same `data`, starting at 0, and may keep
    /// state from earlier calls.
    fn find_sequences(&mut self, data: &[u8], start: usize, end: usize, out: &mut Vec<Sequence>);
}
