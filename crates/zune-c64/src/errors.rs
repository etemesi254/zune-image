/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Errors from decoding

use core::fmt::{Debug, Display, Formatter};

use zune_core::bytestream::ZByteIoError;

/// Errors possible while decoding a C64 picture
pub enum C64DecodeErrors {
    /// The file length matches none of the supported formats
    UnknownLength(usize),
    /// 320 by 200 is above the limits of the decoder options
    TooLargeDimensions,
    /// The output buffer is smaller than [`output_buffer_size`](crate::C64Decoder::output_buffer_size)
    TooSmallOutput(usize, usize),
    /// The data could not be read
    IoErrors(ZByteIoError)
}

impl Debug for C64DecodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnknownLength(length) => {
                write!(f, "No supported C64 picture format is {length} bytes long")
            }
            Self::TooLargeDimensions => write!(f, "320x200 is above the decoder's limits"),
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

impl Display for C64DecodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        Debug::fmt(self, f)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for C64DecodeErrors {}

impl From<ZByteIoError> for C64DecodeErrors {
    fn from(value: ZByteIoError) -> Self {
        Self::IoErrors(value)
    }
}
