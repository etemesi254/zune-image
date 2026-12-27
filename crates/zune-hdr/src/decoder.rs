/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::iter::Iterator;
use core::option::Option::{self, *};
use core::result::Result::{self, *};

use zune_core::bytestream::{ZByteReaderTrait, ZReader};
use zune_core::colorspace::ColorSpace;
use zune_core::log::trace;
use zune_core::options::DecoderOptions;

use crate::errors::HdrDecodeErrors;

/// A simple radiance HDR decoder
///
/// # Accessing metadata
///
/// Radiance files may contain metadata in it's headers as key value pairs,
/// we save the metadata in a hashmap and provide a way to inspect that metadata by exposing
/// the map as an API access method.
///
/// For sophisticated algorithms, they may use the metadata to further understand the data.
pub struct HdrDecoder<T: ZByteReaderTrait> {
    buf: ZReader<T>,
    options: DecoderOptions,
    metadata: BTreeMap<String, String>,
    width: usize,
    height: usize,
    /// `+X M -Y N` files store M scanlines of N pixels, and scanline k is column k of the image
    transposed: bool,
    decoded_headers: bool,
}

impl<T> HdrDecoder<T>
where
    T: ZByteReaderTrait,
{
    /// Create a new HDR decoder
    ///
    /// # Arguments
    ///
    /// * `data`: Raw HDR file contents
    ///
    /// returns: HdrDecoder
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "std")] { // reading files needs std
    /// use zune_core::bytestream::ZCursor;
    /// use zune_hdr::HdrDecoder;
    /// // read hdr file to memory
    /// let file_data = std::io::BufReader::new(std::fs::File::open("sample.hdr").unwrap());
    /// let decoder = HdrDecoder::new(file_data);
    /// # }
    /// ```
    pub fn new(data: T) -> HdrDecoder<T> {
        Self::new_with_options(data, DecoderOptions::default())
    }

    /// Create a new HDR decoder with the specified options
    ///
    /// # Arguments
    ///
    /// * `data`: Raw HDR file contents already in memory
    /// * `options`: Decoder options that influence how decoding occurs
    ///
    /// returns: HdrDecoder
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "std")] { // reading files needs std
    /// use std::io::BufReader;
    /// use zune_core::options::DecoderOptions;
    /// use zune_hdr::HdrDecoder;
    /// // read hdr file to memory
    /// let file_data = std::fs::File::open("sample.hdr").unwrap();
    /// // set that the decoder does not decode images greater than
    /// // 50 px width
    /// let options = DecoderOptions::default().set_max_width(50);
    /// // use the options set
    /// let decoder = HdrDecoder::new_with_options(BufReader::new(file_data),options);
    /// # }
    /// ```
    pub fn new_with_options(data: T, options: DecoderOptions) -> HdrDecoder<T> {
        HdrDecoder {
            buf: ZReader::new(data),
            options,
            width: 0,
            height: 0,
            transposed: false,
            metadata: BTreeMap::new(),
            decoded_headers: false,
        }
    }
    /// Get key value metadata found in the header
    ///
    ///
    /// In case the key or value contains non-valid UTF-8, the
    /// characters are replaced with [REPLACEMENT_CHARACTER](core::char::REPLACEMENT_CHARACTER)
    pub const fn metadata(&self) -> &BTreeMap<String, String> {
        &self.metadata
    }
    /// Decode headers for the HDR image
    ///
    /// The struct is modified in place and data can be
    /// extracted from appropriate getters.
    pub fn decode_headers(&mut self) -> Result<(), HdrDecodeErrors> {
        // maximum size for which we expect the buffer to be
        let mut max_header_size = vec![0; 1024];

        if self.decoded_headers {
            return Ok(());
        }
        self.get_buffer_until(b'\n', &mut max_header_size)?;

        if !(max_header_size.starts_with(b"#?RADIANCE\n")
            || max_header_size.starts_with(b"#?RGBE\n"))
        {
            return Err(HdrDecodeErrors::InvalidMagicBytes);
        }

        loop {
            let size = self.get_buffer_until(b'\n', &mut max_header_size)?;
            if max_header_size.starts_with(b"#")
            // comment
            {
                continue;
            }
            if max_header_size[..size].contains(&b'=') {
                // key value, it should be lossy to avoid failure when the key is not valid
                // utf-8, we throw garbage to the dictionary if the image is garbage
                let keys_and_values = String::from_utf8_lossy(&max_header_size[..size]);

                let mut keys_and_values_split = keys_and_values.trim().split('=');
                let key = keys_and_values_split.next().unwrap().trim().to_string();
                let value = keys_and_values_split.next().unwrap().trim().to_string();
                self.metadata.insert(key, value);
            }

            if size == 0 || max_header_size[0] == b'\n' {
                trace!("Metadata: {:?}", self.metadata);
                break;
            }
        }
        let header_size = self.get_buffer_until(b' ', &mut max_header_size)?;

        let first_type = String::from_utf8_lossy(&max_header_size[..header_size])
            .trim()
            .to_string();

        let header_size = self.get_buffer_until(b' ', &mut max_header_size)?;

        let coords1 = String::from_utf8_lossy(&max_header_size[..header_size])
            .trim()
            .to_string();

        let header_size = self.get_buffer_until(b' ', &mut max_header_size)?;

        let second_type = String::from_utf8_lossy(&max_header_size[..header_size])
            .trim()
            .to_string();

        let header_size = self.get_buffer_until(b'\n', &mut max_header_size)?;

        let coords2 = String::from_utf8_lossy(&max_header_size[..header_size])
            .trim()
            .to_string();

        match (first_type.as_str(), second_type.as_str()) {
            ("-Y", "+X") => {
                self.height = coords1.parse::<usize>()?;
                self.width = coords2.parse::<usize>()?;
            }
            ("+X", "-Y") => {
                self.height = coords2.parse::<usize>()?;
                self.width = coords1.parse::<usize>()?;
                self.transposed = true;
            }
            (_, _) => {
                return Err(HdrDecodeErrors::UnsupportedOrientation(
                    first_type,
                    second_type,
                ));
            }
        }
        if self.height > self.options.max_height() {
            return Err(HdrDecodeErrors::TooLargeDimensions(
                "height",
                self.options.max_height(),
                self.height,
            ));
        }

        if self.width > self.options.max_width() {
            return Err(HdrDecodeErrors::TooLargeDimensions(
                "width",
                self.options.max_width(),
                self.width,
            ));
        }

        trace!("Width: {}", self.width);
        trace!("Height: {}", self.height);

        self.decoded_headers = true;

        Ok(())
    }

    /// Get image dimensions as a tuple of width and height
    /// or `None` if the image hasn't been decoded.
    ///
    /// # Returns
    /// - `Some(width,height)`: Image dimensions
    /// -  None : The image headers haven't been decoded
    pub const fn dimensions(&self) -> Option<(usize, usize)> {
        if self.decoded_headers {
            Some((self.width, self.height))
        } else {
            None
        }
    }

    /// Return the input colorspace of the image
    ///
    /// # Returns
    /// -`Some(Colorspace)`: Input colorspace
    /// - None : Indicates the headers weren't decoded
    pub fn get_colorspace(&self) -> Option<ColorSpace> {
        if self.decoded_headers {
            Some(ColorSpace::RGB)
        } else {
            None
        }
    }

    /// Decode HDR file return a vector containing decoded
    /// coefficients
    ///
    /// # Returns
    /// - `Ok(Vec<f32>)`: The actual decoded coefficients
    /// - `Err(HdrDecodeErrors)`: Indicates an unrecoverable
    ///   error occurred during decoding.
    pub fn decode(&mut self) -> Result<Vec<f32>, HdrDecodeErrors> {
        self.decode_headers()?;
        let mut buffer = vec![0.0f32; self.width * self.height * 3];

        self.decode_into(&mut buffer)?;

        Ok(buffer)
    }
    /// Return the number of bytes required to hold a decoded image frame
    /// decoded using the given input transformations
    ///
    /// # Returns
    ///  - `Some(usize)`: Minimum size for a buffer needed to decode the image
    ///  - `None`: Indicates the image headers were not decoded or
    ///    `width*height*colorspace` calculation  overflows a usize
    ///
    pub fn output_buffer_size(&self) -> Option<usize> {
        if self.decoded_headers {
            Some(self.width.checked_mul(self.height)?.checked_mul(3)?)
        } else {
            None
        }
    }

    /// Decode into a pre-allocated buffer
    ///
    /// It is an error if the buffer size is smaller than
    /// [`output_buffer_size()`](Self::output_buffer_size)
    ///
    /// If the buffer is bigger than expected, we ignore the end padding bytes
    ///
    /// # Example
    ///
    /// - Read  headers and then alloc a buffer big enough to hold the image
    ///
    /// ```no_run
    /// use zune_core::bytestream::ZCursor;
    /// use zune_hdr::HdrDecoder;
    /// let mut decoder = HdrDecoder::new(ZCursor::new(&[]));
    /// // before we get output, we must decode the headers to get width
    /// // height, and input colorspace
    /// decoder.decode_headers().unwrap();
    ///
    /// let mut out = vec![0.0;decoder.output_buffer_size().unwrap()];
    /// // write into out
    /// decoder.decode_into(&mut out).unwrap();
    /// ```
    pub fn decode_into(&mut self, buffer: &mut [f32]) -> Result<(), HdrDecodeErrors> {
        if !self.decoded_headers {
            self.decode_headers()?;
        }

        let output_size = self.output_buffer_size().unwrap();

        if buffer.len() < output_size {
            return Err(HdrDecodeErrors::TooSmallOutputArray(
                output_size,
                buffer.len(),
            ));
        }
        if self.width == 0 {
            return Err(HdrDecodeErrors::Generic("Width cannot be 0"));
        }

        // the length of one scanline in pixels: the width, or the height for `+X M -Y N`
        let scanline_len = if self.transposed { self.height } else { self.width };

        // single scanline, R,G,B,E
        let mut scanline = vec![
            0_u8;
            scanline_len
                .checked_mul(4)
                .ok_or(HdrDecodeErrors::Generic("Scanline too large"))?
        ];

        if self.transposed {
            // M scanlines of N pixels. Scanline k is column k of the image, so each one is
            // converted to a column and written into every row of that column
            let mut column = vec![0.0_f32; scanline_len * 3];

            for k in 0..self.width {
                self.read_scanline(&mut scanline, scanline_len)?;
                convert_scanline(&scanline, &mut column);

                for (j, rgb) in column.chunks_exact(3).enumerate() {
                    let at = (j * self.width + k) * 3;
                    buffer[at..at + 3].copy_from_slice(rgb);
                }
            }
            return Ok(());
        }

        let output_scanline_size = self.width * 3; // RGB, * width gives us size of one scanline

        // read flat data
        for out_scanline in buffer
            .chunks_exact_mut(output_scanline_size)
            .take(self.height)
        {
            self.read_scanline(&mut scanline, self.width)?;
            convert_scanline(&scanline, out_scanline);
        }

        Ok(())
    }

    /// Read one scanline of `len` pixels into `scanline`, which holds `len * 4` bytes
    ///
    /// Scanlines of 8 to 32767 pixels may be new style RLE, otherwise they are flat
    /// or old style RLE.
    fn read_scanline(&mut self, scanline: &mut [u8], len: usize) -> Result<(), HdrDecodeErrors> {
        if !(8..=0x7fff).contains(&len) {
            return self.decompress(scanline, len as i32, 0);
        }

        let mut i = self.buf.read_u8_err()?;

        if i != 2 {
            // undo byte read
            self.buf.rewind(1)?;

            return self.decompress(scanline, len as i32, 0);
        }

        scanline[1] = self.buf.read_u8_err()?;
        scanline[2] = self.buf.read_u8_err()?;
        i = self.buf.read_u8_err()?;

        if scanline[1] != 2 || (scanline[2] & 128) != 0 {
            scanline[0] = 2;
            scanline[3] = i;

            return self.decompress(scanline, len as i32 - 1, 4);
        }

        for i in 0..4 {
            let new_scanline = &mut scanline[i..];

            let mut j = 0;

            loop {
                if j >= len * 4 {
                    break;
                }
                let mut run = i32::from(self.buf.read_u8_err()?);

                if run > 128 {
                    let val = self.buf.read_u8();
                    run &= 127;

                    while run > 0 {
                        run -= 1;

                        if j >= len * 4 {
                            break;
                        }
                        new_scanline[j] = val;
                        j += 4;
                    }
                } else if run > 0 {
                    while run > 0 {
                        run -= 1;

                        if j >= len * 4 {
                            break;
                        }

                        new_scanline[j] = self.buf.read_u8();
                        j += 4;
                    }
                }
            }
        }
        Ok(())
    }

    fn decompress(
        &mut self, scanline: &mut [u8], mut width: i32, mut scanline_offset: usize,
    ) -> Result<(), HdrDecodeErrors> {
        let mut shift = 0;

        while width > 0 {
            scanline[scanline_offset] = self.buf.read_u8_err()?;
            scanline[scanline_offset + 1] = self.buf.read_u8_err()?;
            scanline[scanline_offset + 2] = self.buf.read_u8_err()?;
            scanline[scanline_offset + 3] = self.buf.read_u8_err()?;

            if scanline[scanline_offset] == 1
                && scanline[scanline_offset + 1] == 1
                && scanline[scanline_offset + 2] == 1
            {
                // i64: a count shifted by 24 does not fit in i32
                let run = i64::from(scanline[scanline_offset + 3]) << shift;
                // A zero count is skipped, as in Radiance. A count above zero has no pixel to repeat.
                if scanline_offset < 4 && run > 0 {
                    return Err(HdrDecodeErrors::Generic(
                        "Old-style RLE run marker has no previous pixel",
                    ));
                }
                let repeat_count = run.min(i64::from(width)) as i32;
                for _ in 0..repeat_count {
                    scanline.copy_within(scanline_offset - 4..scanline_offset, scanline_offset);
                    scanline_offset += 4;
                }
                width -= repeat_count;
                // each marker in a row counts 8 bits higher. The limit only keeps the shift valid
                shift = (shift + 8).min(24);
            } else {
                scanline_offset += 4;
                width -= 1;
                shift = 0;
            }
        }
        Ok(())
    }

    /// Get a whole radiance line and increment the buffer
    /// cursor past that line.
    ///
    /// This will write to `write_to` appropriately
    /// resizing the buffer in case the line spans a great length
    fn get_buffer_until(
        &mut self, needle: u8, write_to: &mut Vec<u8>,
    ) -> Result<usize, HdrDecodeErrors> {
        write_to.clear();
        let start = self.buf.position()?;

        while !self.buf.eof()? {
            let byte = self.buf.read_u8_err()?;
            write_to.push(byte);

            if byte == needle {
                break;
            }
        }
        let end = self.buf.position()?;

        Ok(usize::try_from(end - start).unwrap())
    }
}

fn convert_scanline(in_scanline: &[u8], out_scanline: &mut [f32]) {
    for (rgbe, out) in in_scanline
        .chunks_exact(4)
        .zip(out_scanline.chunks_exact_mut(3))
    {
        if rgbe[3] == 0 {
            out[0..3].fill(0.0);
        } else {
            // separate concerns to generate code that has better
            //  ILP
            let epxo = i32::from(rgbe[3]) - 128;

            if epxo.is_positive() {
                out[0] = convert_pos(i32::from(rgbe[0]), epxo);
                out[1] = convert_pos(i32::from(rgbe[1]), epxo);
                out[2] = convert_pos(i32::from(rgbe[2]), epxo);
            } else {
                out[0] = convert_neg(i32::from(rgbe[0]), epxo);
                out[1] = convert_neg(i32::from(rgbe[1]), epxo);
                out[2] = convert_neg(i32::from(rgbe[2]), epxo);
            }
        }
    }
}

/// `2^exp`, for an exponent of at most 127, the largest one that RGBE has
fn exp2(exp: u32) -> f32 {
    f32::from_bits((127 + exp) << 23)
}

fn ldexp_pos(x: f32, exp: u32) -> f32 {
    x * exp2(exp)
}
fn ldexp_neg(x: f32, exp: u32) -> f32 {
    x / exp2(exp)
}

#[inline]
fn convert_pos(val: i32, exponent: i32) -> f32 {
    let v = (val as f32) / 256.0;
    ldexp_pos(v, exponent.unsigned_abs())
}

#[inline]
fn convert_neg(val: i32, exponent: i32) -> f32 {
    let v = (val as f32) / 256.0;
    ldexp_neg(v, exponent.unsigned_abs())
}

#[cfg(test)]
mod tests {
    use alloc::format;
    use alloc::vec;
    use alloc::vec::Vec;

    use zune_core::bytestream::ZCursor;

    use crate::HdrDecoder;

    /// A file with the resolution line `resolution` followed by the raw scanlines
    fn file(resolution: &str, scanlines: &[Vec<u8>]) -> Vec<u8> {
        let mut data = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n".to_vec();
        data.extend_from_slice(resolution.as_bytes());
        for line in scanlines {
            data.extend_from_slice(line);
        }
        data
    }

    /// A flat scanline. The exponent is 136, so each colour channel equals its value
    fn flat(values: &[u8]) -> Vec<u8> {
        values.iter().flat_map(|&v| [v, v, v, 136]).collect()
    }

    /// A new style RLE scanline of at most 127 pixels: one literal run per colour
    /// channel and one repeat run for the exponent
    fn rle(values: &[u8]) -> Vec<u8> {
        let n = values.len() as u8;
        let mut line = vec![2, 2, 0, n];
        for _ in 0..3 {
            line.push(n);
            line.extend_from_slice(values);
        }
        line.extend_from_slice(&[0x80 | n, 136]);
        line
    }

    /// Distinct values for scanline `k` of `n` pixels. They start at 3, because a flat
    /// pixel of 1 1 1 is a run marker and a flat line starting 2 2 is an RLE header
    fn values(k: u8, n: u8) -> Vec<u8> {
        (0..n).map(|j| 3 + 20 * k + j).collect()
    }

    /// Grey pixels, three channels per value
    fn grey(values: &[u8]) -> Vec<f32> {
        values.iter().flat_map(|&v| [f32::from(v); 3]).collect()
    }

    /// Every exponent from the darkest to the brightest one, most of which are powers of two
    /// that don't fit in a `u32`
    #[test]
    fn all_exponents_are_applied() {
        for exponent in 1..=255_u8 {
            let data = file("-Y 1 +X 1\n", &[vec![128, 1, 255, exponent]]);
            let pixels = HdrDecoder::new(ZCursor::new(&data)).decode().unwrap();

            let scale = 2_f64.powi(i32::from(exponent) - 136);
            let expected = [128.0, 1.0, 255.0].map(|v| (v * scale) as f32);
            assert_eq!(pixels, expected, "exponent {exponent}");
        }
    }

    #[test]
    fn plus_x_first_flat_scanlines() {
        // two scanlines of three pixels. Scanline k is column k, read top to bottom
        let data = file("+X 2 -Y 3\n", &[flat(&[3, 4, 5]), flat(&[13, 14, 15])]);
        let mut decoder = HdrDecoder::new(ZCursor::new(&data));
        let pixels = decoder.decode().unwrap();

        assert_eq!(decoder.dimensions(), Some((2, 3)));
        // three rows of two pixels
        assert_eq!(pixels, grey(&[3, 13, 4, 14, 5, 15]));
    }

    #[test]
    fn plus_x_first_rle_scanlines() {
        // three scanlines of nine pixels. The RLE header gives the scanline length,
        // which is nine here, not the image width of three
        let columns = [values(0, 9), values(1, 9), values(2, 9)];
        let lines: Vec<Vec<u8>> = columns.iter().map(|c| rle(c)).collect();
        let data = file("+X 3 -Y 9\n", &lines);
        let mut decoder = HdrDecoder::new(ZCursor::new(&data));
        let pixels = decoder.decode().unwrap();

        assert_eq!(decoder.dimensions(), Some((3, 9)));
        // row j holds pixel j of every scanline
        let expected: Vec<f32> = (0..9)
            .flat_map(|j| grey(&[columns[0][j], columns[1][j], columns[2][j]]))
            .collect();
        assert_eq!(pixels, expected);
    }

    /// The scanlines read as `-Y m +X n` (rows) and as `+X m -Y n` (columns) must
    /// give the same pixels, transposed
    fn assert_columns_are_transposed_rows(lines: &[Vec<u8>], n: usize) {
        let m = lines.len();
        let standard = file(&format!("-Y {m} +X {n}\n"), lines);
        let rows = HdrDecoder::new(ZCursor::new(&standard)).decode().unwrap();
        let transposed = file(&format!("+X {m} -Y {n}\n"), lines);
        let mut decoder = HdrDecoder::new(ZCursor::new(&transposed));
        let columns = decoder.decode().unwrap();

        assert_eq!(decoder.dimensions(), Some((m, n)));
        let mut expected = Vec::new();
        for j in 0..n {
            for k in 0..m {
                expected.extend_from_slice(&rows[(k * n + j) * 3..][..3]);
            }
        }
        assert_eq!(columns, expected);
    }

    #[test]
    fn plus_x_first_is_the_transpose_of_standard_order() {
        // flat scanlines of eight pixels. A first byte other than 2 means no RLE header
        let flat_lines: Vec<Vec<u8>> = (0..4).map(|k| flat(&values(k, 8))).collect();
        assert_columns_are_transposed_rows(&flat_lines, 8);

        // new style RLE scanlines, long enough for the RLE header
        let rle_lines: Vec<Vec<u8>> = (0..3).map(|k| rle(&values(k, 33))).collect();
        assert_columns_are_transposed_rows(&rle_lines, 33);
    }

    #[test]
    fn plus_x_first_truncated_files_are_errors() {
        let data = file("+X 2 -Y 3\n", &[flat(&[1, 2, 3]), flat(&[11, 12, 13])]);
        for end in 0..data.len() {
            assert!(
                HdrDecoder::new(ZCursor::new(&data[..end]))
                    .decode()
                    .is_err(),
                "{end} bytes"
            );
        }
    }
}
