/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use zune_core::bytestream::ZCursor;
use zune_psd::PSDDecoder;

/// An uncompressed image of 2 by 2 pixels, `planes` has the samples of each
/// channel after each other
fn psd(channels: u16, depth: u16, planes: &[u8]) -> Vec<u8> {
    let mut data = b"8BPS\x00\x01\0\0\0\0\0\0".to_vec();
    data.extend(channels.to_be_bytes());
    data.extend([0, 0, 0, 2, 0, 0, 0, 2]);
    data.extend(depth.to_be_bytes());
    // RGB, three empty sections, and no compression
    data.extend([0, 3]);
    data.extend([0; 12]);
    data.extend([0, 0]);
    data.extend(planes);
    data
}

#[test]
fn eight_bit_planes_are_read_to_the_end() {
    let data = psd(3, 8, &[1, 2, 3, 4, 11, 12, 13, 14, 21, 22, 23, 24]);
    let pixels = PSDDecoder::new(ZCursor::new(data)).decode().unwrap();
    assert_eq!(
        pixels.u8().unwrap(),
        [1, 11, 21, 2, 12, 22, 3, 13, 23, 4, 14, 24]
    );
}

#[test]
fn sixteen_bit_samples_are_big_endian() {
    let planes: Vec<u8> = (0x0102_u16..).take(12).flat_map(u16::to_be_bytes).collect();
    let pixels = PSDDecoder::new(ZCursor::new(psd(3, 16, &planes)))
        .decode()
        .unwrap();
    assert_eq!(pixels.u16().unwrap()[..4], [0x0102, 0x0106, 0x010A, 0x0103]);
}

#[test]
fn white_matte_is_removed_from_sixteen_bits() {
    // half transparent black over white
    let samples = [0x8000_u16; 16].map(u16::to_be_bytes).concat();
    let pixels = PSDDecoder::new(ZCursor::new(psd(4, 16, &samples)))
        .decode()
        .unwrap()
        .u16()
        .unwrap();
    assert!(pixels[0] <= 2, "{}", pixels[0]);
    assert_eq!(pixels[3], 0x8000);
}
