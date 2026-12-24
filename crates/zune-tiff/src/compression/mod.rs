/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Decompressing strips and tiles

use zune_core::log::warn;
use zune_inflate::errors::{DecodeErrorStatus, InflateDecodeErrors};
use zune_inflate::{DecodeStatus, StreamingDecoder};

use crate::enums::Compression;
use crate::errors::TiffDecoderErrors;
use crate::image::Image;

pub(crate) mod fax;
#[cfg(feature = "jpeg")]
pub(crate) mod jpeg;
pub(crate) mod lzw;
pub(crate) mod packbits;

/// Why decompressing a strip or tile stopped
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Stop {
    /// The output is full
    Full,
    /// The data ended before that
    EndOfData,
    /// The data makes no sense from here on
    Corrupt(&'static str),
}

/// What a strip or tile should decompress to
#[derive(Copy, Clone, Debug)]
#[cfg_attr(not(feature = "jpeg"), allow(dead_code))]
pub(crate) struct ChunkShape {
    /// in pixels
    pub width: usize,
    pub rows: usize,
    /// Number of samples per pixel in the chunk
    pub samples: usize,
    /// Give YCbCr from a JPEG as it is, instead of converting it to RGB
    pub keep_ycbcr: bool,
}

/// Decompressors, reusable across strips and tiles. They are set up when first
/// needed.
#[derive(Default)]
pub(crate) struct Decompressor {
    lzw: Option<lzw::LzwDecoder>,
    fax: Option<fax::FaxDecoder>,
}

impl Decompressor {
    /// Whether images with this compression can be decoded
    pub fn supports(compression: Compression) -> Result<(), TiffDecoderErrors> {
        match compression {
            Compression::None
            | Compression::CcittRle
            | Compression::CcittRleW
            | Compression::Fax3
            | Compression::Fax4
            | Compression::Lzw
            | Compression::Deflate
            | Compression::OldDeflate
            | Compression::PackBits => Ok(()),
            #[cfg(feature = "jpeg")]
            Compression::Jpeg | Compression::OldJpeg => Ok(()),
            c => Err(TiffDecoderErrors::UnsupportedCompression(c)),
        }
    }

    /// Decompress `data`, all of one strip or tile, into `out`.
    ///
    /// Returns how many bytes were written and why decoding stopped, the rest
    /// of `out` is as it was.
    pub fn decompress(
        &mut self, image: &Image, shape: ChunkShape, data: &mut [u8], out: &mut [u8],
    ) -> (usize, Stop) {
        if image.low_bit_first {
            data.iter_mut().for_each(|b| *b = b.reverse_bits());
        }
        match image.info.compression {
            Compression::None => {
                let length = data.len().min(out.len());
                out[..length].copy_from_slice(&data[..length]);
                let stop = if length == out.len() { Stop::Full } else { Stop::EndOfData };
                (length, stop)
            }
            Compression::Lzw => self
                .lzw
                .get_or_insert_with(lzw::LzwDecoder::new)
                .decode(data, out),
            Compression::PackBits => packbits::decode(data, out),
            Compression::Deflate | Compression::OldDeflate => {
                inflate(data, out, image.confirm_checksum)
            }
            Compression::CcittRle
            | Compression::CcittRleW
            | Compression::Fax3
            | Compression::Fax4 => self.fax.get_or_insert_with(fax::FaxDecoder::new).decode(
                image.fax,
                data,
                shape.width,
                out,
            ),
            #[cfg(feature = "jpeg")]
            Compression::Jpeg | Compression::OldJpeg => jpeg::decode(image, shape, data, out),
            _ => (0, Stop::Corrupt("unsupported compression")),
        }
    }
}

fn inflate(data: &[u8], out: &mut [u8], confirm_checksum: bool) -> (usize, Stop) {
    // zlib data starts with two bytes that are a multiple of 31 and ends with a
    // checksum, which the decoder compares if asked to. Some writers leave both
    // out
    let mut decoder = match data {
        [a, b, ..] if a & 15 == 8 && (usize::from(*a) << 8 | usize::from(*b)) % 31 == 0 => {
            StreamingDecoder::new_zlib(confirm_checksum)
        }
        _ => StreamingDecoder::new(),
    };
    decoder.set_limit(out.len());
    let status = decoder.decode_chunk(data, true, out);
    let written = decoder.current_dest_offset().min(out.len());
    let stop = match status {
        // only data that was decoded to its end is compared
        DecodeStatus::Error(InflateDecodeErrors {
            error: DecodeErrorStatus::MismatchedAdler(..),
            ..
        }) => Stop::Corrupt("the checksum of deflate data does not match"),
        _ if written == out.len() => Stop::Full,
        DecodeStatus::Finished => Stop::EndOfData,
        DecodeStatus::Error(e) => {
            warn!("{e:?}");
            Stop::Corrupt("invalid deflate data")
        }
        _ => Stop::Corrupt("invalid deflate data"),
    };
    (written, stop)
}
