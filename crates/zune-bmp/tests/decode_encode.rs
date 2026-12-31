//! Round trips and file layout checks for the BMP encoder

use zune_bmp::{BmpDecoder, BmpEncodeErrors, BmpEncoder, SUPPORTED_COLORSPACES};
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;

fn encode(width: usize, height: usize, colorspace: ColorSpace, pixels: &[u8]) -> Vec<u8> {
    let options = EncoderOptions::new(width, height, colorspace, BitDepth::Eight);
    let encoder = BmpEncoder::new(pixels, options);
    let mut file = vec![];
    assert_eq!(encoder.encode(&mut file).unwrap(), file.len());
    assert_eq!(encoder.max_size(), file.len());
    file
}

#[test]
fn encoded_images_decode_to_their_pixels() {
    for colorspace in SUPPORTED_COLORSPACES {
        // Cover all row padding lengths and the boundary of the RGB(A) write buffer.
        for width in [1, 2, 3, 4, 5, 257] {
            let height = 3;
            let pixels: Vec<u8> = (0..width * height * colorspace.num_components())
                .map(|i| (i * 37 % 256) as u8)
                .collect();
            let file = encode(width, height, colorspace, &pixels);
            let mut decoder = BmpDecoder::new(ZCursor::new(&file));
            let decoded = decoder.decode().unwrap();
            assert_eq!(decoder.dimensions(), Some((width, height)));
            if colorspace == ColorSpace::Luma {
                // BmpDecoder expands palette indices into RGB.
                assert_eq!(decoder.colorspace(), Some(ColorSpace::RGB));
                let expected: Vec<_> = pixels.iter().flat_map(|&grey| [grey; 3]).collect();
                assert_eq!(decoded, expected, "{width}x{height} {colorspace:?}");
            } else {
                assert_eq!(decoder.colorspace(), Some(colorspace));
                assert_eq!(decoded, pixels, "{width}x{height} {colorspace:?}");
            }
        }
    }
}

#[test]
fn rgb_file_has_exact_bytes() {
    let file = encode(1, 2, ColorSpace::RGB, &[1, 2, 3, 4, 5, 6]);
    assert_eq!(
        file,
        [
            b'B', b'M', 62, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, // File header
            40, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 24, 0, // DIB header
            0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 5, 4, 0, 3,
            2, 1, 0 // Bottom-up BGR with padding
        ]
    );
}

fn field(file: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(file[offset..offset + 4].try_into().unwrap())
}

#[test]
fn luma_file_has_a_grey_palette() {
    let file = encode(2, 1, ColorSpace::Luma, &[23, 145]);
    assert_eq!(field(&file, 2), 1082);
    assert_eq!(field(&file, 10), 1078);
    assert_eq!(field(&file, 14), 40);
    assert_eq!(&file[18..30], &[2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 8, 0]);
    assert_eq!(field(&file, 30), 0);
    assert_eq!(field(&file, 34), 4);
    assert_eq!(field(&file, 46), 256);
    for (grey, entry) in (0..=255_u8).zip(file[54..1078].chunks_exact(4)) {
        assert_eq!(entry, [grey, grey, grey, 0]);
    }
    assert_eq!(&file[1078..], &[23, 145, 0, 0]);
}

#[test]
fn rgba_file_has_v5_header_with_alpha_and_srgb() {
    let file = encode(1, 2, ColorSpace::RGBA, &[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(field(&file, 2), 146);
    assert_eq!(field(&file, 10), 138);
    assert_eq!(field(&file, 14), 124);
    assert_eq!(&file[18..30], &[1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 32, 0]);
    assert_eq!(field(&file, 30), 3);
    assert_eq!(field(&file, 34), 8);
    assert_eq!(field(&file, 54), 0x00ff_0000);
    assert_eq!(field(&file, 58), 0x0000_ff00);
    assert_eq!(field(&file, 62), 0x0000_00ff);
    assert_eq!(field(&file, 66), 0xff00_0000);
    assert_eq!(field(&file, 70), 0x7352_4742);
    assert_eq!(field(&file, 122), 4); // LCS_GM_IMAGES
    assert_eq!(field(&file, 126), 0); // Profile offset
    assert_eq!(field(&file, 130), 0); // Profile size
    assert_eq!(field(&file, 134), 0); // Reserved
    assert_eq!(&file[138..], &[7, 6, 5, 8, 3, 2, 1, 4]);
}

#[test]
fn encoder_refuses_invalid_input_before_writing() {
    use BmpEncodeErrors::{
        FileTooLarge, UnsupportedBitDepth, UnsupportedColorSpace, UnsupportedDimensions,
        WrongInputSize, ZeroWidth,
    };

    let encode_invalid = |width, height, colorspace, depth, pixels| {
        let options = EncoderOptions::new(width, height, colorspace, depth);
        let encoder = BmpEncoder::new(pixels, options);
        let mut file = vec![0x55];
        let error = encoder.encode(&mut file).unwrap_err();
        assert_eq!(file, [0x55]);
        assert_eq!(encoder.max_size(), 0);
        error
    };

    let eight = BitDepth::Eight;
    let rgb = ColorSpace::RGB;
    let rgba = ColorSpace::RGBA;
    let too_large = i32::MAX as usize + 1;
    assert!(matches!(encode_invalid(0, 1, rgb, eight, &[]), ZeroWidth));
    for (width, height) in [(too_large, 1), (1, too_large)] {
        assert!(matches!(encode_invalid(width, height, rgb, eight, &[]),
            UnsupportedDimensions(w, h) if (w, h) == (width, height)));
    }
    for (width, height) in [(i32::MAX as usize, 2), (1, 1 << 30), (1, (1 << 30) - 1)] {
        assert!(matches!(
            encode_invalid(width, height, rgba, eight, &[]),
            FileTooLarge
        ));
    }
    assert!(matches!(
        encode_invalid(1, 1, rgb, BitDepth::Sixteen, &[]),
        UnsupportedBitDepth(BitDepth::Sixteen)
    ));
    assert!(matches!(
        encode_invalid(1, 1, ColorSpace::LumaA, eight, &[]),
        UnsupportedColorSpace(ColorSpace::LumaA)
    ));
    assert!(matches!(
        encode_invalid(1, 1, rgb, eight, &[0; 2]),
        WrongInputSize(3, 2)
    ));
    assert!(matches!(
        encode_invalid(1, 1, rgb, eight, &[0; 4]),
        WrongInputSize(3, 4)
    ));
}

#[test]
fn encoder_propagates_sink_errors() {
    let options = EncoderOptions::new(1, 1, ColorSpace::RGB, BitDepth::Eight);
    let encoder = BmpEncoder::new(&[1, 2, 3], options);
    assert!(matches!(
        encoder.encode(&mut [0; 10][..]),
        Err(BmpEncodeErrors::IoErrors(_))
    ));
}
