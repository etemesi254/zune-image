//! Regression tests for geometry operations across bit depths and alpha.
//!
//! Covers:
//! - output channels sized in bytes (not pixels) for u16 / f32 / alpha images
//! - u8 resize when only one dimension changes
//! - u8 linear-light resampling keeping dark tones intact
//! - RGBA flatten

use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::affine::AffineTransform;
use zune_imageprocs::append::{Append, AppendDirection};
use zune_imageprocs::resize::{Resize, ResizeDimensions, ResizeMethod};
use zune_imageprocs::rotate::Rotate;

const DEPTHS: [BitDepth; 3] = [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32];
const COLORSPACES: [ColorSpace; 3] = [ColorSpace::Luma, ColorSpace::RGB, ColorSpace::RGBA];

/// A deterministic, non-constant u8 test image
fn pattern(w: usize, h: usize, cs: ColorSpace) -> Image {
    let n = cs.num_components();
    let px: Vec<u8> = (0..w * h * n)
        .map(|i| {
            let (p, c) = (i / n, i % n);
            let (x, y) = (p % w, p / w);
            if cs.has_alpha() && c == n - 1 {
                255
            } else {
                ((x * 7 + y * 13 + c * 50) % 256) as u8
            }
        })
        .collect();
    Image::from_u8(&px, w, h, cs)
}

fn assert_channels_match_dims(img: &Image, ctx: &str) {
    let (w, h) = img.dimensions();
    let expected = w * h * img.depth().size_of();
    for c in img.channels_ref(false) {
        assert_eq!(c.len(), expected, "{ctx}: channel length (bytes)");
    }
}

#[test]
fn resize_all_depths_and_alpha() {
    for cs in COLORSPACES {
        for depth in DEPTHS {
            for dims in [
                ResizeDimensions::Exact(31, 17),
                ResizeDimensions::Exact(64, 20), // width unchanged
                ResizeDimensions::Exact(15, 48), // height unchanged
                ResizeDimensions::Exact(100, 90),
            ] {
                let mut img = pattern(64, 48, cs);
                img.convert_depth(depth).unwrap();
                let ctx = format!("resize {cs:?} {depth:?} {dims:?}");
                Resize::new(dims, ResizeMethod::Lanczos3)
                    .execute(&mut img)
                    .unwrap_or_else(|e| panic!("{ctx}: {e:?}"));
                assert_eq!(img.depth(), depth, "{ctx}: depth restored");
                assert_channels_match_dims(&img, &ctx);
            }
        }
    }
}

#[test]
fn resize_same_dimensions_is_noop() {
    let img = pattern(40, 30, ColorSpace::RGB);
    let mut out = img.clone();
    Resize::new(ResizeDimensions::Exact(40, 30), ResizeMethod::Lanczos3)
        .execute(&mut out)
        .unwrap();
    assert_eq!(img.flatten_to_u8(), out.flatten_to_u8());
}

/// A flat image must stay flat (exactly) through a resize, for every u8 value.
///
/// Before linear-light resampling moved into the u8 kernel, values 1..=6 were crushed to 0
/// by an 8-bit linearization step.
#[test]
fn resize_u8_flat_images_survive_for_every_value() {
    for dims in [
        ResizeDimensions::Exact(13, 9),
        ResizeDimensions::Exact(32, 9),
        ResizeDimensions::Exact(13, 24),
        ResizeDimensions::Exact(70, 50),
    ] {
        for v in 0..=255_u8 {
            let mut img = Image::fill(v, ColorSpace::RGB, 32, 24);
            Resize::new(dims, ResizeMethod::Lanczos3)
                .execute(&mut img)
                .unwrap();
            for c in img.flatten_to_u8() {
                assert!(
                    c.iter().all(|&p| p == v),
                    "flat value {v} changed after resize {dims:?}: {:?}",
                    &c[..8]
                );
            }
        }
    }
}

/// u8 and u16 resizes of the same image should agree closely
#[test]
fn resize_u8_matches_u16() {
    let src = pattern(80, 60, ColorSpace::RGB);
    let mut a = src.clone();
    let mut b = src.clone();
    b.convert_depth(BitDepth::Sixteen).unwrap();
    let r = Resize::new(ResizeDimensions::Exact(37, 23), ResizeMethod::Bicubic);
    r.execute(&mut a).unwrap();
    r.execute(&mut b).unwrap();
    b.convert_depth(BitDepth::Eight).unwrap();
    let (a, b) = (a.flatten_to_u8(), b.flatten_to_u8());
    let max_diff = a[0]
        .iter()
        .zip(&b[0])
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap();
    assert!(max_diff <= 2, "u8 vs u16 resize differ by {max_diff}");
}

#[test]
fn rotate_90_all_depths() {
    for cs in COLORSPACES {
        let mut reference = pattern(37, 23, cs);
        Rotate::new(90.0).execute(&mut reference).unwrap();

        for depth in [BitDepth::Sixteen, BitDepth::Float32] {
            for angle in [90.0, 270.0] {
                let mut img = pattern(37, 23, cs);
                img.convert_depth(depth).unwrap();
                let ctx = format!("rotate {angle} {cs:?} {depth:?}");
                Rotate::new(angle)
                    .execute(&mut img)
                    .unwrap_or_else(|e| panic!("{ctx}: {e:?}"));
                assert_eq!(img.dimensions(), (23, 37), "{ctx}");
                assert_channels_match_dims(&img, &ctx);
            }
            let mut img = pattern(37, 23, cs);
            img.convert_depth(depth).unwrap();
            Rotate::new(90.0).execute(&mut img).unwrap();
            img.convert_depth(BitDepth::Eight).unwrap();
            assert_eq!(
                img.flatten_to_u8(),
                reference.flatten_to_u8(),
                "rotate 90 {cs:?} {depth:?} differs from u8"
            );
        }
    }
}

#[test]
fn affine_all_depths_and_alpha() {
    for cs in COLORSPACES {
        for depth in DEPTHS {
            let mut img = pattern(40, 30, cs);
            img.convert_depth(depth).unwrap();
            let ctx = format!("affine {cs:?} {depth:?}");
            AffineTransform::rotation(30.0)
                .execute(&mut img)
                .unwrap_or_else(|e| panic!("{ctx}: {e:?}"));
            assert_eq!(img.depth(), depth, "{ctx}: depth restored");
            assert_channels_match_dims(&img, &ctx);
        }
    }
}

/// Dark tones must survive the linearization done around the affine transform
#[test]
fn affine_u8_keeps_dark_tones() {
    for v in 1..=12_u8 {
        let mut img = Image::fill(v, ColorSpace::Luma, 64, 64);
        AffineTransform::scale(1.0, 1.0).execute(&mut img).unwrap();
        let (w, h) = img.dimensions();
        let out = &img.flatten_to_u8()[0];
        // check an interior pixel, away from edge handling
        assert_eq!(out[(h / 2) * w + w / 2], v, "dark value {v} not preserved");
    }
}

#[test]
fn append_all_depths() {
    for depth in DEPTHS {
        let mut a = pattern(20, 10, ColorSpace::RGB);
        let mut b = pattern(20, 15, ColorSpace::RGB);
        a.convert_depth(depth).unwrap();
        b.convert_depth(depth).unwrap();
        let mut imgs = vec![a, b];
        Append::new(AppendDirection::Vertical)
            .execute_multiple(&mut imgs)
            .unwrap_or_else(|e| panic!("append {depth:?}: {e:?}"));
        assert_eq!(imgs[0].dimensions(), (20, 25));
        assert_channels_match_dims(&imgs[0], &format!("append {depth:?}"));
    }
}

#[test]
fn flatten_rgba_roundtrip() {
    let (w, h) = (17, 11);
    let px: Vec<u8> = (0..w * h * 4).map(|i| (i * 31 % 256) as u8).collect();
    let img = Image::from_u8(&px, w, h, ColorSpace::RGBA);
    assert_eq!(img.flatten_to_u8()[0], px);
    assert_eq!(img.frames_ref()[0].flatten::<u8>(), px);
}

/// Depth conversions must round, so u8 -> u16/f32 -> u8 is lossless
#[test]
fn depth_roundtrip_is_lossless() {
    let px: Vec<u8> = (0..=255).collect();
    for depth in [BitDepth::Sixteen, BitDepth::Float32] {
        let mut img = Image::from_u8(&px, 256, 1, ColorSpace::Luma);
        img.convert_depth(depth).unwrap();
        img.convert_depth(BitDepth::Eight).unwrap();
        assert_eq!(img.flatten_to_u8()[0], px, "u8 -> {depth:?} -> u8");
    }
    // u16 -> f32 -> u16
    let px16: Vec<u16> = (0..=65535).step_by(7).collect();
    let mut img = Image::from_u16(&px16, px16.len(), 1, ColorSpace::Luma);
    img.convert_depth(BitDepth::Float32).unwrap();
    img.convert_depth(BitDepth::Sixteen).unwrap();
    assert_eq!(img.flatten_to_u16()[0], px16, "u16 -> f32 -> u16");
}

#[test]
fn flatten_u16_and_f32_all_channel_counts() {
    for cs in [
        ColorSpace::Luma,
        ColorSpace::LumaA,
        ColorSpace::RGB,
        ColorSpace::RGBA,
    ] {
        let n = cs.num_components();
        let (w, h) = (9, 5);
        let px16: Vec<u16> = (0..w * h * n).map(|i| (i * 977 % 65536) as u16).collect();
        let img = Image::from_u16(&px16, w, h, cs);
        assert_eq!(img.flatten_to_u16()[0], px16, "u16 {cs:?}");

        let pxf: Vec<f32> = (0..w * h * n).map(|i| i as f32 / 1000.0).collect();
        let img = Image::from_f32(&pxf, w, h, cs);
        assert_eq!(img.frames_ref()[0].flatten::<f32>(), pxf, "f32 {cs:?}");
    }
}
