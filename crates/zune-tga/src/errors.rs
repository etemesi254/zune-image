/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Errors from decoding and encoding

use core::fmt::{Debug, Display, Formatter};

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZByteIoError;
use zune_core::colorspace::ColorSpace;

/// Errors possible while decoding a TGA image
pub enum TgaDecodeErrors {
    /// The header describes something that is not a TGA image we can read
    Unsupported(&'static str),
    /// The image is larger than the decoder options allow
    TooLargeDimensions(&'static str, usize, usize),
    /// A colour-mapped pixel points outside the colour map
    IndexOutOfRange(usize),
    /// The output buffer is smaller than [`output_buffer_size`](crate::TgaDecoder::output_buffer_size)
    TooSmallOutput(usize, usize),
    /// The data ended early or could not be read
    IoErrors(ZByteIoError)
}

impl Debug for TgaDecodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Unsupported(reason) => write!(f, "Unsupported TGA: {reason}"),
            Self::TooLargeDimensions(which, found, max) => {
                write!(f, "Image {which} {found} is above the limit of {max}")
            }
            Self::IndexOutOfRange(index) => {
                write!(f, "Colour map index {index} is outside the colour map")
            }
            Self::TooSmallOutput(expected, found) => {
                write!(
                    f,
                    "Output buffer holds {found} bytes, {expected} are needed"
                )
            }
            Self::IoErrors(err) => write!(f, "I/O error: {err:?}")
        }
    }
}

impl Display for TgaDecodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        Debug::fmt(self, f)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for TgaDecodeErrors {}

impl From<ZByteIoError> for TgaDecodeErrors {
    fn from(value: ZByteIoError) -> Self {
        Self::IoErrors(value)
    }
}

/// Errors possible while encoding a TGA image
pub enum TgaEncodeErrors {
    /// TGA stores 8 bit samples only
    UnsupportedBitDepth(BitDepth),
    /// TGA stores `Luma`, `LumaA`, `RGB` and `RGBA` only
    UnsupportedColorSpace(ColorSpace),
    /// Width or height is 0 or above 65535
    UnsupportedDimensions(usize, usize),
    /// The input does not hold `width * height * components` bytes
    WrongInputSize(usize, usize),
    /// The sink could not be written to
    IoErrors(ZByteIoError)
}

impl Debug for TgaEncodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedBitDepth(depth) => write!(f, "Unsupported bit depth {depth:?}"),
            Self::UnsupportedColorSpace(colorspace) => {
                write!(f, "Unsupported colorspace {colorspace:?}")
            }
            Self::UnsupportedDimensions(width, height) => {
                write!(f, "Dimensions {width}x{height} are not within 1..=65535")
            }
            Self::WrongInputSize(expected, found) => {
                write!(f, "Expected {expected} input bytes, found {found}")
            }
            Self::IoErrors(err) => write!(f, "I/O error: {err:?}")
        }
    }
}

impl Display for TgaEncodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        Debug::fmt(self, f)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for TgaEncodeErrors {}

impl From<ZByteIoError> for TgaEncodeErrors {
    fn from(value: ZByteIoError) -> Self {
        Self::IoErrors(value)
    }
}
