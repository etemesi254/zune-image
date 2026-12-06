/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

#![cfg(test)]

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
fn test_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("zune-image-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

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

#[test]
fn saving_to_a_format_without_encoder_keeps_the_existing_file() {
    use zune_core::colorspace::ColorSpace;

    use crate::image::Image;

    let dir = test_dir("save-no-encoder");
    let path = dir.join("existing.bmp");
    std::fs::write(&path, b"keep me").unwrap();
    let result = Image::fill(7_u8, ColorSpace::Luma, 8, 8).save_to(&path, ImageFormat::BMP);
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
