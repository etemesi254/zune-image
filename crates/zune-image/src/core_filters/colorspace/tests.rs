#![cfg(test)]

use nanorand::Rng;
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;

use crate::core_filters::colorspace::ColorspaceConv;
use crate::image::Image;
use crate::prelude::*;
use crate::traits::OperationsTrait;

#[test]
fn test_cmyk_to_rgb() {
    let mut image = Image::fill(231_u8, ColorSpace::CMYK, 100, 100);
    // just confirm it works and hits the right path
    image.convert_color(ColorSpace::RGB).unwrap();
}

#[test]
fn test_rgb_to_cmyk() {
    let mut image = Image::fill(231_u8, ColorSpace::RGB, 100, 100);
    // just confirm it works and hits the right path
    image.convert_color(ColorSpace::CMYK).unwrap();
}

#[test]
#[cfg(feature = "std")]
fn test_real_time_rgb_to_cmyk() {
    use zune_core::bytestream::ZCursor;
    use zune_core::options::DecoderOptions;
    use zune_jpeg::JpegDecoder;

    use crate::traits::DecoderTrait;

    // checks if conversion for cmyk to rgb holds for jpeg and this routine
    let mut file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // remove /zune-image
    file.pop();
    // remove /crates
    file.pop();
    let actual_file = file.join("test-images/jpeg/cymk.jpg");
    let data = std::fs::read(&actual_file).unwrap();
    // tell jpeg to output to cmyk
    let opts = DecoderOptions::new_fast().jpeg_set_out_colorspace(ColorSpace::CMYK);
    // set it up
    let decoder = JpegDecoder::new_with_options(ZCursor::new(&data), opts);
    let mut c: Box<dyn DecoderTrait> = Box::new(decoder);
    let mut im = c.decode().unwrap();
    // just confirm that this is good
    assert_eq!(im.colorspace(), ColorSpace::CMYK);
    // then convert it to rgb
    im.convert_color(ColorSpace::RGB).unwrap();
    // read the same image as rgb
    let new_img = Image::open(&actual_file).unwrap();

    assert!(new_img == im, "RGB to CYMK failed or diverged");
}

/// White, red, green, blue, black and brown
const RGB_SWATCHES: [[u8; 3]; 6] = [
    [255, 255, 255],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [0, 0, 0],
    [150, 90, 40]
];
/// The same colors as inks, 0 is no ink and 255 full ink
const CMYK_SWATCHES: [[u8; 4]; 6] = [
    [0, 0, 0, 0],
    [0, 255, 255, 0],
    [255, 0, 255, 0],
    [255, 255, 0, 0],
    [0, 0, 0, 255],
    [0, 102, 187, 105]
];

/// The pixels of an image 96 wide and 16 high, each color is a square
fn swatches<const N: usize>(colors: [[u8; N]; 6]) -> Vec<u8> {
    let row: Vec<u8> = colors.iter().flat_map(|color| color.repeat(16)).collect();
    row.repeat(16)
}

fn to_eight_bits(mut image: Image, colorspace: ColorSpace) -> Vec<u8> {
    image.convert_color(colorspace).unwrap();
    image.convert_depth(BitDepth::Eight).unwrap();
    image.flatten_to_u8().remove(0)
}

#[test]
fn zero_is_no_ink_at_every_depth() {
    let (rgb, cmyk) = (swatches(RGB_SWATCHES), swatches(CMYK_SWATCHES));
    for depth in [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32] {
        for (from, pixels, to, expected) in [
            (ColorSpace::CMYK, &cmyk, ColorSpace::RGB, &rgb),
            (ColorSpace::RGB, &rgb, ColorSpace::CMYK, &cmyk)
        ] {
            let mut image = Image::from_u8(pixels, 96, 16, from);
            image.convert_depth(depth).unwrap();
            for (i, (a, b)) in to_eight_bits(image, to).iter().zip(expected).enumerate() {
                assert!(
                    a.abs_diff(*b) <= 1,
                    "{depth:?} to {to:?}: sample {i} is {a}, not {b}"
                );
            }
        }
    }
}

#[test]
fn black_is_only_black_ink_at_every_depth() {
    for (depth, full) in [
        (BitDepth::Eight, 255.0),
        (BitDepth::Sixteen, 65535.0),
        (BitDepth::Float32, 1.0)
    ] {
        let mut image = Image::fill(0_u8, ColorSpace::RGB, 1, 1);
        image.convert_depth(depth).unwrap();
        image.convert_color(ColorSpace::CMYK).unwrap();
        let inks: Vec<f32> = match depth {
            BitDepth::Eight => image.flatten_frames::<u8>()[0].iter().map(|x| f32::from(*x)).collect(),
            BitDepth::Sixteen => image.flatten_frames::<u16>()[0].iter().map(|x| f32::from(*x)).collect(),
            _ => image.flatten_frames::<f32>().remove(0)
        };
        assert_eq!(inks, [0.0, 0.0, 0.0, full], "{depth:?}");
    }
}

/// JPEG, JPEG XL and PSD files have 0 for full ink, TIFF files for no ink. Images have one
/// meaning for it, so converting or saving them must not turn the colors around
#[test]
#[cfg(feature = "all")]
fn cmyk_files_keep_their_colors() {
    use zune_core::bytestream::ZCursor;
    use zune_core::options::{DecoderOptions, EncoderOptions};

    use crate::codecs::ImageFormat;

    let read = |data: Vec<u8>, jpeg_colorspace| {
        let options = DecoderOptions::default().jpeg_set_out_colorspace(jpeg_colorspace);
        Image::read(ZCursor::new(data), options).unwrap()
    };
    let file = |name: &str| {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-images/");
        std::fs::read(format!("{path}{name}")).unwrap()
    };
    let rgb_file = |name: &str| to_eight_bits(read(file(name), ColorSpace::RGB), ColorSpace::RGB);
    // four channels of 96 by 16 without compression, one after the other
    let psd = |bits: u8| {
        let mut data = b"8BPS\0\x01\0\0\0\0\0\0\0\x04\0\0\0\x10\0\0\0\x60\0".to_vec();
        data.extend([bits, 0, 4]);
        data.extend([0; 14]);
        for channel in 0..4 {
            for pixel in swatches(CMYK_SWATCHES).chunks_exact(4) {
                data.extend(vec![255 - pixel[channel]; usize::from(bits / 8)]);
            }
        }
        data
    };

    for (name, data, expected) in [
        ("tiff", file("tiff/cmyk.tif"), rgb_file("tiff/rgb_none.tif")),
        ("jpeg", file("jpeg/cymk.jpg"), rgb_file("jpeg/cymk.jpg")),
        ("jpeg xl", file("jxl/cmyk.jxl"), swatches(RGB_SWATCHES)),
        ("8 bit psd", psd(8), swatches(RGB_SWATCHES)),
        ("16 bit psd", psd(16), swatches(RGB_SWATCHES))
    ] {
        let check = |what: &str, image: Image| {
            let pixels = to_eight_bits(image, ColorSpace::RGB);
            assert_eq!(pixels.len(), expected.len(), "{name} {what}");
            let sum: f64 = pixels
                .iter()
                .zip(&expected)
                .map(|(a, b)| f64::from(a.abs_diff(*b)))
                .sum();
            let mean = sum / expected.len() as f64;
            assert!(mean <= 1.0, "{name} {what}: the mean error is {mean}");
        };
        let image = read(data, ColorSpace::CMYK);
        assert_eq!(image.colorspace(), ColorSpace::CMYK, "{name}");

        let options = EncoderOptions::default().set_quality(100);
        for format in [ImageFormat::TIFF, ImageFormat::JPEG] {
            let saved = image.write_to_vec_with_options(format, options).unwrap();
            check(
                &format!("saved as {format:?}"),
                read(saved, ColorSpace::RGB)
            );
        }
        check("to RGB", image);
    }
}

fn test_helper(im1: &Image, im2: &Image, im3: &Image, color: ColorSpace) {
    let filter = ColorspaceConv::new(color);
    filter
        .clone_and_execute(im1)
        .unwrap_or_else(|e| panic!("Could not convert to {:?} for im1, reason: {:?}", color, e));
    filter
        .clone_and_execute(im2)
        .unwrap_or_else(|e| panic!("Could not convert to {:?} for im2, reason: {:?}", color, e));
    filter
        .clone_and_execute(im3)
        .unwrap_or_else(|e| panic!("Could not convert to {:?} for im3, reason: {:?}", color, e));
}

fn create_image(color_space: ColorSpace) -> [Image; 3] {
    let mut rand = nanorand::WyRand::new();
    let f32_image = Image::fill(rand.generate::<f32>(), color_space, 100, 100);
    let u16_image = Image::fill(rand.generate::<u16>(), color_space, 100, 100);
    let u8_image = Image::fill(rand.generate::<u8>(), color_space, 100, 100);

    [u8_image, u16_image, f32_image]
}

fn single_tests(u8_im: &Image, u16_im: &Image, f32_im: &Image) {
    test_helper(u8_im, u16_im, f32_im, ColorSpace::RGB);
    test_helper(u8_im, u16_im, f32_im, ColorSpace::RGBA);
    test_helper(u8_im, u16_im, f32_im, ColorSpace::Luma);
    test_helper(u8_im, u16_im, f32_im, ColorSpace::LumaA);
    test_helper(u8_im, u16_im, f32_im, ColorSpace::CMYK);
    test_helper(u8_im, u16_im, f32_im, ColorSpace::BGR);
    test_helper(u8_im, u16_im, f32_im, ColorSpace::BGRA);
    test_helper(u8_im, u16_im, f32_im, ColorSpace::ARGB);
    test_helper(u8_im, u16_im, f32_im, ColorSpace::HSL);
    test_helper(u8_im, u16_im, f32_im, ColorSpace::HSV);
}
#[test]
fn test_rgb_to_other_colors() {
    let [u8_im, u16_im, f32_im] = create_image(ColorSpace::RGB);

    single_tests(&u8_im, &u16_im, &f32_im);
}

#[test]
fn test_rgba_to_other_colors() {
    let [u8_im, u16_im, f32_im] = create_image(ColorSpace::RGBA);

    single_tests(&u8_im, &u16_im, &f32_im);
}

#[test]
fn test_bgra_to_other_colors() {
    let [u8_im, u16_im, f32_im] = create_image(ColorSpace::BGRA);

    single_tests(&u8_im, &u16_im, &f32_im);
}

#[test]
fn test_bgr_to_other_colors() {
    let [u8_im, u16_im, f32_im] = create_image(ColorSpace::BGR);
    single_tests(&u8_im, &u16_im, &f32_im);
}

#[test]
fn test_hsl_to_other_colors() {
    let [u8_im, u16_im, f32_im] = create_image(ColorSpace::HSL);
    single_tests(&u8_im, &u16_im, &f32_im);
}
#[test]
fn test_luma_to_other_colors() {
    let [u8_im, u16_im, f32_im] = create_image(ColorSpace::Luma);
    single_tests(&u8_im, &u16_im, &f32_im);
}

#[test]
fn test_luma_a_to_other_colors() {
    let [u8_im, u16_im, f32_im] = create_image(ColorSpace::LumaA);
    single_tests(&u8_im, &u16_im, &f32_im);
}

#[test]
fn test_argb_to_other_colors() {
    let [u8_im, u16_im, f32_im] = create_image(ColorSpace::ARGB);
    single_tests(&u8_im, &u16_im, &f32_im);
}

/// Each channel has its own value, so a channel in the wrong place shows
#[test]
fn channels_keep_their_order() {
    const LAYOUTS: [(ColorSpace, &[u8]); 5] = [
        (ColorSpace::RGB, &[10, 20, 30]),
        (ColorSpace::BGR, &[30, 20, 10]),
        (ColorSpace::RGBA, &[10, 20, 30, 40]),
        (ColorSpace::BGRA, &[30, 20, 10, 40]),
        (ColorSpace::ARGB, &[40, 10, 20, 30])
    ];
    for (from, pixel) in LAYOUTS {
        for (to, expected) in LAYOUTS {
            let mut image = Image::from_u8(pixel, 1, 1, from);
            image.convert_color(to).unwrap();
            assert_eq!(image.colorspace(), to);

            let mut expected = expected.to_vec();
            if let (Some(alpha), false) = (to.alpha_position(), from.has_alpha()) {
                // added, so opaque
                expected[alpha] = 255;
            }
            assert_eq!(image.flatten_to_u8()[0], expected, "{from:?} to {to:?}");
        }
    }
}
