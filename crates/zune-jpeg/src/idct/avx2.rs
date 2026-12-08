/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

#![cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
//! AVX optimised IDCT.
//!
//! Okay not thaat optimised.
//!
//!
//! # The implementation
//! The implementation is neatly broken down into two operations.
//!
//! 1. Test for zeroes
//! > There is a shortcut method for idct  where when all AC values are zero, we can get the answer really quickly.
//!  by scaling the 1/8th of the DCT coefficient of the block to the whole block and level shifting.
//!
//! 2. If above fails, we proceed to carry out IDCT as a two pass one dimensional algorithm.
//! IT does two whole scans where it carries out IDCT on all items
//! After each successive scan, data is transposed in register(thank you x86 SIMD powers). and the second
//! pass is carried out.
//!
//! The code is not super optimized, it produces bit identical results with scalar code hence it's
//! `mm256_add_epi16`
//! and it also has the advantage of making this implementation easy to maintain.

#![cfg(feature = "x86")]
#![allow(dead_code)]

#[cfg(all(target_arch = "x86", target_feature = "sse2"))]
use core::arch::x86::*;
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
use core::arch::x86_64::*;

use super::{CONST_BITS, OUTPUT_SHIFT, PASS1_ROUND, PASS1_SHIFT, SCALE_BITS};
use crate::unsafe_utils::{transpose, YmmRegister};

// Pack i32 to i16's,
// clamp them to be between 0-255
// Undo shuffling
// Store back to array
macro_rules! permute_store {
    ($x:tt,$y:tt,$index:tt,$out:tt,$stride:tt) => {
        let a = _mm256_packs_epi32($x, $y);

        // Clamp the values after packing, we can clamp more values at once
        let b = clamp_avx(a);
        // /Undo shuffling
        let c = _mm256_permute4x64_epi64(b, shuffle(3, 1, 2, 0));

        // store first vector
        _mm_storeu_si128(
            ($out)
                .get_mut($index..$index + 8)
                .unwrap()
                .as_mut_ptr()
                .cast(),
            _mm256_extractf128_si256::<0>(c),
        );
        $index += $stride;
        // second vector
        _mm_storeu_si128(
            ($out)
                .get_mut($index..$index + 8)
                .unwrap()
                .as_mut_ptr()
                .cast(),
            _mm256_extractf128_si256::<1>(c),
        );
        $index += $stride;
    };
}

#[inline(always)]
fn check_output_bounds(out_len: usize, stride: usize) {
    assert!(
        stride >= 8
            && stride
                .checked_mul(7)
                .is_some_and(|n| n <= out_len.saturating_sub(8))
    );
}

#[inline(always)]
const fn pack_i16x2(a: i16, b: i16) -> i32 {
    let a_b = a.to_ne_bytes();
    let b_b = b.to_ne_bytes();
    i32::from_ne_bytes([a_b[0], a_b[1], b_b[0], b_b[1]])
}

#[inline(always)]
unsafe fn zip_pair_s16(a: __m128i, b: __m128i) -> __m256i {
    let lo = _mm_unpacklo_epi16(a, b);
    let hi = _mm_unpackhi_epi16(a, b);
    _mm256_set_m128i(hi, lo)
}

#[inline(always)]
unsafe fn narrow_i32x8_to_i16x8(v: __m256i) -> __m128i {
    _mm_packs_epi32(_mm256_castsi256_si128(v), _mm256_extracti128_si256::<1>(v))
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
unsafe fn store_8x8_clamped_avx2(
    q0: __m256i, q1: __m256i, q2: __m256i, q3: __m256i, q4: __m256i, q5: __m256i, q6: __m256i,
    q7: __m256i, out_ptr: *mut i16, stride: usize
) {
    let a01 = _mm256_packs_epi32(q0, q1);
    let a23 = _mm256_packs_epi32(q2, q3);
    let a45 = _mm256_packs_epi32(q4, q5);
    let a67 = _mm256_packs_epi32(q6, q7);

    let u0123 = _mm256_packus_epi16(a01, a23);
    let u4567 = _mm256_packus_epi16(a45, a67);

    let mask_4x4 = _mm256_setr_epi8(
        0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15, 0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10,
        14, 3, 7, 11, 15
    );
    let t0123 = _mm256_shuffle_epi8(u0123, mask_4x4);
    let t4567 = _mm256_shuffle_epi8(u4567, mask_4x4);

    let r01_45 = _mm256_unpacklo_epi32(t0123, t4567);
    let r23_67 = _mm256_unpackhi_epi32(t0123, t4567);

    let r01 = _mm256_castsi256_si128(r01_45);
    let r23 = _mm256_castsi256_si128(r23_67);
    let r45 = _mm256_extracti128_si256::<1>(r01_45);
    let r67 = _mm256_extracti128_si256::<1>(r23_67);

    _mm_storeu_si128(out_ptr.cast(), _mm_cvtepu8_epi16(r01));
    _mm_storeu_si128(
        out_ptr.add(stride).cast(),
        _mm_cvtepu8_epi16(_mm_srli_si128::<8>(r01))
    );
    _mm_storeu_si128(out_ptr.add(2 * stride).cast(), _mm_cvtepu8_epi16(r23));
    _mm_storeu_si128(
        out_ptr.add(3 * stride).cast(),
        _mm_cvtepu8_epi16(_mm_srli_si128::<8>(r23))
    );
    _mm_storeu_si128(out_ptr.add(4 * stride).cast(), _mm_cvtepu8_epi16(r45));
    _mm_storeu_si128(
        out_ptr.add(5 * stride).cast(),
        _mm_cvtepu8_epi16(_mm_srli_si128::<8>(r45))
    );
    _mm_storeu_si128(out_ptr.add(6 * stride).cast(), _mm_cvtepu8_epi16(r67));
    _mm_storeu_si128(
        out_ptr.add(7 * stride).cast(),
        _mm_cvtepu8_epi16(_mm_srli_si128::<8>(r67))
    );
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
unsafe fn idct_1d_8x8_avx2<const SHIFT: i32>(
    r0: __m128i, r1: __m128i, r2: __m128i, r3: __m128i, r4: __m128i, r5: __m128i, r6: __m128i,
    r7: __m128i, v_round: __m256i
) -> [__m256i; 8] {
    let r0_r4 = zip_pair_s16(r0, r4);
    let r2_r6 = zip_pair_s16(r2, r6);
    let r1_r3 = zip_pair_s16(r1, r3);
    let r5_r7 = zip_pair_s16(r5, r7);

    let t0 = _mm256_add_epi32(
        _mm256_madd_epi16(r0_r4, _mm256_set1_epi32(pack_i16x2(8192, 8192))),
        v_round
    );
    let t1 = _mm256_add_epi32(
        _mm256_madd_epi16(r0_r4, _mm256_set1_epi32(pack_i16x2(8192, -8192))),
        v_round
    );
    let t2 = _mm256_madd_epi16(r2_r6, _mm256_set1_epi32(pack_i16x2(4433, -10704)));
    let t3 = _mm256_madd_epi16(r2_r6, _mm256_set1_epi32(pack_i16x2(10703, 4433)));

    let x0 = _mm256_add_epi32(t0, t3);
    let x3 = _mm256_sub_epi32(t0, t3);
    let x1 = _mm256_add_epi32(t1, t2);
    let x2 = _mm256_sub_epi32(t1, t2);

    let o0 = _mm256_add_epi32(
        _mm256_madd_epi16(r1_r3, _mm256_set1_epi32(pack_i16x2(2260, -6436))),
        _mm256_madd_epi16(r5_r7, _mm256_set1_epi32(pack_i16x2(9633, -11363)))
    );
    let o1 = _mm256_add_epi32(
        _mm256_madd_epi16(r1_r3, _mm256_set1_epi32(pack_i16x2(6437, -11362))),
        _mm256_madd_epi16(r5_r7, _mm256_set1_epi32(pack_i16x2(2261, 9633)))
    );
    let o2 = _mm256_add_epi32(
        _mm256_madd_epi16(r1_r3, _mm256_set1_epi32(pack_i16x2(9633, -2259))),
        _mm256_madd_epi16(r5_r7, _mm256_set1_epi32(pack_i16x2(-11362, -6436)))
    );
    let o3 = _mm256_add_epi32(
        _mm256_madd_epi16(r1_r3, _mm256_set1_epi32(pack_i16x2(11363, 9633))),
        _mm256_madd_epi16(r5_r7, _mm256_set1_epi32(pack_i16x2(6437, 2260)))
    );

    [
        _mm256_srai_epi32::<SHIFT>(_mm256_add_epi32(x0, o3)),
        _mm256_srai_epi32::<SHIFT>(_mm256_add_epi32(x1, o2)),
        _mm256_srai_epi32::<SHIFT>(_mm256_add_epi32(x2, o1)),
        _mm256_srai_epi32::<SHIFT>(_mm256_add_epi32(x3, o0)),
        _mm256_srai_epi32::<SHIFT>(_mm256_sub_epi32(x3, o0)),
        _mm256_srai_epi32::<SHIFT>(_mm256_sub_epi32(x2, o1)),
        _mm256_srai_epi32::<SHIFT>(_mm256_sub_epi32(x1, o2)),
        _mm256_srai_epi32::<SHIFT>(_mm256_sub_epi32(x0, o3))
    ]
}

#[target_feature(enable = "avx2")]
#[allow(clippy::cast_possible_truncation)]
pub unsafe fn idct_avx2_1x1(in_vector: &mut [i32; 64], out_vector: &mut [i16], stride: usize) {
    check_output_bounds(out_vector.len(), stride);
    let coeff = ((in_vector[0] + 4 + 1024) >> 3).clamp(0, 255) as i16;
    let idct_value = _mm_set1_epi16(coeff);
    let ptr = out_vector.as_mut_ptr();
    _mm_storeu_si128(ptr.cast(), idct_value);
    _mm_storeu_si128(ptr.add(stride).cast(), idct_value);
    _mm_storeu_si128(ptr.add(2 * stride).cast(), idct_value);
    _mm_storeu_si128(ptr.add(3 * stride).cast(), idct_value);
    _mm_storeu_si128(ptr.add(4 * stride).cast(), idct_value);
    _mm_storeu_si128(ptr.add(5 * stride).cast(), idct_value);
    _mm_storeu_si128(ptr.add(6 * stride).cast(), idct_value);
    _mm_storeu_si128(ptr.add(7 * stride).cast(), idct_value);
}

/// AVX2 8x8 IDCT when the caller already knows AC coefficients are non-zero.
#[target_feature(enable = "avx2")]
#[allow(clippy::too_many_lines, clippy::similar_names)]
pub unsafe fn idct_avx2_nonzero(in_vector: &mut [i32; 64], out_vector: &mut [i16], stride: usize) {
    let rw0 = _mm256_loadu_si256(in_vector[0..].as_ptr().cast());
    let rw1 = _mm256_loadu_si256(in_vector[8..].as_ptr().cast());
    let rw2 = _mm256_loadu_si256(in_vector[16..].as_ptr().cast());
    let rw3 = _mm256_loadu_si256(in_vector[24..].as_ptr().cast());
    let rw4 = _mm256_loadu_si256(in_vector[32..].as_ptr().cast());
    let rw5 = _mm256_loadu_si256(in_vector[40..].as_ptr().cast());
    let rw6 = _mm256_loadu_si256(in_vector[48..].as_ptr().cast());
    let rw7 = _mm256_loadu_si256(in_vector[56..].as_ptr().cast());

    idct_avx2_loaded(rw0, rw1, rw2, rw3, rw4, rw5, rw6, rw7, in_vector[0], out_vector, stride);
}

#[inline(always)]
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::cast_sign_loss
)]
unsafe fn idct_avx2_loaded(
    rw0: __m256i, rw1: __m256i, rw2: __m256i, rw3: __m256i, rw4: __m256i, rw5: __m256i,
    rw6: __m256i, rw7: __m256i, dc: i32, out_vector: &mut [i16], stride: usize
) {
    // Fast 16-bit vpmaddwd path when |DC| <= 4095 and |AC| <= 511.
    // Guarantees all inputs and Pass-1 outputs fit losslessly in i16 and Pass-2 fits in i32.
    let fits_dc = (dc.wrapping_add(4096) as u32) < 8192;
    if fits_dc {
        let ac_bias = _mm256_set1_epi32(512);
        let mask_ac0 = _mm256_setr_epi32(0, -1, -1, -1, -1, -1, -1, -1);
        let r0_ac = _mm256_and_si256(rw0, mask_ac0);
        let ac_or = _mm256_or_si256(
            _mm256_or_si256(
                _mm256_or_si256(_mm256_add_epi32(r0_ac, ac_bias), _mm256_add_epi32(rw1, ac_bias)),
                _mm256_or_si256(_mm256_add_epi32(rw2, ac_bias), _mm256_add_epi32(rw3, ac_bias))
            ),
            _mm256_or_si256(
                _mm256_or_si256(_mm256_add_epi32(rw4, ac_bias), _mm256_add_epi32(rw5, ac_bias)),
                _mm256_or_si256(_mm256_add_epi32(rw6, ac_bias), _mm256_add_epi32(rw7, ac_bias))
            )
        );
        if _mm256_testz_si256(ac_or, _mm256_set1_epi32(!1023)) != 0 {
            check_output_bounds(out_vector.len(), stride);
            let r0 = narrow_i32x8_to_i16x8(rw0);
            let r1 = narrow_i32x8_to_i16x8(rw1);
            let r2 = narrow_i32x8_to_i16x8(rw2);
            let r3 = narrow_i32x8_to_i16x8(rw3);
            let r4 = narrow_i32x8_to_i16x8(rw4);
            let r5 = narrow_i32x8_to_i16x8(rw5);
            let r6 = narrow_i32x8_to_i16x8(rw6);
            let r7 = narrow_i32x8_to_i16x8(rw7);

            let p = idct_1d_8x8_avx2::<PASS1_SHIFT>(
                r0,
                r1,
                r2,
                r3,
                r4,
                r5,
                r6,
                r7,
                _mm256_set1_epi32(PASS1_ROUND)
            );
            let p0 = narrow_i32x8_to_i16x8(p[0]);
            let p1 = narrow_i32x8_to_i16x8(p[1]);
            let p2 = narrow_i32x8_to_i16x8(p[2]);
            let p3 = narrow_i32x8_to_i16x8(p[3]);
            let p4 = narrow_i32x8_to_i16x8(p[4]);
            let p5 = narrow_i32x8_to_i16x8(p[5]);
            let p6 = narrow_i32x8_to_i16x8(p[6]);
            let p7 = narrow_i32x8_to_i16x8(p[7]);

            // 8x8 i16 transpose
            let t0 = _mm_unpacklo_epi16(p0, p1);
            let t1 = _mm_unpackhi_epi16(p0, p1);
            let t2 = _mm_unpacklo_epi16(p2, p3);
            let t3 = _mm_unpackhi_epi16(p2, p3);
            let t4 = _mm_unpacklo_epi16(p4, p5);
            let t5 = _mm_unpackhi_epi16(p4, p5);
            let t6 = _mm_unpacklo_epi16(p6, p7);
            let t7 = _mm_unpackhi_epi16(p6, p7);

            let s0 = _mm_unpacklo_epi32(t0, t2);
            let s1 = _mm_unpackhi_epi32(t0, t2);
            let s2 = _mm_unpacklo_epi32(t1, t3);
            let s3 = _mm_unpackhi_epi32(t1, t3);
            let s4 = _mm_unpacklo_epi32(t4, t6);
            let s5 = _mm_unpackhi_epi32(t4, t6);
            let s6 = _mm_unpacklo_epi32(t5, t7);
            let s7 = _mm_unpackhi_epi32(t5, t7);

            let c0 = _mm_unpacklo_epi64(s0, s4);
            let c1 = _mm_unpackhi_epi64(s0, s4);
            let c2 = _mm_unpacklo_epi64(s1, s5);
            let c3 = _mm_unpackhi_epi64(s1, s5);
            let c4 = _mm_unpacklo_epi64(s2, s6);
            let c5 = _mm_unpackhi_epi64(s2, s6);
            let c6 = _mm_unpacklo_epi64(s3, s7);
            let c7 = _mm_unpackhi_epi64(s3, s7);

            let q = idct_1d_8x8_avx2::<OUTPUT_SHIFT>(
                c0,
                c1,
                c2,
                c3,
                c4,
                c5,
                c6,
                c7,
                _mm256_set1_epi32(SCALE_BITS)
            );
            store_8x8_clamped_avx2(
                q[0],
                q[1],
                q[2],
                q[3],
                q[4],
                q[5],
                q[6],
                q[7],
                out_vector.as_mut_ptr(),
                stride
            );
            return;
        }
    }

    idct_avx2_i32_fallback(rw0, rw1, rw2, rw3, rw4, rw5, rw6, rw7, out_vector, stride);
}

#[cold]
#[target_feature(enable = "avx2")]
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::similar_names,
    clippy::op_ref,
    unused_assignments,
    clippy::zero_prefixed_literal
)]
unsafe fn idct_avx2_i32_fallback(
    rw0: __m256i, rw1: __m256i, rw2: __m256i, rw3: __m256i, rw4: __m256i, rw5: __m256i,
    rw6: __m256i, rw7: __m256i, out_vector: &mut [i16], stride: usize
) {
    let mut pos = 0;

    let mut row0 = YmmRegister { mm256: rw0 };
    let mut row1 = YmmRegister { mm256: rw1 };
    let mut row2 = YmmRegister { mm256: rw2 };
    let mut row3 = YmmRegister { mm256: rw3 };

    let mut row4 = YmmRegister { mm256: rw4 };
    let mut row5 = YmmRegister { mm256: rw5 };
    let mut row6 = YmmRegister { mm256: rw6 };
    let mut row7 = YmmRegister { mm256: rw7 };

    macro_rules! dct_pass {
        ($SCALE_BITS:tt,$scale:tt) => {
            // even part
            let p1 = (row2 + row6) * 4433;

            let mut t2 = p1 + row6 * -15137;
            let mut t3 = p1 + row2 * 6270;

            let mut t0 = YmmRegister {
                mm256: _mm256_slli_epi32((row0 + row4).mm256, CONST_BITS),
            };
            let mut t1 = YmmRegister {
                mm256: _mm256_slli_epi32((row0 - row4).mm256, CONST_BITS),
            };

            let x0 = t0 + t3 + $SCALE_BITS;
            let x3 = t0 - t3 + $SCALE_BITS;
            let x1 = t1 + t2 + $SCALE_BITS;
            let x2 = t1 - t2 + $SCALE_BITS;

            let p3 = row7 + row3;
            let p4 = row5 + row1;
            let p1 = row7 + row1;
            let p2 = row5 + row3;
            let p5 = (p3 + p4) * 9633;

            t0 = row7 * 2446;
            t1 = row5 * 16819;
            t2 = row3 * 25172;
            t3 = row1 * 12299;

            let p1 = p5 + p1 * -7373;
            let p2 = p5 + (p2 * -20995);
            let p3 = p3 * -16069;
            let p4 = p4 * -3196;

            t3 += p1 + p4;
            t2 += p2 + p3;
            t1 += p2 + p4;
            t0 += p1 + p3;

            row0.mm256 = _mm256_srai_epi32((x0 + t3).mm256, $scale);
            row1.mm256 = _mm256_srai_epi32((x1 + t2).mm256, $scale);
            row2.mm256 = _mm256_srai_epi32((x2 + t1).mm256, $scale);
            row3.mm256 = _mm256_srai_epi32((x3 + t0).mm256, $scale);

            row4.mm256 = _mm256_srai_epi32((x3 - t0).mm256, $scale);
            row5.mm256 = _mm256_srai_epi32((x2 - t1).mm256, $scale);
            row6.mm256 = _mm256_srai_epi32((x1 - t2).mm256, $scale);
            row7.mm256 = _mm256_srai_epi32((x0 - t3).mm256, $scale);
        };
    }

    // Process rows
    dct_pass!(PASS1_ROUND, PASS1_SHIFT);
    transpose(
        &mut row0, &mut row1, &mut row2, &mut row3, &mut row4, &mut row5, &mut row6, &mut row7,
    );

    // process columns
    dct_pass!(SCALE_BITS, OUTPUT_SHIFT);
    transpose(
        &mut row0, &mut row1, &mut row2, &mut row3, &mut row4, &mut row5, &mut row6, &mut row7,
    );
    // Pack and write the values back to the array
    permute_store!((row0.mm256), (row1.mm256), pos, out_vector, stride);
    permute_store!((row2.mm256), (row3.mm256), pos, out_vector, stride);
    permute_store!((row4.mm256), (row5.mm256), pos, out_vector, stride);
    permute_store!((row6.mm256), (row7.mm256), pos, out_vector, stride);
}

#[target_feature(enable = "avx2")]
#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::similar_names,
    clippy::op_ref,
    unused_assignments,
    clippy::zero_prefixed_literal
)]
pub unsafe fn idct_avx2(in_vector: &mut [i32; 64], out_vector: &mut [i16], stride: usize) {
    let rw0 = _mm256_loadu_si256(in_vector[00..].as_ptr().cast());
    let rw1 = _mm256_loadu_si256(in_vector[08..].as_ptr().cast());
    let rw2 = _mm256_loadu_si256(in_vector[16..].as_ptr().cast());
    let rw3 = _mm256_loadu_si256(in_vector[24..].as_ptr().cast());
    let rw4 = _mm256_loadu_si256(in_vector[32..].as_ptr().cast());
    let rw5 = _mm256_loadu_si256(in_vector[40..].as_ptr().cast());
    let rw6 = _mm256_loadu_si256(in_vector[48..].as_ptr().cast());
    let rw7 = _mm256_loadu_si256(in_vector[56..].as_ptr().cast());

    let mask_ac0 = _mm256_setr_epi32(0, -1, -1, -1, -1, -1, -1, -1);
    let r0_ac = _mm256_and_si256(rw0, mask_ac0);
    let bitmap = _mm256_or_si256(
        _mm256_or_si256(_mm256_or_si256(r0_ac, rw1), _mm256_or_si256(rw2, rw3)),
        _mm256_or_si256(_mm256_or_si256(rw4, rw5), _mm256_or_si256(rw6, rw7))
    );

    if _mm256_testz_si256(bitmap, bitmap) == 1 {
        idct_avx2_1x1(in_vector, out_vector, stride);
        return;
    }

    idct_avx2_loaded(rw0, rw1, rw2, rw3, rw4, rw5, rw6, rw7, in_vector[0], out_vector, stride);
}

#[target_feature(enable = "avx2")]
#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::similar_names,
    clippy::op_ref,
    unused_assignments,
    clippy::zero_prefixed_literal
)]
pub unsafe fn idct_avx2_4x4(in_vector: &mut [i32; 64], out_vector: &mut [i16], stride: usize) {
    let v0 = _mm_loadu_si128(in_vector[0..].as_ptr().cast());
    let v1 = _mm_loadu_si128(in_vector[8..].as_ptr().cast());
    let v2 = _mm_loadu_si128(in_vector[16..].as_ptr().cast());
    let v3 = _mm_loadu_si128(in_vector[24..].as_ptr().cast());

    // Fast 16-bit vpmaddwd path when |r0| <= 4095 and |r1..r3| <= 1023.
    let ac_bias = _mm_set1_epi32(1024);
    let ac_or = _mm_or_si128(
        _mm_or_si128(_mm_add_epi32(v1, ac_bias), _mm_add_epi32(v2, ac_bias)),
        _mm_add_epi32(v3, ac_bias)
    );
    let r0_shifted = _mm_srli_epi32::<2>(_mm_add_epi32(v0, _mm_set1_epi32(4096)));
    let range_chk = _mm_or_si128(ac_or, r0_shifted);
    if _mm_testz_si128(range_chk, _mm_set1_epi32(!2047)) != 0 {
        check_output_bounds(out_vector.len(), stride);
        let zero = _mm_setzero_si128();
        let r1 = _mm_packs_epi32(v1, zero);
        let r2 = _mm_packs_epi32(v2, zero);
        let r3 = _mm_packs_epi32(v3, zero);

        // Pass 1: 128-bit over the 4 non-zero columns
        let t0 = _mm_add_epi32(_mm_slli_epi32::<CONST_BITS>(v0), _mm_set1_epi32(PASS1_ROUND));
        let r2_z = _mm_unpacklo_epi16(r2, zero);
        let t2 = _mm_madd_epi16(r2_z, _mm_set1_epi32(pack_i16x2(4433, 0)));
        let t3 = _mm_madd_epi16(r2_z, _mm_set1_epi32(pack_i16x2(10703, 0)));

        let x0 = _mm_add_epi32(t0, t3);
        let x3 = _mm_sub_epi32(t0, t3);
        let x1 = _mm_add_epi32(t0, t2);
        let x2 = _mm_sub_epi32(t0, t2);

        let r1_r3 = _mm_unpacklo_epi16(r1, r3);
        let o0 = _mm_madd_epi16(r1_r3, _mm_set1_epi32(pack_i16x2(2260, -6436)));
        let o1 = _mm_madd_epi16(r1_r3, _mm_set1_epi32(pack_i16x2(6437, -11362)));
        let o2 = _mm_madd_epi16(r1_r3, _mm_set1_epi32(pack_i16x2(9633, -2259)));
        let o3 = _mm_madd_epi16(r1_r3, _mm_set1_epi32(pack_i16x2(11363, 9633)));

        let p0 = _mm_srai_epi32::<PASS1_SHIFT>(_mm_add_epi32(x0, o3));
        let p1 = _mm_srai_epi32::<PASS1_SHIFT>(_mm_add_epi32(x1, o2));
        let p2 = _mm_srai_epi32::<PASS1_SHIFT>(_mm_add_epi32(x2, o1));
        let p3 = _mm_srai_epi32::<PASS1_SHIFT>(_mm_add_epi32(x3, o0));
        let p4 = _mm_srai_epi32::<PASS1_SHIFT>(_mm_sub_epi32(x3, o0));
        let p5 = _mm_srai_epi32::<PASS1_SHIFT>(_mm_sub_epi32(x2, o1));
        let p6 = _mm_srai_epi32::<PASS1_SHIFT>(_mm_sub_epi32(x1, o2));
        let p7 = _mm_srai_epi32::<PASS1_SHIFT>(_mm_sub_epi32(x0, o3));

        // 8x4 i16 transpose into c0..c3 (each holding 8 spatial rows)
        let p01 = _mm_packs_epi32(p0, p1);
        let p23 = _mm_packs_epi32(p2, p3);
        let p45 = _mm_packs_epi32(p4, p5);
        let p67 = _mm_packs_epi32(p6, p7);

        let t01 = _mm_unpacklo_epi16(p01, _mm_srli_si128::<8>(p01));
        let t23 = _mm_unpacklo_epi16(p23, _mm_srli_si128::<8>(p23));
        let t45 = _mm_unpacklo_epi16(p45, _mm_srli_si128::<8>(p45));
        let t67 = _mm_unpacklo_epi16(p67, _mm_srli_si128::<8>(p67));

        let s0 = _mm_unpacklo_epi32(t01, t23);
        let s1 = _mm_unpackhi_epi32(t01, t23);
        let s4 = _mm_unpacklo_epi32(t45, t67);
        let s5 = _mm_unpackhi_epi32(t45, t67);

        let c0 = _mm_unpacklo_epi64(s0, s4);
        let c1 = _mm_unpackhi_epi64(s0, s4);
        let c2 = _mm_unpacklo_epi64(s1, s5);
        let c3 = _mm_unpackhi_epi64(s1, s5);

        // Pass 2: 256-bit sparse (c4..c7 == 0) across all 8 rows
        let c0_32 = _mm256_cvtepi16_epi32(c0);
        let t0 = _mm256_add_epi32(
            _mm256_slli_epi32::<CONST_BITS>(c0_32),
            _mm256_set1_epi32(SCALE_BITS)
        );
        let c2_z = zip_pair_s16(c2, zero);
        let t2 = _mm256_madd_epi16(c2_z, _mm256_set1_epi32(pack_i16x2(4433, 0)));
        let t3 = _mm256_madd_epi16(c2_z, _mm256_set1_epi32(pack_i16x2(10703, 0)));

        let x0 = _mm256_add_epi32(t0, t3);
        let x3 = _mm256_sub_epi32(t0, t3);
        let x1 = _mm256_add_epi32(t0, t2);
        let x2 = _mm256_sub_epi32(t0, t2);

        let c1_c3 = zip_pair_s16(c1, c3);
        let o0 = _mm256_madd_epi16(c1_c3, _mm256_set1_epi32(pack_i16x2(2260, -6436)));
        let o1 = _mm256_madd_epi16(c1_c3, _mm256_set1_epi32(pack_i16x2(6437, -11362)));
        let o2 = _mm256_madd_epi16(c1_c3, _mm256_set1_epi32(pack_i16x2(9633, -2259)));
        let o3 = _mm256_madd_epi16(c1_c3, _mm256_set1_epi32(pack_i16x2(11363, 9633)));

        store_8x8_clamped_avx2(
            _mm256_srai_epi32::<OUTPUT_SHIFT>(_mm256_add_epi32(x0, o3)),
            _mm256_srai_epi32::<OUTPUT_SHIFT>(_mm256_add_epi32(x1, o2)),
            _mm256_srai_epi32::<OUTPUT_SHIFT>(_mm256_add_epi32(x2, o1)),
            _mm256_srai_epi32::<OUTPUT_SHIFT>(_mm256_add_epi32(x3, o0)),
            _mm256_srai_epi32::<OUTPUT_SHIFT>(_mm256_sub_epi32(x3, o0)),
            _mm256_srai_epi32::<OUTPUT_SHIFT>(_mm256_sub_epi32(x2, o1)),
            _mm256_srai_epi32::<OUTPUT_SHIFT>(_mm256_sub_epi32(x1, o2)),
            _mm256_srai_epi32::<OUTPUT_SHIFT>(_mm256_sub_epi32(x0, o3)),
            out_vector.as_mut_ptr(),
            stride
        );
        return;
    }

    idct_avx2_4x4_i32_fallback(in_vector, out_vector, stride);
}

#[cold]
#[target_feature(enable = "avx2")]
#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::similar_names,
    clippy::op_ref,
    unused_assignments,
    clippy::zero_prefixed_literal
)]
unsafe fn idct_avx2_4x4_i32_fallback(
    in_vector: &mut [i32; 64], out_vector: &mut [i16], stride: usize
) {
    let rw0 = _mm256_loadu_si256(in_vector[00..].as_ptr().cast());
    let rw1 = _mm256_loadu_si256(in_vector[08..].as_ptr().cast());
    let rw2 = _mm256_loadu_si256(in_vector[16..].as_ptr().cast());
    let rw3 = _mm256_loadu_si256(in_vector[24..].as_ptr().cast());

    let mut row0 = YmmRegister { mm256: rw0 };
    let mut row1 = YmmRegister { mm256: rw1 };
    let mut row2 = YmmRegister { mm256: rw2 };
    let mut row3 = YmmRegister { mm256: rw3 };

    let mut row4 = YmmRegister { mm256: rw0 };
    let mut row5 = YmmRegister { mm256: rw0 };
    let mut row6 = YmmRegister { mm256: rw0 };
    let mut row7 = YmmRegister { mm256: rw0 };

    {
        row0.mm256 = _mm256_slli_epi32(row0.mm256, CONST_BITS);
        row0 += PASS1_ROUND;

        let i2 = row2;

        let p1 = i2 * 4433;
        let p3 = i2 * 10703;

        let x0 = row0 + p3;
        let x1 = row0 + p1;
        let x2 = row0 - p1;
        let x3 = row0 - p3;

        // odd part
        let i4 = row3;
        let i3 = row1;

        let p5 = (i4 + i3) * 9633;

        let p1 = p5 + i3 * -7373;
        let p2 = p5 + i4 * -20995;

        let t3 = p5 + i3 * 1730;
        let t2 = p5 + i4 * -11892;

        let t1 = p2 + i3 * -3196;
        let t0 = p1 + i4 * -16069;

        row0.mm256 = _mm256_srai_epi32((x0 + t3).mm256, PASS1_SHIFT);
        row1.mm256 = _mm256_srai_epi32((x1 + t2).mm256, PASS1_SHIFT);
        row2.mm256 = _mm256_srai_epi32((x2 + t1).mm256, PASS1_SHIFT);
        row3.mm256 = _mm256_srai_epi32((x3 + t0).mm256, PASS1_SHIFT);

        row4.mm256 = _mm256_srai_epi32((x3 - t0).mm256, PASS1_SHIFT);
        row5.mm256 = _mm256_srai_epi32((x2 - t1).mm256, PASS1_SHIFT);
        row6.mm256 = _mm256_srai_epi32((x1 - t2).mm256, PASS1_SHIFT);
        row7.mm256 = _mm256_srai_epi32((x0 - t3).mm256, PASS1_SHIFT);
    }

    transpose(
        &mut row0, &mut row1, &mut row2, &mut row3, &mut row4, &mut row5, &mut row6, &mut row7,
    );

    {
        let i2 = row2;
        let i0 = row0;

        row0.mm256 = _mm256_slli_epi32(i0.mm256, CONST_BITS);
        let t0 = row0 + SCALE_BITS;

        let t2 = i2 * 4433;
        let t3 = i2 * 10703;

        // SCALE_BITS rounds the final pass and level-shifts the samples.
        let x0 = t0 + t3;
        let x3 = t0 - t3;
        let x1 = t0 + t2;
        let x2 = t0 - t2;

        // odd part
        let i3 = row3;
        let i1 = row1;

        let p5 = (i3 + i1) * 9633;

        let p1 = p5 + i1 * -7373;
        let p2 = p5 + i3 * -20995;

        let t3 = p5 + i1 * 1730;
        let t2 = p5 + i3 * -11892;

        let t1 = p2 + i1 * -3196;
        let t0 = p1 + i3 * -16069;

        row0.mm256 = _mm256_srai_epi32((x0 + t3).mm256, OUTPUT_SHIFT);
        row1.mm256 = _mm256_srai_epi32((x1 + t2).mm256, OUTPUT_SHIFT);
        row2.mm256 = _mm256_srai_epi32((x2 + t1).mm256, OUTPUT_SHIFT);
        row3.mm256 = _mm256_srai_epi32((x3 + t0).mm256, OUTPUT_SHIFT);
        row4.mm256 = _mm256_srai_epi32((x3 - t0).mm256, OUTPUT_SHIFT);
        row5.mm256 = _mm256_srai_epi32((x2 - t1).mm256, OUTPUT_SHIFT);
        row6.mm256 = _mm256_srai_epi32((x1 - t2).mm256, OUTPUT_SHIFT);
        row7.mm256 = _mm256_srai_epi32((x0 - t3).mm256, OUTPUT_SHIFT);
    }

    transpose(
        &mut row0, &mut row1, &mut row2, &mut row3, &mut row4, &mut row5, &mut row6, &mut row7,
    );

    let mut pos = 0;

    // Pack and write the values back to the array
    permute_store!((row0.mm256), (row1.mm256), pos, out_vector, stride);
    permute_store!((row2.mm256), (row3.mm256), pos, out_vector, stride);
    permute_store!((row4.mm256), (row5.mm256), pos, out_vector, stride);
    permute_store!((row6.mm256), (row7.mm256), pos, out_vector, stride);
}

#[inline]
#[target_feature(enable = "avx2")]
unsafe fn clamp_avx(reg: __m256i) -> __m256i {
    let min_s = _mm256_set1_epi16(0);
    let max_s = _mm256_set1_epi16(255);

    let max_v = _mm256_max_epi16(reg, min_s); //max(a,0)
    let min_v = _mm256_min_epi16(max_v, max_s); //min(max(a,0),255)
    return min_v;
}

/// A copy of `_MM_SHUFFLE()` that doesn't require
/// a nightly compiler
#[inline]
const fn shuffle(z: i32, y: i32, x: i32, w: i32) -> i32 {
    ((z << 6) | (y << 4) | (x << 2) | w)
}
