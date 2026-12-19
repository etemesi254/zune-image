/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Decode, process and encode images through one [`Image`](image::Image) type.
//!
//! zune-image ties the `zune-` family of decoders and encoders together, and
//! defines the traits that image operations implement. The operations
//! themselves (resize, blur, crop, color adjustments, ...) are in the companion
//! crate [zune-imageprocs](https://docs.rs/zune-imageprocs).
//!
//! ```no_run
//! # #[cfg(feature = "std")] { // opening and saving files needs std
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::image::Image;
//!
//! // the format is detected from the contents
//! let mut image = Image::open("photo.jpg")?;
//! image.convert_color(ColorSpace::Luma)?;
//! // the format comes from the extension
//! image.save("gray.png")?;
//! # }
//! # Ok::<(), zune_image::errors::ImageErrors>(())
//! ```
//!
//! # Where things are
//!
//! | Module | Contents |
//! |--------|----------|
//! | [`image`] | [`Image`](image::Image): constructors, pixel access, conversions |
//! | [`codecs`] | [`ImageFormat`](codecs::ImageFormat), format detection, reading and writing, custom decoders |
//! | [`traits`] | [`DecoderTrait`](traits::DecoderTrait), [`OperationsTrait`](traits::OperationsTrait), [`EncoderTrait`](traits::EncoderTrait) |
//! | [`metadata`] | [`ImageMetadata`](metadata::ImageMetadata): EXIF, ICC profile, transfer characteristics, alpha state |
//! | [`channel_mask`] | [`ChannelMask`](channel_mask::ChannelMask): limit operations to some channels |
//! | [`frame`], [`channel`] | The storage under an image: frames of planar channels |
//! | [`core_filters`] | Colorspace and depth conversion, always available |
//! | [`pipelines`] | [`Pipeline`](pipelines::Pipeline): run operations on several images |
//! | [`planar_regions`], [`iters`] | Parallel processing in strips, and pixel iteration |
//! | [`errors`] | [`ImageErrors`](errors::ImageErrors), returned by everything that can fail |
//! | [`utils`], [`colors`] | Reading headers without decoding, colors |
//! | `web` | Opening images from URLs (the `web` feature) |
//!
//! # How images are stored
//!
//! An [`Image`](image::Image) has a [colorspace](zune_core::colorspace::ColorSpace)
//! (how many channels and what they mean), a [bit depth](zune_core::bit_depth::BitDepth)
//! (`u8`, `u16` or `f32` samples, with `f32` between `0.0` and `1.0`), one or more
//! [frames](frame::Frame) (more than one is an animation) and
//! [metadata](metadata::ImageMetadata).
//!
//! Each frame stores every channel in its own buffer (planar), rather than
//! interleaved `RGBRGB...`. Interleaved data is converted when an image is created
//! with [`Image::from_u8`](image::Image::from_u8) and friends, and back with
//! [`Image::flatten_frames`](image::Image::flatten_frames). Work on the channels
//! directly with [`Image::channels_ref`](image::Image::channels_ref) and
//! [`Image::channels_mut`](image::Image::channels_mut), which is the fast path, or
//! pixel by pixel with [`Image::pixels`](image::Image::pixels).
//!
//! ```
//! use zune_core::bit_depth::BitDepth;
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::image::Image;
//!
//! // a gradient; the closure gets the row, the column and the pixel to fill
//! let mut image = Image::from_fn::<u8, _>(256, 16, ColorSpace::RGB, |_y, x, px| {
//!     px[0] = x as u8;
//!     px[1] = 0;
//!     px[2] = 255 - x as u8;
//! });
//!
//! // brighten every color channel; `true` leaves alpha out
//! for channel in image.channels_mut(true) {
//!     for sample in channel.reinterpret_as_mut::<u8>()? {
//!         *sample = sample.saturating_add(10);
//!     }
//! }
//!
//! image.convert_depth(BitDepth::Sixteen)?;
//! assert_eq!(image.depth(), BitDepth::Sixteen);
//! # Ok::<(), zune_image::errors::ImageErrors>(())
//! ```
//!
//! # Reading and writing
//!
//! Reading detects the format from the data:
//!
//! - From a path: [`Image::open`](image::Image::open), or
//!   [`Image::open_with_options`](image::Image::open_with_options) with
//!   [decoder options](zune_core::options::DecoderOptions) such as size limits for
//!   untrusted input.
//! - From anything `BufRead + Seek`: [`Image::read`](image::Image::read) takes bytes
//!   in memory (wrapped in a [`ZCursor`](zune_core::bytestream::ZCursor)), a
//!   `BufReader<File>`, a `std::io::Cursor`, ...
//! - Headers only: [`decode_info`](utils::decode_info).
//!
//! Writing has a plain and a `*_with_options` form of each method; the options
//! ([`EncoderOptions`](zune_core::options::EncoderOptions)) set the quality, effort,
//! progressive JPEG, metadata stripping and threads:
//!
//! - To a file, format from the extension: [`save`](image::Image::save),
//!   [`save_with_options`](image::Image::save_with_options).
//! - To a file in a given format: [`save_to`](image::Image::save_to),
//!   [`save_to_with_options`](image::Image::save_to_with_options).
//! - To memory: [`write_to_vec`](image::Image::write_to_vec),
//!   [`write_to_vec_with_options`](image::Image::write_to_vec_with_options).
//! - To any writer: [`encode`](image::Image::encode),
//!   [`encode_with_options`](image::Image::encode_with_options), or
//!   [`write_with_encoder`](image::Image::write_with_encoder) with a configured
//!   encoder.
//!
//! When a format cannot store an image's depth or colorspace, the encoder converts
//! a copy; the image itself is not changed.
//!
//! # Operations
//!
//! Everything that changes an image implements
//! [`OperationsTrait`](traits::OperationsTrait) and runs with
//! [`execute`](traits::OperationsTrait::execute), which checks that the operation
//! supports the image's colorspace and depth, then runs it, honouring the
//! image's [channel mask](channel_mask). [`Image::convert_color`](image::Image::convert_color)
//! and [`Image::convert_depth`](image::Image::convert_depth) are the two built in;
//! zune-imageprocs has the rest.
//!
//! # Features
//!
//! Every format is a Cargo feature (`jpeg`, `png`, `webp`, `jpeg-xl`, `qoi`, `ppm`,
//! `farbfeld`, `hdr`, `bmp`, `psd`, `heic`, `jpeg_2000`, `tiff`, `tga`), all enabled by default
//! through `all`. Other features: `metadata` (EXIF), `threads`, `simd`, `uhdr`
//! (Ultra HDR gain maps), `serde-support`, `log` and `web` (opening URLs). The
//! [README](https://github.com/etemesi254/zune-image/tree/dev/crates/zune-image)
//! describes each one.
//!
//! # `no_std`
//!
//! Without the `std` feature (on by default) the crate is `no_std` and needs only
//! `core` and `alloc`. Images are read from and written to memory
//! ([`Image::read`](image::Image::read), [`Image::write_to_vec`](image::Image::write_to_vec));
//! opening and saving files needs `std`. The `no_std_formats` feature enables every
//! format that works without it.
#![allow(
    clippy::redundant_field_names,
    clippy::uninlined_format_args,
    rustdoc::redundant_explicit_links
)]
#![cfg_attr(feature = "benchmarks", feature(test))]
#![cfg_attr(feature = "docs", feature(doc_cfg))]
#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;
extern crate core;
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

pub mod channel;
pub mod channel_mask;
pub mod codecs;
pub mod core_filters;
mod deinterleave;
pub mod errors;
pub mod frame;
pub mod image;
pub mod metadata;
mod ops;
pub mod pipelines;
mod serde;
mod tests;
pub mod traits;
pub mod utils;
pub mod iters;
pub mod colors;
pub mod web;
pub mod planar_regions;
mod prelude;
mod sync;

