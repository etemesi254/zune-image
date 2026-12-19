/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! TGA encoding

use alloc::vec;

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteWriterTrait, ZWriter};
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;

use crate::decoder::TGA_HEADER_SIZE;
use crate::errors::TgaEncodeErrors;

/// The TGA 2.0 footer: no extension area, no developer area, then the signature
const FOOTER: &[u8; 26] = b"\0\0\0\0\0\0\0\0TRUEVISION-XFILE.\0";

/// Colorspaces the encoder accepts
pub const SUPPORTED_COLORSPACES: [ColorSpace; 4] = [
    ColorSpace::Luma,
    ColorSpace::LumaA,
    ColorSpace::RGB,
    ColorSpace::RGBA
];

/// An uncompressed TGA encoder
///
/// Takes 8 bit `Luma`, `LumaA`, `RGB` or `RGBA` pixels, top row first.
///
/// # Example
/// ```
/// use zune_core::bit_depth::BitDepth;
/// use zune_core::colorspace::ColorSpace;
/// use zune_core::options::EncoderOptions;
/// use zune_tga::TgaEncoder;
///
/// let pixels = [255, 0, 0, 0, 255, 0];
/// let options = EncoderOptions::new(2, 1, ColorSpace::RGB, BitDepth::Eight);
/// let mut file = vec![];
/// TgaEncoder::new(&pixels, options).encode(&mut file).unwrap();
/// ```
pub struct TgaEncoder<'a> {
    data:    &'a [u8],
    options: EncoderOptions
}

impl<'a> TgaEncoder<'a> {
    /// Create an encoder for `data`, described by `options`
    pub const fn new(data: &'a [u8], options: EncoderOptions) -> TgaEncoder<'a> {
        TgaEncoder { data, options }
    }

    /// The header for this image, checking it can be stored
    fn header(&self) -> Result<[u8; TGA_HEADER_SIZE], TgaEncodeErrors> {
        let (width, height) = (self.options.width(), self.options.height());
        let colorspace = self.options.colorspace();

        if self.options.depth() != BitDepth::Eight {
            return Err(TgaEncodeErrors::UnsupportedBitDepth(self.options.depth()));
        }
        // image type, bits per pixel, alpha bits
        let (image_type, pixel_depth, alpha_bits) = match colorspace {
            ColorSpace::Luma => (3, 8, 0),
            ColorSpace::LumaA => (3, 16, 8),
            ColorSpace::RGB => (2, 24, 0),
            ColorSpace::RGBA => (2, 32, 8),
            _ => return Err(TgaEncodeErrors::UnsupportedColorSpace(colorspace))
        };
        let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
            return Err(TgaEncodeErrors::UnsupportedDimensions(width, height));
        };
        if w == 0 || h == 0 {
            return Err(TgaEncodeErrors::UnsupportedDimensions(width, height));
        }
        let expected = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(colorspace.num_components()))
            .ok_or(TgaEncodeErrors::UnsupportedDimensions(width, height))?;
        if self.data.len() != expected {
            return Err(TgaEncodeErrors::WrongInputSize(expected, self.data.len()));
        }

        let mut header = [0; TGA_HEADER_SIZE];
        header[2] = image_type;
        header[12..14].copy_from_slice(&w.to_le_bytes());
        header[14..16].copy_from_slice(&h.to_le_bytes());
        header[16] = pixel_depth;
        // rows are stored top-down
        header[17] = 0x20 | alpha_bits;
        Ok(header)
    }

    /// Bytes the encoded file takes
    pub fn max_size(&self) -> usize {
        TGA_HEADER_SIZE + self.data.len() + FOOTER.len()
    }

    /// Encode the image into `sink`, returning the bytes written
    pub fn encode<T: ZByteWriterTrait>(&self, sink: T) -> Result<usize, TgaEncodeErrors> {
        let header = self.header()?;
        let mut stream = ZWriter::new(sink);
        stream.reserve(self.max_size())?;
        stream.write_all(&header)?;

        let components = self.options.colorspace().num_components();
        if components < 3 {
            // gray and gray-alpha are stored as they are
            stream.write_all(self.data)?;
        } else {
            // RGB(A) is stored as BGR(A)
            let mut row = vec![0; self.options.width() * components];
            for source in self.data.chunks_exact(row.len()) {
                row.copy_from_slice(source);
                for pixel in row.chunks_exact_mut(components) {
                    pixel.swap(0, 2);
                }
                stream.write_all(&row)?;
            }
        }
        stream.write_all(FOOTER)?;
        Ok(stream.bytes_written())
    }
}
