/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

#![cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
#![cfg(feature = "sse41")]
//! The algorithm
//!
//! First of all matrix transposition is an easy thing to implement
//! it's
//! ```rust
//! pub fn transpose_u16(a:&[u8],b:&mut [u8],block_size:usize,stride:usize){
//!    for i in 0..block_size/stride {
//!       for j in 0..stride {
//!           b[(i*stride)+j] = a[(j * stride) +i]
//!        }
//!    }
//!}
//! ```
//! But that's not as fast enough as i'd want it, it would incur a lot of cache misses
//! on writing to array b, since array b is moving stride wise(and has to be bounds checked)
//! so we can come up with a better solution
//!
//! A thing to note is that one can never rule out cache misses,
//! because either writing or reading will have to be handled stride wise
//! so the best way to do it is to write multiple elements per stride
//! that way, you can incur less cache misses per element, and overally
//! less operations
//!
//! Also fyi you can have in place transposition, it's a simple
//! core::mem::swap, but not the subject today
//!
//! So optimizing for this operation is simple, transposing using SIMD intrinsics
//!
//! The gist of it is simple, read some data into simd register, do some fancy packing and unpacking
//! and write back the data into memory
//!
//! The problem is how finicky and this issue becomes
//!
//! So reading data is easy, mapping it isn't
//!
//! A quick diagram
//!```text
//! ┌───┬──┬──┬─────────────┐
//! │   │  │  │             │
//! │ X │ 1│ 2│             │
//! ├───┼──┴──┴─────────────┤
//! │1_t│                   │
//! ├───┤                   │
//! │2_t│                   │
//! ├───┤                   │
//! │   │                   │
//! │   │                   │
//! │   │                   │
//! └───┴───────────────────┘
//! ```
//! Each contiguous item in the row becomes separated by a stride, so to reduce this
//! we do tiling as an optimization, i.e separate matrix transposition into smaller optimization
//! problems.
//! A good choice for me was 8 by 8 u8 sizes, so the gist of the algorithm
//! becomes tile into 8 by 8 sub-matrices, transpose_u16 in place, write out transposition
//!
//!
//!
#[cfg(all(target_arch = "x86", target_feature = "sse2"))]
use core::arch::x86::*;
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
use core::arch::x86_64::*;

#[allow(clippy::erasing_op, clippy::identity_op)]
#[rustfmt::skip]
#[target_feature(enable = "sse4.1")]
#[inline]
unsafe fn transpose_8_by_8_u16(
    in_matrix: &[u16], out: &mut [u16], in_stride: usize, out_stride: usize,
)
{
    // ensure the writes are safe
    assert!(in_stride * 7 + 8 <= in_matrix.len(), "{},{}", in_stride * 7 + 8, in_matrix.len());
    assert!(out_stride * 7 + 8 <= out.len());

    let mut row0 = _mm_loadu_si128(in_matrix.get_unchecked(in_stride * 0..).as_ptr().cast());
    let mut row1 = _mm_loadu_si128(in_matrix.get_unchecked(in_stride * 1..).as_ptr().cast());
    let mut row2 = _mm_loadu_si128(in_matrix.get_unchecked(in_stride * 2..).as_ptr().cast());
    let mut row3 = _mm_loadu_si128(in_matrix.get_unchecked(in_stride * 3..).as_ptr().cast());
    let mut row4 = _mm_loadu_si128(in_matrix.get_unchecked(in_stride * 4..).as_ptr().cast());
    let mut row5 = _mm_loadu_si128(in_matrix.get_unchecked(in_stride * 5..).as_ptr().cast());
    let mut row6 = _mm_loadu_si128(in_matrix.get_unchecked(in_stride * 6..).as_ptr().cast());
    let mut row7 = _mm_loadu_si128(in_matrix.get_unchecked(in_stride * 7..).as_ptr().cast());

    // we have rows, let's make this happen.
    // Transpose operation borrowed from stb image
    // at https://github.com/nothings/stb/blob/8b5f1f37b5b75829fc72d38e7b5d4bcbf8a26d55/stb_image.h#L2608
    let mut tmp;
    macro_rules! dct_interleave {
        ($a:tt,$b:tt) => {
            tmp = $a;
            $a = _mm_unpacklo_epi16($a, $b);
            $b = _mm_unpackhi_epi16(tmp, $b)
        };
    }

    // 16bit 8x8 transpose_u16 pass 1
    dct_interleave!(row0, row4);
    dct_interleave!(row1, row5);
    dct_interleave!(row2, row6);
    dct_interleave!(row3, row7);

    // transpose_u16 pass 2
    dct_interleave!(row0, row2);
    dct_interleave!(row1, row3);
    dct_interleave!(row4, row6);
    dct_interleave!(row5, row7);

    // transpose_u16 pass 3
    dct_interleave!(row0, row1);
    dct_interleave!(row2, row3);
    dct_interleave!(row4, row5);
    dct_interleave!(row6, row7);

    _mm_storeu_si128(out.get_unchecked_mut(out_stride * 0..).as_mut_ptr().cast(), row0);
    _mm_storeu_si128(out.get_unchecked_mut(out_stride * 1..).as_mut_ptr().cast(), row1);
    _mm_storeu_si128(out.get_unchecked_mut(out_stride * 2..).as_mut_ptr().cast(), row2);
    _mm_storeu_si128(out.get_unchecked_mut(out_stride * 3..).as_mut_ptr().cast(), row3);
    _mm_storeu_si128(out.get_unchecked_mut(out_stride * 4..).as_mut_ptr().cast(), row4);
    _mm_storeu_si128(out.get_unchecked_mut(out_stride * 5..).as_mut_ptr().cast(), row5);
    _mm_storeu_si128(out.get_unchecked_mut(out_stride * 6..).as_mut_ptr().cast(), row6);
    _mm_storeu_si128(out.get_unchecked_mut(out_stride * 7..).as_mut_ptr().cast(), row7);
}

#[target_feature(enable = "sse4.1")]
#[inline]
unsafe fn transpose_8_by_8_u8(
    in_matrix: &[u8], out: &mut [u8], in_stride: usize, out_stride: usize
) {
    // Godbolt :https://godbolt.org/z/axoorxT8o
    // Stack overflow: https://stackoverflow.com/a/42316675

    assert!((7 * out_stride) <= out.len());

    assert!((7 * in_stride) <= in_matrix.len());

    let sv = _mm_set_epi8(15, 7, 14, 6, 13, 5, 12, 4, 11, 3, 10, 2, 9, 1, 8, 0);

    let mut pos = 0;

    // Load data from memory
    // Load 64 bites to ensure we only take 8 values
    let mn_0 = _mm_loadl_epi64(in_matrix.get_unchecked(pos..).as_ptr().cast());
    pos += in_stride;
    let mn_1 = _mm_loadl_epi64(in_matrix.get_unchecked(pos..).as_ptr().cast());
    pos += in_stride;
    let mv_0 = _mm_unpacklo_epi64(mn_0, mn_1);

    let mn_2 = _mm_loadl_epi64(in_matrix.get_unchecked(pos..).as_ptr().cast());
    pos += in_stride;
    let mn_3 = _mm_loadl_epi64(in_matrix.get_unchecked(pos..).as_ptr().cast());
    pos += in_stride;
    let mv_1 = _mm_unpacklo_epi64(mn_2, mn_3);

    let mn_4 = _mm_loadl_epi64(in_matrix.get_unchecked(pos..).as_ptr().cast());
    pos += in_stride;
    let mn_5 = _mm_loadl_epi64(in_matrix.get_unchecked(pos..).as_ptr().cast());
    pos += in_stride;
    let mv_2 = _mm_unpacklo_epi64(mn_4, mn_5);

    let mn_6 = _mm_loadl_epi64(in_matrix.get_unchecked(pos..).as_ptr().cast());
    pos += in_stride;
    let mn_7 = _mm_loadl_epi64(in_matrix.get_unchecked(pos..).as_ptr().cast());
    let mv_3 = _mm_unpacklo_epi64(mn_6, mn_7);

    let ov_0 = _mm_shuffle_epi8(mv_0, sv);
    let ov_1 = _mm_shuffle_epi8(mv_1, sv);
    let ov_2 = _mm_shuffle_epi8(mv_2, sv);
    let ov_3 = _mm_shuffle_epi8(mv_3, sv);

    let iv_0 = _mm_unpacklo_epi16(ov_0, ov_1);
    let iv_1 = _mm_unpackhi_epi16(ov_0, ov_1);
    let iv_2 = _mm_unpacklo_epi16(ov_2, ov_3);
    let iv_3 = _mm_unpackhi_epi16(ov_2, ov_3);

    let av_0 = _mm_unpacklo_epi32(iv_0, iv_2);
    let av_1 = _mm_unpackhi_epi32(iv_0, iv_2);
    let av_2 = _mm_unpacklo_epi32(iv_1, iv_3);
    let av_3 = _mm_unpackhi_epi32(iv_1, iv_3);

    // Now we have av1 having 0-16, av2 - 16-32 etc etc
    // So we want to extract and write only 8 bytes, as that is essentially a matrix
    // transpose_u16 of a 8 by 8 matrix writing to different strides.

    let sv_0 = _mm_unpackhi_epi64(av_0, _mm_setzero_si128());
    let sv_1 = _mm_unpackhi_epi64(av_1, _mm_setzero_si128());
    let sv_2 = _mm_unpackhi_epi64(av_2, _mm_setzero_si128());
    let sv_3 = _mm_unpackhi_epi64(av_3, _mm_setzero_si128());

    pos = 0;
    // Ensure writes are always in bounds
    // Needed to make the below writes unsafe

    _mm_storel_epi64(out.get_unchecked_mut(pos..).as_mut_ptr().cast(), av_0);
    pos += out_stride;

    _mm_storel_epi64(out.get_unchecked_mut(pos..).as_mut_ptr().cast(), sv_0);
    pos += out_stride;

    _mm_storel_epi64(out.get_unchecked_mut(pos..).as_mut_ptr().cast(), av_1);
    pos += out_stride;

    _mm_storel_epi64(out.get_unchecked_mut(pos..).as_mut_ptr().cast(), sv_1);
    pos += out_stride;

    _mm_storel_epi64(out.get_unchecked_mut(pos..).as_mut_ptr().cast(), av_2);
    pos += out_stride;

    _mm_storel_epi64(out.get_unchecked_mut(pos..).as_mut_ptr().cast(), sv_2);
    pos += out_stride;

    _mm_storel_epi64(out.get_unchecked_mut(pos..).as_mut_ptr().cast(), av_3);
    pos += out_stride;

    _mm_storel_epi64(out.get_unchecked_mut(pos..).as_mut_ptr().cast(), sv_3);
}



pub unsafe fn transpose_sse41_u16(
    in_matrix: &[u16], out_matrix: &mut [u16], width: usize, height: usize
) {
    const BLOCK: usize = 8;

    // If the image is smaller than a single SIMD block, just fallback to scalar
    if width < BLOCK || height < BLOCK {
        return crate::transpose::transpose_scalar(in_matrix, out_matrix, width, height);
    }

    let src_w = width;
    let src_h = height;
    let dest_w = height; // Transposed width

    // Calculate the sizes that fit perfectly into 8x8 blocks
    let main_src_w = src_w - (src_w % BLOCK);
    let main_src_h = src_h - (src_h % BLOCK);

    // Split the destination matrix into the main chunk and the bottom fringe
    let (main_dest, bottom_dest) = out_matrix.split_at_mut(main_src_w * dest_w);

    // Process the main matrix in parallel, 8 destination rows at a time
    main_dest
        .chunks_mut(BLOCK * dest_w)
        .enumerate()
        .for_each(|(band_idx, dest_band)| {
            let dest_y_start = band_idx * BLOCK; // Maps to src_x

            // 1. Process 8x8 SIMD blocks across this band
            for dest_x in (0..main_src_h).step_by(BLOCK) {
                let src_x = dest_y_start;
                let src_y = dest_x;

                let in_offset = src_y * src_w + src_x;
                let out_offset = dest_x;

                unsafe {
                    transpose_8_by_8_u16(
                        &in_matrix[in_offset..],
                        &mut dest_band[out_offset..],
                        src_w,
                        dest_w,
                    );
                }
            }

            // 2. Scalar fallback for the right fringe of THIS specific band
            for dest_x in main_src_h..src_h {
                let src_y = dest_x;
                for local_y in 0..BLOCK {
                    let dest_y_global = dest_y_start + local_y;
                    let src_x = dest_y_global;
                    dest_band[local_y * dest_w + dest_x] = in_matrix[src_y * src_w + src_x];
                }
            }
        });

    // Process the bottom fringe of the destination matrix sequentially
    let start_dest_y = main_src_w;
    for local_y in 0..(src_w % BLOCK) {
        let dest_y = start_dest_y + local_y;
        let src_x = dest_y;
        for dest_x in 0..src_h {
            let src_y = dest_x;
            bottom_dest[local_y * dest_w + dest_x] = in_matrix[src_y * src_w + src_x];
        }
    }
}


pub unsafe fn transpose_sse41_u8(
    in_matrix: &[u8], out_matrix: &mut [u8], width: usize, height: usize
) {
    const BLOCK: usize = 8;

    if width < BLOCK || height < BLOCK {
        return crate::transpose::transpose_scalar(in_matrix, out_matrix, width, height);
    }

    let src_w = width;
    let src_h = height;
    let dest_w = height;

    let main_src_w = src_w - (src_w % BLOCK);
    let main_src_h = src_h - (src_h % BLOCK);

    let (main_dest, bottom_dest) = out_matrix.split_at_mut(main_src_w * dest_w);

    main_dest
        .chunks_mut(BLOCK * dest_w)
        .enumerate()
        .for_each(|(band_idx, dest_band)| {
            let dest_y_start = band_idx * BLOCK;

            for dest_x in (0..main_src_h).step_by(BLOCK) {
                let src_x = dest_y_start;
                let src_y = dest_x;
                let in_offset = src_y * src_w + src_x;
                let out_offset = dest_x;

                unsafe {
                    transpose_8_by_8_u8(
                        &in_matrix[in_offset..],
                        &mut dest_band[out_offset..],
                        src_w,
                        dest_w,
                    );
                }
            }

            for dest_x in main_src_h..src_h {
                let src_y = dest_x;
                for local_y in 0..BLOCK {
                    let dest_y_global = dest_y_start + local_y;
                    let src_x = dest_y_global;
                    dest_band[local_y * dest_w + dest_x] = in_matrix[src_y * src_w + src_x];
                }
            }
        });

    let start_dest_y = main_src_w;
    for local_y in 0..(src_w % BLOCK) {
        let dest_y = start_dest_y + local_y;
        let src_x = dest_y;
        for dest_x in 0..src_h {
            let src_y = dest_x;
            bottom_dest[local_y * dest_w + dest_x] = in_matrix[src_y * src_w + src_x];
        }
    }
}


pub unsafe fn transpose_sse_float(
    in_matrix: &[f32], out_matrix: &mut [f32], width: usize, height: usize
) {
    // Note: F32 uses a 4x4 SIMD block instead of 8x8
    const BLOCK: usize = 4;

    if width < BLOCK || height < BLOCK {
        return crate::transpose::transpose_scalar(in_matrix, out_matrix, width, height);
    }

    let src_w = width;
    let src_h = height;
    let dest_w = height;

    let main_src_w = src_w - (src_w % BLOCK);
    let main_src_h = src_h - (src_h % BLOCK);

    let (main_dest, bottom_dest) = out_matrix.split_at_mut(main_src_w * dest_w);

    main_dest
        .chunks_mut(BLOCK * dest_w)
        .enumerate()
        .for_each(|(band_idx, dest_band)| {
            let dest_y_start = band_idx * BLOCK;

            for dest_x in (0..main_src_h).step_by(BLOCK) {
                let src_x = dest_y_start;
                let src_y = dest_x;
                let in_offset = src_y * src_w + src_x;
                let out_offset = dest_x;

                unsafe {
                    transpose_sse_float_4x4_inner(
                        &in_matrix[in_offset..],
                        &mut dest_band[out_offset..],
                        src_w,
                        dest_w,
                    );
                }
            }

            for dest_x in main_src_h..src_h {
                let src_y = dest_x;
                for local_y in 0..BLOCK {
                    let dest_y_global = dest_y_start + local_y;
                    let src_x = dest_y_global;
                    dest_band[local_y * dest_w + dest_x] = in_matrix[src_y * src_w + src_x];
                }
            }
        });

    let start_dest_y = main_src_w;
    for local_y in 0..(src_w % BLOCK) {
        let dest_y = start_dest_y + local_y;
        let src_x = dest_y;
        for dest_x in 0..src_h {
            let src_y = dest_x;
            bottom_dest[local_y * dest_w + dest_x] = in_matrix[src_y * src_w + src_x];
        }
    }
}

#[target_feature(enable = "sse4.1")]
unsafe fn transpose_sse_float_4x4_inner(
    in_matrix: &[f32], out: &mut [f32], in_stride: usize, out_stride: usize
) {
    assert!((3 * out_stride) <= out.len());

    assert!((3 * in_stride) <= in_matrix.len());

    let mut row0 = _mm_loadu_ps(in_matrix.as_ptr().cast());
    let mut row1 = _mm_loadu_ps(in_matrix.get_unchecked(in_stride..).as_ptr().cast());
    let mut row2 = _mm_loadu_ps(in_matrix.get_unchecked(in_stride * 2..).as_ptr().cast());
    let mut row3 = _mm_loadu_ps(in_matrix.get_unchecked(in_stride * 3..).as_ptr().cast());

    _MM_TRANSPOSE4_PS(&mut row0, &mut row1, &mut row2, &mut row3);

    _mm_storeu_ps(out.as_mut_ptr().cast(), row0);
    _mm_storeu_ps(
        out.get_unchecked_mut(out_stride..).as_mut_ptr().cast(),
        row1
    );
    _mm_storeu_ps(
        out.get_unchecked_mut(out_stride * 2..).as_mut_ptr().cast(),
        row2
    );
    _mm_storeu_ps(
        out.get_unchecked_mut(out_stride * 3..).as_mut_ptr().cast(),
        row3
    );
}


#[cfg(test)]
#[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
#[cfg(feature = "sse41")]
mod transpose_equivalence_tests {
    use crate::prelude::*;
    use super::*;
    use crate::transpose::transpose_scalar;

    /// A robust selection of sizes to test SIMD block boundaries and fringes
    fn test_dimensions() -> Vec<(usize, usize)> {
        vec![
            (1, 1),       // Tiny (bypasses SIMD)
            (3, 5),       // Smaller than an 8x8 or 4x4 block
            (4, 4),       // Exact match for f32 SIMD block
            (8, 8),       // Exact match for u8/u16 SIMD block
            (16, 16),     // Perfect multiple of blocks
            (9, 7),       // Awkward fringe
            (15, 17),     // Awkward fringe > block size
            (31, 33),     // Larger uneven boundaries
            (128, 128),   // Decent cache-sized chunk
        ]
    }

    #[test]
    fn test_transpose_u8_equivalence() {
        if !x86_feature!("sse4.1") {
            return; // Skip if the runner doesn't support the instruction set
        }

        for (width, height) in test_dimensions() {
            let len = width * height;
            // Generate predictable sequential data
            let input: Vec<u8> = (0..len).map(|i| (i % 255) as u8).collect();

            let mut scalar_out = vec![0u8; len];
            let mut simd_out = vec![0u8; len];

            transpose_scalar(&input, &mut scalar_out, width, height);
            unsafe {
                transpose_sse41_u8(&input, &mut simd_out, width, height);
            }

            assert_eq!(
                scalar_out, simd_out,
                "u8 Transpose mismatch at width={} height={}",
                width, height
            );
        }
    }

    #[test]
    fn test_transpose_u16_equivalence() {
        if !x86_feature!("sse4.1") {
            return;
        }

        for (width, height) in test_dimensions() {
            let len = width * height;
            let input: Vec<u16> = (0..len).map(|i| (i % 65535) as u16).collect();

            let mut scalar_out = vec![0u16; len];
            let mut simd_out = vec![0u16; len];

            transpose_scalar(&input, &mut scalar_out, width, height);
            unsafe {
                transpose_sse41_u16(&input, &mut simd_out, width, height);
            }

            assert_eq!(
                scalar_out, simd_out,
                "u16 Transpose mismatch at width={} height={}",
                width, height
            );
        }
    }

    #[test]
    fn test_transpose_f32_equivalence() {
        if !x86_feature!("sse4.1") {
            return;
        }

        for (width, height) in test_dimensions() {
            let len = width * height;
            let input: Vec<f32> = (0..len).map(|i| i as f32).collect();

            let mut scalar_out = vec![0.0f32; len];
            let mut simd_out = vec![0.0f32; len];

            transpose_scalar(&input, &mut scalar_out, width, height);
            unsafe {
                transpose_sse_float(&input, &mut simd_out, width, height);
            }

            // Since transposition only moves data and performs no math,
            // exact equality (==) is completely safe here despite using f32.
            assert_eq!(
                scalar_out, simd_out,
                "f32 Transpose mismatch at width={} height={}",
                width, height
            );
        }
    }
}