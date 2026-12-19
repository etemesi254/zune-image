/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Encoding, read back with zune-tiff and the `tiff` crate, and reading what
//! the `tiff` crate writes

use core::num::NonZeroU32;
use std::io::Cursor;

use tiff::decoder::{Decoder, DecodingResult as Reference};
use tiff::encoder::{colortype, Compression as ReferenceCompression, DeflateLevel};
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
use zune_core::result::DecodingResult;
use zune_tiff::{
    tags, Alpha, Compression, TagValue, TiffDecoder, TiffEncoder, TiffEncoderErrors, TiffSamples,
};

const COMPRESSIONS: [Compression; 4] = [
    Compression::None,
    Compression::PackBits,
    Compression::Lzw,
    Compression::Deflate,
];

/// Values that change slowly, with some noise
fn values(count: usize) -> impl Iterator<Item = f64> + Clone {
    (0..count).map(|i| {
        let noise = (i * 7919 % 101) as f64 * 1e-4;
        (i as f64 * 0.013).sin() * 0.45 + 0.5 + noise
    })
}

/// The same image with every type of sample
fn all_samples(count: usize) -> Vec<TiffSamples> {
    let v = values(count);
    vec![
        TiffSamples::U8(v.clone().map(|v| (v * 255.0) as u8).collect()),
        TiffSamples::U16(v.clone().map(|v| (v * 65535.0) as u16).collect()),
        TiffSamples::U32(v.clone().map(|v| (v * 4e9) as u32).collect()),
        TiffSamples::U64(v.clone().map(|v| (v * 1e19) as u64).collect()),
        TiffSamples::I8(v.clone().map(|v| (v * 200.0 - 100.0) as i8).collect()),
        TiffSamples::I16(v.clone().map(|v| (v * 6e4 - 3e4) as i16).collect()),
        TiffSamples::I32(v.clone().map(|v| (v * 4e9 - 2e9) as i32).collect()),
        TiffSamples::I64(v.clone().map(|v| (v * 1e19 - 5e18) as i64).collect()),
        TiffSamples::F32(v.clone().map(|v| v as f32).collect()),
        TiffSamples::F64(v.collect()),
    ]
}

/// The first `components` samples of every pixel of `stored`
fn same(ours: &TiffSamples, theirs: &Reference, stored: usize, components: usize) -> bool {
    fn equal<T: PartialEq>(a: &[T], b: &[T], stored: usize, components: usize) -> bool {
        a.len() / stored == b.len() / components
            && a.chunks_exact(stored)
                .zip(b.chunks_exact(components))
                .all(|(a, b)| a[..components] == *b)
    }
    macro_rules! compare {
        ($($kind:ident),*) => {
            match (ours, theirs) {
                $((TiffSamples::$kind(a), Reference::$kind(b)) => {
                    equal(a, b, stored, components)
                })*
                _ => false,
            }
        };
    }
    compare!(U8, U16, U32, U64, I8, I16, I32, I64, F32, F64)
}

#[test]
fn all_types_round_trip() {
    let (width, height) = (61, 43);
    for colorspace in [
        ColorSpace::Luma,
        ColorSpace::LumaA,
        ColorSpace::RGB,
        ColorSpace::RGBA,
        ColorSpace::CMYK,
        ColorSpace::MultiBand(NonZeroU32::new(6).unwrap()),
    ] {
        let components = colorspace.num_components();
        for samples in all_samples(width * height * components) {
            for compression in COMPRESSIONS {
                for (predictor, big) in [(true, false), (false, true)] {
                    let mut encoder =
                        TiffEncoder::new_with_samples(&samples, width, height, colorspace);
                    encoder.set_compression(compression);
                    encoder.set_predictor(predictor);
                    encoder.set_big_tiff(big);
                    let mut data = Vec::new();
                    assert_eq!(encoder.encode(&mut data).unwrap(), data.len());
                    assert_eq!(data[2], if big { 43 } else { 42 });

                    let mut decoder = TiffDecoder::new(ZCursor::new(&data));
                    assert!(decoder.decode_samples().unwrap() == samples);
                    assert_eq!(decoder.colorspace(), Some(colorspace));

                    let mut reference = Decoder::new(Cursor::new(&data)).unwrap();
                    let read = reference.read_image().unwrap();
                    let found = usize::from(reference.colortype().unwrap().num_samples());
                    assert!(
                        same(&samples, &read, components, found),
                        "{colorspace:?} {compression:?} {predictor} {big}"
                    );
                }
            }
        }
    }
}

#[test]
fn files_of_the_tiff_crate_decode() {
    let (width, height) = (300, 211);
    macro_rules! check {
        ($color:ty, $kind:ident, $components:literal) => {
            let samples = all_samples(width * height * $components);
            let pixels = samples
                .iter()
                .find_map(|s| match s {
                    TiffSamples::$kind(v) => Some(v),
                    _ => None,
                })
                .unwrap();
            for compression in [
                ReferenceCompression::Uncompressed,
                ReferenceCompression::Packbits,
                ReferenceCompression::Lzw,
                ReferenceCompression::Deflate(DeflateLevel::Fast),
            ] {
                let mut data = Cursor::new(Vec::new());
                tiff::encoder::TiffEncoder::new(&mut data)
                    .unwrap()
                    .with_compression(compression)
                    .write_image::<$color>(width as u32, height as u32, pixels)
                    .unwrap();
                let mut decoder = TiffDecoder::new(ZCursor::new(data.get_ref()));
                assert!(decoder.decode_samples().unwrap() == TiffSamples::$kind(pixels.clone()));
            }
        };
    }
    check!(colortype::Gray8, U8, 1);
    check!(colortype::Gray16, U16, 1);
    check!(colortype::Gray32Float, F32, 1);
    check!(colortype::RGB8, U8, 3);
    check!(colortype::RGB16, U16, 3);
    check!(colortype::RGBA8, U8, 4);
    check!(colortype::RGB32Float, F32, 3);
    check!(colortype::CMYK8, U8, 4);
}

#[test]
fn images_from_options_round_trip() {
    let (width, height) = (80, 50);
    let count = width * height * 4;
    let eight: Vec<u8> = values(count).map(|v| (v * 255.0) as u8).collect();
    let sixteen: Vec<u16> = values(count).map(|v| (v * 65535.0) as u16).collect();
    let floats: Vec<f32> = values(count).map(|v| v as f32 * 3.0 - 1.0).collect();
    for (data, depth) in [
        (&eight[..], BitDepth::Eight),
        (bytemuck::cast_slice(&sixteen), BitDepth::Sixteen),
        (bytemuck::cast_slice(&floats), BitDepth::Float32),
    ] {
        let options = EncoderOptions::new(width, height, ColorSpace::RGBA, depth);
        let mut out = Vec::new();
        TiffEncoder::new(data, options).encode(&mut out).unwrap();
        let mut decoder = TiffDecoder::new(ZCursor::new(&out));
        match decoder.decode().unwrap() {
            DecodingResult::U8(v) => assert!(v == eight),
            DecodingResult::U16(v) => assert!(v == sixteen),
            // values outside of 0 to 1 are kept
            DecodingResult::F32(v) => assert!(v == floats),
            _ => unreachable!(),
        }
        assert_eq!(decoder.depth(), Some(depth));
    }
}

#[test]
fn pages_and_tags_are_written() {
    let first = vec![10_u8; 30 * 20 * 4];
    let second: Vec<u8> = values(40 * 10).map(|v| (v * 255.0) as u8).collect();
    let options = EncoderOptions::new(30, 20, ColorSpace::RGBA, BitDepth::Eight);
    let mut encoder = TiffEncoder::new(&first, options);
    encoder.set_alpha(Alpha::Premultiplied);
    encoder.set_icc_profile(&[1, 2, 3, 4, 5]);
    let software = TagValue::Ascii("zune-tiff".into());
    encoder
        .set_tag(tags::SOFTWARE, TagValue::Ascii("x".into()))
        .unwrap();
    encoder.set_tag(tags::SOFTWARE, software.clone()).unwrap();
    encoder
        .set_tag(tags::X_RESOLUTION, TagValue::Rational(vec![(300, 1)]))
        .unwrap();
    assert!(matches!(
        encoder.set_tag(tags::IMAGE_WIDTH, TagValue::Long(vec![1])),
        Err(TiffEncoderErrors::ReservedTag(tags::IMAGE_WIDTH))
    ));
    let options = EncoderOptions::new(40, 10, ColorSpace::Luma, BitDepth::Eight);
    encoder.add_page(&second, options);
    let mut out = Vec::new();
    encoder.encode(&mut out).unwrap();

    let mut decoder = TiffDecoder::new(ZCursor::new(&out));
    assert!(decoder.decode().unwrap().u8().unwrap() == first);
    assert_eq!(decoder.num_pages(), 2);
    assert!(decoder.is_premultiplied());
    assert_eq!(decoder.icc_profile().unwrap(), Some(vec![1, 2, 3, 4, 5]));
    assert_eq!(decoder.tag(tags::SOFTWARE).unwrap(), Some(software));
    assert_eq!(
        decoder.tag(tags::X_RESOLUTION).unwrap().unwrap().to_f64s(),
        Some(vec![300.0])
    );
    decoder.select_page(1).unwrap();
    assert!(decoder.decode().unwrap().u8().unwrap() == second);
    assert_eq!(decoder.icc_profile().unwrap(), None);
}

#[test]
fn invalid_input_is_refused() {
    let options = |width, colorspace| EncoderOptions::new(width, 1, colorspace, BitDepth::Eight);
    let encode = |options| TiffEncoder::new(&[0; 6], options).encode(&mut Vec::new());
    assert!(encode(options(2, ColorSpace::RGB)).is_ok());
    assert!(matches!(
        encode(options(3, ColorSpace::RGB)),
        Err(TiffEncoderErrors::WrongBufferSize(9, 6))
    ));
    assert!(matches!(
        encode(options(0, ColorSpace::RGB)),
        Err(TiffEncoderErrors::InvalidDimensions(0, 1))
    ));
    assert!(matches!(
        encode(options(2, ColorSpace::HSV)),
        Err(TiffEncoderErrors::UnsupportedColorspace(ColorSpace::HSV))
    ));
    let mut encoder = TiffEncoder::new(&[0; 6], options(2, ColorSpace::RGB));
    encoder.set_compression(Compression::Jpeg);
    assert!(matches!(
        encoder.encode(&mut Vec::new()),
        Err(TiffEncoderErrors::UnsupportedCompression(Compression::Jpeg))
    ));
}
