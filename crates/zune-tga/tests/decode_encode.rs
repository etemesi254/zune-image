//! Round trips through the encoder and decoder, and hand-made files for what
//! the encoder does not write

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, EncoderOptions};
use zune_tga::{probe_tga, TgaDecoder, TgaEncoder};

/// A header for a `width` by `height` image of `image_type` and `depth` bits
fn header(image_type: u8, depth: u8, width: u16, height: u16, descriptor: u8) -> Vec<u8> {
    let mut file = vec![0, 0, image_type, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    file.extend(width.to_le_bytes());
    file.extend(height.to_le_bytes());
    file.extend([depth, descriptor]);
    file
}

/// Decode `file`, returning the pixels and the colorspace
fn decode(file: &[u8]) -> (Vec<u8>, ColorSpace) {
    let mut decoder = TgaDecoder::new(ZCursor::new(file));
    let pixels = decoder.decode().unwrap();
    (pixels, decoder.colorspace().unwrap())
}

/// Decode `file` in strict mode
fn decode_strict(file: &[u8]) -> Result<Vec<u8>, zune_tga::TgaDecodeErrors> {
    let options = DecoderOptions::default().set_strict_mode(true);
    TgaDecoder::new_with_options(ZCursor::new(file), options).decode()
}

#[test]
fn encoded_images_decode_to_their_pixels() {
    for colorspace in zune_tga::SUPPORTED_COLORSPACES {
        let (width, height) = (5, 3);
        let pixels: Vec<u8> = (0..width * height * colorspace.num_components())
            .map(|i| (i * 37 % 256) as u8)
            .collect();
        let options = EncoderOptions::new(width, height, colorspace, BitDepth::Eight);
        let mut file = vec![];
        let written = TgaEncoder::new(&pixels, options).encode(&mut file).unwrap();

        assert_eq!(written, file.len());
        assert!(probe_tga(&file), "{colorspace:?}");
        assert_eq!(decode(&file), (pixels, colorspace), "{colorspace:?}");
    }
}

#[test]
fn bottom_up_rows_come_out_top_down() {
    let mut file = header(3, 8, 2, 2, 0);
    // bottom row first
    file.extend([3, 4, 1, 2]);
    assert_eq!(decode(&file).0, [1, 2, 3, 4]);
}

#[test]
fn right_to_left_pixels_are_mirrored() {
    let mut file = header(2, 24, 2, 1, 0x30);
    // blue then red, stored right to left
    file.extend([255, 0, 0, 0, 0, 255]);
    assert_eq!(decode(&file).0, [255, 0, 0, 0, 0, 255]);
}

#[test]
fn run_length_packets_cross_rows() {
    let mut file = header(11, 8, 3, 2, 0x20);
    // a run of four 7s, then two literals
    file.extend([0x83, 7, 0x01, 8, 9]);
    assert_eq!(decode(&file).0, [7, 7, 7, 7, 8, 9]);
}

#[test]
fn colour_map_starts_at_its_first_index() {
    let mut file = header(1, 8, 2, 1, 0x20);
    file[1] = 1;
    // two 24 bit entries, numbered from 10
    file[3..5].copy_from_slice(&10_u16.to_le_bytes());
    file[5..7].copy_from_slice(&2_u16.to_le_bytes());
    file[7] = 24;
    file.extend([0, 0, 255, 255, 0, 0]);
    file.extend([11, 10]);
    assert_eq!(decode(&file), (vec![0, 0, 255, 255, 0, 0], ColorSpace::RGB));

    // index 9 is below the first entry: black, or an error in strict mode
    *file.last_mut().unwrap() = 9;
    assert_eq!(decode(&file).0, [0, 0, 255, 0, 0, 0]);
    assert!(decode_strict(&file).is_err());
}

#[test]
fn sixteen_bit_colour_expands_to_full_range() {
    let mut file = header(2, 16, 2, 1, 0x20);
    // white, then pure red
    file.extend(0x7FFF_u16.to_le_bytes());
    file.extend(0x7C00_u16.to_le_bytes());
    assert_eq!(
        decode(&file),
        (vec![255, 255, 255, 255, 0, 0], ColorSpace::RGB)
    );
}

#[test]
fn image_id_is_skipped() {
    let mut file = header(3, 8, 1, 1, 0);
    file[0] = 3;
    file.extend([b'a', b'b', b'c', 42]);
    assert_eq!(decode(&file).0, [42]);
}

#[test]
fn colour_map_fields_without_a_colour_map_are_ignored() {
    let mut file = header(3, 8, 1, 1, 0);
    file[5] = 1;
    file[7] = 24;
    file.push(42);
    assert_eq!(decode(&file).0, [42]);
    // but such a file does not look like TGA
    assert!(!probe_tga(&file));
}

#[test]
fn truncated_data_keeps_the_rows_read() {
    // bottom-up, so the one complete row is the bottom one
    let mut file = header(2, 24, 2, 2, 0);
    file.extend([1; 11]);
    assert_eq!(decode(&file).0, [0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1]);
    assert!(decode_strict(&file).is_err());

    // a run cut short
    let mut file = header(11, 8, 2, 2, 0x20);
    file.extend([0x81, 5, 0x83]);
    assert_eq!(decode(&file).0, [5, 5, 0, 0]);
    assert!(decode_strict(&file).is_err());
}

#[test]
fn premultiplied_alpha_survives_a_round_trip() {
    let pixels = [10, 20, 30, 40];
    for premultiplied in [false, true] {
        let options = EncoderOptions::new(1, 1, ColorSpace::RGBA, BitDepth::Eight);
        let mut encoder = TgaEncoder::new(&pixels, options);
        encoder.set_premultiplied(premultiplied);
        let mut file = vec![];
        assert_eq!(encoder.encode(&mut file).unwrap(), file.len());
        assert_eq!(file.len(), encoder.max_size());

        let mut decoder = TgaDecoder::new(ZCursor::new(&file));
        assert_eq!(decoder.decode().unwrap(), pixels);
        assert_eq!(decoder.is_premultiplied(), premultiplied);
    }
}

#[test]
fn dimensions_above_the_limit_are_an_error() {
    let file = header(3, 8, 100, 1, 0);
    let options = DecoderOptions::default().set_max_width(99);
    let mut decoder = TgaDecoder::new_with_options(ZCursor::new(&file), options);
    assert!(decoder.decode_headers().is_err());
}

#[test]
fn probe_rejects_other_formats() {
    // ICO and CUR start with what reads as a colour-mapped or true-colour type
    let ico = [0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0, 0x68, 4, 0, 0];
    let cur = [0, 0, 2, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0, 0x68, 4, 0, 0];
    assert!(!probe_tga(&ico));
    assert!(!probe_tga(&cur));
    assert!(!probe_tga(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01"));
    assert!(!probe_tga(&header(3, 8, 1, 1, 0)[..17]));
    assert!(probe_tga(&header(3, 8, 1, 1, 0)));
}

#[test]
fn encoder_rejects_what_tga_cannot_store() {
    let pixels = [0_u8; 6];
    let sixteen = EncoderOptions::new(1, 1, ColorSpace::RGB, BitDepth::Sixteen);
    let cmyk = EncoderOptions::new(1, 1, ColorSpace::CMYK, BitDepth::Eight);
    let too_wide = EncoderOptions::new(65536, 1, ColorSpace::Luma, BitDepth::Eight);
    let short = EncoderOptions::new(3, 1, ColorSpace::RGB, BitDepth::Eight);
    for options in [sixteen, cmyk, too_wide, short] {
        assert!(TgaEncoder::new(&pixels, options)
            .encode(&mut vec![])
            .is_err());
    }
}
