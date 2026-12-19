/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Samples of 33 to 63 bits, which are not whole bytes and are unpacked bit by
//! bit, into 64 bits.

use zune_core::bytestream::ZCursor;
use zune_tiff::{TiffDecoder, TiffSamples};

/// A little endian, gray file of one row holding `values`, each `bits` bits
/// wide, highest bit first. With `predictor` they are differences, stored in
/// zlib without compression, as predictors need LZW or deflate.
fn file(bits: u16, values: &[u64], predictor: bool) -> Vec<u8> {
    let mut raster = Vec::new();
    let (mut buffer, mut available) = (0_u128, 0);
    for &value in values {
        buffer = buffer << bits | u128::from(value);
        available += u32::from(bits);
        while available >= 8 {
            available -= 8;
            raster.push((buffer >> available) as u8);
        }
    }
    if available > 0 {
        raster.push((buffer << (8 - available)) as u8);
    }
    if predictor {
        raster = zlib_stored(&raster);
    }

    // tag, type (3 is short, 4 is long) and value
    let entries: [(u16, u16, u32); 10] = [
        (256, 4, values.len() as u32),
        (257, 4, 1),
        (258, 3, u32::from(bits)),
        (259, 3, if predictor { 8 } else { 1 }),
        (262, 3, 1),
        (273, 4, 8 + 2 + 10 * 12 + 4),
        (277, 3, 1),
        (278, 4, 1),
        (279, 4, raster.len() as u32),
        (317, 3, if predictor { 2 } else { 1 }),
    ];
    let mut data = b"II*\0\x08\0\0\0".to_vec();
    data.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, kind, value) in entries {
        data.extend_from_slice(&tag.to_le_bytes());
        data.extend_from_slice(&kind.to_le_bytes());
        data.extend_from_slice(&1_u32.to_le_bytes());
        data.extend_from_slice(&value.to_le_bytes());
    }
    data.extend_from_slice(&0_u32.to_le_bytes());
    data.extend_from_slice(&raster);
    data
}

/// `data` as one stored deflate block in a zlib stream
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    let length = data.len() as u16;
    let mut out = vec![0x78, 0x01, 0x01];
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&(!length).to_le_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(&(b << 16 | a).to_be_bytes());
    out
}

/// Decode a file of one row of `bits` bit samples
fn decode(bits: u16, values: &[u64], predictor: bool) -> Vec<u64> {
    let data = file(bits, values, predictor);
    let samples = TiffDecoder::new(ZCursor::new(&data))
        .decode_samples()
        .unwrap();
    let TiffSamples::U64(samples) = samples else {
        panic!("{bits} bits should give 64 bit samples");
    };
    samples
}

/// A sample can start up to 7 bits into a byte, so up to 71 bits are read for
/// one, more than a `u64` holds
#[test]
fn samples_wider_than_57_bits_keep_their_high_bits() {
    for bits in 33..=63 {
        let max = (1_u64 << bits) - 1;
        let values = [
            0,
            max,
            0x0123_4567_89ab_cdef & max,
            0,
            max,
            0xfedc_ba98_7654_3210 & max,
            0,
            0,
            max,
        ];
        assert_eq!(decode(bits, &values, false), values, "{bits} bits");
    }
}

/// Sums of differences wrap at the size of the sample, not at 64 bits
#[test]
fn predicted_samples_wrap_at_their_size() {
    for bits in 33..=63 {
        let max = (1_u64 << bits) - 1;
        // 1, then 1 - 1 and 0 - 1
        assert_eq!(decode(bits, &[1, max, max], true), [1, 0, max], "{bits} bits");
    }
}
