/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! PackBits, a run length encoding of bytes

use alloc::vec::Vec;

use super::Stop;

/// Longest run or literal
const MAX_RUN: usize = 128;

/// Decode `data` until `out` is full. Returns how much was written and why
/// decoding stopped.
pub(crate) fn decode(data: &[u8], out: &mut [u8]) -> (usize, Stop) {
    let mut written = 0;
    let mut input = data;
    while written < out.len() {
        let Some((&header, rest)) = input.split_first() else {
            return (written, Stop::EndOfData);
        };
        input = rest;
        let room = out.len() - written;
        match header as i8 {
            // does nothing
            -128 => {}
            literals @ 0.. => {
                let wanted = literals as usize + 1;
                let length = wanted.min(input.len()).min(room);
                out[written..written + length].copy_from_slice(&input[..length]);
                input = &input[length..];
                written += length;
            }
            repeats => {
                let Some((&value, rest)) = input.split_first() else {
                    return (written, Stop::EndOfData);
                };
                input = rest;
                let length = (1 + usize::from(repeats.unsigned_abs())).min(room);
                out[written..written + length].fill(value);
                written += length;
            }
        }
    }
    (written, Stop::Full)
}

/// Compress one row, appending to `out`. The specification asks for rows to be
/// compressed on their own.
pub(crate) fn encode_row(row: &[u8], out: &mut Vec<u8>) {
    let mut rest = row;
    while let Some(&first) = rest.first() {
        let run = rest
            .iter()
            .take(MAX_RUN)
            .take_while(|&&b| b == first)
            .count();
        if run >= 2 {
            out.push((1 - run as i32) as u8);
            out.push(first);
            rest = &rest[run..];
            continue;
        }
        // literals until the next run of three, shorter ones save nothing
        let length = rest
            .windows(3)
            .take(MAX_RUN)
            .position(|w| w[0] == w[1] && w[1] == w[2])
            .unwrap_or(rest.len())
            .clamp(1, MAX_RUN);
        out.push((length - 1) as u8);
        out.extend_from_slice(&rest[..length]);
        rest = &rest[length..];
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::{decode, encode_row};
    use crate::compression::Stop;

    #[test]
    fn example_of_the_specification() {
        let packed = [
            0xFE, 0xAA, 0x02, 0x80, 0x00, 0x2A, 0xFD, 0xAA, 0x03, 0x80, 0x00, 0x2A, 0x22, 0xF7,
            0xAA,
        ];
        let expected = [
            0xAA, 0xAA, 0xAA, 0x80, 0x00, 0x2A, 0xAA, 0xAA, 0xAA, 0xAA, 0x80, 0x00, 0x2A, 0x22,
            0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA,
        ];
        let mut out = [0; 24];
        assert_eq!(decode(&packed, &mut out), (24, Stop::Full));
        assert_eq!(out, expected);
        let mut encoded = Vec::new();
        encode_row(&expected, &mut encoded);
        assert_eq!(encoded, packed);
    }

    #[test]
    fn rows_round_trip() {
        for length in [1, 2, 3, 127, 128, 129, 130, 255, 256, 257, 1000] {
            for period in [1, 2, 3, 5, 200, 5000] {
                let row: Vec<u8> = (0..length).map(|i| (i / period) as u8).collect();
                let mixed: Vec<u8> = (0..length).map(|i| (i * i / period) as u8).collect();
                for row in [row, mixed] {
                    let mut encoded = Vec::new();
                    encode_row(&row, &mut encoded);
                    let mut out = vec![0; length];
                    assert_eq!(decode(&encoded, &mut out), (length, Stop::Full));
                    assert!(out == row);
                }
            }
        }
    }
}
