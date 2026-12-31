// /*
//  * Copyright (c) 2023.
//  *
//  * This software is free software;
//  *
//  * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
//  */
//
// use std::fs::read;
// use std::path::Path;
//
// use zune_bmp::BmpDecoder;
//
// fn open_and_read<P: AsRef<Path>>(path: P) -> Vec<u8> {
//     read(path).unwrap()
// }
//
// fn decode(file: &String) -> Vec<u8> {
//     let file = open_and_read(file);
//     BmpDecoder::new(&file).decode().unwrap()
// }
// //
// #[test]
// fn decode_palette_8bpp() {
//     let path = env!("CARGO_MANIFEST_DIR").to_string() + "/test-images/pal8.bmp";
//     let _ = decode(&path);
// }

use zune_bmp::BmpDecoder;
use zune_core::bytestream::ZCursor;

/// Rows with less than 8 bits per pixel are padded to 4 bytes
#[test]
fn test_palette_row_padding() {
    for depth in [1_usize, 2, 4] {
        let colors = 1 << depth;
        for (width, height) in [
            (1_usize, 3_usize),
            (5, 4),
            (9, 3),
            (17, 2),
            (33, 3),
            (64, 2),
        ] {
            let index = |x: usize, y: usize| (x * 3 + y * 5 + x / 4) % colors;

            let mut data = b"BM".to_vec();
            data.extend([0; 8]);
            data.extend((54 + 4 * colors as u32).to_le_bytes());
            // BITMAPINFOHEADER, BI_RGB
            data.extend(40_u32.to_le_bytes());
            data.extend((width as u32).to_le_bytes());
            data.extend((height as u32).to_le_bytes());
            data.extend([1, 0, depth as u8, 0]);
            data.extend([0; 16]);
            data.extend((colors as u32).to_le_bytes());
            data.extend([0; 4]);
            for color in 0..colors as u8 {
                data.extend([color, color + 100, color + 200, 0]);
            }
            // rows are stored from the bottom up
            for y in (0..height).rev() {
                let mut row = vec![0_u8; (width * depth).div_ceil(32) * 4];
                for x in 0..width {
                    row[x * depth / 8] |= (index(x, y) << (8 - depth - x * depth % 8)) as u8;
                }
                data.extend(row);
            }

            let expected: Vec<u8> = (0..width * height)
                .map(|i| index(i % width, i / width) as u8)
                .flat_map(|color| [color + 200, color + 100, color])
                .collect();
            let pixels = BmpDecoder::new(ZCursor::new(&data)).decode().unwrap();

            assert_eq!(pixels, expected, "{width}x{height} at {depth} bpp");
        }
    }
}

#[test]
fn truncated_8bit_palette_is_an_error() {
    // 4x2, 8 bits per pixel, 2 colour palette
    let mut bmp = b"BM".to_vec();
    for v in [70u32, 0, 62, 40, 4, 2, 1 | (8 << 16), 0, 8, 0, 0, 2, 0] {
        bmp.extend_from_slice(&v.to_le_bytes());
    }
    bmp.extend_from_slice(&[0, 0, 0, 0, 255, 255, 255, 0]);
    bmp.extend_from_slice(&[0, 1, 0, 1, 1, 0, 1, 0]);

    assert!(BmpDecoder::new(ZCursor::new(&bmp)).decode().is_ok());
    assert!(BmpDecoder::new(ZCursor::new(&bmp[..bmp.len() - 4]))
        .decode()
        .is_err());
}
