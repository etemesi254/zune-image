/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! TGA decoding

use alloc::vec;
use alloc::vec::Vec;

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteIoError, ZByteReaderTrait, ZReader, ZSeekFrom};
use zune_core::colorspace::ColorSpace;
use zune_core::log::{trace, warn};
use zune_core::options::DecoderOptions;

use crate::errors::TgaDecodeErrors;

/// Size of the fixed header at the start of every TGA file
pub const TGA_HEADER_SIZE: usize = 18;

/// The signature ending a TGA 2.0 file, after the extension and developer
/// area offsets
pub(crate) const TGA_SIGNATURE: &[u8; 18] = b"TRUEVISION-XFILE.\0";

/// Size of the TGA 2.0 footer: two offsets, then the signature
pub(crate) const TGA_FOOTER_SIZE: usize = 8 + TGA_SIGNATURE.len();

/// Size of the TGA 2.0 extension area
pub(crate) const TGA_EXTENSION_SIZE: usize = 495;

/// Offset of the attributes type in the extension area
pub(crate) const TGA_ATTRIBUTES_TYPE: usize = 494;

/// The attributes type marking alpha as premultiplied
pub(crate) const TGA_PREMULTIPLIED: u8 = 4;

/// How the samples of one stored pixel are laid out
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum Layout {
    /// 8 bit gray
    Gray,
    /// 8 bit gray, then 8 bit alpha
    GrayAlpha,
    /// 15 or 16 bit little-endian `xRRRRRGG GGGBBBBB`
    Bgr555,
    /// Blue, green, red
    Bgr,
    /// Blue, green, red, alpha
    Bgra,
    /// An 8 or 16 bit little-endian index into the colour map
    Indexed
}

/// What the 18 byte header says
#[derive(Copy, Clone, Debug)]
struct Header {
    id_length:        usize,
    has_color_map:    bool,
    rle:              bool,
    color_map_first:  usize,
    color_map_length: usize,
    /// Bits per colour map entry
    color_map_depth:  u8,
    width:            usize,
    height:           usize,
    /// Bits per stored pixel
    pixel_depth:      u8,
    top_down:         bool,
    right_to_left:    bool,
    layout:           Layout
}

/// Bytes a pixel or colour map entry of `bits` takes
const fn bytes_for(bits: u8) -> usize {
    (bits as usize).div_ceil(8)
}

/// The output layout of a true-colour pixel or colour map entry of `bits`
const fn color_layout(bits: u8) -> Option<Layout> {
    match bits {
        15 | 16 => Some(Layout::Bgr555),
        24 => Some(Layout::Bgr),
        32 => Some(Layout::Bgra),
        _ => None
    }
}

impl Header {
    /// Parse and validate a header, without looking at anything after it
    fn parse(bytes: &[u8; TGA_HEADER_SIZE]) -> Result<Header, &'static str> {
        let u16_at = |i: usize| usize::from(u16::from_le_bytes([bytes[i], bytes[i + 1]]));

        let color_map_type = bytes[1];
        let image_type = bytes[2];
        let color_map_depth = bytes[7];
        let pixel_depth = bytes[16];
        let descriptor = bytes[17];

        let has_color_map = match color_map_type {
            0 => false,
            1 => true,
            _ => return Err("colour map type is neither 0 nor 1")
        };
        if has_color_map && color_layout(color_map_depth).is_none() {
            return Err("colour map entries are not 15, 16, 24 or 32 bits");
        }

        let layout = match (image_type & !8, pixel_depth) {
            (1, 8 | 16) if has_color_map => Layout::Indexed,
            (1, _) => return Err("colour-mapped image without a colour map or 8/16 bit indices"),
            (2, depth) => color_layout(depth).ok_or("true-colour depth is not 15, 16, 24 or 32")?,
            (3, 8) => Layout::Gray,
            (3, 16) => Layout::GrayAlpha,
            (3, _) => return Err("grayscale depth is not 8 or 16"),
            _ => return Err("image type is not 1, 2, 3, 9, 10 or 11")
        };
        if descriptor & 0xC0 != 0 {
            return Err("interleaved storage is not supported");
        }
        if descriptor & 0x0F > 8 {
            return Err("more than 8 alpha bits");
        }

        let header = Header {
            id_length: usize::from(bytes[0]),
            has_color_map,
            rle: image_type & 8 != 0,
            color_map_first: u16_at(3),
            color_map_length: u16_at(5),
            color_map_depth,
            width: u16_at(12),
            height: u16_at(14),
            pixel_depth,
            top_down: descriptor & 0x20 != 0,
            right_to_left: descriptor & 0x10 != 0,
            layout
        };
        if header.width == 0 || header.height == 0 {
            return Err("width or height is 0");
        }
        Ok(header)
    }

    /// The colorspace pixels are decoded to
    fn colorspace(&self) -> ColorSpace {
        let layout = match self.layout {
            Layout::Indexed => color_layout(self.color_map_depth).unwrap_or(Layout::Bgr),
            layout => layout
        };
        match layout {
            Layout::Gray => ColorSpace::Luma,
            Layout::GrayAlpha => ColorSpace::LumaA,
            Layout::Bgr555 | Layout::Bgr | Layout::Indexed => ColorSpace::RGB,
            Layout::Bgra => ColorSpace::RGBA
        }
    }
}

/// Whether `bytes`, the start of a file, look like a TGA header
///
/// TGA has no magic bytes, so this checks the header fields agree with each
/// other. Files it accepts may still be something else, so try it after
/// formats that have a signature.
pub fn probe_tga(bytes: &[u8]) -> bool {
    bytes
        .get(..TGA_HEADER_SIZE)
        .and_then(|header| header.try_into().ok())
        .is_some_and(|header: &[u8; TGA_HEADER_SIZE]| {
            // writers zero the colour map fields when there is no colour map;
            // decoders ignore them, but other formats (ICO, CUR) rarely zero them
            let no_map_fields = header[1] != 0 || header[3..8].iter().all(|&byte| byte == 0);
            no_map_fields && Header::parse(header).is_ok()
        })
}

/// Expand a 5-5-5 little-endian pixel into three 8 bit samples
fn expand_555(low: u8, high: u8, out: &mut [u8]) {
    let value = u16::from_le_bytes([low, high]);
    let scale = |five: u16| ((five << 3) | (five >> 2)) as u8;
    out[0] = scale((value >> 10) & 31);
    out[1] = scale((value >> 5) & 31);
    out[2] = scale(value & 31);
}

/// Convert stored pixels of `layout` to output samples
///
/// `palette` holds the colour map, already converted, `first` the index of
/// its first entry. Neither is used outside [`Layout::Indexed`]. Outside
/// `strict` mode, indices outside the colour map decode to black.
#[allow(clippy::too_many_arguments)]
fn convert_pixels(
    layout: Layout, source: &[u8], out: &mut [u8], palette: &[u8], first: usize, components: usize,
    index_bytes: usize, strict: bool
) -> Result<(), TgaDecodeErrors> {
    match layout {
        Layout::Gray | Layout::GrayAlpha => out.copy_from_slice(source),
        Layout::Bgr555 => {
            for (pixel, rgb) in source.chunks_exact(2).zip(out.chunks_exact_mut(3)) {
                expand_555(pixel[0], pixel[1], rgb);
            }
        }
        Layout::Bgr => {
            for (pixel, rgb) in source.chunks_exact(3).zip(out.chunks_exact_mut(3)) {
                rgb.copy_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
        }
        Layout::Bgra => {
            for (pixel, rgba) in source.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
                rgba.copy_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
            }
        }
        Layout::Indexed => {
            for (pixel, color) in source
                .chunks_exact(index_bytes)
                .zip(out.chunks_exact_mut(components))
            {
                let index = usize::from(pixel[0]) | usize::from(*pixel.get(1).unwrap_or(&0)) << 8;
                let entry = index
                    .checked_sub(first)
                    .map(|entry| entry * components)
                    .and_then(|start| palette.get(start..start + components));
                match entry {
                    Some(entry) => color.copy_from_slice(entry),
                    None if strict => return Err(TgaDecodeErrors::IndexOutOfRange(index)),
                    None => color.fill(0)
                }
            }
        }
    }
    Ok(())
}

/// Where a run-length encoded stream is between rows
///
/// Packets may span rows, so this carries over from one row to the next.
#[derive(Default)]
struct RunState {
    /// Pixels left in the current packet
    left:    usize,
    /// Whether the current packet holds literal pixels rather than a run
    literal: bool,
    /// The pixel a run repeats
    pixel:   [u8; 4]
}

impl RunState {
    /// Fill `row` with stored pixels of `pixel_bytes` each
    fn fill<T: ZByteReaderTrait>(
        &mut self, stream: &mut ZReader<T>, row: &mut [u8], pixel_bytes: usize
    ) -> Result<(), TgaDecodeErrors> {
        let mut filled = 0;
        while filled < row.len() {
            if self.left == 0 {
                let packet = stream.read_u8_err()?;
                self.left = usize::from(packet & 0x7F) + 1;
                self.literal = packet & 0x80 == 0;
                if !self.literal {
                    stream.read_exact_bytes(&mut self.pixel[..pixel_bytes])?;
                }
            }
            let count = self.left.min((row.len() - filled) / pixel_bytes);
            let target = &mut row[filled..filled + count * pixel_bytes];
            if self.literal {
                stream.read_exact_bytes(target)?;
            } else {
                for pixel in target.chunks_exact_mut(pixel_bytes) {
                    pixel.copy_from_slice(&self.pixel[..pixel_bytes]);
                }
            }
            filled += count * pixel_bytes;
            self.left -= count;
        }
        Ok(())
    }
}

/// A TGA decoder
///
/// # Example
/// ```
/// use zune_core::bytestream::ZCursor;
/// use zune_tga::TgaDecoder;
/// // a 1x1 top-down true-colour image holding one blue pixel
/// let file = [0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 0x20, 255, 0, 0];
/// let mut decoder = TgaDecoder::new(ZCursor::new(&file));
///
/// assert_eq!(decoder.decode().unwrap(), [0, 0, 255]);
/// ```
pub struct TgaDecoder<T: ZByteReaderTrait> {
    stream:        ZReader<T>,
    options:       DecoderOptions,
    header:        Option<Header>,
    /// The colour map converted to output samples
    palette:       Vec<u8>,
    /// Whether the extension area marks alpha as premultiplied
    premultiplied: bool
}

impl<T: ZByteReaderTrait> TgaDecoder<T> {
    /// Create a decoder reading from `data`
    pub fn new(data: T) -> TgaDecoder<T> {
        Self::new_with_options(data, DecoderOptions::default())
    }

    /// Create a decoder with the limits of `options`
    pub fn new_with_options(data: T, options: DecoderOptions) -> TgaDecoder<T> {
        TgaDecoder {
            stream: ZReader::new(data),
            options,
            header: None,
            palette: Vec::new(),
            premultiplied: false
        }
    }

    /// Read the header, the image ID and the colour map
    ///
    /// Does nothing when they were already read.
    pub fn decode_headers(&mut self) -> Result<(), TgaDecodeErrors> {
        if self.header.is_some() {
            return Ok(());
        }
        let bytes = self.stream.read_fixed_bytes_or_error::<TGA_HEADER_SIZE>()?;
        let header = Header::parse(&bytes).map_err(TgaDecodeErrors::Unsupported)?;

        if header.width > self.options.max_width() {
            let max = self.options.max_width();
            return Err(TgaDecodeErrors::TooLargeDimensions(
                "width",
                header.width,
                max
            ));
        }
        if header.height > self.options.max_height() {
            let max = self.options.max_height();
            return Err(TgaDecodeErrors::TooLargeDimensions(
                "height",
                header.height,
                max
            ));
        }
        trace!("Image width: {}", header.width);
        trace!("Image height: {}", header.height);
        trace!("Pixel layout: {:?}, RLE: {}", header.layout, header.rle);

        self.stream.skip(header.id_length)?;

        if header.has_color_map {
            let entry_bytes = bytes_for(header.color_map_depth);
            let mut stored = vec![0; header.color_map_length * entry_bytes];
            self.stream.read_exact_bytes(&mut stored)?;

            if header.layout == Layout::Indexed {
                let components = header.colorspace().num_components();
                let layout = color_layout(header.color_map_depth).unwrap_or(Layout::Bgr);
                self.palette = vec![0; header.color_map_length * components];
                convert_pixels(
                    layout,
                    &stored,
                    &mut self.palette,
                    &[],
                    0,
                    components,
                    1,
                    true
                )?;
            }
        }
        if header.colorspace().has_alpha() {
            let pixels = self.stream.position()?;
            // the footer is optional, so a file without one is not an error
            self.premultiplied = self.read_attributes_type().ok() == Some(TGA_PREMULTIPLIED);
            self.stream.seek(ZSeekFrom::Start(pixels))?;
        }
        self.header = Some(header);
        Ok(())
    }

    /// The attributes type from the TGA 2.0 extension area, moving the stream
    fn read_attributes_type(&mut self) -> Result<u8, ZByteIoError> {
        self.stream
            .seek(ZSeekFrom::End(-(TGA_FOOTER_SIZE as i64)))?;
        let footer = self.stream.read_fixed_bytes_or_error::<TGA_FOOTER_SIZE>()?;
        if &footer[8..] != TGA_SIGNATURE {
            return Err(ZByteIoError::Generic("no TGA 2.0 footer"));
        }
        let extension = u32::from_le_bytes([footer[0], footer[1], footer[2], footer[3]]);
        if extension == 0 {
            return Err(ZByteIoError::Generic("no extension area"));
        }
        self.stream.seek(ZSeekFrom::Start(u64::from(extension)))?;
        let size = self.stream.read_fixed_bytes_or_error::<2>()?;
        if usize::from(u16::from_le_bytes(size)) < TGA_EXTENSION_SIZE {
            return Err(ZByteIoError::Generic("extension area is too small"));
        }
        self.stream.skip(TGA_ATTRIBUTES_TYPE - 2)?;
        self.stream.read_u8_err()
    }

    /// Whether the alpha channel is premultiplied, as the TGA 2.0 extension
    /// area says, once the headers are decoded
    pub const fn is_premultiplied(&self) -> bool {
        self.premultiplied
    }

    /// Width and height, once the headers are decoded
    pub fn dimensions(&self) -> Option<(usize, usize)> {
        self.header.map(|header| (header.width, header.height))
    }

    /// The colorspace pixels are decoded to, once the headers are decoded
    pub fn colorspace(&self) -> Option<ColorSpace> {
        self.header.map(|header| header.colorspace())
    }

    /// Output samples are always 8 bits
    pub const fn bit_depth(&self) -> BitDepth {
        BitDepth::Eight
    }

    /// Bits per sample in the file, once the headers are decoded: 5 for
    /// 15 and 16 bit colours, 8 otherwise
    pub fn source_bits(&self) -> Option<u8> {
        self.header.map(|header| {
            let depth = match header.layout {
                Layout::Indexed => header.color_map_depth,
                _ => header.pixel_depth
            };
            if matches!(depth, 15 | 16) && header.layout != Layout::GrayAlpha {
                5
            } else {
                8
            }
        })
    }

    /// Bytes [`decode_into`](Self::decode_into) writes, once the headers are
    /// decoded
    pub fn output_buffer_size(&self) -> Option<usize> {
        let header = self.header?;
        header
            .width
            .checked_mul(header.height)?
            .checked_mul(header.colorspace().num_components())
    }

    /// Decode the image into `sink`, top row first
    ///
    /// `sink` must hold at least [`output_buffer_size`](Self::output_buffer_size)
    /// bytes. Outside strict mode, data that ends early leaves the missing
    /// rows black, and indices outside the colour map decode to black.
    pub fn decode_into(&mut self, sink: &mut [u8]) -> Result<(), TgaDecodeErrors> {
        self.decode_headers()?;
        let header = self.header.unwrap();
        let expected = self
            .output_buffer_size()
            .ok_or(TgaDecodeErrors::Unsupported("image size overflows usize"))?;
        if sink.len() < expected {
            return Err(TgaDecodeErrors::TooSmallOutput(expected, sink.len()));
        }

        let components = header.colorspace().num_components();
        let pixel_bytes = bytes_for(header.pixel_depth);
        let out_stride = header.width * components;
        let mut row = vec![0; header.width * pixel_bytes];
        let mut runs = RunState::default();
        let strict = self.options.strict_mode();
        let out_row = |y: usize| if header.top_down { y } else { header.height - 1 - y };

        for y in 0..header.height {
            let read = if header.rle {
                runs.fill(&mut self.stream, &mut row, pixel_bytes)
            } else {
                self.stream.read_exact_bytes(&mut row).map_err(Into::into)
            };
            if let Err(error) = read {
                if strict {
                    return Err(error);
                }
                warn!(
                    "TGA data ends after {y} of {} rows: {error:?}",
                    header.height
                );
                for y in y..header.height {
                    sink[out_row(y) * out_stride..][..out_stride].fill(0);
                }
                return Ok(());
            }
            let out = &mut sink[out_row(y) * out_stride..][..out_stride];
            convert_pixels(
                header.layout,
                &row,
                out,
                &self.palette,
                header.color_map_first,
                components,
                pixel_bytes,
                strict
            )?;
            if header.right_to_left {
                reverse_pixels(out, components);
            }
        }
        Ok(())
    }

    /// Decode the image, top row first
    pub fn decode(&mut self) -> Result<Vec<u8>, TgaDecodeErrors> {
        self.decode_headers()?;
        let size = self
            .output_buffer_size()
            .ok_or(TgaDecodeErrors::Unsupported("image size overflows usize"))?;
        let mut pixels = vec![0; size];
        self.decode_into(&mut pixels)?;
        Ok(pixels)
    }
}

/// Reverse the order of the pixels of `components` samples in `row`
fn reverse_pixels(row: &mut [u8], components: usize) {
    let pixels = row.len() / components;
    for i in 0..pixels / 2 {
        let j = pixels - 1 - i;
        for c in 0..components {
            row.swap(i * components + c, j * components + c);
        }
    }
}
