/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! The Huffman 1D coding of an OS/2 bitmap, which is the one dimensional coding
//! of ITU-T T.4 ("Group 3"). A row is runs of white and of black pixels in turn,
//! the first of them white.

use alloc::vec;
use alloc::vec::Vec;

use crate::BmpDecoderErrors;

/// The bits of a code, its value, and the length of the run it stands for
type Code = (u8, u16, u16);

/// The codes of a run of white pixels
#[rustfmt::skip]
const WHITE: [Code; 91] = [
    (8, 0b110101, 0), (6, 0b111, 1), (4, 0b111, 2), (4, 0b1000, 3), (4, 0b1011, 4),
    (4, 0b1100, 5), (4, 0b1110, 6), (4, 0b1111, 7), (5, 0b10011, 8), (5, 0b10100, 9),
    (5, 0b111, 10), (5, 0b1000, 11), (6, 0b1000, 12), (6, 0b11, 13), (6, 0b110100, 14),
    (6, 0b110101, 15), (6, 0b101010, 16), (6, 0b101011, 17), (7, 0b100111, 18), (7, 0b1100, 19),
    (7, 0b1000, 20), (7, 0b10111, 21), (7, 0b11, 22), (7, 0b100, 23), (7, 0b101000, 24),
    (7, 0b101011, 25), (7, 0b10011, 26), (7, 0b100100, 27), (7, 0b11000, 28), (8, 0b10, 29),
    (8, 0b11, 30), (8, 0b11010, 31), (8, 0b11011, 32), (8, 0b10010, 33), (8, 0b10011, 34),
    (8, 0b10100, 35), (8, 0b10101, 36), (8, 0b10110, 37), (8, 0b10111, 38), (8, 0b101000, 39),
    (8, 0b101001, 40), (8, 0b101010, 41), (8, 0b101011, 42), (8, 0b101100, 43),
    (8, 0b101101, 44), (8, 0b100, 45), (8, 0b101, 46), (8, 0b1010, 47), (8, 0b1011, 48),
    (8, 0b1010010, 49), (8, 0b1010011, 50), (8, 0b1010100, 51), (8, 0b1010101, 52),
    (8, 0b100100, 53), (8, 0b100101, 54), (8, 0b1011000, 55), (8, 0b1011001, 56),
    (8, 0b1011010, 57), (8, 0b1011011, 58), (8, 0b1001010, 59), (8, 0b1001011, 60),
    (8, 0b110010, 61), (8, 0b110011, 62), (8, 0b110100, 63), (5, 0b11011, 64), (5, 0b10010, 128),
    (6, 0b10111, 192), (7, 0b110111, 256), (8, 0b110110, 320), (8, 0b110111, 384),
    (8, 0b1100100, 448), (8, 0b1100101, 512), (8, 0b1101000, 576), (8, 0b1100111, 640),
    (9, 0b11001100, 704), (9, 0b11001101, 768), (9, 0b11010010, 832), (9, 0b11010011, 896),
    (9, 0b11010100, 960), (9, 0b11010101, 1024), (9, 0b11010110, 1088), (9, 0b11010111, 1152),
    (9, 0b11011000, 1216), (9, 0b11011001, 1280), (9, 0b11011010, 1344), (9, 0b11011011, 1408),
    (9, 0b10011000, 1472), (9, 0b10011001, 1536), (9, 0b10011010, 1600), (6, 0b11000, 1664),
    (9, 0b10011011, 1728)
];

/// The codes of a run of black pixels
#[rustfmt::skip]
const BLACK: [Code; 91] = [
    (10, 0b110111, 0), (3, 0b10, 1), (2, 0b11, 2), (2, 0b10, 3), (3, 0b11, 4), (4, 0b11, 5),
    (4, 0b10, 6), (5, 0b11, 7), (6, 0b101, 8), (6, 0b100, 9), (7, 0b100, 10), (7, 0b101, 11),
    (7, 0b111, 12), (8, 0b100, 13), (8, 0b111, 14), (9, 0b11000, 15), (10, 0b10111, 16),
    (10, 0b11000, 17), (10, 0b1000, 18), (11, 0b1100111, 19), (11, 0b1101000, 20),
    (11, 0b1101100, 21), (11, 0b110111, 22), (11, 0b101000, 23), (11, 0b10111, 24),
    (11, 0b11000, 25), (12, 0b11001010, 26), (12, 0b11001011, 27), (12, 0b11001100, 28),
    (12, 0b11001101, 29), (12, 0b1101000, 30), (12, 0b1101001, 31), (12, 0b1101010, 32),
    (12, 0b1101011, 33), (12, 0b11010010, 34), (12, 0b11010011, 35), (12, 0b11010100, 36),
    (12, 0b11010101, 37), (12, 0b11010110, 38), (12, 0b11010111, 39), (12, 0b1101100, 40),
    (12, 0b1101101, 41), (12, 0b11011010, 42), (12, 0b11011011, 43), (12, 0b1010100, 44),
    (12, 0b1010101, 45), (12, 0b1010110, 46), (12, 0b1010111, 47), (12, 0b1100100, 48),
    (12, 0b1100101, 49), (12, 0b1010010, 50), (12, 0b1010011, 51), (12, 0b100100, 52),
    (12, 0b110111, 53), (12, 0b111000, 54), (12, 0b100111, 55), (12, 0b101000, 56),
    (12, 0b1011000, 57), (12, 0b1011001, 58), (12, 0b101011, 59), (12, 0b101100, 60),
    (12, 0b1011010, 61), (12, 0b1100110, 62), (12, 0b1100111, 63), (10, 0b1111, 64),
    (12, 0b11001000, 128), (12, 0b11001001, 192), (12, 0b1011011, 256), (12, 0b110011, 320),
    (12, 0b110100, 384), (12, 0b110101, 448), (13, 0b1101100, 512), (13, 0b1101101, 576),
    (13, 0b1001010, 640), (13, 0b1001011, 704), (13, 0b1001100, 768), (13, 0b1001101, 832),
    (13, 0b1110010, 896), (13, 0b1110011, 960), (13, 0b1110100, 1024), (13, 0b1110101, 1088),
    (13, 0b1110110, 1152), (13, 0b1110111, 1216), (13, 0b1010010, 1280), (13, 0b1010011, 1344),
    (13, 0b1010100, 1408), (13, 0b1010101, 1472), (13, 0b1011010, 1536), (13, 0b1011011, 1600),
    (13, 0b1100100, 1664), (13, 0b1100101, 1728)
];

/// The codes of a longer run of either
#[rustfmt::skip]
const LONG: [Code; 13] = [
    (11, 0b1000, 1792), (11, 0b1100, 1856), (11, 0b1101, 1920), (12, 0b10010, 1984),
    (12, 0b10011, 2048), (12, 0b10100, 2112), (12, 0b10101, 2176), (12, 0b10110, 2240),
    (12, 0b10111, 2304), (12, 0b11100, 2368), (12, 0b11101, 2432), (12, 0b11110, 2496),
    (12, 0b11111, 2560)
];

/// The most bits a code has
const LONGEST: u8 = 13;

/// Bits of a stream, the highest of a byte first
struct Bits<'a> {
    bytes: &'a [u8],
    at:    usize
}

impl Bits<'_> {
    /// The next `count` bits, where those past the end are zero
    fn peek(&self, count: u8) -> u16 {
        (self.at..self.at + usize::from(count)).fold(0, |bits, at| {
            let byte = self.bytes.get(at / 8).copied().unwrap_or(0);
            bits << 1 | u16::from(byte >> (7 - at % 8) & 1)
        })
    }

    fn is_past_end(&self) -> bool {
        self.at > self.bytes.len() * 8
    }

    /// Skip an end of line code, and the zeros that may fill the space before it
    fn skip_end_of_line(&mut self) {
        if self.peek(11) == 0 {
            while !self.is_past_end() && self.peek(1) == 0 {
                self.at += 1;
            }
            self.at += 1;
        }
    }

    /// The length of the next run, whose codes are `codes`
    fn run(&mut self, codes: &[Code]) -> Result<usize, BmpDecoderErrors> {
        let mut run = 0;
        loop {
            let next = self.peek(LONGEST);
            let code = codes
                .iter()
                .chain(&LONG)
                .find(|(length, code, _)| next >> (LONGEST - length) == *code);
            // no code is all zeros, which is what there is past the end
            self.at += usize::from(code.map_or(LONGEST, |(length, ..)| *length));
            if self.is_past_end() {
                return Err(BmpDecoderErrors::GenericStatic(
                    "The Huffman codes end before the image does"
                ));
            }
            let (_, _, pixels) =
                code.ok_or(BmpDecoderErrors::GenericStatic("Invalid Huffman code"))?;
            run += usize::from(*pixels);
            // a run of 64 pixels or more goes on with the rest of its length
            if *pixels < 64 {
                return Ok(run);
            }
        }
    }
}

/// Decode rows of `width` pixels until `height` of them are there, to one byte a
/// pixel: 0 for white and 1 for black, in the order of the stream
pub(crate) fn decode_huffman_1d(
    bytes: &[u8], width: usize, height: usize
) -> Result<Vec<u8>, BmpDecoderErrors> {
    let size = width
        .checked_mul(height)
        .ok_or(BmpDecoderErrors::OverFlowOccurred)?;
    let mut pixels = vec![0; size];
    let mut bits = Bits { bytes, at: 0 };

    for row in pixels.chunks_exact_mut(width) {
        bits.skip_end_of_line();
        let mut at = 0;
        let mut is_black = false;
        while at < width {
            let run = bits.run(if is_black { &BLACK } else { &WHITE })?;
            row.get_mut(at..at + run)
                .ok_or(BmpDecoderErrors::GenericStatic(
                    "A run of pixels goes past the end of its row"
                ))?
                .fill(u8::from(is_black));
            at += run;
            is_black = !is_black;
        }
    }
    Ok(pixels)
}
