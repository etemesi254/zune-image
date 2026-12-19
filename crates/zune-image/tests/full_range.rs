//! Every decoder gives samples that use the full range of their type: white is
//! 255, 65535 or 1.0 and black is 0, whatever the number of bits in the file.
//!
//! All images are black in the left half and white in the right one.
#![cfg(feature = "all")]

use zune_core::bit_depth::BitDepth;
use zune_core::bit_depth::BitDepth::{Eight, Float32, Sixteen};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_image::codecs::ImageFormat;
use zune_image::image::Image;

/// Formats that can't store black and white exactly may be off by two 8 bit
/// levels
const LOSSY: f32 = 2.0 / 255.0;
/// Less than half a 16 bit level
const EXACT: f32 = 0.4 / 65535.0;

fn check(name: &str, data: Vec<u8>, depth: BitDepth, bits: Option<u8>, tolerance: f32) {
    let mut image = Image::read(ZCursor::new(data), DecoderOptions::default()).unwrap();
    assert_eq!(image.depth(), depth, "{name}");
    assert_eq!(image.metadata().source_bits(), bits, "{name}");

    // every 8 and 16 bit value has a float of its own
    if depth != Float32 {
        image.convert_depth(Float32).unwrap();
    }
    let (width, _) = image.dimensions();
    let components = image.colorspace().num_components();
    let pixels = image.flatten_frames::<f32>().remove(0);
    for (i, pixel) in pixels.chunks_exact(components).enumerate() {
        let expected = if i % width < width / 2 { 0.0 } else { 1.0 };
        // alpha is always 1
        for value in &pixel[..components.min(3)] {
            assert!(
                (value - expected).abs() <= tolerance,
                "{name}: pixel {i} is {value}, not {expected}"
            );
        }
    }
}

#[test]
fn files() {
    for (name, depth, bits) in [
        ("gray_1.png", Eight, Some(1)),
        ("gray_2.png", Eight, Some(2)),
        ("gray_4.png", Eight, Some(4)),
        ("gray_8.png", Eight, Some(8)),
        ("gray_16.png", Sixteen, Some(16)),
        ("gray_10_in_16.png", Sixteen, Some(10)),
        ("palette_1.png", Eight, Some(8)),
        ("gray_1.tif", Eight, Some(1)),
        ("gray_4.tif", Eight, Some(4)),
        ("gray_8.tif", Eight, Some(8)),
        ("gray_12.tif", Sixteen, Some(12)),
        ("gray_16.tif", Sixteen, Some(16)),
        ("gray_32.tif", Float32, Some(32)),
        ("gray_float.tif", Float32, None),
        ("gray_5.jp2", Eight, Some(5)),
        ("gray_8.jp2", Eight, Some(8)),
        ("gray_10.jp2", Sixteen, Some(10)),
        ("gray_12.jp2", Sixteen, Some(12)),
        ("gray_16.jp2", Sixteen, Some(16)),
        ("rgb_8.jp2", Eight, Some(8)),
        ("rgb_10.jp2", Sixteen, Some(10)),
        ("rgb_12.jp2", Sixteen, Some(12)),
        ("rgb_16.jp2", Sixteen, Some(16)),
        ("rgb_8.jxl", Float32, Some(8)),
        ("rgb_10.jxl", Float32, Some(10)),
        ("rgb_12.jxl", Float32, Some(12)),
        ("rgb_16.jxl", Float32, Some(16)),
        ("gray_8_lossless.jpg", Eight, Some(8)),
        ("rgb_555.bmp", Eight, Some(8)),
        ("rgb_565.bmp", Eight, Some(8)),
        ("rgb_24.bmp", Eight, Some(8)),
        ("rgb_8.psd", Eight, Some(8)),
        ("rgb_16.psd", Sixteen, Some(16)),
        ("rgb_8.heic", Eight, None),
    ] {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-images/white/");
        let data = std::fs::read(format!("{path}{name}")).unwrap();
        let tolerance = if name.ends_with("heic") { LOSSY } else { EXACT };
        check(name, data, depth, bits, tolerance);
    }
}

#[test]
fn portable_maps() {
    let floats = [0.0_f32, 1.0].map(f32::to_le_bytes).concat();
    for (data, depth, bits) in [
        (b"P1 2 1 10".to_vec(), Eight, Some(1)),
        (b"P2 2 1 15 0 15".to_vec(), Eight, Some(4)),
        (b"P3 2 1 1023 0 0 0 1023 1023 1023".to_vec(), Sixteen, Some(10)),
        (b"P4 2 1\n\x80".to_vec(), Eight, Some(1)),
        (b"P5 2 1 100\n\x00\x64".to_vec(), Eight, Some(7)),
        (b"P5 2 1 4095\n\x00\x00\x0f\xff".to_vec(), Sixteen, Some(12)),
        ([&b"Pf 2 1 -1.0\n"[..], &floats].concat(), Float32, None),
    ] {
        let name = String::from_utf8_lossy(&data).into_owned();
        check(&name, data, depth, bits, EXACT);
    }
}

#[test]
fn targa() {
    // a top-down 2x1 true-colour image of 16 bit pixels, black and white
    let header = [0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 16, 0x20];
    let data = [&header[..], &[0x00, 0x00, 0xff, 0x7f]].concat();
    check("16 bit tga", data, Eight, Some(5), EXACT);
}

#[test]
fn saved_images() {
    for (format, depth, bits) in [
        (ImageFormat::JPEG, Eight, Some(8)),
        (ImageFormat::GIF, Eight, Some(8)),
        (ImageFormat::WEBP, Eight, Some(8)),
        (ImageFormat::QOI, Eight, Some(8)),
        (ImageFormat::PNG, Eight, Some(8)),
        (ImageFormat::PPM, Eight, Some(8)),
        (ImageFormat::TIFF, Eight, Some(8)),
        (ImageFormat::TGA, Eight, Some(8)),
        (ImageFormat::Farbfeld, Sixteen, Some(16)),
        (ImageFormat::HDR, Float32, None),
        (ImageFormat::JPEG_XL, Float32, Some(8)),
    ] {
        let image = Image::from_fn::<u8, _>(32, 32, ColorSpace::RGB, |_, x, pixel| {
            pixel[..3].fill(if x < 16 { 0 } else { 255 });
        });
        let data = image.write_to_vec(format).unwrap();
        let tolerance = if format == ImageFormat::JPEG { LOSSY } else { EXACT };
        check(&format!("{format:?}"), data, depth, bits, tolerance);
    }
}
