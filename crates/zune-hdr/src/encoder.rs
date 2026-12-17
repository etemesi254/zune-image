/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Radiance HDR encoder

use alloc::vec::Vec;
use alloc::{format, vec};

use zune_core::bytestream::{ZByteIoError, ZByteWriterTrait, ZWriter};
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;

use crate::errors::HdrEncodeErrors;

/// A simple HDR encoder
///
/// Data is expected to be in `f32` and its size should be
/// `width*height*3`
pub struct HdrEncoder<'a> {
    data:    &'a [f32],
    headers: Vec<(&'a str, &'a str)>,
    options: EncoderOptions
}

impl<'a> HdrEncoder<'a> {
    /// Create a new HDR encoder context that can encode
    /// the provided data
    ///
    /// # Arguments
    ///  - `data`: Data to encode
    ///  - `options`: Contains metadata for data, including width and height
    pub fn new(data: &'a [f32], options: EncoderOptions) -> HdrEncoder<'a> {
        Self {
            data,
            headers: Vec::new(),
            options
        }
    }
    /// Add extra headers to be encoded  with the image
    ///
    /// This must be called before you call [`encode`](crate::encoder::HdrEncoder::encode)
    /// otherwise it will have no effect.
    ///
    /// # Arguments:
    /// - headers: A hashmap containing keys and values, the values will be encoded as key=value
    ///   in the hdr header before encoding
    ///
    /// Needs the `std` feature; [`add_header`](Self::add_header) works without it.
    #[cfg(feature = "std")]
    pub fn add_headers(&mut self, headers: &'a std::collections::HashMap<String, String>) {
        for (key, value) in headers {
            self.add_header(key, value);
        }
    }

    /// Add one extra header, encoded as `key=value` in the hdr header
    ///
    /// This must be called before you call [`encode`](crate::encoder::HdrEncoder::encode)
    /// otherwise it will have no effect.
    pub fn add_header(&mut self, key: &'a str, value: &'a str) {
        self.headers.push((key, value));
    }

    /// Calculate buffer with padding size needed for
    /// encoding this into a vec
    ///
    /// This is a given upper limit and doesn't specifically mean that
    /// your buffer should exactly be that size.
    ///
    /// The size of the output will depend on the nature of your data
    pub fn expected_buffer_size(&self) -> Option<usize> {
        self.options
            .width()
            .checked_mul(self.options.height())?
            .checked_mul(4)?
            .checked_add(1024)
    }

    /// Encode into a sink
    ///
    /// The encoder expects colorspace to be in RGB and the  length to match
    ///
    /// otherwise it's an error to try and encode
    ///
    /// The floating point data is expected to be normalized between 0.0 and 1.0, it will not be clipped
    /// if not in this range
    ///
    /// The size of output cannot be determined up until compression is over hence
    /// we cannot be sure if the output buffer will be enough.
    ///
    /// The library provides [expected_buffer_size](crate::HdrEncoder::expected_buffer_size) which
    /// guarantees that if your buffer is that big, encoding will always succeed
    ///
    /// # Arguments:
    /// - out: The output buffer to write bytes into
    ///
    /// # Returns
    /// - Ok(usize):  The number of bytes written into out
    /// - Err(HdrEncodeErrors): An error if something occurred
    ///
    /// # Examples
    /// - Encode a black image of 10x10
    ///```
    /// use zune_core::bit_depth::BitDepth;
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_core::options::EncoderOptions;
    /// use zune_hdr::HdrEncoder;
    /// let w = 10;
    /// let h = 10;
    /// let comp = 3;
    /// let data = vec![0.0_f32;w*h*comp];
    /// let opts = EncoderOptions::new(w,h,ColorSpace::RGB,BitDepth::Float32);
    /// let encoder = HdrEncoder::new(&data,opts);
    /// // create output buffer , this is the upper limit on it
    /// let mut output = Vec::with_capacity(encoder.expected_buffer_size().unwrap());
    /// let size = encoder.encode(&mut output).unwrap();
    ///```  
    ///
    /// - Encode but directly write to a file
    ///```no_run
    /// # #[cfg(feature = "std")] { // reading files needs std
    /// use std::fs::OpenOptions;
    /// use std::io::{BufReader, BufWriter};
    /// use zune_core::bit_depth::BitDepth;
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_core::options::EncoderOptions;
    /// use zune_hdr::HdrEncoder;
    /// let w = 10;
    /// let h = 10;
    /// let comp = 3;
    /// let data = vec![0.0_f32;w*h*comp];
    /// let opts = EncoderOptions::new(w,h,ColorSpace::RGB,BitDepth::Float32);
    /// let encoder = HdrEncoder::new(&data,opts);
    /// // create output buffer , this is the upper limit on it
    /// let mut output = OpenOptions::new().create(true).write(true).truncate(true).open("./black.hdr").unwrap();
    /// let mut buffered_output = BufWriter::new(output);
    /// let size = encoder.encode(&mut buffered_output).unwrap();
    ///
    /// # }
    /// ```
    pub fn encode<T: ZByteWriterTrait>(&self, out: T) -> Result<usize, HdrEncodeErrors> {
        let expected = self
            .options
            .width()
            .checked_mul(self.options.height())
            .ok_or(HdrEncodeErrors::Static("overflow detected"))?
            .checked_mul(3)
            .ok_or(HdrEncodeErrors::Static("overflow detected"))?;

        let found = self.data.len();

        if expected != found {
            return Err(HdrEncodeErrors::WrongInputSize(expected, found));
        }
        if self.options.colorspace() != ColorSpace::RGB {
            return Err(HdrEncodeErrors::UnsupportedColorspace(
                self.options.colorspace()
            ));
        }
        let mut writer = ZWriter::new(out);
        // reserve space
        let size = self
            .expected_buffer_size()
            .ok_or(HdrEncodeErrors::Static("overflow detected"))?;
        writer.reserve(size)?;
        // write headers
        {
            writer.write_all(b"#?RADIANCE\n")?;
            writer.write_all(b"SOFTWARE=zune-hdr\n")?;
            for (k, v) in &self.headers {
                writer.write_all(format!("{k}={v}\n").as_bytes())?;
            }
            writer.write_all(b"FORMAT=32-bit_rle_rgbe\n\n")?;

            // write lengths
            let length_format =
                format!("-Y {} +X {}\n", self.options.height(), self.options.width());

            writer.write_all(length_format.as_bytes())?;
        }
        let width = self.options.width();

        let scanline_stride = width * 3;

        let mut in_scanline = vec![0_u8; width * 4]; // RGBE

        for scanline in self.data.chunks_exact(scanline_stride) {
            if !(8..=0x7fff).contains(&width) {
                for (pixels, out) in scanline
                    .chunks_exact(3)
                    .zip(in_scanline.chunks_exact_mut(4))
                {
                    float_to_rgbe(pixels.try_into().unwrap(), out.try_into().unwrap());
                }
                writer.write_all(&in_scanline)?;
            } else {
                let bytes = [2, 2, (width >> 8) as u8, (width & 255) as u8];
                writer.write_const_bytes(&bytes)?;

                for (pixels, out) in scanline
                    .chunks_exact(3)
                    .zip(in_scanline.chunks_exact_mut(4))
                {
                    float_to_rgbe(pixels.try_into().unwrap(), out.try_into().unwrap());
                }
                for i in 0..4 {
                    rle(&in_scanline[i..], &mut writer, width)?;
                }
            }
        }
        // truncate position to where we reached
        let position = writer.bytes_written();
        Ok(position)
    }
}

fn rle<T: ZByteWriterTrait>(
    data: &[u8], writer: &mut ZWriter<T>, width: usize
) -> Result<(), ZByteIoError> {
    const MIN_RLE: usize = 4;
    let mut cur = 0;

    while cur < width {
        let mut run_count = 0;
        let mut old_run_count = 0;
        let mut beg_run = cur;
        let mut buf: [u8; 2] = [0; 2];

        while run_count < MIN_RLE && beg_run < width {
            beg_run += run_count;
            old_run_count = run_count;
            run_count = 1;

            while (beg_run + run_count < width)
                && (run_count < 127)
                && (data[beg_run * 4] == data[(beg_run + run_count) * 4])
            {
                run_count += 1;
            }
        }

        if (old_run_count > 1) && (old_run_count == beg_run - cur) {
            buf[0] = (128 + old_run_count) as u8;
            buf[1] = data[cur * 4];
            writer.write_all(&buf)?;
            cur = beg_run;
        }

        while cur < beg_run {
            let nonrun_count = 128.min(beg_run - cur);
            buf[0] = nonrun_count as u8;
            writer.write_u8(buf[0]);
            for i in 0..nonrun_count {
                writer.write_u8_err(data[(cur + i) * 4])?;
            }

            cur += nonrun_count;
        }

        if run_count >= MIN_RLE {
            buf[0] = (128 + run_count) as u8;
            buf[1] = data[beg_run * 4];
            writer.write_all(&buf)?;
            cur += run_count;
        }
    }
    Ok(())
}

fn float_to_rgbe(rgb: &[f32; 3], rgbe: &mut [u8; 4]) {
    let v = rgb.iter().fold(f32::MIN, |x, y| x.max(*y));

    if v > 1e-32 {
        let old_v = v;
        let (mut v, e) = frexp(v);
        v = v * 256. / old_v;
        rgbe[0] = (rgb[0] * v).clamp(0.0, 255.0) as u8;
        rgbe[1] = (rgb[1] * v).clamp(0.0, 255.0) as u8;
        rgbe[2] = (rgb[2] * v).clamp(0.0, 255.0) as u8;

        rgbe[3] = (e.wrapping_add(128)) as u8;
    } else {
        rgbe.fill(0);
    }
}

/// Split `s` into a mantissa in `0.5..1.0` (with the sign of `s`) and a power of
/// two, so that `s = mantissa * 2^exponent`, like C's `frexp`
///
/// Zero, infinities and NaN are returned unchanged with an exponent of 0.
fn frexp(s: f32) -> (f32, i32) {
    const EXPONENT_MASK: u32 = 0xFF;
    // the biased exponent of numbers in 0.5..1.0
    const HALF_EXPONENT: u32 = 126;
    // 2^25, which makes a subnormal number normal
    const SUBNORMAL_SCALE: f32 = 33_554_432.0;

    let bits = s.to_bits();
    let exponent = (bits >> 23) & EXPONENT_MASK;

    if exponent == 0 {
        if s == 0.0 {
            return (s, 0);
        }
        let (mantissa, exponent) = frexp(s * SUBNORMAL_SCALE);
        return (mantissa, exponent - 25);
    }
    if exponent == EXPONENT_MASK {
        return (s, 0);
    }
    let mantissa = f32::from_bits((bits & !(EXPONENT_MASK << 23)) | (HALF_EXPONENT << 23));
    (mantissa, exponent as i32 - HALF_EXPONENT as i32)
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use zune_core::bit_depth::BitDepth;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::EncoderOptions;

    use super::frexp;
    use crate::{HdrDecoder, HdrEncoder};

    #[test]
    fn frexp_splits_exactly() {
        for value in [1.0_f32, 0.5, 3.0, -6.25, 1e-3, 1e-40, 123_456.0, f32::MAX] {
            let (mantissa, exponent) = frexp(value);
            assert!((0.5..1.0).contains(&mantissa.abs()), "{value}: {mantissa}");
            assert_eq!(f64::from(mantissa) * 2_f64.powi(exponent), f64::from(value));
        }
        assert_eq!(frexp(0.0), (0.0, 0));
    }

    #[test]
    fn small_values_keep_their_precision() {
        let values = [0.001_f32, 0.01, 0.1, 1.0, 100.0];
        let data: Vec<f32> = values.iter().flat_map(|&v| [v, v, v]).collect();
        let options = EncoderOptions::new(values.len(), 1, ColorSpace::RGB, BitDepth::Float32);

        let mut encoded = Vec::new();
        HdrEncoder::new(&data, options).encode(&mut encoded).unwrap();
        let decoded = HdrDecoder::new(ZCursor::new(&encoded)).decode().unwrap();

        for (value, pixel) in values.iter().zip(decoded.chunks_exact(3)) {
            // RGBE keeps 8 bits of mantissa
            assert!((pixel[0] - value).abs() <= value / 128.0, "{value} -> {}", pixel[0]);
        }
    }
}
