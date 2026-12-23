/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! A TIFF and BigTIFF decoder and encoder.
//!
//! # Decoding
//! [`TiffDecoder`] reads a file page by page. [`decode`](TiffDecoder::decode)
//! gives an image, with samples that use the full range of their type:
//!
//! ```no_run
//! use zune_core::bytestream::ZCursor;
//! use zune_core::result::DecodingResult;
//! use zune_tiff::TiffDecoder;
//!
//! let data = std::fs::read("photo.tiff").unwrap();
//! let mut decoder = TiffDecoder::new(ZCursor::new(&data));
//!
//! match decoder.decode().unwrap() {
//!     DecodingResult::U8(pixels) => println!("8 bits: {:?}", &pixels[..3]),
//!     DecodingResult::U16(pixels) => println!("9 to 16 bits: {:?}", &pixels[..3]),
//!     DecodingResult::F32(pixels) => println!("more, or floats: {:?}", &pixels[..3]),
//!     _ => unreachable!(),
//! }
//! println!("{:?}, {:?}", decoder.dimensions(), decoder.colorspace());
//! ```
//!
//! [`decode_into`](TiffDecoder::decode_into) writes to a buffer of the caller,
//! and [`decode_planes_into`](TiffDecoder::decode_planes_into) to one buffer for
//! each component.
//!
//! TIFF is used for more than images. Elevations, measurements and labels are
//! best read with [`decode_samples`](TiffDecoder::decode_samples), which gives
//! the numbers the file has in one of ten types, without scaling them or
//! converting colors. [`tag`](TiffDecoder::tag) and
//! [`read_directory`](TiffDecoder::read_directory) read anything else a file
//! says.
//!
//! Large files can be decoded in parts, reading only the strips or tiles that
//! are needed:
//!
//! ```no_run
//! # use zune_core::bytestream::ZCursor;
//! # use zune_tiff::TiffDecoder;
//! use zune_tiff::Region;
//! # let data = std::fs::read("photo.tiff").unwrap();
//! # let mut decoder = TiffDecoder::new(ZCursor::new(&data));
//! let region = Region { x: 2000, y: 1000, width: 256, height: 256 };
//! let part = decoder.decode_region(region).unwrap();
//! ```
//!
//! [`scanline_output`](TiffDecoder::scanline_output) reads a region a few rows
//! at a time, so that neither the file nor the image has to be in memory at
//! once. That holds for a file that is one large strip too, without
//! compression, with Deflate or with LZW:
//!
//! ```no_run
//! use std::fs::File;
//! use std::io::BufReader;
//!
//! use zune_tiff::{Region, TiffDecoder};
//!
//! let file = BufReader::new(File::open("scan.tiff").unwrap());
//! let mut decoder = TiffDecoder::new(file);
//! decoder.decode_headers().unwrap();
//! let (width, height) = decoder.dimensions().unwrap();
//! let page = Region { x: 0, y: 0, width, height };
//!
//! let mut session = decoder.scanline_output(page).unwrap();
//! // any number of rows will do, as long as there is room for one; they are
//! // laid out as `decode_into` would write them
//! const ROWS_AT_A_TIME: usize = 16;
//! let mut rows = vec![0; ROWS_AT_A_TIME * session.output_row_bytes()];
//! loop {
//!     let read = session.read_scanlines(&mut rows).unwrap();
//!     if read == 0 {
//!         break;
//!     }
//!     let pixels = &rows[..read * session.output_row_bytes()];
//!     println!("{read} rows, {} left", height - session.output_scanline());
//! #   let _ = pixels;
//! }
//! ```
//!
//! # What is supported
//!
//! | | Decoder | Encoder |
//! |---|---|---|
//! | Layout | strips, tiles, whole pixels or planes, any number of pages, both byte orders, BigTIFF | strips of whole pixels, pages, BigTIFF |
//! | Compression | none, LZW (old style too), Deflate, PackBits, CCITT RLE, Group 3 and 4 fax, JPEG (both kinds) | none, LZW, Deflate, PackBits |
//! | Predictor | horizontal, floating point | horizontal, floating point |
//! | Samples | 1 to 64 bit unsigned, 8 to 64 bit signed, 16 to 64 bit float | 8 to 64 bit, 32 and 64 bit float |
//! | Colors | gray, RGB, palette, CMYK, YCbCr with subsampling, L\*a\*b\*, bands | gray, RGB, CMYK, bands |
//! | Alpha | straight and premultiplied | straight and premultiplied |
//!
//! Zstd, WebP, LERC, LogLuv and other rare compressions are not supported,
//! [`read_raw_chunk`](TiffDecoder::read_raw_chunk) gives their data.
//!
//! # Files that are not quite right
//! Outside strict mode ([`DecoderOptions::set_strict_mode`]) tags that are
//! missing or wrong are filled in where there is one sensible reading, and
//! damaged strips decode as far as their data goes.
//!
//! # Encoding
//! [`TiffEncoder`] writes one or more pages, compressed with Deflate unless
//! told otherwise, and any tags that are added.
//!
//! # Features
//!  - `std` (on): decoding and encoding on several threads, and
//!    [`std::error::Error`]. Without it the crate is `no_std` and needs `alloc`
//!  - `jpeg` (on): JPEG compressed files, with zune-jpeg
//!  - `log`: log details and what was wrong with a file
//!
//! [`DecoderOptions::set_strict_mode`]: zune_core::options::DecoderOptions::set_strict_mode
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub use zune_core;

pub use crate::decoder::{ScanlineDecodeSession, TiffDecoder};
pub use crate::encoder::TiffEncoder;
pub use crate::enums::{Alpha, Compression, Photometric, Predictor, SampleFormat};
pub use crate::errors::{TiffDecoderErrors, TiffEncoderErrors};
pub use crate::ifd::TagValue;
pub use crate::image::{ChunkLayout, TiffInfo};
pub use crate::pixels::Region;
pub use crate::samples::TiffSamples;

mod color;
mod compression;
mod decoder;
mod encoder;
mod enums;
mod errors;
mod ifd;
mod image;
mod pixels;
mod samples;
pub mod tags;
