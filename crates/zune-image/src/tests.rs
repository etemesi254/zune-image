/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

#![cfg(test)]

use crate::prelude::*;
use crate::codecs::ImageFormat;

#[test]
fn test_fractal() {
    use zune_core::colorspace::ColorSpace;

    let img_x = 800;
    let img_y = 800;

    let scale_x = 3.0 / img_x as f32;
    let scale_y = 3.0 / img_y as f32;

    let mut image = crate::image::Image::from_fn(img_x, img_y, ColorSpace::RGB, |x, y, px| {
        let r = (0.3 * x as f32) as u8;
        let b = (0.3 * y as f32) as u8;
        px[0] = r;
        px[2] = b;
    });

    image
        .modify_pixels_mut::<u8, _>(|y, x, px| {
            let cx = y as f32 * scale_x - 1.5;
            let cy = x as f32 * scale_y - 1.5;

            let c = num_complex::Complex::new(-0.4, 0.6);
            let mut z = num_complex::Complex::new(cx, cy);

            let mut i = 0;
            while i < 255 && z.norm() <= 2.0 {
                z = z * z + c;
                i += 1;
            }
            // write it
            *px[1] = i as u8;
        })
        .unwrap();
    image.write_to_vec(ImageFormat::PPM).unwrap();
}

/// A fresh, empty directory for a test
#[cfg(feature = "std")]
fn test_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("zune-image-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(feature = "std")]
#[test]
fn save_with_options_uses_the_options() {
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::EncoderOptions;

    use crate::image::Image;

    let dir = test_dir("save-options");
    let image = Image::from_fn::<u8, _>(128, 128, ColorSpace::RGB, |y, x, px| {
        px[0] = (x * 2) as u8;
        px[1] = (y * 2) as u8;
        px[2] = ((x * y) % 256) as u8;
    });
    let low = dir.join("low.jpg");
    let high = dir.join("high.jpg");
    image
        .save_with_options(&low, EncoderOptions::default().set_quality(20))
        .unwrap();
    image
        .save_with_options(&high, EncoderOptions::default().set_quality(95))
        .unwrap();
    let (low, high) = (std::fs::read(low).unwrap(), std::fs::read(high).unwrap());
    assert_eq!(&low[..2], &[0xFF, 0xD8]);
    assert!(low.len() < high.len(), "{} >= {}", low.len(), high.len());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "std")]
#[test]
fn save_matches_extensions_without_regard_to_case() {
    use zune_core::colorspace::ColorSpace;

    use crate::image::Image;

    let dir = test_dir("save-case");
    let path = dir.join("PHOTO.PNG");
    Image::fill(7_u8, ColorSpace::Luma, 8, 8).save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[1..4], b"PNG");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "std")]
#[test]
fn saving_to_a_format_without_encoder_keeps_the_existing_file() {
    use zune_core::colorspace::ColorSpace;

    use crate::image::Image;

    let dir = test_dir("save-no-encoder");
    let path = dir.join("existing.psd");
    std::fs::write(&path, b"keep me").unwrap();
    let result = Image::fill(7_u8, ColorSpace::Luma, 8, 8).save_to(&path, ImageFormat::PSD);
    assert!(result.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn encode_with_options_matches_write_to_vec_with_options() {
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::EncoderOptions;

    use crate::image::Image;

    let image = Image::fill(90_u8, ColorSpace::RGB, 32, 32);
    let options = EncoderOptions::default().set_quality(40);
    let mut sink = Vec::new();
    image
        .encode_with_options(ImageFormat::JPEG, options, &mut sink)
        .unwrap();
    let vec = image
        .write_to_vec_with_options(ImageFormat::JPEG, options)
        .unwrap();
    assert_eq!(sink, vec);
}

/// BGRA and ARGB are converted before encoding, which must keep the alpha channel
#[test]
fn alpha_is_kept_whatever_the_channel_order() {
    use zune_core::bit_depth::BitDepth;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;

    use crate::image::Image;

    let pixels = [
        10_u8, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160,
    ];
    for order in [ColorSpace::BGRA, ColorSpace::ARGB] {
        let mut image = Image::from_u8(&pixels, 2, 2, ColorSpace::RGBA);
        image.convert_color(order).unwrap();
        for format in [
            ImageFormat::PNG,
            ImageFormat::WEBP,
            ImageFormat::JPEG_XL,
            ImageFormat::PPM,
        ] {
            let data = image.write_to_vec(format).unwrap();
            let mut decoded = Image::read(ZCursor::new(data), DecoderOptions::default()).unwrap();
            decoded.convert_depth(BitDepth::Eight).unwrap();
            assert_eq!(
                decoded.colorspace(),
                ColorSpace::RGBA,
                "{order:?} {format:?}"
            );
            assert_eq!(decoded.flatten_to_u8()[0], pixels, "{order:?} {format:?}");
        }
    }
}

mod registered_decoders {
    use crate::prelude::*;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;

    use crate::codecs::{
        register_decoder, register_format_detection_hook, BoxableReader, ImageFormat,
    };
    use crate::errors::ImageErrors;
    use crate::image::Image;
    use crate::traits::DecoderTrait;

    /// Decodes to a 1x1 grey image whose value says which decoder ran
    struct Marker<R> {
        _reader: R,
        value: u8,
    }

    impl<R: BoxableReader> DecoderTrait for Marker<R> {
        fn decode(&mut self) -> Result<Image, ImageErrors> {
            Ok(Image::fill(self.value, ColorSpace::Luma, 1, 1))
        }
        fn dimensions(&self) -> Option<(usize, usize)> {
            Some((1, 1))
        }
        fn out_colorspace(&self) -> ColorSpace {
            ColorSpace::Luma
        }
        fn name(&self) -> &'static str {
            "marker"
        }
    }

    fn read(data: &'static [u8]) -> Result<Image, ImageErrors> {
        Image::read(ZCursor::new(data), DecoderOptions::default())
    }

    fn value(image: &Image) -> u8 {
        image.frames_ref()[0].channels_ref(ColorSpace::Luma, false)[0]
            .reinterpret_as::<u8>()
            .unwrap()[0]
    }

    #[test]
    fn a_registered_signature_is_detected() {
        const FORMAT: ImageFormat = ImageFormat::Custom("test-detected");
        register_decoder(FORMAT, |r, _| {
            Ok(Box::new(Marker {
                _reader: r,
                value: 7,
            }))
        });
        register_format_detection_hook(FORMAT, b"DETECTED", None);

        let image = read(b"DETECTED and some data").unwrap();
        assert_eq!(value(&image), 7);
        assert_eq!(image.metadata().image_format(), Some(FORMAT));
    }

    #[test]
    fn the_mask_ignores_bytes() {
        const FORMAT: ImageFormat = ImageFormat::Custom("test-masked");
        register_decoder(FORMAT, |r, _| {
            Ok(Box::new(Marker {
                _reader: r,
                value: 5,
            }))
        });
        register_format_detection_hook(FORMAT, b"MSK\0\0K", Some(b"\xFF\xFF\xFF\0\0"));

        assert_eq!(value(&read(b"MSK12K").unwrap()), 5);
        assert_eq!(value(&read(b"MSKabK").unwrap()), 5);
        // bytes past the end of the mask are compared
        assert!(read(b"MSK12X").is_err());
    }

    #[test]
    fn a_format_can_have_several_signatures() {
        const FORMAT: ImageFormat = ImageFormat::Custom("test-several");
        register_decoder(FORMAT, |r, _| {
            Ok(Box::new(Marker {
                _reader: r,
                value: 6,
            }))
        });
        register_format_detection_hook(FORMAT, b"FIRSTSIG", None);
        register_format_detection_hook(FORMAT, b"SECONDSIG", None);

        assert_eq!(value(&read(b"FIRSTSIG").unwrap()), 6);
        assert_eq!(value(&read(b"SECONDSIG").unwrap()), 6);
    }

    #[test]
    fn without_a_signature_a_format_is_used_explicitly() {
        const FORMAT: ImageFormat = ImageFormat::Custom("test-explicit");
        register_decoder(FORMAT, |r, _| {
            Ok(Box::new(Marker {
                _reader: r,
                value: 3,
            }))
        });

        assert!(read(b"anything").is_err());
        let mut decoder = FORMAT.decoder(ZCursor::new(b"anything")).unwrap();
        assert_eq!(value(&decoder.decode().unwrap()), 3);
    }

    #[test]
    #[cfg(feature = "std")]
    fn open_falls_back_to_the_extension() {
        const FORMAT: ImageFormat = ImageFormat::Custom("testext");
        register_decoder(FORMAT, |r, _| {
            Ok(Box::new(Marker {
                _reader: r,
                value: 8,
            }))
        });

        let dir = super::test_dir("registered-extension");
        let path = dir.join("picture.TestExt");
        std::fs::write(&path, b"no recognisable signature").unwrap();

        let image = Image::open(&path).unwrap();
        assert_eq!(value(&image), 8);
        assert_eq!(image.metadata().image_format(), Some(FORMAT));

        // an unregistered extension is still an error
        let other = dir.join("picture.unregistered");
        std::fs::write(&other, b"no recognisable signature").unwrap();
        assert!(Image::open(&other).is_err());
    }

    #[test]
    fn data_shorter_than_a_signature_falls_through_to_the_built_ins() {
        register_format_detection_hook(
            ImageFormat::Custom("test-long"),
            b"A SIGNATURE LONGER THAN THE FILE",
            None,
        );
        // a 1x1 PPM, shorter than the registered signature
        let image = read(b"P5 1 1 255 \x09").unwrap();
        assert_eq!(image.metadata().image_format(), Some(ImageFormat::PPM));
    }
}

#[cfg(all(feature = "bmp", feature = "std"))]
#[test]
fn bmp_encodes_alpha_converts_pixels_and_saves_by_extension() {
    use zune_core::bit_depth::BitDepth;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;

    use crate::image::Image;
    use crate::metadata::AlphaState;

    let rgba = [10, 20, 30, 64, 100, 110, 120, 128];
    let image = Image::from_u8(&rgba, 1, 2, ColorSpace::RGBA);
    let bytes = image.write_to_vec(ImageFormat::BMP).unwrap();
    let decoded = Image::read(ZCursor::new(bytes), DecoderOptions::default()).unwrap();
    assert_eq!(decoded.colorspace(), ColorSpace::RGBA);
    assert_eq!(decoded.to_u8()[0], rgba);

    // BMP has no flag for premultiplied alpha, so the colors are converted
    let premultiplied = [10, 20, 30, 64, 100, 110, 120, 128, 7, 8, 9, 0];
    let mut image = Image::from_u8(&premultiplied, 1, 3, ColorSpace::RGBA);
    image.metadata.set_alpha(AlphaState::PreMultiplied);
    let bytes = image.write_to_vec(ImageFormat::BMP).unwrap();
    let decoded = Image::read(ZCursor::new(bytes), DecoderOptions::default()).unwrap();
    assert!(!decoded.metadata().is_premultiplied_alpha());
    assert_eq!(decoded.to_u8()[0], [40, 80, 120, 64, 199, 219, 239, 128, 0, 0, 0, 0]);

    let luma_alpha = Image::from_u8(&[18, 123, 91, 45], 1, 2, ColorSpace::LumaA);
    let bytes = luma_alpha.write_to_vec(ImageFormat::BMP).unwrap();
    let decoded = Image::read(ZCursor::new(bytes), DecoderOptions::default()).unwrap();
    assert_eq!(decoded.colorspace(), ColorSpace::RGBA);
    assert_eq!(decoded.to_u8()[0], [18, 18, 18, 123, 91, 91, 91, 45]);

    assert!(ImageFormat::BMP.has_encoder());
    assert_eq!(ImageFormat::encoder_for_extension("bmp"), Some(ImageFormat::BMP));
    assert_eq!(ImageFormat::encoder_for_extension("dib"), None);

    let dir = test_dir("save-bmp");
    let path = dir.join("grey.bmp");
    let luma = Image::from_u16(&[0, 65535], 1, 2, ColorSpace::Luma);
    luma.save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(&bytes[28..30], &8_u16.to_le_bytes());
    let decoded = Image::read(ZCursor::new(bytes), DecoderOptions::default()).unwrap();
    assert_eq!(decoded.depth(), BitDepth::Eight);
    assert_eq!(decoded.to_u8()[0], [0, 0, 0, 255, 255, 255]);
}
