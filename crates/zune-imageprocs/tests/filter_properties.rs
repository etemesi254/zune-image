//! Property tests that run every `FilterExt` filter over many image shapes.
//!
//! - No filter may panic, whatever the size, depth or colorspace: bad input must be
//!   reported as an error.
//! - Filters given "do nothing" settings must leave the image unchanged.
//! - Blurs, sharpening and resampling must keep a flat image flat, edges included.
//! - Operations that undo each other must round-trip.
use std::panic::{catch_unwind, AssertUnwindSafe};

use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::metadata::AlphaState;
use zune_imageprocs::affine::AffineTransform;
use zune_imageprocs::composite::{CompositeMethod, Gravity};
use zune_imageprocs::flip::FlipDirection;
use zune_imageprocs::mirror::MirrorMode;
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};
use zune_imageprocs::spatial_ops::SpatialOperations;
use zune_imageprocs::threshold::ThresholdMethod;
use zune_imageprocs::transfer_curve::{ConversionType, TransferFunction};
use zune_imageprocs::FilterExt;

type Filter = (&'static str, Box<dyn Fn(Image) -> Result<Image, ImageErrors>>);

const DEPTHS: [BitDepth; 3] = [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32];

fn identity_matrix() -> [[f32; 5]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0, 0.0],
    ]
}

/// A varied pattern; alpha, when present, is opaque.
fn pattern(w: usize, h: usize, cs: ColorSpace, depth: BitDepth) -> Image {
    let alpha = cs.alpha_position();
    let mut img = Image::from_fn::<u8, _>(w, h, cs, |y, x, p| {
        for (i, v) in p.iter_mut().enumerate().take(cs.num_components()) {
            *v = if Some(i) == alpha {
                255
            } else {
                ((x * 37 + y * 11 + i * 50) % 256) as u8
            };
        }
    });
    if depth != BitDepth::Eight {
        img.convert_depth(depth).unwrap();
    }
    img
}

/// Every channel constant (a different value per channel); alpha opaque.
fn flat(w: usize, h: usize, cs: ColorSpace, depth: BitDepth) -> Image {
    let alpha = cs.alpha_position();
    let mut img = Image::from_fn::<u8, _>(w, h, cs, |_, _, p| {
        for (i, v) in p.iter_mut().enumerate().take(cs.num_components()) {
            *v = if Some(i) == alpha { 255 } else { 90 + 30 * i as u8 };
        }
    });
    if depth != BitDepth::Eight {
        img.convert_depth(depth).unwrap();
    }
    img
}

/// Channels as normalized f32 values.
fn samples(img: &Image) -> Vec<Vec<f32>> {
    let mut img = img.clone();
    img.convert_depth(BitDepth::Float32).unwrap();
    img.frames_ref()[0]
        .channels_ref(img.colorspace(), false)
        .iter()
        .map(|c| c.reinterpret_as::<f32>().unwrap().to_vec())
        .collect()
}

/// Largest difference between two images of the same shape, in 8-bit levels.
fn max_diff(a: &Image, b: &Image) -> f32 {
    assert_eq!(a.dimensions(), b.dimensions(), "dimensions differ");
    assert_eq!(a.colorspace(), b.colorspace(), "colorspace differs");
    samples(a)
        .iter()
        .flatten()
        .zip(samples(b).iter().flatten())
        .map(|(x, y)| (x - y).abs() * 255.0)
        .fold(0.0, f32::max)
}

fn all_filters() -> Vec<Filter> {
    vec![
        ("affine", Box::new(|i: Image| i.affine_transform(AffineTransform::rotation(30.0)))),
        ("bilateral", Box::new(|i: Image| i.bilateral_filter(5, 25.0, 25.0))),
        ("blend", Box::new(|i: Image| {
            let other = i.clone();
            i.blend(&other, 0.5)
        })),
        ("box_blur", Box::new(|i: Image| i.box_blur(5))),
        ("box_blur_huge", Box::new(|i: Image| i.box_blur(50))),
        ("brighten", Box::new(|i: Image| i.brighten(0.2))),
        ("color_matrix", Box::new(|i: Image| i.color_matrix(identity_matrix()))),
        ("composite", Box::new(|i: Image| {
            let other = i.clone();
            i.composite(&other, CompositeMethod::Over, (1, 1))
        })),
        ("composite_far", Box::new(|i: Image| {
            let other = i.clone();
            i.composite(&other, CompositeMethod::Over, (1000, 1000))
        })),
        ("composite_gravity", Box::new(|i: Image| {
            let other = i.clone();
            i.composite_gravity(&other, CompositeMethod::Multiply, Gravity::Center)
        })),
        ("convolve_3", Box::new(|i: Image| i.convolve(vec![1.0 / 9.0; 9], 1.0))),
        ("convolve_7", Box::new(|i: Image| i.convolve(vec![1.0 / 49.0; 49], 1.0))),
        ("contrast", Box::new(|i: Image| i.contrast(30.0))),
        ("crop", Box::new(|i: Image| i.crop(1, 1, 0, 0))),
        ("crop_out_of_bounds", Box::new(|i: Image| i.crop(5, 5, 100, 100))),
        ("crop_empty", Box::new(|i: Image| i.crop(0, 0, 0, 0))),
        ("exposure", Box::new(|i: Image| i.exposure(1.5, 0.1))),
        ("gamma", Box::new(|i: Image| i.gamma(2.2))),
        ("gaussian_blur", Box::new(|i: Image| i.gaussian_blur(2.0))),
        ("gaussian_blur_huge", Box::new(|i: Image| i.gaussian_blur(40.0))),
        ("gaussian_blur_zero", Box::new(|i: Image| i.gaussian_blur(0.0))),
        ("hsv_adjust", Box::new(|i: Image| i.hsv_adjust(30.0, 1.2, 1.0))),
        ("transfer_curve", Box::new(|i: Image| {
            i.transfer_curve(TransferFunction::PQ, ConversionType::GammaToLinear)
        })),
        ("invert", Box::new(|i: Image| i.invert())),
        ("median_blur", Box::new(|i: Image| i.median_blur(2))),
        ("median_blur_huge", Box::new(|i: Image| i.median_blur(20))),
        ("flip", Box::new(|i: Image| i.flip(FlipDirection::Vertical))),
        ("mirror", Box::new(|i: Image| i.mirror(MirrorMode::East))),
        ("premultiply_alpha", Box::new(|i: Image| i.premultiply_alpha(AlphaState::PreMultiplied))),
        ("resize_up", Box::new(|i: Image| {
            i.resize(ResizeDimensions::Exact(17, 13), ResizeMethod::Lanczos3)
        })),
        ("resize_down", Box::new(|i: Image| {
            i.resize(ResizeDimensions::Exact(1, 1), ResizeMethod::Bicubic)
        })),
        ("resize_empty", Box::new(|i: Image| {
            i.resize(ResizeDimensions::Exact(0, 0), ResizeMethod::Bilinear)
        })),
        ("rotate_45", Box::new(|i: Image| i.rotate(45.0, 0.5))),
        ("rotate_minus_90", Box::new(|i: Image| i.rotate(-90.0, 0.0))),
        ("scharr", Box::new(|i: Image| i.scharr())),
        ("sobel", Box::new(|i: Image| i.sobel())),
        ("sharpen", Box::new(|i: Image| i.sharpen(1.5, 0, 80))),
        ("spatial", Box::new(|i: Image| i.spatial(2, SpatialOperations::Contrast))),
        ("stretch_contrast", Box::new(|i: Image| i.stretch_contrast(0.1, 0.9))),
        ("threshold", Box::new(|i: Image| i.threshold(100.0, ThresholdMethod::Binary))),
        ("transpose", Box::new(|i: Image| i.transpose())),
        #[cfg(feature = "cms")]
        ("color_transform", Box::new(|i: Image| {
            i.color_transform(zune_imageprocs::color_transform::ColorProfiles::DisplayP3)
        })),
        #[cfg(feature = "fx")]
        ("fx", Box::new(|i: Image| i.fx("r * 0.5"))),
        #[cfg(feature = "exif")]
        ("auto_orient", Box::new(|i: Image| i.auto_orient())),
    ]
}

#[test]
fn no_filter_panics_on_any_shape() {
    let sizes = [(1, 1), (1, 7), (7, 1), (2, 2), (3, 5), (17, 9)];
    let spaces = [
        ColorSpace::Luma,
        ColorSpace::LumaA,
        ColorSpace::RGB,
        ColorSpace::RGBA,
        ColorSpace::CMYK,
        ColorSpace::YCbCr,
    ];
    let mut failures = vec![];

    for (name, filter) in all_filters() {
        for &(w, h) in &sizes {
            for &cs in &spaces {
                for depth in DEPTHS {
                    let img = pattern(w, h, cs, depth);
                    let result = catch_unwind(AssertUnwindSafe(|| filter(img)));
                    match result {
                        Err(_) => failures.push(format!("{name} panicked on {w}x{h} {cs:?} {depth:?}")),
                        Ok(Ok(out)) => {
                            let (ow, oh) = out.dimensions();
                            if ow == 0 || oh == 0 {
                                failures.push(format!(
                                    "{name} produced an empty image from {w}x{h} {cs:?} {depth:?}"
                                ));
                            }
                        }
                        // returning an error is fine
                        Ok(Err(_)) => {}
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn no_op_settings_leave_the_image_unchanged() {
    // (name, filter, tolerance in 8-bit levels)
    let filters: Vec<(&str, Box<dyn Fn(Image) -> Result<Image, ImageErrors>>, f32)> = vec![
        ("brighten(0)", Box::new(|i| i.brighten(0.0)), 0.0),
        ("contrast(0)", Box::new(|i| i.contrast(0.0)), 0.0),
        ("exposure(1, 0)", Box::new(|i| i.exposure(1.0, 0.0)), 0.0),
        ("gamma(1)", Box::new(|i| i.gamma(1.0)), 0.0),
        // grayscale goes through RGB and back, which can round by a level
        ("hsv_adjust(0, 1, 1)", Box::new(|i| i.hsv_adjust(0.0, 1.0, 1.0)), 1.0),
        ("sharpen(.., 0%)", Box::new(|i| i.sharpen(1.0, 0, 0)), 0.0),
        ("color_matrix(identity)", Box::new(|i| i.color_matrix(identity_matrix())), 1.0),
        ("resize to same size", Box::new(|i| {
            let (w, h) = i.dimensions();
            i.resize(ResizeDimensions::Exact(w, h), ResizeMethod::Lanczos3)
        }), 0.0),
        ("rotate(0)", Box::new(|i| i.rotate(0.0, 0.0)), 0.0),
        ("rotate(360)", Box::new(|i| i.rotate(360.0, 0.0)), 0.0),
        ("rotate(-360)", Box::new(|i| i.rotate(-360.0, 0.0)), 0.0),
        ("affine identity", Box::new(|i| i.affine_transform(AffineTransform::identity())), 0.0),
        ("box_blur(0)", Box::new(|i| i.box_blur(0)), 0.0),
        ("gaussian_blur(0)", Box::new(|i| i.gaussian_blur(0.0)), 0.0),
        ("convolve(delta)", Box::new(|i| {
            i.convolve(vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0], 1.0)
        }), 0.0),
        ("crop to full size", Box::new(|i| {
            let (w, h) = i.dimensions();
            i.crop(w, h, 0, 0)
        }), 0.0),
        ("stretch_contrast(full range)", Box::new(|i| {
            let max = i.depth().white_level();
            i.stretch_contrast(0.0, max)
        }), 0.0),
        ("blend(alpha 0)", Box::new(|i| {
            let other = i.clone().invert()?;
            i.blend(&other, 0.0)
        }), 0.0),
    ];
    let mut failures = vec![];
    for (name, filter, tolerance) in &filters {
        for cs in [ColorSpace::Luma, ColorSpace::RGB, ColorSpace::RGBA] {
            for depth in DEPTHS {
                let img = pattern(17, 11, cs, depth);
                match filter(img.clone()) {
                    Ok(out) => {
                        let diff = max_diff(&img, &out);
                        // 0.01 of a level allows for f32 rounding
                        if diff > *tolerance + 0.01 {
                            failures.push(format!("{name} {cs:?} {depth:?}: changed by {diff}"));
                        }
                    }
                    Err(e) => failures.push(format!("{name} {cs:?} {depth:?}: {e:?}")),
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn flat_images_stay_flat() {
    let filters: Vec<(&str, Box<dyn Fn(Image) -> Result<Image, ImageErrors>>, bool)> = vec![
        // (name, filter, supports f32)
        ("box_blur", Box::new(|i| i.box_blur(5)), true),
        ("gaussian_blur(3)", Box::new(|i| i.gaussian_blur(3.0)), true),
        ("gaussian_blur(0.5)", Box::new(|i| i.gaussian_blur(0.5)), true),
        ("median_blur", Box::new(|i| i.median_blur(2)), false),
        ("bilateral_filter", Box::new(|i| i.bilateral_filter(5, 30.0, 30.0)), false),
        ("sharpen", Box::new(|i| i.sharpen(1.5, 0, 100)), true),
        ("convolve 3x3 mean", Box::new(|i| i.convolve(vec![1.0 / 9.0; 9], 1.0)), true),
        ("convolve 5x5 mean", Box::new(|i| i.convolve(vec![1.0 / 25.0; 25], 1.0)), true),
        ("spatial mean", Box::new(|i| i.spatial(2, SpatialOperations::Mean)), false),
        ("resize up", Box::new(|i| {
            i.resize(ResizeDimensions::Exact(29, 23), ResizeMethod::Lanczos3)
        }), true),
        ("resize down", Box::new(|i| {
            i.resize(ResizeDimensions::Exact(7, 5), ResizeMethod::Bicubic)
        }), true),
        ("affine scale", Box::new(|i| i.affine_transform(AffineTransform::scale(1.7, 2.3))), true),
    ];
    let mut failures = vec![];
    for (name, filter, supports_f32) in &filters {
        for cs in [ColorSpace::Luma, ColorSpace::RGB, ColorSpace::RGBA] {
            for depth in DEPTHS {
                if depth == BitDepth::Float32 && !supports_f32 {
                    continue;
                }
                let img = flat(17, 11, cs, depth);
                let expected: Vec<f32> = samples(&img).iter().map(|c| c[0]).collect();
                match filter(img) {
                    Ok(out) => {
                        for (c, channel) in samples(&out).iter().enumerate() {
                            let worst = channel
                                .iter()
                                .map(|v| (v - expected[c]).abs() * 255.0)
                                .fold(0.0, f32::max);
                            if worst > 0.5 {
                                failures.push(format!(
                                    "{name} {cs:?} {depth:?} channel {c}: off by {worst}"
                                ));
                            }
                        }
                    }
                    Err(e) => failures.push(format!("{name} {cs:?} {depth:?}: {e:?}")),
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn inverse_operations_round_trip() {
    let filters: Vec<(&str, Box<dyn Fn(Image) -> Result<Image, ImageErrors>>)> = vec![
        ("rotate 90 four times", Box::new(|i| {
            i.rotate(90.0, 0.0)?.rotate(90.0, 0.0)?.rotate(90.0, 0.0)?.rotate(90.0, 0.0)
        })),
        ("rotate 90 then -90", Box::new(|i| i.rotate(90.0, 0.0)?.rotate(-90.0, 0.0))),
        ("rotate 180 twice", Box::new(|i| i.rotate(180.0, 0.0)?.rotate(-180.0, 0.0))),
        ("invert twice", Box::new(|i| i.invert()?.invert())),
        ("flip twice", Box::new(|i| i.flip(FlipDirection::Vertical)?.flip(FlipDirection::Vertical))),
        ("transpose twice", Box::new(|i| i.transpose()?.transpose())),
        ("premultiply and back", Box::new(|i| {
            i.premultiply_alpha(AlphaState::PreMultiplied)?
                .premultiply_alpha(AlphaState::NonPreMultiplied)
        })),
    ];
    let mut failures = vec![];
    for (name, filter) in &filters {
        for cs in [ColorSpace::Luma, ColorSpace::RGB, ColorSpace::RGBA] {
            for depth in DEPTHS {
                let img = pattern(17, 11, cs, depth);
                match filter(img.clone()) {
                    Ok(out) if out.dimensions() == img.dimensions() => {
                        let diff = max_diff(&img, &out);
                        // 0.01 of a level allows for f32 rounding
                        if diff > 0.01 {
                            failures.push(format!("{name} {cs:?} {depth:?}: changed by {diff}"));
                        }
                    }
                    Ok(out) => failures.push(format!(
                        "{name} {cs:?} {depth:?}: {:?} became {:?}",
                        img.dimensions(),
                        out.dimensions()
                    )),
                    Err(e) => failures.push(format!("{name} {cs:?} {depth:?}: {e:?}")),
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn transfer_curves_round_trip_in_f32() {
    for tf in [TransferFunction::Srgb, TransferFunction::HLG, TransferFunction::PQ] {
        let img = pattern(17, 11, ColorSpace::RGB, BitDepth::Float32);
        let out = img
            .clone()
            .transfer_curve(tf, ConversionType::GammaToLinear)
            .unwrap()
            .transfer_curve(tf, ConversionType::LinearToGamma)
            .unwrap();
        let diff = max_diff(&img, &out);
        assert!(diff < 0.01, "{tf:?} changed by {diff}");
    }
}

#[test]
fn convolve_rejects_bad_kernels_instead_of_panicking() {
    let img = pattern(8, 8, ColorSpace::RGB, BitDepth::Eight);
    for len in [0, 4, 10, 48] {
        let result = catch_unwind(AssertUnwindSafe(|| img.clone().convolve(vec![0.1; len], 1.0)));
        assert!(matches!(result, Ok(Err(_))), "kernel of length {len}");
    }
}

/// Floats brighter than white are kept by operations, and become white in
/// 8 and 16 bits
#[test]
fn floats_above_white_are_kept() {
    let ops: [(&str, fn(Image) -> Result<Image, ImageErrors>, f32); 6] = [
        ("brighten", |i| i.brighten(0.0), 4.0),
        ("brighten(0.5)", |i| i.brighten(0.5), 4.5),
        ("contrast", |i| i.contrast(0.0), 4.0),
        ("stretch_contrast", |i| i.stretch_contrast(0.0, 0.5), 8.0),
        ("gamma", |i| i.gamma(1.0), 4.0),
        ("exposure", |i| i.exposure(2.0, 0.0), 8.0),
    ];
    for (name, op, expected) in ops {
        let mut image = op(Image::fill(4.0_f32, ColorSpace::RGB, 9, 9)).unwrap();
        for value in image.flatten_frames::<f32>().remove(0) {
            assert!((value - expected).abs() < 1e-4, "{name}: {value}");
        }
        image.convert_depth(BitDepth::Eight).unwrap();
        assert!(image.flatten_frames::<u8>()[0].iter().all(|&v| v == 255));
    }
    let dark = Image::fill(0.1_f32, ColorSpace::RGB, 9, 9);
    let dark = dark.brighten(-0.5).unwrap().flatten_frames::<f32>();
    assert!(dark[0].iter().all(|&v| v == 0.0));
}
