/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use zune_bmp::BmpDecoder;
use zune_core::bytestream::ZCursor;

/// A 1x1 24 bpp BI_RGB image with a 40 byte BITMAPINFOHEADER, so
/// fewer than 12 bytes follow the header
#[rustfmt::skip]
const RGB24_1X1: [u8; 58] = [
    // file header
    0x42, 0x4D, 0x3A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00,
    // BITMAPINFOHEADER: 1x1, 24 bpp, BI_RGB, 4 bytes of pixel data
    0x28, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x13, 0x0B, 0x00, 0x00,
    0x13, 0x0B, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    // one pixel (blue, green, red) and one byte of padding
    0x10, 0x20, 0x30, 0x00
];

#[test]
fn test_rgb24_without_masks() {
    let pixels = BmpDecoder::new(ZCursor::new(&RGB24_1X1[..]))
        .decode()
        .unwrap();

    assert_eq!(pixels, [0x30, 0x20, 0x10]);
}

/// Rows of 16 bit images are padded to 4 bytes, which depends on the width and
/// not on the height
#[test]
fn test_rgb16_row_padding() {
    for (width, height) in [(1_u8, 1_u8), (1, 5), (2, 9), (3, 2), (4, 1), (7, 30), (30, 7)] {
        let mut data = RGB24_1X1[..54].to_vec();
        data[18] = width;
        data[22] = height;
        data[28] = 16;
        // the blue of every pixel is its column, rows are stored bottom up and
        // have the row in green
        for y in (0..height).rev() {
            for x in 0..width {
                let pixel = u16::from(y) << 5 | u16::from(x);
                data.extend(pixel.to_le_bytes());
            }
            if width % 2 == 1 {
                data.extend([0xFF, 0xFF]);
            }
        }
        let pixels = BmpDecoder::new(ZCursor::new(&data)).decode().unwrap();
        assert_eq!(pixels.len(), usize::from(width) * usize::from(height) * 3);
        for (i, pixel) in pixels.chunks_exact(3).enumerate() {
            let (x, y) = (i % usize::from(width), i / usize::from(width));
            let scale = |v: usize| ((v * 255 + 15) / 31) as u8;
            assert_eq!(pixel, [0, scale(y), scale(x)], "{width}x{height}, {x}, {y}");
        }
    }
}

/// The colour masks of a `BI_BITFIELDS` image apply to the same channels when
/// the output is in BGRA order
#[cfg(feature = "rgb_inverse")]
#[test]
fn test_bitfields_preserve_bgra() {
    for (depth, masks, pixel) in [
        (16_u8, [0xF800_u32, 0x07E0, 0x001F], 0xF80C_u32),
        (32, [0x00FF_0000, 0xFF00, 0xFF], 0x0030_2010)
    ] {
        let mut data = RGB24_1X1[..54].to_vec();
        // the pixels start after the three masks
        data[10] = 66;
        data[28] = depth;
        data[30] = 3;
        data.extend(masks.iter().flat_map(|mask| mask.to_le_bytes()));
        data.extend(pixel.to_le_bytes());

        let rgba = BmpDecoder::new(ZCursor::new(&data)).decode().unwrap();
        let bgra = BmpDecoder::new(ZCursor::new(&data))
            .preserve_bgra(true)
            .decode()
            .unwrap();

        assert_eq!(bgra, [rgba[2], rgba[1], rgba[0], rgba[3]], "{depth} bits");
    }
}
