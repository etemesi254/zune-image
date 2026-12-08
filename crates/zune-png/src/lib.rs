/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
#![cfg_attr(feature = "portable-simd", feature(portable_simd))]

//! A fast, safe PNG and APNG decoder, and a PNG encoder.
//!
//! - Decodes every standard PNG color type and bit depth, including interlaced
//!   images and animated PNGs (APNG).
//! - SIMD accelerated (SSE on x86, NEON on aarch64, or `portable-simd` on
//!   nightly), with a fast inflate implementation.
//! - 8 bit and 16 bit output; images with fewer bits per sample are expanded to
//!   8 bits.
//! - Reads metadata: gamma, chromaticities, EXIF, ICC profile, text chunks,
//!   physical size, modification time, CICP color information and HDR light
//!   levels.
//! - Works without `std` (disable default features).
//!
//! # Decoding
//!
//! [`PngDecoder::decode`] returns the pixels interleaved (`RGBRGB...`), as `u8` or
//! `u16` depending on the image:
//!
//! ```
//! use zune_core::bit_depth::BitDepth;
//! use zune_core::bytestream::ZCursor;
//! use zune_core::colorspace::ColorSpace;
//! use zune_core::options::EncoderOptions;
//! use zune_core::result::DecodingResult;
//! use zune_png::{PngDecoder, PngEncoder};
//!
//! // make a small PNG to decode
//! let rgb = [255_u8, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
//! let options = EncoderOptions::new(2, 2, ColorSpace::RGB, BitDepth::Eight);
//! let mut png = Vec::new();
//! PngEncoder::new(&rgb, options).encode(&mut png).unwrap();
//!
//! let mut decoder = PngDecoder::new(ZCursor::new(&png));
//! match decoder.decode().unwrap() {
//!     DecodingResult::U8(pixels) => assert_eq!(pixels, rgb),
//!     DecodingResult::U16(_pixels) => { /* 16 bit images */ }
//!     _ => unreachable!(),
//! }
//! assert_eq!(decoder.dimensions(), Some((2, 2)));
//! assert_eq!(decoder.colorspace(), Some(ColorSpace::RGB));
//! ```
//!
//! Other ways to get the pixels:
//!
//! - [`PngDecoder::decode_raw`] returns bytes whatever the depth; a 16 bit sample
//!   is two bytes, in the order set by
//!   [`DecoderOptions::set_byte_endian`](zune_core::options::DecoderOptions::set_byte_endian)
//!   (the machine's order by default).
//! - [`PngDecoder::decode_into`] decodes into a buffer you provide, of
//!   [`PngDecoder::output_buffer_size`] bytes, so a loop over many images does not
//!   allocate each time.
//!
//! To read the dimensions, colorspace, depth and metadata without decoding the
//! pixels, call [`PngDecoder::decode_headers`], then [`PngDecoder::info`],
//! [`PngDecoder::dimensions`], [`PngDecoder::colorspace`] or [`PngDecoder::depth`].
//!
//! ## Options
//!
//! [`DecoderOptions`](zune_core::options::DecoderOptions), passed to
//! [`PngDecoder::new_with_options`], change the output:
//!
//! - `png_set_strip_to_8bit(true)`: decode 16 bit images to 8 bits.
//! - `png_set_add_alpha_channel(true)`: always output an alpha channel (RGB
//!   becomes RGBA, Luma becomes LumaA).
//! - `set_byte_endian(...)`: the byte order of 16 bit samples from `decode_raw`
//!   and `decode_into`.
//! - `png_set_confirm_crc(false)`: skip checksum checks on damaged files.
//! - `set_max_width`, `set_max_height`: refuse larger images, for untrusted input.
//!
//! ```no_run
//! use zune_core::bytestream::ZCursor;
//! use zune_core::options::DecoderOptions;
//! use zune_png::PngDecoder;
//!
//! let data = std::fs::read("image.png").unwrap();
//! let options = DecoderOptions::default()
//!     .png_set_strip_to_8bit(true)
//!     .png_set_add_alpha_channel(true);
//! let mut decoder = PngDecoder::new_with_options(ZCursor::new(&data), options);
//! let rgba = decoder.decode_raw().unwrap();
//! ```
//!
//! # Animated PNG
//!
//! An APNG holds frames that are drawn one over another: a frame can cover only
//! part of the image, blend with what is below it, and be cleared or reverted
//! after it is shown. [`PngDecoder::decode`] returns each frame's own pixels;
//! [`ApngContext`] turns them into the complete image for every frame.
//!
//! ```no_run
//! use zune_core::bytestream::ZCursor;
//! use zune_core::result::DecodingResult;
//! use zune_png::{ApngContext, PngDecoder};
//!
//! let data = std::fs::read("animated.png").unwrap();
//! let mut decoder = PngDecoder::new(ZCursor::new(&data));
//! decoder.decode_headers().unwrap();
//!
//! if decoder.is_animated() {
//!     let info = decoder.info().unwrap().clone();
//!     let colorspace = decoder.colorspace().unwrap();
//!     let canvas_len = info.width * info.height * colorspace.num_components();
//!
//!     // one context and one canvas for the whole animation
//!     let mut context8 = ApngContext::<u8>::new(&info, colorspace);
//!     let mut canvas8 = vec![0_u8; canvas_len];
//!     let mut context16 = ApngContext::<u16>::new(&info, colorspace);
//!     let mut canvas16 = vec![0_u16; canvas_len];
//!
//!     while decoder.more_frames() {
//!         decoder.decode_headers().unwrap();
//!         // read the frame information before decoding the frame
//!         let frame = decoder.frame_info().unwrap();
//!         match decoder.decode().unwrap() {
//!             DecodingResult::U8(pixels) => {
//!                 context8.process_frame(&frame, &pixels, &mut canvas8).unwrap();
//!                 // canvas8 is now the complete image for this frame
//!             }
//!             DecodingResult::U16(pixels) => {
//!                 context16.process_frame(&frame, &pixels, &mut canvas16).unwrap();
//!             }
//!             _ => unreachable!(),
//!         }
//!     }
//! }
//! ```
//!
//! An image is only ever 8 or 16 bit, so a real program creates just the context it
//! needs, from [`PngDecoder::depth`].
//!
//! ## Migrating from `post_process_image`
//!
//! zune-png 0.5.2 and earlier composited frames with the free function
//! [`post_process_image`]. It cannot follow the APNG specification without state
//! carried between frames, renders many animations incorrectly, and is deprecated;
//! it will be removed in 0.6. Replace it with an [`ApngContext`] created before the
//! frame loop:
//!
//! ```text
//! // before
//! let mut background: Option<Vec<u8>> = None;
//! while decoder.more_frames() {
//!     decoder.decode_headers()?;
//!     let frame = decoder.frame_info().unwrap();
//!     let pixels = decoder.decode_raw()?;
//!     post_process_image(&info, colorspace, &frame, &pixels,
//!                        background.as_deref(), &mut output, None)?;
//!     background = Some(output.clone());
//! }
//!
//! // after
//! let mut context = ApngContext::<u8>::new(&info, colorspace);
//! while decoder.more_frames() {
//!     decoder.decode_headers()?;
//!     let frame = decoder.frame_info().unwrap();
//!     let pixels = decoder.decode_raw()?;
//!     context.process_frame(&frame, &pixels, &mut output)?;
//! }
//! ```
//!
//! # Encoding
//!
//! [`PngEncoder`] writes grayscale, grayscale with alpha, RGB and RGBA images at
//! 8 or 16 bits per sample, and palette images. 16 bit samples are given as bytes
//! in big endian order.
//!
//! ```
//! use zune_core::bit_depth::BitDepth;
//! use zune_core::colorspace::ColorSpace;
//! use zune_core::options::{EncoderOptions, PngCompression};
//! use zune_png::PngEncoder;
//!
//! let pixels = vec![128_u8; 64 * 48 * 4];
//! let options = EncoderOptions::new(64, 48, ColorSpace::RGBA, BitDepth::Eight)
//!     // the default is Balanced
//!     .set_png_compression_level(PngCompression::Fast);
//! let mut png = Vec::new();
//! PngEncoder::new(&pixels, options).encode(&mut png).unwrap();
//! assert_eq!(&png[1..4], b"PNG");
//! ```
//!
//! The compression level trades speed for size; see
//! [`PngCompression`](zune_core::options::PngCompression). The encoder can also
//! write transparency, physical size, EXIF and an ICC profile; see
//! [`PngEncoder`].
//!
//! ## Animated PNG
//!
//! [`PngEncoder::set_animation`] makes the image the first frame of an animation,
//! and [`PngEncoder::add_frame`] adds the frames after it. A frame can cover part
//! of the image, and has its own delay, disposal and blending ([`FrameInfo`]).
//!
//! ```
//! use zune_core::bit_depth::BitDepth;
//! use zune_core::colorspace::ColorSpace;
//! use zune_core::options::EncoderOptions;
//! use zune_png::{FrameInfo, PngEncoder};
//!
//! let (width, height) = (16, 16);
//! let options = EncoderOptions::new(width, height, ColorSpace::RGB, BitDepth::Eight);
//! let frames: Vec<Vec<u8>> = (0..4_u8).map(|i| vec![i * 60; width * height * 3]).collect();
//!
//! let mut encoder = PngEncoder::new(&frames[0], options);
//! // play forever, 100 ms per frame
//! encoder.set_animation(0, FrameInfo::new(width, height, 1, 10));
//! for frame in &frames[1..] {
//!     encoder.add_frame(frame, FrameInfo::new(width, height, 1, 10));
//! }
//! let mut apng = Vec::new();
//! encoder.encode(&mut apng).unwrap();
//! ```
//!
//! # Features
//!
//! - `std` (default): standard library support: `std::error::Error` for the errors
//!   and `std::io` readers. Without it the crate needs only `core` and `alloc`.
//! - `sse` (default): SSE accelerated filters on x86.
//! - `portable-simd`: accelerated filters through `std::simd` on any platform;
//!   needs a nightly compiler.
//! - `log`: diagnostics through the `log` crate.
//!
//! # Debug builds
//!
//! The SIMD paths are slow without optimizations. To keep decoding fast in debug
//! builds of your program, add this to its `Cargo.toml`:
//!
//! ```toml
//! [profile.dev.package.zune-png]
//! opt-level = 3
//! ```
#![cfg_attr(not(feature = "std"), no_std)]
#![allow(clippy::op_ref, clippy::identity_op)]
extern crate alloc;
extern crate core;

#[allow(deprecated)]
pub use apng::post_process_image;

pub use apng::{ApngContext, BlendOp, DisposeOp, FrameInfo};
pub use decoder::{
    ChrmInfo, CicpInfo, ClliInfo, ItxtChunk, PhysInfo, PngDecoder, PngInfo, TextChunk, TimeInfo,
    ZtxtChunk,
};
pub use encoder::PngEncoder;
pub use enums::InterlaceMethod;
pub use zune_core;

mod apng;
mod math;
mod constants;
mod crc;
mod decoder;
mod encoder;
mod enums;
pub mod error;
mod filters;
mod headers;
mod options;
mod streaming;
mod utils;
