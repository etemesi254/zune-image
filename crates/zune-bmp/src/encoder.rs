/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! BMP encoding

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteWriterTrait, ZWriter};
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;

use crate::errors::BmpEncodeErrors;

const FILE_HEADER_SIZE: usize = 14;
const INFO_HEADER_SIZE: usize = 40;
const V5_HEADER_SIZE: usize = 124;
const GREY_PALETTE_SIZE: usize = 256 * 4;

/// Colorspaces the encoder accepts
pub const SUPPORTED_COLORSPACES: [ColorSpace; 3] =
    [ColorSpace::Luma, ColorSpace::RGB, ColorSpace::RGBA];

/// An uncompressed BMP encoder
///
/// Takes 8 bit `Luma`, `RGB` or `RGBA` pixels, top row first.
/// RGBA pixels use straight alpha and are stored as BGRA with an sRGB
/// `BITMAPV5HEADER` and explicit channel masks.
///
/// # Example
/// ```
/// use zune_bmp::BmpEncoder;
/// use zune_core::bit_depth::BitDepth;
/// use zune_core::colorspace::ColorSpace;
/// use zune_core::options::EncoderOptions;
///
/// let pixels = [255, 0, 0, 0, 255, 0];
/// let options = EncoderOptions::new(2, 1, ColorSpace::RGB, BitDepth::Eight);
/// let mut file = vec![];
/// BmpEncoder::new(&pixels, options).encode(&mut file).unwrap();
/// ```
pub struct BmpEncoder<'a> {
    data: &'a [u8],
    options: EncoderOptions,
}

struct Layout {
    width: i32,
    height: i32,
    components: usize,
    dib_size: usize,
    palette_size: usize,
    row_bytes: usize,
    padding: usize,
    image_size: u32,
    pixel_offset: u32,
    file_size: u32,
}

impl<'a> BmpEncoder<'a> {
    /// Create an encoder for `data`, described by `options`
    pub const fn new(data: &'a [u8], options: EncoderOptions) -> BmpEncoder<'a> {
        BmpEncoder { data, options }
    }

    fn layout(&self) -> Result<Layout, BmpEncodeErrors> {
        let width = self.options.width();
        if width == 0 {
            return Err(BmpEncodeErrors::ZeroWidth);
        }
        let height = self.options.height();
        let colorspace = self.options.colorspace();
        if self.options.depth() != BitDepth::Eight {
            return Err(BmpEncodeErrors::UnsupportedBitDepth(self.options.depth()));
        }
        let (dib_size, palette_size) = match colorspace {
            ColorSpace::Luma => (INFO_HEADER_SIZE, GREY_PALETTE_SIZE),
            ColorSpace::RGB => (INFO_HEADER_SIZE, 0),
            ColorSpace::RGBA => (V5_HEADER_SIZE, 0),
            _ => return Err(BmpEncodeErrors::UnsupportedColorSpace(colorspace)),
        };
        let (Ok(w), Ok(h)) = (i32::try_from(width), i32::try_from(height)) else {
            return Err(BmpEncodeErrors::UnsupportedDimensions(width, height));
        };

        let components = colorspace.num_components();
        // These are fixed header and palette sizes, at most 1078 bytes total.
        let pixel_offset = (FILE_HEADER_SIZE + dib_size + palette_size) as u32;
        let row_bytes = width
            .checked_mul(components)
            .ok_or(BmpEncodeErrors::FileTooLarge)?;
        let stride = row_bytes
            .checked_add(3)
            .ok_or(BmpEncodeErrors::FileTooLarge)?
            & !3;
        let image_size = stride
            .checked_mul(height)
            .and_then(|size| u32::try_from(size).ok())
            .ok_or(BmpEncodeErrors::FileTooLarge)?;
        let file_size = pixel_offset
            .checked_add(image_size)
            .ok_or(BmpEncodeErrors::FileTooLarge)?;
        // The full output must also fit in a single buffer on this target.
        isize::try_from(file_size).map_err(|_| BmpEncodeErrors::FileTooLarge)?;

        // The unpadded image is bounded by the checked, padded size above.
        let expected = row_bytes * height;
        if self.data.len() != expected {
            return Err(BmpEncodeErrors::WrongInputSize(expected, self.data.len()));
        }

        Ok(Layout {
            width: w,
            height: h,
            components,
            dib_size,
            palette_size,
            row_bytes,
            padding: stride - row_bytes,
            image_size,
            pixel_offset,
            file_size,
        })
    }

    /// Bytes the encoded file takes, or zero if the input cannot be encoded
    ///
    /// # Panics
    /// If the configured width is nonzero and the height is zero.
    pub fn max_size(&self) -> usize {
        self.layout().map_or(0, |layout| layout.file_size as usize)
    }

    /// Encode the image into `sink`, returning the bytes written
    ///
    /// # Panics
    /// If the configured width is nonzero and the height is zero.
    pub fn encode<T: ZByteWriterTrait>(&self, sink: T) -> Result<usize, BmpEncodeErrors> {
        let layout = self.layout()?;
        let mut stream = ZWriter::new(sink);
        stream.reserve(layout.file_size as usize)?;

        let mut header = [0; FILE_HEADER_SIZE + V5_HEADER_SIZE];
        header[..2].copy_from_slice(b"BM");
        header[2..6].copy_from_slice(&layout.file_size.to_le_bytes());
        header[10..14].copy_from_slice(&layout.pixel_offset.to_le_bytes());
        let dib = &mut header[FILE_HEADER_SIZE..][..layout.dib_size];
        dib[..4].copy_from_slice(&(layout.dib_size as u32).to_le_bytes());
        dib[4..8].copy_from_slice(&layout.width.to_le_bytes());
        dib[8..12].copy_from_slice(&layout.height.to_le_bytes());
        dib[12..14].copy_from_slice(&1_u16.to_le_bytes()); // planes
        dib[14..16].copy_from_slice(&((layout.components * 8) as u16).to_le_bytes());
        dib[20..24].copy_from_slice(&layout.image_size.to_le_bytes());

        if layout.dib_size == V5_HEADER_SIZE {
            dib[16..20].copy_from_slice(&3_u32.to_le_bytes()); // BI_BITFIELDS
            dib[40..44].copy_from_slice(&0x00ff_0000_u32.to_le_bytes()); // red
            dib[44..48].copy_from_slice(&0x0000_ff00_u32.to_le_bytes()); // green
            dib[48..52].copy_from_slice(&0x0000_00ff_u32.to_le_bytes()); // blue
            dib[52..56].copy_from_slice(&0xff00_0000_u32.to_le_bytes()); // alpha
            dib[56..60].copy_from_slice(&0x7352_4742_u32.to_le_bytes()); // LCS_sRGB
            dib[108..112].copy_from_slice(&4_u32.to_le_bytes()); // LCS_GM_IMAGES
            // The profile offset, profile size and reserved field stay zero.
        } else if layout.palette_size != 0 {
            dib[32..36].copy_from_slice(&256_u32.to_le_bytes());
        }
        stream.write_all(&header[..FILE_HEADER_SIZE + layout.dib_size])?;

        if layout.palette_size != 0 {
            let mut palette = [0; GREY_PALETTE_SIZE];
            for (grey, entry) in (0..=255_u8).zip(palette.chunks_exact_mut(4)) {
                entry.copy_from_slice(&[grey, grey, grey, 0]);
            }
            stream.write_all(&palette)?;
        }

        // Store bottom-up rows and use a fixed-size buffer to swap RGB(A) to BGR(A).
        let mut buffer = [0; 256 * 4];
        for row in self.data.chunks_exact(layout.row_bytes).rev() {
            if layout.components == 1 {
                stream.write_all(row)?;
            } else {
                for chunk in row.chunks(256 * layout.components) {
                    let output = &mut buffer[..chunk.len()];
                    output.copy_from_slice(chunk);
                    for pixel in output.chunks_exact_mut(layout.components) {
                        pixel.swap(0, 2);
                    }
                    stream.write_all(output)?;
                }
            }
            if layout.padding != 0 {
                stream.write_all(&[0; 3][..layout.padding])?;
            }
        }

        Ok(stream.bytes_written())
    }
}
