/*
 * Copyright (c) 2026.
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

use crate::enums::{Compression, SampleFormat};

/// Errors that can occur while decoding a TIFF
pub enum TiffDecoderErrors {
    /// The data does not start with a TIFF or BigTIFF header
    NotATiff,
    /// A generic error
    Static(&'static str),
    /// A generic error, with details
    Generic(String),
    /// The width or height is larger than the decoder options allow:
    /// `(which, limit, found)`
    TooLargeDimensions(&'static str, usize, usize),
    /// The image has a width or height of zero
    ZeroDimensions,
    /// Reading the underlying data failed
    IoErrors(ZByteIoError),
    /// A calculation that wasn't meant to overflow overflowed
    OverflowError(&'static str),
    /// The output buffer is too small: `(needed, found)`
    TooSmallSize(usize, usize),
    /// A tag the image cannot be decoded without is missing
    MissingTag(u16),
    /// A tag has a value that makes no sense: `(tag, what is wrong)`
    InvalidTag(u16, &'static str),
    /// The compression is not supported.
    /// [`read_raw_chunk`](crate::TiffDecoder::read_raw_chunk) gives the
    /// compressed data
    UnsupportedCompression(Compression),
    /// Samples of this many bits and type have no place in a
    /// [`DecodingResult`](zune_core::result::DecodingResult).
    /// [`decode_samples`](crate::TiffDecoder::decode_samples) reads most of
    /// them
    UnsupportedSamples(u8, SampleFormat),
    /// The compressed data of a strip or tile is invalid (strict mode only,
    /// otherwise what was decoded before that is kept)
    Corrupt(&'static str),
    /// The data ends before the image does (strict mode only, otherwise what
    /// was decoded is kept)
    Truncated,
    /// There is no such page: `(asked for, number of pages)`
    NoSuchPage(usize, usize),
    /// The region is empty or not inside the image
    InvalidRegion,
}

impl Debug for TiffDecoderErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotATiff => writeln!(f, "Not a tiff, magic bytes didn't match"),
            Self::Static(v) => writeln!(f, "{v}"),
            Self::Generic(v) => writeln!(f, "{v}"),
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
                writeln!(
                    f,
                    "Expected a buffer of at least {needed} bytes but found {found}"
                )
            }
            Self::MissingTag(tag) => writeln!(f, "Tag {tag} is missing"),
            Self::InvalidTag(tag, reason) => writeln!(f, "Tag {tag} is invalid: {reason}"),
            #[cfg(not(feature = "jpeg"))]
            Self::UnsupportedCompression(c @ (Compression::Jpeg | Compression::OldJpeg)) => {
                writeln!(
                    f,
                    "Unsupported compression {c:?} ({}), it needs the `jpeg` feature",
                    c.to_u16()
                )
            }
            Self::UnsupportedCompression(c) => {
                writeln!(f, "Unsupported compression {c:?} ({})", c.to_u16())
            }
            Self::UnsupportedSamples(bits, format) => writeln!(
                f,
                "{bits} bit {format:?} samples cannot be turned into an image"
            ),
            Self::Corrupt(reason) => writeln!(f, "Corrupt image data: {reason}"),
            Self::Truncated => writeln!(f, "The data ends before the image does"),
            Self::NoSuchPage(page, pages) => {
                writeln!(f, "Page {page} does not exist, the file has {pages}")
            }
            Self::InvalidRegion => writeln!(f, "The region is empty or not inside the image"),
        }
    }
}

impl Display for TiffDecoderErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[cfg(feature = "std")]
impl std::error::Error for TiffDecoderErrors {}

impl From<&'static str> for TiffDecoderErrors {
    fn from(value: &'static str) -> Self {
        Self::Static(value)
    }
}

impl From<ZByteIoError> for TiffDecoderErrors {
    fn from(value: ZByteIoError) -> Self {
        TiffDecoderErrors::IoErrors(value)
    }
}

/// Errors that can occur while encoding a TIFF
pub enum TiffEncoderErrors {
    /// The colorspace cannot be encoded; Luma, LumaA, RGB, RGBA, CMYK and
    /// multi-band can
    UnsupportedColorspace(ColorSpace),
    /// The depth cannot be encoded; 8 bit, 16 bit and 32 bit float can
    UnsupportedDepth(BitDepth),
    /// The compression can be decoded but not encoded
    UnsupportedCompression(Compression),
    /// The width or height is zero or does not fit in 32 bits
    InvalidDimensions(usize, usize),
    /// A page's buffer does not hold `width * height * components` samples:
    /// `(expected, found)`, in bytes
    WrongBufferSize(usize, usize),
    /// [`set_tag`](crate::TiffEncoder::set_tag) was used for a tag the encoder
    /// writes itself
    ReservedTag(u16),
    /// Writing to the sink failed
    IoErrors(ZByteIoError),
}

impl Debug for TiffEncoderErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedColorspace(c) => writeln!(
                f,
                "Cannot encode {c:?} as TIFF, supported are Luma, LumaA, RGB, RGBA, CMYK and multi-band"
            ),
            Self::UnsupportedDepth(d) => writeln!(f, "Cannot encode {d:?} samples as TIFF"),
            Self::UnsupportedCompression(c) => writeln!(f, "Cannot encode with {c:?} compression"),
            Self::InvalidDimensions(w, h) => writeln!(f, "Invalid TIFF dimensions {w}x{h}"),
            Self::WrongBufferSize(expected, found) => {
                writeln!(f, "Expected a page of {expected} bytes but found {found}")
            }
            Self::ReservedTag(tag) => writeln!(f, "Tag {tag} is written by the encoder itself"),
            Self::IoErrors(err) => writeln!(f, "{err:?}"),
        }
    }
}

impl Display for TiffEncoderErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[cfg(feature = "std")]
impl std::error::Error for TiffEncoderErrors {}

impl From<ZByteIoError> for TiffEncoderErrors {
    fn from(value: ZByteIoError) -> Self {
        TiffEncoderErrors::IoErrors(value)
    }
}
