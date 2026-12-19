/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};
use core::fmt::{Debug, Formatter};

use zune_core::bit_depth::{BitDepth, BitType, ByteEndian};
use zune_core::bytestream::{ZByteIoError, ZByteReaderTrait, ZReader};
use zune_core::colorspace::ColorSpace;
use zune_core::log::trace;
use zune_core::options::DecoderOptions;
use zune_core::result::DecodingResult;

/// An instance of a PPM decoder
///
/// The decoder can decode P1 to P7 (PBM, PGM, PPM and PAM, as text and binary)
/// and PFM.
///
/// Samples always use the full range of their type: a file's maximum value
/// becomes 255 or 65535, and PBM images have black at 0 and white at 255.
pub struct PPMDecoder<T>
where
    T: ZByteReaderTrait
{
    width:           usize,
    height:          usize,
    decoded_headers: bool,
    reader:          ZReader<T>,
    colorspace:      ColorSpace,
    bit_depth:       BitDepth,
    /// The value of white in the file, 0 for PFM
    max_value:       u16,
    raster:          Raster,
    options:         DecoderOptions
}

/// How the samples of a file are stored
#[derive(Copy, Clone, Eq, PartialEq)]
enum Raster {
    Binary,
    /// Numbers in ASCII
    Text,
    /// ASCII zeros and ones, 1 for black
    TextBits,
    /// 8 pixels in a byte, 1 for black
    PackedBits
}

/// Decoding errors that may occur
pub enum PPMDecodeErrors {
    Generic(String),
    GenericStatic(&'static str),
    /// There is a problem with the header
    /// of a ppm file.
    InvalidHeader(String),
    /// The PPM format is not supported
    UnsupportedImpl(String),
    /// The PPM file in question has larger dimensions(width,height)
    /// than the accepted one
    LargeDimensions(usize, usize),
    IoErrors(ZByteIoError)
}
impl From<ZByteIoError> for PPMDecodeErrors {
    fn from(value: ZByteIoError) -> Self {
        PPMDecodeErrors::IoErrors(value)
    }
}

impl Debug for PPMDecodeErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Generic(val) => {
                writeln!(f, "{val}")
            }
            Self::GenericStatic(val) => writeln!(f, "{val}"),
            Self::InvalidHeader(val) => {
                writeln!(f, "Invalid header, reason: {val}")
            }
            Self::UnsupportedImpl(val) => {
                writeln!(f, "Invalid header, reason: {val}")
            }
            Self::LargeDimensions(expected, found) => {
                writeln!(
                    f,
                    "Too large dimensions, expected a value less than {expected} but found {found}"
                )
            }
            Self::IoErrors(err) => {
                writeln!(f, "{err:?}")
            }
        }
    }
}

impl<T> PPMDecoder<T>
where
    T: ZByteReaderTrait
{
    /// Create a new ppm decoder with default options
    ///
    /// # Arguments
    /// - data:PPM encoded pixels
    ///
    /// # Example
    /// ```
    /// use zune_core::bytestream::ZCursor;
    /// use zune_ppm::PPMDecoder;
    /// let mut decoder = PPMDecoder::new(ZCursor::new(b"NOT VALID PPM"));
    ///
    /// assert!(decoder.decode().is_err());
    /// ```
    pub fn new(data: T) -> PPMDecoder<T> {
        PPMDecoder::new_with_options(data, DecoderOptions::default())
    }
    /// Create a new PPM decoder with the specified options
    ///
    /// # Arguments
    /// - options: Modified options for the decoder
    /// - data: PPM encoded fata.
    /// # Example
    /// ```
    /// use zune_core::bytestream::ZCursor;
    /// use zune_core::options::DecoderOptions;
    /// use zune_ppm::PPMDecoder;
    /// let mut decoder = PPMDecoder::new_with_options(ZCursor::new(b"NOT VALID PPM"),DecoderOptions::default());
    ///
    /// assert!(decoder.decode().is_err());
    /// ```
    pub fn new_with_options(data: T, options: DecoderOptions) -> PPMDecoder<T> {
        let reader = ZReader::new(data);

        PPMDecoder {
            width: 0,
            height: 0,
            decoded_headers: false,
            reader,
            colorspace: ColorSpace::Unknown,
            bit_depth: BitDepth::Eight,
            max_value: 0,
            raster: Raster::Binary,
            options
        }
    }
    /// Read PPM headers and store them in internal state
    ///
    /// After this, information about the image can be accessed by other
    /// accessors like [`get_dimensions`] to get image dimensions
    ///
    /// # Returns
    /// - `()` : On successful decode, items can be accessed by accessors
    ///
    /// - `Err(PPMDecodeErrors)`: This will return an `InvalidHeader`  enum, the string
    ///   will more information about what went wrong
    ///
    /// [`get_dimensions`]:Self::dimensions
    pub fn decode_headers(&mut self) -> Result<(), PPMDecodeErrors> {
        let p = self.reader.read_u8_err()?;
        let version = self.reader.read_u8_err()?;

        if p != b'P' {
            let msg = format!("Expected P as first PPM byte but got '{}' ", p as char);

            return Err(PPMDecodeErrors::InvalidHeader(msg));
        }

        if (b'1'..=b'6').contains(&version) {
            self.decode_p1_to_p6_header(version)?;
        } else if version == b'7' {
            self.decode_p7_header()?;
        } else if version == b'f' {
            self.decode_pf_header(ColorSpace::Luma)?;
        } else if version == b'F' {
            self.decode_pf_header(ColorSpace::RGB)?;
        } else {
            let msg = format!(
                "Unsupported PPM version `{}`, supported versions are 1 to 7, f and F",
                version as char
            );

            return Err(PPMDecodeErrors::InvalidHeader(msg));
        }

        Ok(())
    }
    fn decode_pf_header(&mut self, colorspace: ColorSpace) -> Result<(), PPMDecodeErrors> {
        self.colorspace = colorspace;
        // read width and height
        // skip whitespace
        skip_spaces(&mut self.reader)?;
        // read width
        self.width = self.get_integer()?;

        if self.width > self.options.max_width() {
            let msg = format!(
                "Width {} greater than max width {}",
                self.width,
                self.options.max_width()
            );
            return Err(PPMDecodeErrors::Generic(msg));
        }
        // skip whitespace
        skip_spaces(&mut self.reader)?;

        self.height = self.get_integer()?;

        if self.height > self.options.max_height() {
            let msg = format!(
                "Height {} greater than max height {}",
                self.height,
                self.options.max_height()
            );
            return Err(PPMDecodeErrors::Generic(msg));
        }

        trace!("Width: {}, height: {}", self.width, self.height);

        skip_spaces(&mut self.reader)?;

        let mut byte_header = Vec::with_capacity(20);

        let value_size = get_bytes_until_whitespace(&mut self.reader, &mut byte_header)?;
        let value = &byte_header[..value_size];

        // get the magnitude byte
        let int_bytes = match core::str::from_utf8(value) {
            Ok(valid_str) => match valid_str.trim().parse::<f32>() {
                Ok(number) => number,
                Err(_) => {
                    return Err(PPMDecodeErrors::Generic(format!(
                        "Invalid number {valid_str:?}"
                    )))
                }
            },
            Err(_) => return Err(PPMDecodeErrors::GenericStatic("Invalid string"))
        };
        // " is a number used to indicate the byte order within the file.
        // A positive number (e.g. "1.0") indicates big-endian
        //
        // If the number is negative (e.g. "-1.0") this indicates little-endian, with the least significant byte first.
        if int_bytes < 0.0 {
            self.options = self.options.set_byte_endian(ByteEndian::LE);
        } else {
            self.options = self.options.set_byte_endian(ByteEndian::BE);
        }
        self.decoded_headers = true;
        self.bit_depth = BitDepth::Float32;

        Ok(())
    }
    /// Decode header types from P7 format
    fn decode_p7_header(&mut self) -> Result<(), PPMDecodeErrors> {
        let mut seen_depth = false;
        let mut seen_width = false;
        let mut seen_height = false;
        let mut seen_max_val = false;
        let mut seen_tuple_type = false;

        let mut byte_header = Vec::with_capacity(20);

        'infinite: loop {
            if self.reader.eof()? {
                return Err(PPMDecodeErrors::InvalidHeader("No more bytes".to_string()));
            }
            skip_spaces(&mut self.reader)?;

            let value_size = get_bytes_until_whitespace(&mut self.reader, &mut byte_header)?;
            let value = &byte_header[..value_size];

            if value.starts_with(b"ENDHDR") {
                // the raster starts right after the whitespace ending this line
                break 'infinite;
            }
            skip_spaces(&mut self.reader)?;

            match value {
                // Notice the explicit space,
                // It's needed
                b"WIDTH " => {
                    self.width = self.get_integer()?;

                    if self.width > self.options.max_width() {
                        return Err(PPMDecodeErrors::LargeDimensions(
                            self.options.max_width(),
                            self.width
                        ));
                    }
                    seen_width = true;
                }
                b"HEIGHT " => {
                    self.height = self.get_integer()?;

                    if self.height > self.options.max_height() {
                        return Err(PPMDecodeErrors::LargeDimensions(
                            self.options.max_height(),
                            self.height
                        ));
                    }

                    seen_height = true;
                }
                b"DEPTH " => {
                    let depth = self.get_integer()?;

                    if depth > 4 {
                        let msg = format!("Depth {depth} is greater than 4");
                        return Err(PPMDecodeErrors::InvalidHeader(msg));
                    }

                    seen_depth = true;
                }
                b"MAXVAL " => {
                    let max_value = self.get_integer()?;
                    self.set_max_value(max_value)?;
                    seen_max_val = true;
                }
                b"TUPLTYPE " => {
                    let value_size =
                        get_bytes_until_whitespace(&mut self.reader, &mut byte_header)?;
                    let new_value = &byte_header[..value_size];

                    // Order matters here.
                    // we want to match RGB_ALPHA before matching RGB.
                    // BLACKANDWHITE is grayscale with a maximum of 1, unlike in
                    // PBM 1 is white
                    if new_value.starts_with(b"RGB_ALPHA") {
                        self.colorspace = ColorSpace::RGBA;
                    } else if new_value.starts_with(b"RGB") {
                        self.colorspace = ColorSpace::RGB;
                    } else if new_value.starts_with(b"GRAYSCALE_ALPHA")
                        || new_value.starts_with(b"BLACKANDWHITE_ALPHA")
                    {
                        self.colorspace = ColorSpace::LumaA;
                    } else if new_value.starts_with(b"GRAYSCALE")
                        || new_value.starts_with(b"BLACKANDWHITE")
                    {
                        self.colorspace = ColorSpace::Luma;
                    } else {
                        let msg = format!(
                            "Unknown/unsupported tuple type {}",
                            String::from_utf8_lossy(new_value)
                        );
                        return Err(PPMDecodeErrors::InvalidHeader(msg));
                    }
                    seen_tuple_type = true;
                }
                _ => {
                    let msg = format!(
                        "Unknown/unsupported header declaration {}",
                        String::from_utf8_lossy(value)
                    );
                    return Err(PPMDecodeErrors::InvalidHeader(msg));
                }
            }
        }
        if !seen_max_val || !seen_tuple_type || !seen_height || !seen_width || !seen_depth {
            return Err(PPMDecodeErrors::InvalidHeader(
                "Not all expected headers were found".to_string()
            ));
        }

        self.decoded_headers = true;

        trace!("Width: {}", self.width);
        trace!("Height: {}", self.height);
        trace!("Colorspace: {:?}", self.colorspace);
        trace!("Depth: {:?}", self.bit_depth);

        Ok(())
    }
    /// Store the value of white and the depth it needs
    fn set_max_value(&mut self, max_value: usize) -> Result<(), PPMDecodeErrors> {
        self.max_value = match u16::try_from(max_value) {
            Ok(0) | Err(_) => {
                let msg = format!("MAX value {max_value} is not between 1 and 65535");

                return Err(PPMDecodeErrors::Generic(msg));
            }
            Ok(value) => value
        };
        self.bit_depth = if self.max_value > 255 { BitDepth::Sixteen } else { BitDepth::Eight };
        Ok(())
    }
    /// Decode the headers of PBM, PGM and PPM files
    fn decode_p1_to_p6_header(&mut self, version: u8) -> Result<(), PPMDecodeErrors> {
        let colorspace = match version {
            b'1' | b'2' | b'4' | b'5' => ColorSpace::Luma,
            b'3' | b'6' => ColorSpace::RGB,
            _ => unreachable!()
        };
        self.raster = match version {
            b'1' => Raster::TextBits,
            b'2' | b'3' => Raster::Text,
            b'4' => Raster::PackedBits,
            _ => Raster::Binary
        };
        trace!("Colorspace: {colorspace:?}");

        self.colorspace = colorspace;

        // skip whitespace
        skip_spaces(&mut self.reader)?;
        // read width
        self.width = self.get_integer()?;

        if self.width > self.options.max_width() {
            let msg = format!(
                "Width {} greater than max width {}",
                self.width,
                self.options.max_width()
            );
            return Err(PPMDecodeErrors::Generic(msg));
        }
        // skip whitespace
        skip_spaces(&mut self.reader)?;

        self.height = self.get_integer()?;

        if self.height > self.options.max_height() {
            let msg = format!(
                "Height {} greater than max height {}",
                self.height,
                self.options.max_height()
            );
            return Err(PPMDecodeErrors::Generic(msg));
        }

        trace!("Width: {}, height: {}", self.width, self.height);

        if matches!(self.raster, Raster::TextBits | Raster::PackedBits) {
            // these have no max value
            self.set_max_value(1)?;
        } else {
            skip_spaces(&mut self.reader)?;
            let max_value = self.get_integer()?;
            self.set_max_value(max_value)?;
        }
        // skip the single whitespace before the raster
        skip_header_end(&mut self.reader)?;

        trace!("Bit Depth: {:?}", self.bit_depth);
        self.decoded_headers = true;

        Ok(())
    }

    fn get_integer(&mut self) -> Result<usize, PPMDecodeErrors> {
        let mut value = 0_usize;

        while !self.reader.eof()? {
            let byte = self.reader.read_u8();

            if byte.is_ascii_digit() {
                // if it overflows, we have bigger problems.
                value = value
                    .wrapping_mul(10_usize)
                    .wrapping_add(usize::from(byte - b'0'))
            } else {
                // rewind to the previous byte
                self.reader.rewind(1)?;
                break;
            }
        }
        Ok(value)
    }

    /// Return the image bit depth or none if headers
    /// are not decoded.
    ///
    /// # Returns
    /// - `Some(BitDepth)`: The image bit depth, can be Eight or Sixteen, or F32 for (.pfm files)
    /// - `None`: Indicates the header wasn't decoded or there was an unhandled error
    ///   in parsing
    ///
    pub const fn bit_depth(&self) -> Option<BitDepth> {
        if self.decoded_headers {
            Some(self.bit_depth)
        } else {
            None
        }
    }
    /// Return the value that stands for white in the file, or none if headers
    /// are not decoded or it is a PFM file.
    ///
    /// [`decode`](Self::decode) scales it to 255 or 65535.
    pub const fn max_value(&self) -> Option<u16> {
        if self.decoded_headers && self.max_value != 0 {
            Some(self.max_value)
        } else {
            None
        }
    }
    /// Return the image colorspace or none if
    /// headers aren't decoded
    ///
    /// # Returns
    /// - `Some(ColorSpace)`: The colorspace of the input image
    /// - None: Indicates headers weren't decoded or an unhandled error occurred
    ///   during header decoding
    pub const fn colorspace(&self) -> Option<ColorSpace> {
        if self.decoded_headers {
            Some(self.colorspace)
        } else {
            None
        }
    }
    /// Return image dimensions or none if image isn't decoded
    ///
    /// # Returns
    /// - `Some(width,height)`: The image width and height as a usize
    /// -  None: Indicates the image headers weren't decoded or an error occurred
    ///
    ///  # Example
    /// ```
    /// use zune_core::bit_depth::BitDepth;
    /// use zune_core::bytestream::ZCursor;
    /// use zune_ppm::PPMDecoder;
    /// // a simple ppm header
    /// let data = b"P6 34 32 255";
    /// let mut decoder = PPMDecoder::new(ZCursor::new(data));
    ///
    /// decoder.decode_headers().unwrap();
    ///
    /// assert_eq!(decoder.bit_depth(),Some(BitDepth::Eight));
    /// assert_eq!(decoder.dimensions(),Some((34,32)))
    /// ```
    pub const fn dimensions(&self) -> Option<(usize, usize)> {
        if self.decoded_headers {
            Some((self.width, self.height))
        } else {
            None
        }
    }
    /// Decode a ppm encoded file and return the row bytes from it
    ///
    /// DecodingResult is an enum that can have either `Vec<u8>` or `Vec<u16>`,
    /// and that depends on image bit depth.
    ///
    /// Samples are scaled to the full range of the type, whatever the maximum
    /// value of the file is.
    ///
    /// # Returns
    /// - `Ok(DecodingResult)`: This is a simple enum that can hold either
    ///   eight or 16 bits ([`u8`] or [`u16`]) singe ppm images can either be 8 bit or 16 bit.
    ///   It can also return `DecodingResult::F32` in case of decoding PFM  images
    ///
    ///  -  Err(PPMDecodeErrors)`: There was a problem
    /// # Example
    /// ```
    /// use zune_ppm::PPMDecoder;
    /// use zune_core::bit_depth::BitDepth;
    /// use zune_core::bytestream::ZCursor;
    /// // a 1 by 1 grayscale 16 bit ppm
    /// let data = b"P5 1 1 65535 23";
    ///
    /// let mut decoder = PPMDecoder::new(ZCursor::new(data));
    ///
    /// decoder.decode_headers().unwrap();
    ///
    /// assert_eq!(decoder.bit_depth(),Some(BitDepth::Sixteen));
    /// assert_eq!(decoder.dimensions(),Some((1,1)));
    /// let bytes = decoder.decode().unwrap();
    ///
    /// assert_eq!(&bytes.u16().unwrap(),&[12851]); // 23 in ascii is 12851
    ///
    /// ```
    pub fn decode(&mut self) -> Result<DecodingResult, PPMDecodeErrors> {
        // decode headers only if no previous call was made.
        if !self.decoded_headers {
            self.decode_headers()?;
        }

        if self.width == 0 || self.height == 0 {
            return Err(PPMDecodeErrors::GenericStatic(
                "Zero dimensions not allowed"
            ));
        }
        // okay check if the stream is large enough for the bit depth
        let size =
            self.width * self.height * self.colorspace.num_components() * self.bit_depth.size_of();

        match self.bit_depth.bit_type() {
            BitType::U8 => {
                let mut data = vec![0; size];
                match self.raster {
                    Raster::Binary => self.reader.read_exact_bytes(&mut data)?,
                    Raster::PackedBits => self.read_packed_bits(&mut data)?,
                    Raster::TextBits => {
                        for datum in &mut data {
                            // 1 is black
                            *datum = 1 - self.read_text_bit()?;
                        }
                    }
                    Raster::Text => {
                        for datum in &mut data {
                            *datum = self.read_text_value()?.min(255) as u8;
                        }
                    }
                }
                if self.max_value != 255 {
                    let table: [u8; 256] =
                        core::array::from_fn(|v| scale(v as u16, self.max_value, 255) as u8);
                    for datum in &mut data {
                        *datum = table[usize::from(*datum)];
                    }
                }

                Ok(DecodingResult::U8(data))
            }
            BitType::U16 => {
                // size is divided by 2 since sizeof added 2 for u16
                // and when channel stores u16 it uses double the size
                // as that of u8

                // Get bytes from heaven.
                // This saves us the memset part of vec![0;size/2]; by
                // borrowing uninitialized memory from the heap
                //let remaining = self.reader.remaining_bytes();
                let mut data = vec![0; size / 2];

                for datum in &mut data {
                    *datum = match self.raster {
                        Raster::Text => self.read_text_value()?,
                        _ => self.reader.get_u16_be_err()?
                    };
                }
                if self.max_value != u16::MAX {
                    for datum in &mut data {
                        *datum = scale(*datum, self.max_value, u16::MAX);
                    }
                }

                Ok(DecodingResult::U16(data))
            }
            BitType::F32 => {
                // match endianness
                // specified by the decoder options
                let mut result = if self.options.byte_endian() == ByteEndian::BE {
                    let mut output =
                        vec![0.0f32; self.width * self.height * self.colorspace.num_components()];

                    for out in &mut output {
                        // TODO: Should it be ne or be?
                        *out = f32::from_bits(self.reader.get_u32_be_err()?);
                    }
                    output
                } else if self.options.byte_endian() == ByteEndian::LE {
                    let mut output =
                        vec![0.0f32; self.width * self.height * self.colorspace.num_components()];

                    for out in &mut output {
                        // TODO: Should it be ne or be?
                        *out = f32::from_bits(self.reader.get_u32_le_err()?);
                    }
                    output
                } else {
                    unreachable!()
                };

                // pfm uses bottom-top orientation, so let's fix it
                let single_stride = self.width * self.colorspace.num_components();
                // split at a row boundary, an odd height leaves the middle row in place
                let length = (self.height / 2) * single_stride;

                let (in_img_top, in_img_bottom) = result.split_at_mut(length);
                let in_img_bottom = &mut in_img_bottom[(self.height % 2) * single_stride..];

                let mut stride = vec![0.; single_stride];

                for (in_dim, out_dim) in in_img_top
                    .chunks_exact_mut(single_stride)
                    .rev()
                    .zip(in_img_bottom.chunks_exact_mut(single_stride))
                {
                    // copy in_top to temp vec
                    stride.copy_from_slice(in_dim);
                    // copy bottom to top
                    in_dim.copy_from_slice(out_dim);
                    // copy temp to bottom
                    out_dim.copy_from_slice(&stride);
                }

                Ok(DecodingResult::F32(result))
            }
            _ => unreachable!()
        }
    }

    /// Read rows of bits, each starts in a new byte, to 0 and 1 for white
    fn read_packed_bits(&mut self, data: &mut [u8]) -> Result<(), PPMDecodeErrors> {
        let mut row_bytes = vec![0; self.width.div_ceil(8)];
        for row in data.chunks_exact_mut(self.width) {
            self.reader.read_exact_bytes(&mut row_bytes)?;

            for (pixels, byte) in row.chunks_mut(8).zip(&row_bytes) {
                for (i, pixel) in pixels.iter_mut().enumerate() {
                    *pixel = 1 - (byte >> (7 - i) & 1);
                }
            }
        }
        Ok(())
    }

    /// The first byte that is not whitespace or in a comment
    fn next_text_byte(&mut self) -> Result<u8, PPMDecodeErrors> {
        loop {
            let byte = self.reader.read_u8_err()?;
            if byte == b'#' {
                self.skip_comment();
            } else if !byte.is_ascii_whitespace() {
                return Ok(byte);
            }
        }
    }

    fn skip_comment(&mut self) {
        // the end of the file also ends it
        while self.reader.read_u8_err().is_ok_and(|byte| byte != b'\n') {}
    }

    /// Read a 0 or 1. They don't need whitespace between them
    fn read_text_bit(&mut self) -> Result<u8, PPMDecodeErrors> {
        match self.next_text_byte()? {
            byte @ b'0'..=b'1' => Ok(byte - b'0'),
            _ => Err(PPMDecodeErrors::GenericStatic(
                "Expected 0 or 1 in a text PBM"
            ))
        }
    }

    /// Read a decimal number, larger ones than fit become 65535
    fn read_text_value(&mut self) -> Result<u16, PPMDecodeErrors> {
        let mut byte = self.next_text_byte()?;
        if !byte.is_ascii_digit() {
            return Err(PPMDecodeErrors::GenericStatic(
                "Expected a number in a text PGM or PPM"
            ));
        }
        let mut value = 0_u16;
        while byte.is_ascii_digit() {
            value = value.saturating_mul(10).saturating_add(u16::from(byte - b'0'));
            // nothing has to follow the last number
            byte = self.reader.read_u8_err().unwrap_or(b' ');
        }
        if byte == b'#' {
            self.skip_comment();
        }
        Ok(value)
    }
}

/// Scale a sample so that `max_value` becomes `to`, rounded to nearest. Samples
/// above `max_value`, which are invalid, become `to` as well
fn scale(value: u16, max_value: u16, to: u16) -> u16 {
    let max = u32::from(max_value);
    // at most 65535 * 65535 + 32767, which fits
    ((u32::from(value.min(max_value)) * u32::from(to) + max / 2) / max) as u16
}

/// Skip all whitespace characters and comments
/// until one hits a character that isn't a space or
/// we reach eof
fn skip_spaces<T>(byte_stream: &mut ZReader<T>) -> Result<(), PPMDecodeErrors>
where
    T: ZByteReaderTrait
{
    while !byte_stream.eof()? {
        let mut byte = byte_stream.read_u8();

        if byte == b'#' {
            // comment
            // skip the whole comment
            while byte != b'\n' && !byte_stream.eof()? {
                byte = byte_stream.read_u8();
            }
        } else if !byte.is_ascii_whitespace() {
            // go back one step, we hit something that is not a space
            byte_stream.rewind(1)?;
            break;
        }
    }
    Ok(())
}

/// Skip the single whitespace character (or comment) that ends the header.
///
/// The raster starts right after it, and its first bytes may themselves
/// look like whitespace or a comment, so they must not be skipped
fn skip_header_end<T>(byte_stream: &mut ZReader<T>) -> Result<(), PPMDecodeErrors>
where
    T: ZByteReaderTrait
{
    if !byte_stream.eof()? {
        let mut byte = byte_stream.read_u8();

        if byte == b'#' {
            // skip the whole comment
            while byte != b'\n' && !byte_stream.eof()? {
                byte = byte_stream.read_u8();
            }
        }
    }
    Ok(())
}

/// Return a reference to all bytes preceding a whitespace.
///
/// # Note
/// This consumes the first whitespace it finds, but not any whitespace after it
///
/// # Panics
/// If end < start
fn get_bytes_until_whitespace<T: ZByteReaderTrait>(
    z: &mut ZReader<T>, write_to: &mut Vec<u8>
) -> Result<usize, PPMDecodeErrors> {
    let start = z.position()?;
    let mut end = start;
    // clear out buffer for the next iteration
    write_to.clear();

    while !z.eof()? {
        let byte = z.read_u8();
        write_to.push(byte);

        if byte.is_ascii_whitespace() {
            // mark where the text ends
            end = z.position()?;
            break;
        }
        // push the byte read
    }
    // z.skip(end - start);
    Ok((end - start) as usize)
}
