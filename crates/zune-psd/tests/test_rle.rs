/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use zune_core::bytestream::ZCursor;
use zune_psd::PSDDecoder;

/// An 8-bit RLE compressed image. `rows` holds one PackBits encoded scan line
/// per channel and row, channel by channel, as the file stores them.
fn rle_psd(channels: u16, width: u32, height: u32, mode: u16, rows: &[&[u8]]) -> Vec<u8> {
    let mut data = b"8BPS\x00\x01\0\0\0\0\0\0".to_vec();
    data.extend(channels.to_be_bytes());
    data.extend(height.to_be_bytes());
    data.extend(width.to_be_bytes());
    data.extend(8_u16.to_be_bytes());
    data.extend(mode.to_be_bytes());
    // three empty sections, then RLE compression
    data.extend([0; 12]);
    data.extend(1_u16.to_be_bytes());
    // the byte count of every scan line, then the scan lines
    for row in rows {
        data.extend((row.len() as u16).to_be_bytes());
    }
    for row in rows {
        data.extend_from_slice(row);
    }
    data
}

fn decode(data: Vec<u8>) -> Vec<u8> {
    PSDDecoder::new(ZCursor::new(data))
        .decode()
        .unwrap()
        .u8()
        .unwrap()
}

#[test]
fn rgb_planes_are_read_past_the_first_channel() {
    // 2 by 2 pixels. Each plane ends on its last pixel, and the green plane
    // has a no-op byte (128) before its literal.
    let rows: [&[u8]; 6] = [
        &[0xFF, 9],       // red, row 0: 9 9
        &[1, 3, 4],       // red, row 1: 3 4
        &[0x80, 1, 0, 1], // green, row 0: 0 1
        &[0xFF, 0],       // green, row 1: 0 0
        &[1, 6, 7],       // blue, row 0: 6 7
        &[0, 2, 0, 3]     // blue, row 1: 2 3
    ];
    let data = rle_psd(3, 2, 2, 3, &rows);
    assert_eq!(decode(data), [9, 0, 6, 9, 1, 7, 3, 0, 2, 4, 0, 3]);
}

#[test]
fn rgba_planes_are_read_past_the_first_channel() {
    // 2 by 1 pixels, alpha 0 and 255
    let rows: [&[u8]; 4] = [
        &[0xFF, 10],    // red: 10 10
        &[1, 20, 21],   // green: 20 21
        &[0, 30, 0, 31], // blue: 30 31
        &[1, 0, 255]    // alpha: 0 255
    ];
    let data = rle_psd(4, 2, 1, 3, &rows);
    assert_eq!(decode(data), [10, 20, 30, 0, 10, 21, 31, 255]);
}

#[test]
fn cmyk_planes_are_read_past_the_first_channel() {
    // 2 by 1 pixels
    let rows: [&[u8]; 4] = [
        &[0xFF, 10],  // cyan: 10 10
        &[1, 20, 21], // magenta: 20 21
        &[1, 30, 31], // yellow: 30 31
        &[0xFF, 40]   // black: 40 40
    ];
    let data = rle_psd(4, 2, 1, 4, &rows);
    assert_eq!(decode(data), [10, 20, 30, 40, 10, 21, 31, 40]);
}

#[test]
fn gray_with_alpha_skips_the_row_table_of_every_channel() {
    // 1 by 2 pixels. The row table has an entry for the alpha channel too.
    let rows: [&[u8]; 4] = [
        &[0, 5],   // gray, row 0
        &[0, 6],   // gray, row 1
        &[0, 255], // alpha, row 0
        &[0, 255]  // alpha, row 1
    ];
    let data = rle_psd(2, 1, 2, 1, &rows);
    assert_eq!(decode(data), [5, 6]);
}

#[test]
fn truncated_rle_planes_are_an_error() {
    // the value of the last scan line is cut off, it must not be read as zero
    let rows: [&[u8]; 2] = [&[0, 5], &[0, 6]];
    let mut data = rle_psd(1, 1, 2, 1, &rows);
    data.pop();
    assert!(PSDDecoder::new(ZCursor::new(data)).decode().is_err());
}
