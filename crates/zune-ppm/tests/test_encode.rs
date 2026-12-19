/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! What the encoder writes decodes back to the same image

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
use zune_core::result::DecodingResult;
use zune_ppm::{PPMDecoder, PPMEncoder};

const COLORSPACES: [ColorSpace; 4] = [
    ColorSpace::Luma,
    ColorSpace::LumaA,
    ColorSpace::RGB,
    ColorSpace::RGBA,
];

#[test]
fn encoded_images_decode_the_same() {
    let (width, height) = (7, 5);
    for colorspace in COLORSPACES {
        for depth in [BitDepth::Eight, BitDepth::Sixteen] {
            let size = width * height * colorspace.num_components() * depth.size_of();
            let data: Vec<u8> = (0..size).map(|i| (i * 37 % 256) as u8).collect();
            let options = EncoderOptions::new(width, height, colorspace, depth);

            let mut out = Vec::new();
            let written = PPMEncoder::new(&data, options).encode(&mut out).unwrap();
            assert_eq!(written, out.len());

            let mut decoder = PPMDecoder::new(ZCursor::new(&out));
            let pixels = decoder.decode().unwrap();
            assert_eq!(decoder.dimensions(), Some((width, height)));
            assert_eq!(decoder.colorspace(), Some(colorspace));
            let bytes = match pixels {
                DecodingResult::U8(v) => v,
                // the encoder takes 16 bit samples in native byte order
                DecodingResult::U16(v) => v.iter().flat_map(|s| s.to_ne_bytes()).collect(),
                _ => unreachable!(),
            };
            assert!(bytes == data, "{colorspace:?} {depth:?}");
        }
    }
}

#[test]
fn a_small_output_is_an_error() {
    let data = [0; 4 * 4];
    let options = EncoderOptions::new(2, 2, ColorSpace::RGBA, BitDepth::Eight);
    let mut out = [0; 16];
    assert!(PPMEncoder::new(&data, options).encode(&mut out[..]).is_err());
}
