/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;
use zune_hdr::HdrDecoder;

fn decode(width: usize, height: usize, scanlines: &[u8]) -> Result<Vec<f32>, ()> {
    let mut file =
        format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {height} +X {width}\n").into_bytes();
    file.extend_from_slice(scanlines);
    HdrDecoder::new_with_options(ZCursor::new(file), DecoderOptions::default())
        .decode()
        .map_err(|_| ())
}

/// The red channel of every decoded pixel
fn reds(decoded: &[f32]) -> Vec<f32> {
    decoded.chunks_exact(3).map(|p| p[0]).collect()
}

fn pixel(red: u8) -> [u8; 4] {
    [red, 0, 0, 136]
}

#[test]
fn old_rle_repeats_the_previous_pixel_at_the_current_position() {
    let mut bytes = pixel(10).to_vec();
    bytes.extend_from_slice(&pixel(20));
    bytes.extend_from_slice(&[1, 1, 1, 2]);
    for red in [30, 40, 50, 60] {
        bytes.extend_from_slice(&pixel(red));
    }

    let decoded = decode(8, 1, &bytes).unwrap();
    assert_eq!(
        reds(&decoded),
        [10.0, 20.0, 20.0, 20.0, 30.0, 40.0, 50.0, 60.0]
    );
}

#[test]
fn old_rle_shifts_consecutive_markers_and_clips_runs_to_scanline() {
    let mut bytes = pixel(10).to_vec();
    bytes.extend_from_slice(&[1, 1, 1, 1]);
    // The second marker repeats 1 << 8 pixels, clipped to the rest of the scanline
    bytes.extend_from_slice(&[1, 1, 1, 1]);

    let decoded = decode(12, 1, &bytes).unwrap();
    assert_eq!(reds(&decoded), vec![10.0; 12]);
}

#[test]
fn old_rle_resets_shift_after_a_literal_pixel() {
    let mut bytes = pixel(10).to_vec();
    bytes.extend_from_slice(&[1, 1, 1, 1]);
    bytes.extend_from_slice(&pixel(20));
    bytes.extend_from_slice(&[1, 1, 1, 2]);
    bytes.extend_from_slice(&pixel(30));

    let decoded = decode(6, 1, &bytes).unwrap();
    assert_eq!(reds(&decoded), [10.0, 10.0, 20.0, 20.0, 20.0, 30.0]);
}

#[test]
fn old_rle_three_zero_markers_do_not_end_the_scanline() {
    // Three markers that repeat nothing, then pixels. The first row must be filled, and
    // the second row must start right after its own data.
    let mut bytes = pixel(10).to_vec();
    bytes.extend_from_slice(&[1, 1, 1, 0].repeat(3));
    for red in [20, 30, 40, 50, 60, 70, 80] {
        bytes.extend_from_slice(&pixel(red));
    }
    for red in 11..=18 {
        bytes.extend_from_slice(&pixel(red));
    }

    let decoded = decode(8, 2, &bytes).unwrap();
    assert_eq!(
        reds(&decoded),
        [
            10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0,
            17.0, 18.0
        ]
    );
}

#[test]
fn old_rle_marker_after_a_first_byte_of_two_repeats_that_pixel() {
    // First byte 2 with a green byte other than 2 is an old-style pixel, not a new-style scanline
    let first = [2, 1, 1, 129];
    let mut bytes = first.to_vec();
    bytes.extend_from_slice(&[1, 1, 1, 2]);
    for red in [30, 40, 50, 60, 70, 80, 90] {
        bytes.extend_from_slice(&pixel(red));
    }

    let decoded = decode(9, 1, &bytes).unwrap();
    assert_eq!(
        reds(&decoded),
        [0.015625, 0.015625, 0.015625, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0]
    );
}

#[test]
fn old_rle_marker_at_first_pixel_is_an_error() {
    let mut bytes = vec![1, 1, 1, 1];
    for red in [10, 20, 30, 40] {
        bytes.extend_from_slice(&pixel(red));
    }

    assert!(decode(4, 1, &bytes).is_err());
}

#[test]
fn random_input_never_panics() {
    let mut seed = 0x1234_5678_u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    };
    // Half of the bytes are 1, so run markers are common; a 2 can start the first byte 2 path
    let alphabet = [1_u8, 1, 1, 0, 2, 255];
    for width in 1..40 {
        for length in 0..=width * 8 {
            let bytes: Vec<u8> = (0..length)
                .map(|_| alphabet[usize::from(next()) % alphabet.len()])
                .collect();
            let _ = decode(width, 1, &bytes);
        }
    }
}
