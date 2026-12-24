/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! The Adler-32 checksum after the image data, which is compared when
//! `inflate_set_confirm_adler` asks for it.

use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;
use zune_png::PngDecoder;

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    let mut crc = !0_u32;
    for &byte in &out[start..] {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

/// A gray image of 5 by 3 pixels in one stored block, with `adler` after it.
/// The image data is cut into IDAT chunks `cut` bytes before its end
fn png(pixels: &[u8; 15], adler: u32, cut: usize) -> Vec<u8> {
    let mut raw = Vec::new();
    for row in pixels.chunks(5) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01, 1];
    zlib.extend_from_slice(&(raw.len() as u16).to_le_bytes());
    zlib.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut png, b"IHDR", &[0, 0, 0, 5, 0, 0, 0, 3, 8, 0, 0, 0, 0]);
    let (first, second) = zlib.split_at(zlib.len() - cut);
    chunk(&mut png, b"IDAT", first);
    if !second.is_empty() {
        chunk(&mut png, b"IDAT", second);
    }
    chunk(&mut png, b"IEND", &[]);
    png
}

fn adler32(pixels: &[u8; 15]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for row in pixels.chunks(5) {
        for &byte in [0].iter().chain(row) {
            a = (a + u32::from(byte)) % 65521;
            b = (b + a) % 65521;
        }
    }
    (b << 16) | a
}

#[test]
fn checksum_is_compared_when_asked_for() {
    let pixels: [u8; 15] = core::array::from_fn(|i| (i * 17) as u8);
    let right = adler32(&pixels);
    // the checksum in one chunk with the data, in its own, and cut in two
    for cut in [0, 4, 2] {
        for confirm in [false, true] {
            let options = DecoderOptions::default().inflate_set_confirm_adler(confirm);
            let what = format!("cut {cut}, confirm {confirm}");

            let data = png(&pixels, right, cut);
            let mut decoder = PngDecoder::new_with_options(ZCursor::new(&data), options);
            assert_eq!(decoder.decode_raw().expect(&what), pixels, "{what}");

            let data = png(&pixels, right ^ 1, cut);
            let mut decoder = PngDecoder::new_with_options(ZCursor::new(&data), options);
            let decoded = decoder.decode_raw();
            if confirm {
                assert!(decoded.is_err(), "{what}: a wrong checksum is accepted");
            } else {
                assert_eq!(decoded.expect(&what), pixels, "{what}");
            }
        }
    }
}
