/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Samples, from the bits of a row to numbers.
//!
//! After decompression a row goes through [`RowReader::read`], which undoes the
//! byte order and the predictor and gives every sample a whole number of
//! bytes: 1, 2, 4 or 8, in native byte order. The value is the stored one, it
//! is scaled to the full range only when the row becomes part of an image.

use alloc::vec::Vec;

use zune_core::bit_depth::ByteEndian;

use crate::enums::{Predictor, SampleFormat};
use crate::errors::TiffDecoderErrors;
use crate::image::Image;

/// The samples of an image as the file has them, from
/// [`TiffDecoder::decode_samples`](crate::TiffDecoder::decode_samples).
///
/// Samples of other sizes are in the next larger type, with their value
/// unchanged: a 12 bit sample is 0 to 4095 in [`U16`](Self::U16). Floats of 16
/// and 24 bits are converted to 32.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TiffSamples {
    U8(Vec<u8>),
    U16(Vec<u16>),
    U32(Vec<u32>),
    U64(Vec<u64>),
    I8(Vec<i8>),
    I16(Vec<i16>),
    I32(Vec<i32>),
    I64(Vec<i64>),
    F32(Vec<f32>),
    F64(Vec<f64>),
}

impl TiffSamples {
    /// Room for `count` samples. `None` if there is no type for them
    pub(crate) fn zeroed(bits: u8, format: SampleFormat, count: usize) -> Option<TiffSamples> {
        use alloc::vec;
        Some(match (format, bits) {
            (SampleFormat::Uint, 1..=8) => TiffSamples::U8(vec![0; count]),
            (SampleFormat::Uint, 9..=16) => TiffSamples::U16(vec![0; count]),
            (SampleFormat::Uint, 17..=32) => TiffSamples::U32(vec![0; count]),
            (SampleFormat::Uint, 33..=64) => TiffSamples::U64(vec![0; count]),
            (SampleFormat::Int, 8) => TiffSamples::I8(vec![0; count]),
            (SampleFormat::Int, 16) => TiffSamples::I16(vec![0; count]),
            (SampleFormat::Int, 32) => TiffSamples::I32(vec![0; count]),
            (SampleFormat::Int, 64) => TiffSamples::I64(vec![0; count]),
            (SampleFormat::Float, 16 | 24 | 32) => TiffSamples::F32(vec![0.0; count]),
            (SampleFormat::Float, 64) => TiffSamples::F64(vec![0.0; count]),
            _ => return None,
        })
    }

    pub(crate) fn as_bytes_mut(&mut self) -> &mut [u8] {
        match self {
            TiffSamples::U8(v) => v,
            TiffSamples::U16(v) => bytemuck::cast_slice_mut(v),
            TiffSamples::U32(v) => bytemuck::cast_slice_mut(v),
            TiffSamples::U64(v) => bytemuck::cast_slice_mut(v),
            TiffSamples::I8(v) => bytemuck::cast_slice_mut(v),
            TiffSamples::I16(v) => bytemuck::cast_slice_mut(v),
            TiffSamples::I32(v) => bytemuck::cast_slice_mut(v),
            TiffSamples::I64(v) => bytemuck::cast_slice_mut(v),
            TiffSamples::F32(v) => bytemuck::cast_slice_mut(v),
            TiffSamples::F64(v) => bytemuck::cast_slice_mut(v),
        }
    }
}

impl TiffSamples {
    /// Number of samples
    pub fn len(&self) -> usize {
        self.as_bytes().len() / usize::from(self.sample_type().0 / 8)
    }

    pub fn is_empty(&self) -> bool {
        self.as_bytes().is_empty()
    }

    /// The samples as bytes, in native byte order
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            TiffSamples::U8(v) => v,
            TiffSamples::U16(v) => bytemuck::cast_slice(v),
            TiffSamples::U32(v) => bytemuck::cast_slice(v),
            TiffSamples::U64(v) => bytemuck::cast_slice(v),
            TiffSamples::I8(v) => bytemuck::cast_slice(v),
            TiffSamples::I16(v) => bytemuck::cast_slice(v),
            TiffSamples::I32(v) => bytemuck::cast_slice(v),
            TiffSamples::I64(v) => bytemuck::cast_slice(v),
            TiffSamples::F32(v) => bytemuck::cast_slice(v),
            TiffSamples::F64(v) => bytemuck::cast_slice(v),
        }
    }

    /// Bits per sample and their type
    pub(crate) fn sample_type(&self) -> (u8, SampleFormat) {
        match self {
            TiffSamples::U8(_) => (8, SampleFormat::Uint),
            TiffSamples::U16(_) => (16, SampleFormat::Uint),
            TiffSamples::U32(_) => (32, SampleFormat::Uint),
            TiffSamples::U64(_) => (64, SampleFormat::Uint),
            TiffSamples::I8(_) => (8, SampleFormat::Int),
            TiffSamples::I16(_) => (16, SampleFormat::Int),
            TiffSamples::I32(_) => (32, SampleFormat::Int),
            TiffSamples::I64(_) => (64, SampleFormat::Int),
            TiffSamples::F32(_) => (32, SampleFormat::Float),
            TiffSamples::F64(_) => (64, SampleFormat::Float),
        }
    }
}

/// Bytes a sample of `bits` bits takes after [`RowReader::read`]
pub(crate) const fn storage_bytes(bits: u8) -> usize {
    match bits {
        0..=8 => 1,
        9..=16 => 2,
        17..=32 => 4,
        _ => 8,
    }
}

/// Largest value of `bits` bits
pub(crate) const fn max_value(bits: u8) -> u64 {
    u64::MAX >> (64 - bits)
}

/// Turns decompressed rows of one plane into samples
pub(crate) struct RowReader<'a> {
    /// Bits of the samples of a pixel
    bits: &'a [u8],
    /// Bits of every sample, if they are the same
    uniform: Option<u8>,
    /// Bytes per sample in the result
    storage: usize,
    predictor: Predictor,
    endian: ByteEndian,
}

impl<'a> RowReader<'a> {
    pub fn new(image: &'a Image, plane: usize) -> Result<RowReader<'a>, TiffDecoderErrors> {
        let all = &image.info.bits_per_sample;
        let max = all.iter().copied().max().unwrap_or(1);
        let bits = if image.info.planar { &all[plane..=plane] } else { &all[..] };
        let uniform = bits.iter().all(|&b| b == bits[0]).then_some(bits[0]);
        if uniform.is_none() && max > 16 {
            return Err(TiffDecoderErrors::UnsupportedSamples(
                max,
                image.info.sample_format,
            ));
        }
        let predictor = image.info.predictor;
        let supported = match predictor {
            Predictor::None => true,
            Predictor::Horizontal => uniform.is_some() && !image.is_subsampled(),
            Predictor::FloatingPoint => {
                matches!(uniform, Some(16 | 24 | 32 | 64))
                    && image.info.sample_format == SampleFormat::Float
            }
            Predictor::Unknown(_) => false,
        };
        if !supported {
            return Err(TiffDecoderErrors::InvalidTag(
                crate::tags::PREDICTOR,
                "the predictor does not work with these samples",
            ));
        }
        Ok(RowReader {
            bits,
            uniform,
            storage: storage_bytes(max),
            predictor,
            endian: image.endian,
        })
    }

    /// Whether [`read_in_place`](Self::read_in_place) does the job
    pub fn is_in_place(&self) -> bool {
        self.uniform == Some(self.storage as u8 * 8)
    }

    /// Turn a row into samples, for samples that are stored in whole bytes
    /// already. `scratch` is for the floating point predictor.
    pub fn read_in_place(&self, row: &mut [u8], scratch: &mut Vec<u8>) {
        let samples = self.bits.len();
        if self.predictor == Predictor::FloatingPoint {
            undo_float_predictor(row, samples, self.storage, scratch);
            return;
        }
        to_native(row, self.storage, self.endian);
        if self.predictor == Predictor::Horizontal {
            undo_horizontal(row, samples, self.storage);
        }
    }

    /// Turn a row into samples, written to `out`, which says how many
    pub fn read(&self, row: &mut [u8], out: &mut [u8], scratch: &mut Vec<u8>) {
        let samples = self.bits.len();
        if self.is_in_place() {
            self.read_in_place(row, scratch);
            out.copy_from_slice(&row[..out.len()]);
            return;
        }
        if self.uniform == Some(24) {
            // like other whole bytes these are in the byte order of the file
            if self.predictor == Predictor::FloatingPoint {
                undo_float_predictor(row, samples, 3, scratch);
            }
            let little = self.predictor != Predictor::FloatingPoint
                && self.endian == ByteEndian::LE
                || self.predictor == Predictor::FloatingPoint && cfg!(target_endian = "little");
            for (o, i) in out.chunks_exact_mut(4).zip(row.chunks_exact(3)) {
                let v = if little {
                    u32::from_le_bytes([i[0], i[1], i[2], 0])
                } else {
                    u32::from_be_bytes([0, i[0], i[1], i[2]])
                };
                o.copy_from_slice(&v.to_ne_bytes());
            }
        } else {
            self.unpack(row, out);
        }
        if self.predictor == Predictor::Horizontal {
            undo_horizontal(out, samples, self.storage);
            // differences are modulo the size of the sample
            let mask = max_value(self.bits[0]);
            match self.storage {
                1 => out.iter_mut().for_each(|v| *v &= mask as u8),
                2 => out.chunks_exact_mut(2).for_each(|v| {
                    let masked = u16::from_ne_bytes([v[0], v[1]]) & mask as u16;
                    v.copy_from_slice(&masked.to_ne_bytes());
                }),
                4 => out.chunks_exact_mut(4).for_each(|v| {
                    let masked = u32::from_ne_bytes([v[0], v[1], v[2], v[3]]) & mask as u32;
                    v.copy_from_slice(&masked.to_ne_bytes());
                }),
                _ => out.chunks_exact_mut(8).for_each(|v| {
                    let masked = u64::from_ne_bytes(v.try_into().unwrap()) & mask;
                    v.copy_from_slice(&masked.to_ne_bytes());
                }),
            }
        }
    }

    /// Samples that are not whole bytes follow each other from the highest bit
    /// down, whatever the byte order
    fn unpack(&self, row: &[u8], out: &mut [u8]) {
        if self.uniform == Some(1) {
            for (o, i) in out.chunks_mut(8).zip(row) {
                for (bit, o) in o.iter_mut().enumerate() {
                    *o = (i >> (7 - bit)) & 1;
                }
            }
            return;
        }
        if let (Some(bits @ 9..=15), 2) = (self.uniform, self.storage) {
            let bits = usize::from(bits);
            for (i, o) in out.chunks_exact_mut(2).enumerate() {
                let bit = i * bits;
                let word = match row.get(bit / 8..bit / 8 + 4) {
                    Some(word) => u32::from_be_bytes(word.try_into().unwrap()),
                    None => {
                        let mut word = [0; 4];
                        let rest = &row[(bit / 8).min(row.len())..];
                        word[..rest.len()].copy_from_slice(rest);
                        u32::from_be_bytes(word)
                    }
                };
                let value = (word << (bit % 8)) >> (32 - bits);
                o.copy_from_slice(&(value as u16).to_ne_bytes());
            }
            return;
        }
        // up to 7 bits are left over when a sample of up to 64 starts, 71 in all
        let mut buffer = 0_u128;
        let mut available = 0;
        let mut input = row.iter();
        let bits = self.bits.iter().cycle();
        for (o, &bits) in out.chunks_exact_mut(self.storage).zip(bits) {
            while available < u32::from(bits) {
                buffer = buffer << 8 | u128::from(*input.next().unwrap_or(&0));
                available += 8;
            }
            available -= u32::from(bits);
            let value = (buffer >> available) as u64 & max_value(bits);
            match o.len() {
                1 => o[0] = value as u8,
                2 => o.copy_from_slice(&(value as u16).to_ne_bytes()),
                4 => o.copy_from_slice(&(value as u32).to_ne_bytes()),
                _ => o.copy_from_slice(&value.to_ne_bytes()),
            }
        }
    }
}

/// Change samples of `size` bytes from `endian` to the native byte order
pub(crate) fn to_native(samples: &mut [u8], size: usize, endian: ByteEndian) {
    let native = if cfg!(target_endian = "little") { ByteEndian::LE } else { ByteEndian::BE };
    if endian == native {
        return;
    }
    match size {
        2 => samples.chunks_exact_mut(2).for_each(<[u8]>::reverse),
        4 => samples.chunks_exact_mut(4).for_each(<[u8]>::reverse),
        8 => samples.chunks_exact_mut(8).for_each(<[u8]>::reverse),
        _ => {}
    }
}

/// Add the pixel on the left to every pixel
fn undo_horizontal(row: &mut [u8], samples: usize, size: usize) {
    macro_rules! sums {
        ($t:ty, $size:literal, $samples:literal) => {{
            let mut left = [0 as $t; $samples];
            for pixel in row.chunks_exact_mut($size * $samples) {
                for (left, v) in left.iter_mut().zip(pixel.chunks_exact_mut($size)) {
                    let difference = <$t>::from_ne_bytes((&*v).try_into().unwrap());
                    *left = left.wrapping_add(difference);
                    v.copy_from_slice(&left.to_ne_bytes());
                }
            }
        }};
        ($t:ty, $size:literal) => {
            // a known number of samples lets the compiler unroll the loop
            match samples {
                1 => sums!($t, $size, 1),
                2 => sums!($t, $size, 2),
                3 => sums!($t, $size, 3),
                4 => sums!($t, $size, 4),
                _ => {
                    for i in (samples * $size..row.len() / $size * $size).step_by($size) {
                        let left = i - samples * $size;
                        let a = <$t>::from_ne_bytes(row[left..left + $size].try_into().unwrap());
                        let b = <$t>::from_ne_bytes(row[i..i + $size].try_into().unwrap());
                        row[i..i + $size].copy_from_slice(&a.wrapping_add(b).to_ne_bytes());
                    }
                }
            }
        };
    }
    match size {
        1 => sums!(u8, 1),
        2 => sums!(u16, 2),
        4 => sums!(u32, 4),
        _ => sums!(u64, 8),
    }
}

/// Undo the floating point predictor: differences between bytes, which are
/// sorted by significance, the highest of all samples first. The result is in
/// native byte order.
fn undo_float_predictor(row: &mut [u8], samples: usize, size: usize, scratch: &mut Vec<u8>) {
    undo_horizontal(row, samples, 1);
    scratch.clear();
    scratch.extend_from_slice(row);
    let count = row.len() / size;
    for (i, plane) in scratch.chunks_exact(count.max(1)).take(size).enumerate() {
        let at = if cfg!(target_endian = "little") { size - 1 - i } else { i };
        for (v, &byte) in row.chunks_exact_mut(size).zip(plane) {
            v[at] = byte;
        }
    }
}

/// Convert a half float, given as its bits
pub(crate) fn f16_to_f32(bits: u16) -> f32 {
    small_float(u32::from(bits), 10, 15)
}

/// Convert a float of 1 sign, 7 exponent and 16 mantissa bits
pub(crate) fn f24_to_f32(bits: u32) -> f32 {
    small_float(bits, 16, 23)
}

/// Convert a float with fewer bits than `f32`. `sign` is the place of the sign
/// bit.
#[inline(always)]
fn small_float(bits: u32, mantissa: u32, sign: u32) -> f32 {
    let exponent_bits = sign - mantissa;
    let shift = 23 - mantissa;
    let magnitude = bits & ((1 << sign) - 1);
    let sign = (bits >> sign & 1) << 31;
    let infinity = ((1 << exponent_bits) - 1) << mantissa;
    let value = if magnitude >= infinity {
        f32::from_bits(0x7F80_0000 | magnitude << shift)
    } else {
        // the exponents count from different points, a power of two is the
        // difference. This works for subnormal numbers too
        let bias = 127 - ((1 << (exponent_bits - 1)) - 1);
        f32::from_bits(magnitude << shift) * f32::from_bits((127 + bias) << 23)
    };
    f32::from_bits(value.to_bits() | sign)
}

#[cfg(test)]
mod tests {
    use super::{f16_to_f32, f24_to_f32};

    /// What a float means, from its parts
    fn value(bits: u32, mantissa: i32, exponent: i32) -> f64 {
        let m = f64::from(bits & ((1 << mantissa) - 1));
        let e = (bits >> mantissa & ((1 << exponent) - 1)) as i32;
        let bias = (1 << (exponent - 1)) - 1;
        let sign = if bits >> (mantissa + exponent) & 1 == 1 { -1.0 } else { 1.0 };
        let one = f64::from(1 << mantissa);
        if e == (1 << exponent) - 1 {
            return if m == 0.0 { sign * f64::INFINITY } else { f64::NAN };
        }
        if e == 0 {
            sign * m / one * 2_f64.powi(1 - bias)
        } else {
            sign * (1.0 + m / one) * 2_f64.powi(e - bias)
        }
    }

    #[test]
    fn small_floats_convert_exactly() {
        for bits in 0..=u16::MAX {
            let (a, b) = (f16_to_f32(bits), value(u32::from(bits), 10, 5) as f32);
            assert!(
                a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan(),
                "{bits:x}"
            );
        }
        for bits in (0..1 << 24).step_by(13) {
            let (a, b) = (f24_to_f32(bits), value(bits, 16, 7) as f32);
            assert!(
                a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan(),
                "{bits:x}"
            );
        }
    }
}
