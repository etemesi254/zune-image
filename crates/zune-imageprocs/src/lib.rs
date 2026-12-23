#![cfg_attr(feature = "portable-simd", feature(portable_simd))]
/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Image processing routines for [`zune-image`](zune_image).
//!
//! Every filter in this crate implements zune-image's [`OperationsTrait`], so it works on
//! any [`Image`]. Filters are multithreaded through zune-image's region helpers, which
//! split images into strips of rows; hot paths have SSE/AVX2 and NEON implementations
//! chosen at runtime.
//!
//! # Quick start
//!
//! There are two ways to run a filter.
//!
//! **Chain filters with [`FilterExt`].** Each method takes the image by value and returns it,
//! so a pipeline reads top to bottom:
//!
//! ```
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::errors::ImageErrors;
//! use zune_image::image::Image;
//! use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};
//! use zune_imageprocs::FilterExt;
//!
//! let image = Image::fill(128_u8, ColorSpace::RGB, 640, 480)
//!     .resize(ResizeDimensions::FitWithin(320, 320), ResizeMethod::Lanczos3)?
//!     .contrast(15.0)?
//!     .sharpen(1.0, 0, 50)?;
//!
//! assert_eq!(image.dimensions(), (320, 240));
//! # Ok::<(), ImageErrors>(())
//! ```
//!
//! **Or build an operation and execute it.** This is useful when the operation is chosen or
//! configured at runtime, stored, or reused:
//!
//! ```
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::errors::ImageErrors;
//! use zune_image::image::Image;
//! use zune_image::traits::OperationsTrait;
//! use zune_imageprocs::exposure::Exposure;
//!
//! let mut image = Image::fill(100_u8, ColorSpace::RGB, 100, 100);
//! // double the brightness (1.0 would leave it unchanged)
//! Exposure::new(2.0, 0.0).execute(&mut image)?;
//! # Ok::<(), ImageErrors>(())
//! ```
//!
//! Opening and saving files is zune-image's job: `Image::open` and `Image::save` need
//! the matching format features (e.g. `jpeg`, `png`) enabled on `zune-image`.
//!
//! # Available filters
//!
//! Each filter lives in a module named after it. The [`FilterExt`] method is in brackets.
//!
//! **Geometry**
//! - [`Resize`](resize::Resize) (`resize`): Lanczos, bicubic, Catmull-Rom, Mitchell, bilinear and more
//! - [`Crop`](crop::Crop) (`crop`), [`Flip`](flip::Flip) (`flip`), [`Mirror`](mirror::Mirror) (`mirror`),
//!   [`Transpose`](transpose::Transpose) (`transpose`)
//! - [`Rotate`](rotate::Rotate) (`rotate`): any angle, exact for multiples of 90°
//! - [`AffineTransform`](affine::AffineTransform) (`affine_transform`): rotate, scale, shear and translate
//! - `AutoOrient` (`auto_orient`): undo the EXIF orientation. Needs the `exif` feature
//!
//! **Blur and sharpen**
//! - [`Blur`](blur::Blur) (`gaussian_blur`): fast approximate gaussian blur
//! - [`BoxBlur`](box_blur::BoxBlur) (`box_blur`), [`MedianBlur`](median::MedianBlur) (`median_blur`)
//! - [`BilateralFilter`](bilateral_filter::BilateralFilter) (`bilateral_filter`): smooths while keeping edges
//! - [`Sharpen`](sharpen::Sharpen) (`sharpen`): unsharp mask
//! - [`Convolve`](convolve::Convolve) (`convolve`): custom 3×3, 5×5 or 7×7 kernels
//!
//! **Tone and color**
//! - [`Brighten`](brighten::Brighten) (`brighten`), [`Contrast`](contrast::Contrast) (`contrast`),
//!   [`StretchContrast`](stretch_contrast::StretchContrast) (`stretch_contrast`),
//!   [`Exposure`](exposure::Exposure) (`exposure`), [`Gamma`](gamma::Gamma) (`gamma`)
//! - [`HsvAdjust`](hsv_adjust::HsvAdjust) (`hsv_adjust`), [`Invert`](invert::Invert) (`invert`),
//!   [`Threshold`](threshold::Threshold) (`threshold`)
//! - [`ColorMatrix`](color_matrix::ColorMatrix) (`color_matrix`): a 4×5 matrix over RGBA
//! - [`TransferCurve`](transfer_curve::TransferCurve) (`transfer_curve`): convert between
//!   gamma-encoded and linear light (sRGB, Rec. 709, PQ, HLG, …)
//! - `ColorTransform` (`color_transform`): convert between ICC color profiles. Needs the `cms` feature
//! - `Fx` (`fx`): per-pixel math expressions. Needs the `fx` feature
//!
//! **Edges and neighborhoods**
//! - [`Sobel`](sobel::Sobel) (`sobel`), [`Scharr`](scharr::Scharr) (`scharr`): edge detection
//! - [`SpatialOps`](spatial::SpatialOps) (`spatial`): min, max, mean, gradient or contrast of each
//!   pixel's neighborhood
//!
//! **Alpha**
//! - [`PremultiplyAlpha`](premul_alpha::PremultiplyAlpha) (`premultiply_alpha`): premultiply or
//!   un-premultiply alpha
//!
//! **Two images**
//! - [`Composite`](composite::Composite) (`composite`, `composite_gravity`): draw one image onto
//!   another with Porter-Duff operators or blend modes
//! - [`Blend`](blend::Blend) (`blend`): mix two images with a uniform opacity
//!
//! **Image stacks**
//! - [`Append`](append::Append), [`Smush`](smush::Smush): join images side by side or top to bottom
//! - [`AverageSequence`](average::AverageSequence): average several exposures of the same scene
//! - [`HaldClut`](hald_clut::HaldClut): recolor with a Hald color lookup table
//! - [`SsimDetection`](ssim::SsimDetection): measure structural similarity between two images
//! - [`Swap`](swap::Swap): reorder the stack
//!
//! # Working with two or more images
//!
//! [`Composite`](composite::Composite) and [`Blend`](blend::Blend) borrow the image they draw,
//! so one source, such as a watermark, can be applied to many images without cloning it:
//!
//! ```
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::errors::ImageErrors;
//! use zune_image::image::Image;
//! use zune_imageprocs::composite::{CompositeMethod, Gravity};
//! use zune_imageprocs::FilterExt;
//!
//! let logo = Image::fill(0_u8, ColorSpace::RGBA, 32, 32);
//!
//! for _ in 0..3 {
//!     let photo = Image::fill(255_u8, ColorSpace::RGBA, 256, 256);
//!     let marked = photo.composite_gravity(&logo, CompositeMethod::Over, Gravity::BottomRight)?;
//!     assert_eq!(marked.dimensions(), (256, 256));
//! }
//! # Ok::<(), ImageErrors>(())
//! ```
//!
//! Operations on a whole stack run with
//! [`execute_multiple`](zune_image::traits::OperationsTrait::execute_multiple) on a `Vec<Image>`. They pop the
//! images they need off the end and leave the result on the stack:
//!
//! ```
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::errors::ImageErrors;
//! use zune_image::image::Image;
//! use zune_image::traits::OperationsTrait;
//! use zune_imageprocs::append::{Append, AppendDirection};
//!
//! let mut stack = vec![
//!     Image::fill(0_u8, ColorSpace::RGB, 100, 80),
//!     Image::fill(255_u8, ColorSpace::RGB, 100, 80),
//! ];
//! Append::new(AppendDirection::Horizontal).execute_multiple(&mut stack)?;
//! assert_eq!(stack[0].dimensions(), (200, 80));
//! # Ok::<(), ImageErrors>(())
//! ```
//!
//! For a single-image filter, `execute_multiple` simply runs it on every image in the stack.
//!
//! # Bit depths and colorspaces
//!
//! Most filters handle 8-bit, 16-bit and 32-bit float images; a few, such as
//! [`MedianBlur`](median::MedianBlur), [`BilateralFilter`](bilateral_filter::BilateralFilter) and
//! [`SpatialOps`](spatial::SpatialOps), are 8- and 16-bit only. Each operation lists what it
//! accepts in [`supported_types`](zune_image::traits::OperationsTrait::supported_types) and
//! [`supported_colorspaces`](zune_image::traits::OperationsTrait::supported_colorspaces).
//!
//! [`execute`](zune_image::traits::OperationsTrait::execute) checks both before running and returns an error
//! rather than converting the image for you. Convert first with
//! [`Image::convert_depth`] or [`Image::convert_color`] if needed:
//!
//! ```
//! use zune_core::bit_depth::BitDepth;
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::errors::ImageErrors;
//! use zune_image::image::Image;
//! use zune_imageprocs::FilterExt;
//!
//! let mut image = Image::fill(0.5_f32, ColorSpace::RGB, 64, 64);
//! // median blur has no f32 implementation
//! image.convert_depth(BitDepth::Sixteen)?;
//! let image = image.median_blur(2)?;
//! # Ok::<(), ImageErrors>(())
//! ```
//!
//! Most filters operate on samples as they are stored. [`Resize`](resize::Resize) and
//! [`AffineTransform`](affine::AffineTransform) are the exception: they resample in linear
//! light, premultiplying alpha where needed, and convert back afterwards.
//!
//! # Cargo features
//!
//! | Feature | Default | Enables |
//! |---|---|---|
//! | `std` | yes | The standard library; without it the crate is `no_std` (see below) |
//! | `threads` | yes | Multithreaded filters, through zune-image's `threads` feature. On `wasm32-unknown-unknown` it needs a thread pool from wasm-bindgen-rayon (see zune-wasm); turn it off otherwise |
//! | `sse2`, `sse3`, `sse41`, `avx2` | yes | x86 SIMD code paths, chosen at runtime from what the CPU supports |
//! | `cms` | yes | `color_transform::ColorTransform`, via [moxcms](https://docs.rs/moxcms) |
//! | `fx` | yes | `fx::Fx`, via [exmex](https://docs.rs/exmex) |
//! | `exif` | no | `auto_orient::AutoOrient` |
//! | `draw` | no | `draw::Canvas`, shapes, flood fill and a canvas, via [tiny-skia](https://docs.rs/tiny-skia) |
//! | `text` | no | `draw::text` and `draw::mvg` (ImageMagick's drawing language), via [ttf-parser](https://docs.rs/ttf-parser). Turns on `draw` |
//! | `system-fonts` | no | Installed fonts by name for text, via [fontdb](https://docs.rs/fontdb). Turns on `text` |
//! | `log` | no | Trace logging through the `log` crate |
//! | `portable-simd` | no | Routines written with portable SIMD. Needs nightly |
//! | `benchmarks` | no | Built-in benchmarks. Needs nightly |
//!
//! `threads`, `cms`, `fx`, `exif` and `system-fonts` need the standard library, so they
//! turn on `std`.
//!
//! # `no_std`
//!
//! With `default-features = false` the crate needs only `core` and `alloc`. Every
//! operation but `ColorTransform`, `Fx` and `AutoOrient`'s EXIF handling is
//! available; operations run on one thread, SIMD paths are chosen from the target
//! features the crate is compiled with, and float functions come from `libm`.
//!
//! [`OperationsTrait`]: zune_image::traits::OperationsTrait
//! [`Image`]: zune_image::image::Image
//! [`Image::convert_depth`]: zune_image::image::Image::convert_depth
//! [`Image::convert_color`]: zune_image::image::Image::convert_color

// Benchmark support needs sse
#![cfg_attr(feature = "benchmarks", feature(test))]
#![warn(
    clippy::correctness,
    clippy::perf,
    clippy::pedantic,
    clippy::inline_always,
    clippy::missing_errors_doc,
    clippy::panic
)]
#![allow(
    clippy::items_after_statements,
    clippy::needless_return,
    clippy::similar_names,
    clippy::inline_always,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::doc_markdown,
    clippy::module_name_repetitions,
    clippy::missing_panics_doc,
    clippy::missing_errors_doc,
    clippy::wildcard_imports,
    unexpected_cfgs,
    clippy::too_many_lines
)]

#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;
// the tests use std even when the library does not
#[cfg(all(test, not(feature = "std")))]
extern crate std;

/// Whether the CPU supports an x86 feature: detected at run time with `std`,
/// otherwise known from the target features the crate was compiled with
#[allow(unused_macros)]
macro_rules! x86_feature {
    ($feature:tt) => {{
        #[cfg(feature = "std")]
        {
            std::is_x86_feature_detected!($feature)
        }
        #[cfg(not(feature = "std"))]
        {
            cfg!(target_feature = $feature)
        }
    }};
}

/// Whether the CPU supports an aarch64 feature, like [`x86_feature`]
#[allow(unused_macros)]
macro_rules! aarch64_feature {
    ($feature:tt) => {{
        #[cfg(feature = "std")]
        {
            std::arch::is_aarch64_feature_detected!($feature)
        }
        #[cfg(not(feature = "std"))]
        {
            cfg!(target_feature = $feature)
        }
    }};
}

pub use filter_ext::FilterExt;
pub use zune_image;

mod prelude;

pub mod affine;
pub mod append;
pub mod auto_orient;
pub mod average;
pub mod bilateral_filter;
pub mod bilateral_blur;
pub mod blend;
pub mod box_blur;
pub mod brighten;
pub mod color_matrix;
pub mod color_transform;
pub mod composite;
pub mod contrast;
pub mod convolve;
pub mod crop;
pub mod despeckle;
pub mod edge;
pub mod equalize;
#[cfg(feature = "draw")]
#[allow(
    // coordinates are full of these
    clippy::many_single_char_names,
    clippy::cast_possible_wrap,
    clippy::manual_midpoint,
    clippy::float_cmp,
    clippy::option_option,
    clippy::unnecessary_wraps,
    clippy::needless_pass_by_value
)]
pub mod draw;
pub mod exposure;
pub mod filter_ext;
pub mod flip;
pub mod fx;
pub mod gamma;
pub mod blur;
pub mod hald_clut;
pub mod histogram;
pub mod hsv_adjust;
pub mod invert;
pub mod level;
pub mod mathops;
pub mod median;
pub mod mirror;
pub mod pad;
pub mod premul_alpha;
pub mod resize;
pub mod rotate;
pub mod roll;
pub mod scharr;
pub mod sharpen;
pub mod smush;
pub mod sobel;
pub mod spatial;
pub mod spatial_ops;
pub mod splice;
pub mod ssim;
pub mod stretch_contrast;
pub mod swap;
pub mod threshold;
pub mod traits;
pub mod transfer_curve;
pub mod transpose;
pub mod trim;
mod utils;

#[macro_use]
pub(crate)  mod macro_utils;
