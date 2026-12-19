/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! A Truevision TGA (Targa) decoder and encoder
//!
//! # Decoding
//! - Image types 1, 2, 3 (colour-mapped, true-colour, grayscale) and their
//!   run-length encoded forms 9, 10 and 11.
//! - 8 and 16 bit grayscale, 15, 16, 24 and 32 bit true colour, 8 and 16 bit
//!   indices into 15, 16, 24 or 32 bit colour maps.
//! - Every origin: bottom-up or top-down, left-to-right or right-to-left.
//!
//! Output is always 8 bits per sample: `Luma`, `LumaA`, `RGB` or `RGBA`.
//! 15 and 16 bit colours come out as `RGB`; their attribute bit is ignored,
//! as most writers leave it unset even when they declare it as alpha.
//! A TGA 2.0 extension area marking alpha as premultiplied is reported by
//! [`TgaDecoder::is_premultiplied`].
//!
//! Outside strict mode, data that ends early leaves the missing rows black,
//! and colour map indices outside the colour map decode to black.
//!
//! # Encoding
//! Uncompressed `Luma`, `LumaA`, `RGB` and `RGBA` images with 8 bit samples,
//! stored top-down and followed by a TGA 2.0 footer. Premultiplied alpha,
//! set with [`TgaEncoder::set_premultiplied`], adds an extension area.
//!
//! # Detecting
//! TGA has no magic bytes at the start of the file. [`probe_tga`] checks
//! that the header is self-consistent, which rules out most other files
//! but is not proof.
//!
//! ## `no_std`
//! Disable the `std` feature to build for `no_std` with `alloc`.
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub use decoder::*;
pub use encoder::*;
pub use errors::*;
pub use zune_core;

mod decoder;
mod encoder;
mod errors;
