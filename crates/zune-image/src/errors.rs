/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Errors returned by decoding, processing and encoding.
//!
//! Every fallible function in this crate returns [`ImageErrors`]. Errors from
//! operations ([`ImageOperationsErrors`]) and encoders ([`ImgEncodeErrors`]) are
//! wrapped in it, and convert into it with `?`, as do `std::io::Error` (with the
//! `std` feature),
//! [`ChannelErrors`] and plain strings.
use crate::prelude::*;
use core::any::TypeId;
use core::fmt::{Debug, Display, Formatter};

use zune_core::bit_depth::BitType;
use zune_core::bytestream::ZByteIoError;
use zune_core::colorspace::ColorSpace;

use crate::channel::ChannelErrors;
use crate::codecs::ImageFormat;

/// Any error from this crate.
///
/// This contains every decoding, processing and encoding error. Its `Display` and
/// `Debug` output are human readable messages.
pub enum ImageErrors {
    /// A decoder failed; the message comes from the decoder
    ImageDecodeErrors(String),
    /// A channel has the wrong length for the image dimensions and depth:
    /// `(expected, found)` in bytes
    DimensionsMisMatch(usize, usize),
    /// An operation does not support the image's colorspace:
    /// `(colorspace, operation name, colorspaces it supports)`
    UnsupportedColorspace(ColorSpace, &'static str, &'static [ColorSpace]),
    /// A [`Pipeline`](crate::pipelines::Pipeline) was asked to run operations
    /// but holds no images
    NoImageForOperations,
    /// Encoding was requested without an image. Not returned by this crate
    /// itself; available to custom encoders
    NoImageForEncoding,
    /// The image has no pixel data. Not returned by this crate itself; available
    /// to custom code
    NoImageBuffer,
    /// An image operation failed
    OperationsError(ImageOperationsErrors),
    /// An encoder failed
    EncodeErrors(ImgEncodeErrors),
    /// Any other error, with a message
    GenericString(String),
    /// Any other error, with a static message
    GenericStr(&'static str),
    /// Pixels were requested as the wrong type: `(expected, found)`. Not returned
    /// by this crate itself, which uses [`ChannelErrors`] for this
    WrongTypeId(TypeId, TypeId),
    /// Reading or writing a channel failed, e.g. it was read as the wrong type
    ChannelErrors(ChannelErrors),
    /// The data is in a known format whose Cargo feature is not enabled
    ImageDecoderNotIncluded(ImageFormat),
    /// The format has no decoder, e.g. the data was not recognized
    /// ([`ImageFormat::Unknown`])
    ImageDecoderNotImplemented(ImageFormat),
    /// Reading or writing a file or stream failed
    #[cfg(feature = "std")]
    IoError(std::io::Error),
    /// An operation does not support the image's bit depth:
    /// `(operation name, bit type)`
    ImageOperationNotImplemented(&'static str, BitType)
}

/// Errors that may occur during image operations
pub enum ImageOperationsErrors {
    /// Unexpected colorspace
    WrongColorspace(ColorSpace, ColorSpace),
    /// Wrong number of components
    WrongComponents(usize, usize),
    /// Channel layout does not match expected
    InvalidChannelLayout(&'static str),
    /// Unsupported bit depth for an operation
    ///
    /// The current operation does not support the bit depth
    UnsupportedType(&'static str, BitType),
    /// Generic errors
    Generic(&'static str),
    /// Generic errors which have more context
    GenericString(String)
}

/// Errors from encoders, returned inside [`ImageErrors::EncodeErrors`]
pub enum ImgEncodeErrors {
    /// The underlying encoder library failed, with its message
    Generic(String),
    /// An encoder failed, with a static message. Not returned by this crate
    /// itself; available to custom encoders
    GenericStatic(&'static str),
    /// The encoder cannot store the image's colorspace:
    /// `(colorspace, colorspaces the encoder supports)`
    UnsupportedColorspace(ColorSpace, &'static [ColorSpace]),
    /// The image cannot be encoded in this format, e.g. it is too large
    ImageEncodeErrors(String),
    /// The format has no encoder, or its Cargo feature is not enabled
    NoEncoderForFormat(ImageFormat)
}

impl Debug for ImageErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ImageDecodeErrors(err) => {
                writeln!(f, "{err}")
            }

            Self::GenericStr(err) => {
                writeln!(f, "{err}")
            }

            Self::GenericString(err) => {
                writeln!(f, "{err}")
            }
            Self::NoImageForOperations => {
                writeln!(f, "No image found for which we can execute operations")
            }
            Self::NoImageForEncoding => {
                writeln!(f, "No image found for which we can encode")
            }
            Self::NoImageBuffer => writeln!(f, "No image buffer present"),

            Self::OperationsError(ref error) => writeln!(f, "{error:?}"),

            Self::EncodeErrors(ref err) => writeln!(f, "{err:?}"),
            ImageErrors::UnsupportedColorspace(present, operation, supported) => {
                writeln!(f, "Unsupported colorspace {present:?}, for the operation {operation}\nSupported colorspaces are {supported:?}")
            }
            ImageErrors::DimensionsMisMatch(expected, found) => {
                writeln!(
                    f,
                    "Dimensions mismatch, expected {expected} but found {found}"
                )
            }
            ImageErrors::WrongTypeId(expected, found) => {
                writeln!(
                    f,
                    "Expected type with ID of {expected:?} but found {found:?}"
                )
            }
            #[cfg(feature = "std")]
            ImageErrors::IoError(reason) => {
                writeln!(f, "IO error, {:?}", reason)
            }
            ImageErrors::ImageDecoderNotIncluded(format) => {
                writeln!(
                    f,
                    "The feature required to decode {format:?} has not been included"
                )
            }
            ImageErrors::ImageDecoderNotImplemented(format) => {
                writeln!(
                    f,
                    "The decoder to parse {format:?} has not been implemented"
                )
            }
            ImageErrors::ChannelErrors(err) => {
                writeln!(f, "Channel error : {:?}", err)
            }
            ImageErrors::ImageOperationNotImplemented(op_type, depth) => {
                writeln!(
                    f,
                    "Image operation {} for depth {:?}  not implemented",
                    op_type, depth
                )
            }
        }
    }
}

#[cfg(feature = "std")]
impl From<std::io::Error> for ImageErrors {
    fn from(value: std::io::Error) -> Self {
        Self::IoError(value)
    }
}

impl From<ImageOperationsErrors> for ImageErrors {
    fn from(from: ImageOperationsErrors) -> Self {
        ImageErrors::OperationsError(from)
    }
}

impl From<ImgEncodeErrors> for ImageErrors {
    fn from(from: ImgEncodeErrors) -> Self {
        ImageErrors::EncodeErrors(from)
    }
}

impl Debug for ImageOperationsErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedType(operation, depth) => {
                writeln!(
                    f,
                    "Unsupported bit type {depth:?} for operation {operation}"
                )
            }
            Self::InvalidChannelLayout(reason) => {
                writeln!(f, "{reason:}")
            }
            Self::Generic(reason) => {
                writeln!(f, "{reason:}")
            }
            Self::GenericString(err) => {
                writeln!(f, "{err}")
            }
            Self::WrongColorspace(ref expected, ref found) => {
                writeln!(f, "Expected {expected:?} colorspace but found {found:?}")
            }
            Self::WrongComponents(expected, found) => {
                writeln!(f, "Expected {expected} components and found {found}")
            }
        }
    }
}

impl From<String> for ImageErrors {
    fn from(s: String) -> ImageErrors {
        ImageErrors::GenericString(s)
    }
}

impl From<&'static str> for ImageErrors {
    fn from(s: &'static str) -> ImageErrors {
        ImageErrors::GenericStr(s)
    }
}

impl From<ChannelErrors> for ImageErrors {
    fn from(value: ChannelErrors) -> Self {
        ImageErrors::ChannelErrors(value)
    }
}
impl From<ZByteIoError> for ImageErrors {
    fn from(value: ZByteIoError) -> Self {
        Self::GenericString(format!("{:?}", value))
    }
}

impl Debug for ImgEncodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Generic(ref string) => writeln!(f, "{string}"),
            Self::GenericStatic(ref string) => writeln!(f, "{string}"),
            Self::UnsupportedColorspace(ref found, ref expected) => {
                writeln!(
                    f,
                    "Found colorspace {found:?} but the encoder supports {expected:?}"
                )
            }
            Self::ImageEncodeErrors(err) => {
                writeln!(f, "Image could not be encoded, reason: {err}")
            }
            Self::NoEncoderForFormat(format) => {
                writeln!(f, "No encoder for image format {:?}", format)
            }
        }
    }
}

impl Display for ImageErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        writeln!(f, "{:?}", self)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for ImageErrors {}
