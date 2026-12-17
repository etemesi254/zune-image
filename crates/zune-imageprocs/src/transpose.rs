/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Interchange row and columns in an image
//!

use zune_core::bit_depth::BitType;
use zune_image::channel::Channel;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;

use crate::transpose::scalar::transpose_scalar;
use crate::utils::execute_on;

pub(crate) mod neon;
pub(crate) mod scalar;
pub(crate) mod sse41;
#[cfg(test)]
mod tests;

/// Transposes an image by swapping its rows and columns.
///
/// This operation reflects the image across its main diagonal (top-left to bottom-right).
/// As a result, the image's width and height are swapped.
///
/// # Visual Example
///
/// ```text
/// Old Image      New Image
/// ┌─────────┐   ┌───────┐
/// │ a b c d │   │ a e i │
/// │ e f g h │   │ b f j │
/// │ i j k l │   │ c g k │
/// └─────────┘   │ d h l │
///               └───────┘
/// ```
///
/// # Hardware Acceleration
///
/// Transposition is heavily constrained by memory bandwidth and cache locality.
/// When compiled with the `sse41` feature on x86/x86_64 architectures, or `neon` on aarch64,
/// this operation utilizes highly optimized SIMD instructions to transpose the matrix in cache-friendly blocks.
#[derive(Default)]
pub struct Transpose;

impl Transpose {
    /// Create a new transpose operation.
    #[must_use]
    pub fn new() -> Transpose {
        Transpose
    }
}

impl OperationsTrait for Transpose {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // moves whole pixels, so every channel must change together
        zune_image::traits::ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Transpose"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (width, height) = image.dimensions();
        let out_dim = width * height * image.depth().size_of();

        let depth = image.depth();

        let transpose_fn = |channel: &mut Channel| -> Result<(), ImageErrors> {
            let mut out_channel = Channel::new_with_bit_type(out_dim, depth.bit_type());

            match depth.bit_type() {
                BitType::U8 => {
                    transpose_u8(
                        channel.reinterpret_as::<u8>()?,
                        out_channel.reinterpret_as_mut::<u8>()?,
                        width,
                        height,
                    );
                }
                BitType::U16 => {
                    transpose_u16(
                        channel.reinterpret_as::<u16>()?,
                        out_channel.reinterpret_as_mut::<u16>()?,
                        width,
                        height,
                    );
                }
                BitType::F32 => {
                    transpose_float(
                        channel.reinterpret_as()?,
                        out_channel.reinterpret_as_mut()?,
                        width,
                        height,
                    );
                }
                d => {
                    return Err(ImageErrors::ImageOperationNotImplemented(self.name(), d));
                }
            }
            *channel = out_channel;
            Ok(())
        };

        execute_on(transpose_fn, image, false)?;
        image.set_dimensions(height, width);

        Ok(())
    }
    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

/// The SIMD kernels read and write without bounds checks, they rely on this
fn assert_matrix_sizes(in_len: usize, out_len: usize, width: usize, height: usize) {
    let size = width.checked_mul(height).expect("matrix size overflows usize");
    assert!(in_len >= size, "input has {in_len} samples, {width}x{height} needs {size}");
    assert!(out_len >= size, "output has {out_len} samples, {width}x{height} needs {size}");
}

/// Transpose a `width × height` matrix of `u16` into `out_matrix` (`height × width`),
/// using SIMD when the CPU supports it.
pub fn transpose_u16(in_matrix: &[u16], out_matrix: &mut [u16], width: usize, height: usize) {
    assert_matrix_sizes(in_matrix.len(), out_matrix.len(), width, height);
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    #[cfg(feature = "sse41")]
    {
        if x86_feature!("sse4.1") {
            unsafe {
                return crate::transpose::sse41::transpose_sse41_u16(in_matrix, out_matrix, width, height);
            }
        }
    }

    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        if aarch64_feature!("neon") {
            unsafe {
                return crate::transpose::neon::transpose_neon_u16(in_matrix, out_matrix, width, height);
            }
        }
    }

    transpose_scalar(in_matrix, out_matrix, width, height);
}

/// Transpose a `width × height` matrix of `u8` into `out_matrix` (`height × width`),
/// using SIMD when the CPU supports it.
pub fn transpose_u8(in_matrix: &[u8], out_matrix: &mut [u8], width: usize, height: usize) {
    assert_matrix_sizes(in_matrix.len(), out_matrix.len(), width, height);
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    #[cfg(feature = "sse41")]
    {
        if x86_feature!("sse4.1") {
            unsafe {
                return crate::transpose::sse41::transpose_sse41_u8(in_matrix, out_matrix, width, height);
            }
        }
    }

    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        if aarch64_feature!("neon") {
            unsafe {
                return crate::transpose::neon::transpose_neon_u8(in_matrix, out_matrix, width, height);
            }
        }
    }

    transpose_scalar(in_matrix, out_matrix, width, height);
}

/// Transpose a `width × height` matrix of `f32` into `out_matrix` (`height × width`),
/// using SIMD when the CPU supports it.
pub fn transpose_float(in_matrix: &[f32], out_matrix: &mut [f32], width: usize, height: usize) {
    assert_matrix_sizes(in_matrix.len(), out_matrix.len(), width, height);
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    #[cfg(feature = "sse41")]
    {
        if x86_feature!("sse4.1") {
            unsafe {
                return crate::transpose::sse41::transpose_sse_float(in_matrix, out_matrix, width, height);
            }
        }
    }

    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        if aarch64_feature!("neon") {
            unsafe {
                return crate::transpose::neon::transpose_neon_float(in_matrix, out_matrix, width, height);
            }
        }
    }

    transpose_scalar(in_matrix, out_matrix, width, height);
}

/// Transpose a `width × height` matrix of any `Copy` type into `out_matrix` (`height × width`).
pub fn transpose_generic<T: Default + Copy + Send + Sync>(
    in_matrix: &[T], out_matrix: &mut [T], width: usize, height: usize,
) {
    transpose_scalar(in_matrix, out_matrix, width, height);
}

#[cfg(all(feature = "benchmarks", feature = "sse41"))]
#[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
#[cfg(test)]
mod benchmarks {
    extern crate test;

    use crate::transpose::transpose_generic;

    #[bench]
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    fn transpose_sse_u16(b: &mut test::Bencher) {
        use crate::transpose::sse41::transpose_sse41_u16;
        let width = 800;
        let height = 800;
        let dimensions = width * height;
        let in_vec = vec![255; dimensions];
        let mut out_vec = vec![0; dimensions];
        b.iter(|| unsafe {
            transpose_sse41_u16(&in_vec, &mut out_vec, width, height);
        });
    }

    #[bench]
    fn transpose_scalar(b: &mut test::Bencher) {
        use crate::transpose::scalar::transpose_scalar;
        let width = 800;
        let height = 800;
        let dimensions = width * height;
        let in_vec = vec![255; dimensions];
        let mut out_vec = vec![0_u16; dimensions];
        b.iter(|| {
            transpose_scalar(&in_vec, &mut out_vec, width, height);
        });
    }

    #[bench]
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    fn transpose_sse_u8(b: &mut test::Bencher) {
        use crate::transpose::sse41::transpose_sse41_u8;
        let width = 800;
        let height = 800;
        let dimensions = width * height;
        let in_vec = vec![255; dimensions];
        let mut out_vec = vec![0_u8; dimensions];
        b.iter(|| unsafe {
            transpose_sse41_u8(&in_vec, &mut out_vec, width, height);
        });
    }

    #[bench]
    fn transpose_scalar_f32(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;
        let dimensions = width * height;
        let in_vec = vec![255_f32; dimensions];
        let mut out_vec = vec![0_f32; dimensions];
        b.iter(|| transpose_generic(&in_vec, &mut out_vec, width, height));
    }

    #[bench]
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    fn transpose_sse_f32(b: &mut test::Bencher) {
        use crate::transpose::sse41::transpose_sse_float;
        let width = 800;
        let height = 800;
        let dimensions = width * height;
        let in_vec = vec![255.; dimensions];
        let mut out_vec = vec![0.; dimensions];
        b.iter(|| unsafe {
            transpose_sse_float(&in_vec, &mut out_vec, width, height);
        });
    }
}