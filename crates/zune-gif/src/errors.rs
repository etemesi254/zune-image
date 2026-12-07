/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use core::fmt::{Debug, Display, Formatter};

use zune_core::bytestream::ZByteIoError;
use zune_core::colorspace::ColorSpace;

/// Errors that can occur while decoding a GIF
pub enum GifDecoderErrors {
    /// The data does not start with `GIF87a` or `GIF89a`
    NotAGif,
    /// A generic error
    Static(&'static str),
    /// The width or height is larger than the decoder options allow:
    /// `(which, limit, found)`
    TooLargeDimensions(&'static str, usize, usize),
    /// The canvas has a width or height of zero
    ZeroDimensions,
    /// Reading the underlying data failed
    IoErrors(ZByteIoError),
    /// A calculation that wasn't meant to overflow overflowed
    OverflowError(&'static str),
    /// The output buffer is too small: `(needed, found)`
    TooSmallSize(usize, usize),
    /// A frame has no local palette and the image has no global palette
    MissingPalette,
    /// The LZW minimum code size of a frame is outside 1 to 11 (2 to 8 in
    /// strict mode)
    InvalidCodeSize(u8),
    /// The LZW data of a frame contains an invalid code (strict mode only,
    /// otherwise decoding of that frame stops there)
    InvalidCode,
    /// The data ends before the image does (strict mode only, otherwise what
    /// was decoded is kept)
    Truncated,
    /// A frame was requested after the last one
    NoMoreFrames
}

impl Debug for GifDecoderErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotAGif => writeln!(f, "Not a gif, magic bytes didn't match"),
            Self::Static(v) => writeln!(f, "{v}"),
            Self::TooLargeDimensions(which, limit, found) => writeln!(
                f,
                "Too large dimensions for {which}, expected at most {limit} but found {found}"
            ),
            Self::ZeroDimensions => writeln!(f, "The image has a width or height of zero"),
            Self::IoErrors(err) => writeln!(f, "{err:?}"),
            Self::OverflowError(err) => writeln!(
                f,
                "A calculation that wasn't meant to overflow overflowed: {err}"
            ),
            Self::TooSmallSize(needed, found) => {
                writeln!(f, "Expected a buffer of at least {needed} bytes but found {found}")
            }
            Self::MissingPalette => {
                writeln!(f, "A frame has no local palette and there is no global palette")
            }
            Self::InvalidCodeSize(size) => writeln!(f, "Invalid LZW minimum code size {size}"),
            Self::InvalidCode => writeln!(f, "Invalid code in the LZW data"),
            Self::Truncated => writeln!(f, "The data ends before the image does"),
            Self::NoMoreFrames => writeln!(f, "No more frames to decode")
        }
    }
}

impl Display for GifDecoderErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[cfg(feature = "std")]
impl std::error::Error for GifDecoderErrors {}

impl From<&'static str> for GifDecoderErrors {
    fn from(value: &'static str) -> Self {
        Self::Static(value)
    }
}

impl From<ZByteIoError> for GifDecoderErrors {
    fn from(value: ZByteIoError) -> Self {
        GifDecoderErrors::IoErrors(value)
    }
}

/// Errors that can occur while encoding a GIF
pub enum GifEncoderErrors {
    /// The colorspace cannot be encoded; Luma, LumaA, RGB and RGBA can
    UnsupportedColorspace(ColorSpace),
    /// Only 8 bit samples can be encoded
    UnsupportedDepth,
    /// The width or height is zero or larger than 65535
    InvalidDimensions(usize, usize),
    /// A frame's buffer does not hold `width * height * components` bytes:
    /// `(expected, found)`
    WrongBufferSize(usize, usize),
    /// Writing to the sink failed
    IoErrors(ZByteIoError)
}

impl Debug for GifEncoderErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedColorspace(c) => writeln!(
                f,
                "Cannot encode {c:?} as GIF, supported are Luma, LumaA, RGB and RGBA"
            ),
            Self::UnsupportedDepth => writeln!(f, "Only 8 bit images can be encoded as GIF"),
            Self::InvalidDimensions(w, h) => {
                writeln!(f, "Invalid GIF dimensions {w}x{h}, each must be in 1..=65535")
            }
            Self::WrongBufferSize(expected, found) => {
                writeln!(f, "Expected a frame of {expected} bytes but found {found}")
            }
            Self::IoErrors(err) => writeln!(f, "{err:?}")
        }
    }
}

impl Display for GifEncoderErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[cfg(feature = "std")]
impl std::error::Error for GifEncoderErrors {}

impl From<ZByteIoError> for GifEncoderErrors {
    fn from(value: ZByteIoError) -> Self {
        GifEncoderErrors::IoErrors(value)
    }
}
