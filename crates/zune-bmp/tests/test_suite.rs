/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! The kinds of [bmpsuite](https://entropymine.com/jason/bmpsuite/) that are in
//! `test-images/bmp`, held to another of its files that has the same picture

use zune_bmp::{probe_bmp, BmpDecoder, BmpDecoderErrors};
use zune_core::bytestream::ZCursor;

fn read(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../../test-images/bmp/{name}.bmp",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).unwrap()
}

fn decode(data: &[u8]) -> Result<Vec<u8>, BmpDecoderErrors> {
    BmpDecoder::new(ZCursor::new(data)).decode()
}

fn assert_refused(data: &[u8], words: &str) {
    let error = format!("{:?}", decode(data).unwrap_err());
    assert!(error.contains(words), "{error}");
}

#[test]
fn test_huffman_1d() {
    let expected = decode(&read("pal1")).unwrap();
    let mut data = read("pal1huffmsb");
    assert_eq!(decode(&data).unwrap(), expected);

    // the codes end in the middle of the image
    data.truncate(1000);
    assert_refused(&data, "Huffman codes end");
}

#[test]
fn test_rle24() {
    let expected = decode(&read("pal8")).unwrap();
    assert_eq!(decode(&read("rgb24rle24")).unwrap(), expected);
}

#[test]
fn test_alpha_bitfields() {
    let expected = decode(&read("rgba32h56")).unwrap();
    assert_eq!(decode(&read("rgba32abf")).unwrap(), expected);
}

#[test]
fn test_os2_header_of_16_bytes() {
    let expected = decode(&read("pal8")).unwrap();
    assert_eq!(decode(&read("pal8os2v2-16")).unwrap(), expected);
}

/// An array of one image is a header of 14 bytes before it, and the offset of the
/// pixels is from the start of the array
#[test]
fn test_bitmap_array() {
    let image = read("pal8os2");
    let mut data = b"BA".to_vec();
    data.extend(40_u32.to_le_bytes());
    data.extend([0; 8]);
    data.extend(&image);
    let pixels_at = u32::from_le_bytes(image[10..14].try_into().unwrap()) + 14;
    data[24..28].copy_from_slice(&pixels_at.to_le_bytes());

    assert!(probe_bmp(&data));
    assert_eq!(decode(&data).unwrap(), decode(&image).unwrap());
}

/// Samples are linear, 8192 is 1.0, and one outside 0.0 to 1.0 is cut
#[test]
fn test_64_bit() {
    let mut data = read("rgb24")[..54].to_vec();
    data[18] = 2;
    data[22] = 1;
    data[28] = 64;
    for sample in [0_i16, 4096, 8192, 8192, -5, 9000, 1, 4096] {
        data.extend(sample.to_le_bytes());
    }
    assert_eq!(decode(&data).unwrap(), [255, 188, 0, 255, 0, 255, 0, 128]);
}

/// A 4x2 image of 8 bits a pixel with two colors, in these run lengths
fn runs(codes: &[u8]) -> Vec<u8> {
    let mut data = read("pal8rle")[..54].to_vec();
    data[10..14].copy_from_slice(&62_u32.to_le_bytes());
    data[18] = 4;
    data[22] = 2;
    data[46] = 2;
    data.extend([0, 0, 0, 0, 9, 9, 9, 0]);
    data.extend(codes);
    data
}

#[test]
fn test_runs_stay_in_the_image() {
    let pixels = decode(&runs(&[4, 1, 0, 0, 0, 3, 1, 0, 1, 0, 1, 1])).unwrap();
    let indices: Vec<u8> = pixels.chunks_exact(3).map(|p| p[0] / 9).collect();
    assert_eq!(indices, [1, 0, 1, 1, 1, 1, 1, 1]);

    for codes in [
        &[5, 1, 0, 1][..],
        &[3, 1, 0, 3, 1, 1, 1, 0, 0, 1],
        &[0, 2, 5, 0, 0, 1],
        &[0, 2, 0, 3, 0, 1]
    ] {
        assert_refused(&runs(codes), "outside the image");
    }
    // they end before the image does
    assert!(decode(&runs(&[4, 1, 0, 0])).is_err());
}

#[test]
fn test_broken_headers() {
    let change = |name: &str, at: usize, value: u32| {
        let mut data = read(name);
        data[at..at + 4].copy_from_slice(&value.to_le_bytes());
        data
    };
    assert_refused(&change("pal8", 46, 253), "A palette of 253 colors");
    assert_refused(&change("pal8", 46, 101), "not in the palette");
    assert_refused(&change("pal8", 26, 2 | 8 << 16), "planes");
    assert_refused(&change("pal8", 18, -127_i32 as u32), "width is negative");
    assert_refused(&change("pal8rle", 22, -64_i32 as u32), "from the top down");
    assert_refused(&change("pal8", 30, 2), "8 bits a pixel");
}

/// A file that is cut short gives an error, and no pixels that are made up
#[test]
fn test_cut_short() {
    for name in [
        "pal8", "pal8rle", "pal4rle", "rgb16", "rgb24", "rgb32", "rgb32bf"
    ] {
        let data = read(name);
        assert!(decode(&data).is_ok(), "{name}");
        assert!(decode(&data[..data.len() / 2]).is_err(), "{name}");
    }
}

/// A sample of any number of bits is scaled to 8 and rounded, as in the reference
/// images of the suite
#[test]
fn test_masked_samples_are_scaled() {
    for (mask, sample, expected) in [
        (0x1_u32, 1_u32, 255),
        (0x1F, 3, 25),
        (0x3F, 6, 24),
        (0x3F, 7, 28),
        (0xFF, 77, 77),
        (0x3FF, 99, 25),
        (0xFFFF_FFFF, 0x8080_8080, 128)
    ] {
        let mut data = read("rgb32bf")[..54].to_vec();
        data[10..14].copy_from_slice(&66_u32.to_le_bytes());
        data[18] = 1;
        data[22] = 1;
        data.extend(
            [mask, mask, mask]
                .iter()
                .flat_map(|mask| mask.to_le_bytes())
        );
        data.extend(sample.to_le_bytes());
        let pixel = decode(&data).unwrap();
        assert_eq!(
            pixel,
            [expected, expected, expected, 255],
            "{sample} of {mask:#x}"
        );
    }
}
