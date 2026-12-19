/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! C64 picture decoding

use alloc::vec;
use alloc::vec::Vec;

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteReaderTrait, ZReader};
use zune_core::colorspace::ColorSpace;
use zune_core::log::trace;
use zune_core::options::DecoderOptions;

use crate::errors::C64DecodeErrors;

/// Width of every decoded picture
pub const WIDTH: usize = 320;
/// Height of every decoded picture
pub const HEIGHT: usize = 200;

/// The C64's colours as RGB, by Philip "Pepto" Timmermann
pub const PALETTE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00], // black
    [0xFF, 0xFF, 0xFF], // white
    [0x68, 0x37, 0x2B], // red
    [0x70, 0xA4, 0xB2], // cyan
    [0x6F, 0x3D, 0x86], // purple
    [0x58, 0x8D, 0x43], // green
    [0x35, 0x28, 0x79], // blue
    [0xB8, 0xC7, 0x6F], // yellow
    [0x6F, 0x4F, 0x25], // orange
    [0x43, 0x39, 0x00], // brown
    [0x9A, 0x67, 0x59], // light red
    [0x44, 0x44, 0x44], // dark grey
    [0x6C, 0x6C, 0x6C], // grey
    [0x9A, 0xD2, 0x84], // light green
    [0x6C, 0x5E, 0xB5], // light blue
    [0x95, 0x95, 0x95]  // light grey
];

/// The longest supported file, Advanced Art Studio
const MAX_LENGTH: usize = 10018;

/// Bytes in a bitmap: 1000 cells of 8 bytes
const BITMAP_BYTES: usize = 8000;

/// A supported picture format
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum C64Format {
    /// Koala Painter, multicolor
    Koala,
    /// Advanced Art Studio, multicolor
    AdvancedArtStudio,
    /// Art Studio, hires
    ArtStudio,
    /// Doodle, hires
    Doodle
}

/// Where the parts of a picture are in the file
#[derive(Copy, Clone, Debug)]
struct Layout {
    format:     C64Format,
    bitmap:     usize,
    screen:     usize,
    /// Colour RAM and background colour, for multicolor pictures
    multicolor: Option<(usize, usize)>
}

impl Layout {
    /// The layout of a file `length` bytes long
    const fn for_length(length: usize) -> Option<Layout> {
        let (format, bitmap, screen, multicolor) = match length {
            // with and without the two byte load address, and RPM's padding
            10003 | 10006 => (C64Format::Koala, 2, 8002, Some((9002, 10002))),
            10001 => (C64Format::Koala, 0, 8000, Some((9000, 10000))),
            10018 => (C64Format::AdvancedArtStudio, 2, 8002, Some((9018, 9003))),
            9002 | 9003 | 9009 => (C64Format::ArtStudio, 2, 8002, None),
            9026 | 9217 | 9218 | 9346 => (C64Format::Doodle, 1026, 2, None),
            _ => return None
        };
        Some(Layout {
            format,
            bitmap,
            screen,
            multicolor
        })
    }
}

/// A decoder for C64 pictures
///
/// # Example
/// ```
/// use zune_c64::{C64Decoder, C64Format};
/// use zune_core::bytestream::ZCursor;
/// // an all blank Koala Painter picture with a blue background
/// let mut file = vec![0; 10003];
/// file[10002] = 6;
/// let mut decoder = C64Decoder::new(ZCursor::new(&file));
/// let pixels = decoder.decode().unwrap();
///
/// assert_eq!(decoder.format(), Some(C64Format::Koala));
/// assert_eq!(pixels[..3], [0x35, 0x28, 0x79]);
/// ```
pub struct C64Decoder<T: ZByteReaderTrait> {
    stream:  ZReader<T>,
    options: DecoderOptions,
    layout:  Option<Layout>,
    /// The whole file
    file:    Vec<u8>
}

impl<T: ZByteReaderTrait> C64Decoder<T> {
    /// Create a decoder reading from `data`
    pub fn new(data: T) -> C64Decoder<T> {
        Self::new_with_options(data, DecoderOptions::default())
    }

    /// Create a decoder with the limits of `options`
    pub fn new_with_options(data: T, options: DecoderOptions) -> C64Decoder<T> {
        C64Decoder {
            stream: ZReader::new(data),
            options,
            layout: None,
            file: Vec::new()
        }
    }

    /// Read the file and tell its format by its length
    ///
    /// Does nothing when it was already read.
    pub fn decode_headers(&mut self) -> Result<(), C64DecodeErrors> {
        if self.layout.is_some() {
            return Ok(());
        }
        if WIDTH > self.options.max_width() || HEIGHT > self.options.max_height() {
            return Err(C64DecodeErrors::TooLargeDimensions);
        }
        // one byte more than the longest format, so longer files are caught
        // without reading them whole
        let mut file = vec![0; MAX_LENGTH + 1];
        let mut length = 0;
        while length < file.len() {
            let read = self.stream.read_bytes(&mut file[length..])?;
            if read == 0 {
                break;
            }
            length += read;
        }
        file.truncate(length);

        let layout = Layout::for_length(length).ok_or(C64DecodeErrors::UnknownLength(length))?;
        trace!("Format: {:?}", layout.format);

        self.file = file;
        self.layout = Some(layout);
        Ok(())
    }

    /// The format of the picture, once the headers are decoded
    pub fn format(&self) -> Option<C64Format> {
        self.layout.map(|layout| layout.format)
    }

    /// Width and height, once the headers are decoded: always 320 by 200
    pub fn dimensions(&self) -> Option<(usize, usize)> {
        self.layout.map(|_| (WIDTH, HEIGHT))
    }

    /// Pictures are always decoded to RGB
    pub const fn colorspace(&self) -> ColorSpace {
        ColorSpace::RGB
    }

    /// Output samples are always 8 bits
    pub const fn bit_depth(&self) -> BitDepth {
        BitDepth::Eight
    }

    /// Bytes [`decode_into`](Self::decode_into) writes
    pub const fn output_buffer_size(&self) -> usize {
        WIDTH * HEIGHT * 3
    }

    /// Decode the picture into `sink` as RGB, top row first
    pub fn decode_into(&mut self, sink: &mut [u8]) -> Result<(), C64DecodeErrors> {
        self.decode_headers()?;
        let layout = self.layout.unwrap();
        let expected = self.output_buffer_size();
        if sink.len() < expected {
            return Err(C64DecodeErrors::TooSmallOutput(expected, sink.len()));
        }
        let file = &self.file;
        let bitmap = &file[layout.bitmap..layout.bitmap + BITMAP_BYTES];

        // the screen is 40 by 25 cells of 8 by 8 pixels
        for cell in 0..1000 {
            let screen = file[layout.screen + cell];
            let (cell_x, cell_y) = (cell % 40, cell / 40);

            for row in 0..8 {
                let bits = bitmap[cell * 8 + row];
                let start = ((cell_y * 8 + row) * WIDTH + cell_x * 8) * 3;
                let out = &mut sink[start..start + 8 * 3];

                match layout.multicolor {
                    None => {
                        // set bits take the upper nibble, clear ones the lower
                        for (x, pixel) in out.chunks_exact_mut(3).enumerate() {
                            let set = bits >> (7 - x) & 1 == 1;
                            let color = if set { screen >> 4 } else { screen & 15 };
                            pixel.copy_from_slice(&PALETTE[usize::from(color)]);
                        }
                    }
                    Some((color_ram, background)) => {
                        for (x, pixels) in out.chunks_exact_mut(6).enumerate() {
                            let color = match bits >> (6 - 2 * x) & 3 {
                                0 => file[background],
                                1 => screen >> 4,
                                2 => screen,
                                _ => file[color_ram + cell]
                            };
                            let rgb = PALETTE[usize::from(color & 15)];
                            pixels[..3].copy_from_slice(&rgb);
                            pixels[3..].copy_from_slice(&rgb);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Decode the picture as RGB, top row first
    pub fn decode(&mut self) -> Result<Vec<u8>, C64DecodeErrors> {
        let mut pixels = vec![0; self.output_buffer_size()];
        self.decode_into(&mut pixels)?;
        Ok(pixels)
    }
}
