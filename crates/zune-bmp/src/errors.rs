/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use alloc::string::String;
use core::fmt::{Debug, Display, Formatter};

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZByteIoError;
use zune_core::colorspace::ColorSpace;

/// BMP errors that can occur during decoding
#[non_exhaustive]
pub enum BmpDecoderErrors {
    /// The file/bytes do not start with `BM`
    InvalidMagicBytes,
    /// The output buffer is too small, expected at least
    /// a size but got another size
    TooSmallBuffer(usize, usize),
    /// Generic message
    GenericStatic(&'static str),
    /// Generic allocated message
    Generic(String),
    /// Too large dimensions for a given width or
    /// height
    TooLargeDimensions(&'static str, usize, usize),
    /// A calculation overflowed
    OverFlowOccurred,
    IoErrors(ZByteIoError)
}

impl Debug for BmpDecoderErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidMagicBytes => {
                writeln!(f, "Invalid magic bytes, file does not start with BM")
            }
            Self::TooSmallBuffer(expected, found) => {
                writeln!(
                    f,
                    "Too small of buffer, expected {expected} but found {found}"
                )
            }
            Self::GenericStatic(header) => {
                writeln!(f, "{header}")
            }
            Self::TooLargeDimensions(dimension, expected, found) => {
                writeln!(
                    f,
                    "Too large dimensions for {dimension} , {found} exceeds {expected}"
                )
            }
            Self::Generic(message) => {
                writeln!(f, "{message}")
            }
            Self::OverFlowOccurred => {
                writeln!(f, "Overflow occurred")
            }
            Self::IoErrors(err) => {
                writeln!(f, "{err:?}")
            }
        }
    }
}

impl From<ZByteIoError> for BmpDecoderErrors {
    fn from(value: ZByteIoError) -> Self {
        BmpDecoderErrors::IoErrors(value)
    }
}

/// Errors possible while encoding a BMP image
pub enum BmpEncodeErrors {
    /// The encoder takes 8 bit samples only
    UnsupportedBitDepth(BitDepth),
    /// The encoder takes `Luma`, `RGB` and `RGBA` only
    UnsupportedColorSpace(ColorSpace),
    /// Width is zero
    ZeroWidth,
    /// Width or height is above `i32::MAX`
    UnsupportedDimensions(usize, usize),
    /// The encoded file exceeds the BMP file size or platform buffer limit
    FileTooLarge,
    /// The input does not hold `width * height * components` bytes
    WrongInputSize(usize, usize),
    /// The sink could not be written to
    IoErrors(ZByteIoError)
}

impl Debug for BmpEncodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedBitDepth(depth) => write!(f, "Unsupported bit depth {depth:?}"),
            Self::UnsupportedColorSpace(colorspace) => {
                write!(f, "Unsupported colorspace {colorspace:?}")
            }
            Self::ZeroWidth => write!(f, "Width must be greater than zero"),
            Self::UnsupportedDimensions(width, height) => {
                write!(f, "Dimensions {width}x{height} are not within 1..=2147483647")
            }
            Self::FileTooLarge => write!(f, "Encoded BMP is too large"),
            Self::WrongInputSize(expected, found) => {
                write!(f, "Expected {expected} input bytes, found {found}")
            }
            Self::IoErrors(err) => write!(f, "I/O error: {err:?}")
        }
    }
}

impl Display for BmpEncodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        Debug::fmt(self, f)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for BmpEncodeErrors {}

impl From<ZByteIoError> for BmpEncodeErrors {
    fn from(value: ZByteIoError) -> Self {
        Self::IoErrors(value)
    }
}
