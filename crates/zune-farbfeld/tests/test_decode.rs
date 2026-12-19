/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use zune_core::bytestream::ZCursor;
use zune_farbfeld::FarbFeldDecoder;

#[test]
fn images_decode() {
    let mut data = b"farbfeld\0\0\0\x02\0\0\0\x01".to_vec();
    data.extend((0x0102_u16..).take(8).flat_map(u16::to_be_bytes));
    let mut decoder = FarbFeldDecoder::new(ZCursor::new(&data));
    let pixels = decoder.decode().unwrap();
    assert!(pixels.iter().copied().eq((0x0102..).take(8)));

    // a buffer that is one sample short
    let mut decoder = FarbFeldDecoder::new(ZCursor::new(&data));
    assert!(decoder.decode_into(&mut [0; 7]).is_err());
}
