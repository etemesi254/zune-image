/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Platform independent IDCT algorithm
//!
//! Not as fast as AVX one.

#[cfg(feature = "scaled")]
use super::scaled_basis::{BASIS_10, BASIS_12, BASIS_14, BASIS_3, BASIS_5, BASIS_6, BASIS_7};
use super::{CONST_BITS, OUTPUT_SHIFT, PASS1_ROUND, PASS1_SHIFT, SCALE_BITS};

#[inline(always)]
fn wa(a: i32, b: i32) -> i32 {
    a.wrapping_add(b)
}

#[inline(always)]
fn ws(a: i32, b: i32) -> i32 {
    a.wrapping_sub(b)
}

#[inline(always)]
fn wm(a: i32, b: i32) -> i32 {
    a.wrapping_mul(b)
}

#[inline]
pub fn idct_int_1x1(in_vector: &mut [i32; 64], mut out_vector: &mut [i16], stride: usize) {
    let coeff = ((wa(wa(in_vector[0], 4), 1024) >> 3).clamp(0, 255)) as i16;

    out_vector[..8].fill(coeff);
    for _ in 0..7 {
        out_vector = &mut out_vector[stride..];
        out_vector[..8].fill(coeff);
    }
}

// Separable reduced-IDCT weights and pass precision match libjpeg-turbo's
// jidctred.c. These average DCT reconstruction cells, rather than sampling a
// full 8x8 reconstruction. Frequency four vanishes at half scale; even AC
// frequencies vanish at quarter scale. Sample n - 1 - i shares the even weights
// of sample i and negates the odd ones, so only the first half is stored.
#[cfg(feature = "scaled")]
const HALF_WEIGHTS: [[i32; 8]; 2] = [
    [16384, 20995, 15137, 7373, 0, -4926, -6270, -4176],
    [16384, 8697, -15137, -17799, 0, 11893, 6270, -1730]
];

#[cfg(feature = "scaled")]
const QUARTER_WEIGHTS: [i32; 8] = [32768, 29692, 0, -10426, 0, 6967, 0, -5906];

#[cfg(feature = "scaled")]
#[inline(always)]
fn ac_is_zero(coefficients: &[i32; 64]) -> bool {
    coefficients[1..].iter().fold(0, |acc, &c| acc | c) == 0
}

#[cfg(feature = "scaled")]
#[inline(always)]
fn half_sums<const SPARSE: bool>(v: [i32; 8]) -> [i32; 4] {
    let even = |w: &[i32; 8]| {
        let sum = wa(wm(v[0], w[0]), wm(v[2], w[2]));
        if SPARSE { sum } else { wa(sum, wm(v[6], w[6])) }
    };
    let odd = |w: &[i32; 8]| {
        let sum = wa(wm(v[1], w[1]), wm(v[3], w[3]));
        if SPARSE { sum } else { wa(wa(sum, wm(v[5], w[5])), wm(v[7], w[7])) }
    };
    let [w0, w1] = &HALF_WEIGHTS;
    let (e0, e1, o0, o1) = (even(w0), even(w1), odd(w0), odd(w1));
    [wa(e0, o0), wa(e1, o1), ws(e1, o1), ws(e0, o0)]
}

#[cfg(feature = "scaled")]
#[inline(always)]
fn quarter_sums<const SPARSE: bool>(v: [i32; 8]) -> [i32; 2] {
    let w = &QUARTER_WEIGHTS;
    let even = wm(v[0], w[0]);
    let odd = wa(wm(v[1], w[1]), wm(v[3], w[3]));
    let odd = if SPARSE { odd } else { wa(wa(odd, wm(v[5], w[5])), wm(v[7], w[7])) };
    [wa(even, odd), ws(even, odd)]
}

#[cfg(feature = "scaled")]
#[inline(never)]
pub(crate) fn idct_scaled_dc(
    coefficients: &[i32; 64], output: &mut [i16], stride: usize, side: usize, dc_weight: i32,
    column_shift: u32, row_shift: u32
) {
    assert!(side > 0 && stride >= side && output.len() >= (side - 1) * stride + side);
    let column = wa(wm(coefficients[0], dc_weight), 1 << (column_shift - 1)) >> column_shift;
    let sample = wa(wm(column, dc_weight), 1 << (row_shift - 1)) >> row_shift;
    let sample = clamp(wa(sample, 128));
    for row in output.chunks_mut(stride).take(side) {
        row[..side].fill(sample);
    }
}

#[cfg(feature = "scaled")]
#[inline(always)]
fn butterfly_idct<const SIDE: usize, const SPARSE: bool>(
    coefficients: &[i32; 64], output: &mut [i16], stride: usize,
    sums: impl Fn([i32; 8]) -> [i32; SIDE], dc_weight: i32, column_shift: u32, row_shift: u32
) {
    assert!(stride >= SIDE && output.len() >= (SIDE - 1) * stride + SIDE);
    if ac_is_zero(coefficients) {
        return idct_scaled_dc(coefficients, output, stride, SIDE, dc_weight, column_shift, row_shift);
    }
    let column_round = |sum: i32| wa(sum, 1 << (column_shift - 1)) >> column_shift;
    let row_round = |sum: i32| clamp(wa(wa(sum, 1 << (row_shift - 1)) >> row_shift, 128));
    let columns = if SPARSE { 4 } else { 8 };
    let mut workspace = [[0_i32; SIDE]; 8];
    for (column, samples) in workspace.iter_mut().enumerate().take(columns) {
        let column_sums = sums(core::array::from_fn(|f| coefficients[f * 8 + column]));
        for (sample, sum) in samples.iter_mut().zip(column_sums) {
            *sample = column_round(sum);
        }
    }
    for row in 0..SIDE {
        let row_sums = sums(core::array::from_fn(|f| workspace[f][row]));
        for (sample, sum) in output[row * stride..][..SIDE].iter_mut().zip(row_sums) {
            *sample = row_round(sum);
        }
    }
}

#[cfg(feature = "scaled")]
fn reduced_idct<const SIDE: usize>(
    coefficients: &[i32; 64], output: &mut [i16], stride: usize, weights: &[[i32; 8]; SIDE],
    column_shift: u32, row_shift: u32
) {
    assert!(stride >= SIDE && output.len() >= (SIDE - 1) * stride + SIDE);
    let mut workspace = [[0_i32; 8]; SIDE];
    for row in 0..SIDE {
        for column in 0..8 {
            let mut sum = 0_i32;
            for frequency in 0..8 {
                sum = wa(
                    sum,
                    wm(
                        coefficients[frequency * 8 + column],
                        weights[row][frequency]
                    )
                );
            }
            workspace[row][column] = wa(sum, 1 << (column_shift - 1)) >> column_shift;
        }
    }
    for row in 0..SIDE {
        for column in 0..SIDE {
            let mut sum = 0_i32;
            for frequency in 0..8 {
                sum = wa(
                    sum,
                    wm(workspace[row][frequency], weights[column][frequency])
                );
            }
            let sample = wa(sum, 1 << (row_shift - 1)) >> row_shift;
            output[row * stride + column] = clamp(wa(sample, 128));
        }
    }
}

/// Reconstruct a half-scale 4x4 block without modifying coefficients or row padding.
#[cfg(feature = "scaled")]
#[inline(never)]
pub fn idct_scaled_4x4(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    butterfly_idct::<4, false>(
        coefficients, output, stride, half_sums::<false>, HALF_WEIGHTS[0][0], 12, 19
    );
}

/// Reconstruct a half-scale 4x4 block whose nonzero coefficients are in the top-left 4x4.
#[cfg(feature = "scaled")]
#[inline(never)]
pub fn idct_scaled_4x4_sparse(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    butterfly_idct::<4, true>(
        coefficients, output, stride, half_sums::<true>, HALF_WEIGHTS[0][0], 12, 19
    );
}

/// Reconstruct a quarter-scale 2x2 block without modifying coefficients or row padding.
#[cfg(feature = "scaled")]
#[inline(never)]
pub fn idct_scaled_2x2(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    butterfly_idct::<2, false>(
        coefficients, output, stride, quarter_sums::<false>, QUARTER_WEIGHTS[0], 13, 20
    );
}

/// Reconstruct a quarter-scale 2x2 block whose nonzero coefficients are in the top-left 4x4.
#[cfg(feature = "scaled")]
#[inline(never)]
pub fn idct_scaled_2x2_sparse(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    butterfly_idct::<2, true>(
        coefficients, output, stride, quarter_sums::<true>, QUARTER_WEIGHTS[0], 13, 20
    );
}

/// Reconstruct the eighth-scale block average without modifying coefficients.
#[cfg(feature = "scaled")]
pub fn idct_scaled_1x1(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    assert!(stride > 0 && !output.is_empty());
    output[0] = clamp(wa(wa(coefficients[0], 4) >> 3, 128));
}

/// Reconstruct a three-eighths-scale block with native integer rounding.
#[cfg(feature = "scaled")]
pub fn idct_scaled_3x3(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    reduced_idct(coefficients, output, stride, &BASIS_3, 11, 18);
}

/// Reconstruct a five-eighths-scale block with native integer rounding.
#[cfg(feature = "scaled")]
pub fn idct_scaled_5x5(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    reduced_idct(coefficients, output, stride, &BASIS_5, 11, 18);
}

/// Reconstruct a three-quarters-scale block with native integer rounding.
#[cfg(feature = "scaled")]
pub fn idct_scaled_6x6(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    reduced_idct(coefficients, output, stride, &BASIS_6, 11, 18);
}

/// Reconstruct a seven-eighths-scale block with native integer rounding.
#[cfg(feature = "scaled")]
pub fn idct_scaled_7x7(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    reduced_idct(coefficients, output, stride, &BASIS_7, 11, 18);
}

/// Reconstruct a ten-sample chroma block for native component scaling.
#[cfg(feature = "scaled")]
pub fn idct_scaled_10x10(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    reduced_idct(coefficients, output, stride, &BASIS_10, 11, 18);
}

/// Reconstruct a twelve-sample chroma block for native component scaling.
#[cfg(feature = "scaled")]
pub fn idct_scaled_12x12(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    reduced_idct(coefficients, output, stride, &BASIS_12, 11, 18);
}

/// Reconstruct a fourteen-sample chroma block for native component scaling.
#[cfg(feature = "scaled")]
pub fn idct_scaled_14x14(coefficients: &mut [i32; 64], output: &mut [i16], stride: usize) {
    reduced_idct(coefficients, output, stride, &BASIS_14, 11, 18);
}

#[allow(unused_assignments)]
#[allow(
    clippy::too_many_lines,
    clippy::op_ref,
    clippy::cast_possible_truncation
)]
pub fn idct_int(in_vector: &mut [i32; 64], out_vector: &mut [i16], stride: usize) {
    let mut pos = 0;
    let mut i = 0;

    if &in_vector[1..] == &[0_i32; 63] {
        return idct_int_1x1(in_vector, out_vector, stride);
    }

    // vertical pass
    for ptr in 0..8 {
        let p2 = in_vector[ptr + 16];
        let p3 = in_vector[ptr + 48];

        let p1 = wm(wa(p2, p3), 4433);

        let t2 = wa(p1, wm(p3, -15137));
        let t3 = wa(p1, wm(p2, 6270));

        let p2 = in_vector[ptr];
        let p3 = in_vector[32 + ptr];

        let t0 = fsh(wa(p2, p3));
        let t1 = fsh(ws(p2, p3));

        let x0 = wa(wa(t0, t3), PASS1_ROUND);
        let x3 = wa(ws(t0, t3), PASS1_ROUND);
        let x1 = wa(wa(t1, t2), PASS1_ROUND);
        let x2 = wa(ws(t1, t2), PASS1_ROUND);

        let mut t0 = in_vector[ptr + 56];
        let mut t1 = in_vector[ptr + 40];
        let mut t2 = in_vector[ptr + 24];
        let mut t3 = in_vector[ptr + 8];

        let p3 = wa(t0, t2);
        let p4 = wa(t1, t3);
        let p1 = wa(t0, t3);
        let p2 = wa(t1, t2);
        let p5 = wm(wa(p3, p4), 9633);

        t0 = wm(t0, 2446);
        t1 = wm(t1, 16819);
        t2 = wm(t2, 25172);
        t3 = wm(t3, 12299);

        let p1 = wa(p5, wm(p1, -7373));
        let p2 = wa(p5, wm(p2, -20995));
        let p3 = wm(p3, -16069);
        let p4 = wm(p4, -3196);

        t3 = wa(t3, wa(p1, p4));
        t2 = wa(t2, wa(p2, p3));
        t1 = wa(t1, wa(p2, p4));
        t0 = wa(t0, wa(p1, p3));

        in_vector[ptr] = wa(x0, t3) >> PASS1_SHIFT;
        in_vector[ptr + 8] = wa(x1, t2) >> PASS1_SHIFT;
        in_vector[ptr + 16] = wa(x2, t1) >> PASS1_SHIFT;
        in_vector[ptr + 24] = wa(x3, t0) >> PASS1_SHIFT;
        in_vector[ptr + 32] = ws(x3, t0) >> PASS1_SHIFT;
        in_vector[ptr + 40] = ws(x2, t1) >> PASS1_SHIFT;
        in_vector[ptr + 48] = ws(x1, t2) >> PASS1_SHIFT;
        in_vector[ptr + 56] = ws(x0, t3) >> PASS1_SHIFT;
    }

    // horizontal pass
    while i < 64 {
        let p2 = in_vector[i + 2];
        let p3 = in_vector[i + 6];

        let p1 = wm(wa(p2, p3), 4433);
        let t2 = wa(p1, wm(p3, -15137));
        let t3 = wa(p1, wm(p2, 6270));

        let p2 = in_vector[i];
        let p3 = in_vector[i + 4];

        let t0 = fsh(wa(p2, p3));
        let t1 = fsh(ws(p2, p3));

        let x0 = wa(wa(t0, t3), SCALE_BITS);
        let x3 = wa(ws(t0, t3), SCALE_BITS);
        let x1 = wa(wa(t1, t2), SCALE_BITS);
        let x2 = wa(ws(t1, t2), SCALE_BITS);

        let mut t0 = in_vector[i + 7];
        let mut t1 = in_vector[i + 5];
        let mut t2 = in_vector[i + 3];
        let mut t3 = in_vector[i + 1];

        let p3 = wa(t0, t2);
        let p4 = wa(t1, t3);
        let p1 = wa(t0, t3);
        let p2 = wa(t1, t2);
        let p5 = wm(wa(p3, p4), 9633);

        t0 = wm(t0, 2446);
        t1 = wm(t1, 16819);
        t2 = wm(t2, 25172);
        t3 = wm(t3, 12299);

        let p1 = wa(p5, wm(p1, -7373));
        let p2 = wa(p5, wm(p2, -20995));
        let p3 = wm(p3, -16069);
        let p4 = wm(p4, -3196);

        t3 = wa(t3, wa(p1, p4));
        t2 = wa(t2, wa(p2, p3));
        t1 = wa(t1, wa(p2, p4));
        t0 = wa(t0, wa(p1, p3));

        // to prevent some bad images from crashing
        let mut tmp = [0; 8];

        let out: &mut [i16; 8] = out_vector
            .get_mut(pos..pos + 8)
            .unwrap_or(&mut tmp)
            .try_into()
            .unwrap();

        out[0] = clamp(wa(x0, t3) >> OUTPUT_SHIFT);
        out[1] = clamp(wa(x1, t2) >> OUTPUT_SHIFT);
        out[2] = clamp(wa(x2, t1) >> OUTPUT_SHIFT);
        out[3] = clamp(wa(x3, t0) >> OUTPUT_SHIFT);
        out[4] = clamp(ws(x3, t0) >> OUTPUT_SHIFT);
        out[5] = clamp(ws(x2, t1) >> OUTPUT_SHIFT);
        out[6] = clamp(ws(x1, t2) >> OUTPUT_SHIFT);
        out[7] = clamp(ws(x0, t3) >> OUTPUT_SHIFT);

        i += 8;
        pos += stride;
    }
}

#[inline]
/// Scale a number to the IDCT constant precision.
fn fsh(x: i32) -> i32 {
    x << CONST_BITS
}

/// Clamp values between 0 and 255
#[inline]
#[allow(clippy::cast_possible_truncation)]
fn clamp(a: i32) -> i16 {
    a.clamp(0, 255) as i16
}

/// IDCT assuming only the upper 4x4 is filled.
pub fn idct4x4(in_vector: &mut [i32; 64], out_vector: &mut [i16], stride: usize) {
    let mut pos = 0;

    // vertical pass
    for ptr in 0..4 {
        let i0 = wa(fsh(in_vector[ptr]), PASS1_ROUND);
        let i2 = in_vector[ptr + 16];

        let p1 = wm(i2, 4433);
        let p3 = wm(i2, 10703);

        let x0 = wa(i0, p3);
        let x1 = wa(i0, p1);
        let x2 = ws(i0, p1);
        let x3 = ws(i0, p3);

        // odd part
        let i4 = in_vector[ptr + 24];
        let i3 = in_vector[ptr + 8];

        let p5 = wm(wa(i4, i3), 9633);

        let p1 = wa(p5, wm(i3, -7373));
        let p2 = wa(p5, wm(i4, -20995));

        let t3 = wa(p5, wm(i3, 1730));
        let t2 = wa(p5, wm(i4, -11892));

        let t1 = wa(p2, wm(i3, -3196));
        let t0 = wa(p1, wm(i4, -16069));

        in_vector[ptr] = wa(x0, t3) >> PASS1_SHIFT;
        in_vector[ptr + 8] = wa(x1, t2) >> PASS1_SHIFT;
        in_vector[ptr + 16] = wa(x2, t1) >> PASS1_SHIFT;
        in_vector[ptr + 24] = wa(x3, t0) >> PASS1_SHIFT;
        in_vector[ptr + 32] = ws(x3, t0) >> PASS1_SHIFT;
        in_vector[ptr + 40] = ws(x2, t1) >> PASS1_SHIFT;
        in_vector[ptr + 48] = ws(x1, t2) >> PASS1_SHIFT;
        in_vector[ptr + 56] = ws(x0, t3) >> PASS1_SHIFT;
    }

    // horizontal pass
    for i in (0..8).map(|i| 8 * i) {
        let i2 = in_vector[i + 2];
        let i0 = in_vector[i];

        let t0 = wa(fsh(i0), SCALE_BITS);
        let t2 = wm(i2, 4433);
        let t3 = wm(i2, 10703);

        let x0 = wa(t0, t3);
        let x3 = ws(t0, t3);
        let x1 = wa(t0, t2);
        let x2 = ws(t0, t2);

        // odd part
        let i3 = in_vector[i + 3];
        let i1 = in_vector[i + 1];

        let p5 = wm(wa(i3, i1), 9633);

        let p1 = wa(p5, wm(i1, -7373));
        let p2 = wa(p5, wm(i3, -20995));

        let t3 = wa(p5, wm(i1, 1730));
        let t2 = wa(p5, wm(i3, -11892));

        let t1 = wa(p2, wm(i1, -3196));
        let t0 = wa(p1, wm(i3, -16069));

        // to prevent some bad images from crashing
        let mut tmp = [0; 8];

        let out: &mut [i16; 8] = out_vector
            .get_mut(pos..pos + 8)
            .unwrap_or(&mut tmp)
            .try_into()
            .unwrap();

        out.copy_from_slice(&[
            clamp(wa(x0, t3) >> OUTPUT_SHIFT),
            clamp(wa(x1, t2) >> OUTPUT_SHIFT),
            clamp(wa(x2, t1) >> OUTPUT_SHIFT),
            clamp(wa(x3, t0) >> OUTPUT_SHIFT),
            clamp(ws(x3, t0) >> OUTPUT_SHIFT),
            clamp(ws(x2, t1) >> OUTPUT_SHIFT),
            clamp(ws(x1, t2) >> OUTPUT_SHIFT),
            clamp(ws(x0, t3) >> OUTPUT_SHIFT)
        ]);

        pos += stride;
    }

    in_vector[32..36].fill(0);
    in_vector[40..44].fill(0);
    in_vector[48..52].fill(0);
    in_vector[56..60].fill(0);
}

#[cfg(all(test, feature = "scaled"))]
mod scaled_idct_tests {
    use alloc::vec;

    use super::*;

    const FULL_HALF_WEIGHTS: [[i32; 8]; 4] = [
        [16384, 20995, 15137, 7373, 0, -4926, -6270, -4176],
        [16384, 8697, -15137, -17799, 0, 11893, 6270, -1730],
        [16384, -8697, -15137, 17799, 0, -11893, 6270, 1730],
        [16384, -20995, 15137, -7373, 0, 4926, -6270, 4176]
    ];

    const FULL_QUARTER_WEIGHTS: [[i32; 8]; 2] = [
        [32768, 29692, 0, -10426, 0, 6967, 0, -5906],
        [32768, -29692, 0, 10426, 0, -6967, 0, 5906]
    ];

    fn reference_reduced_idct<const SIDE: usize>(
        coefficients: &[i32; 64], output: &mut [i16], stride: usize, weights: &[[i32; 8]; SIDE],
        column_shift: u32, row_shift: u32
    ) {
        let mut workspace = [[0_i32; 8]; SIDE];
        for row in 0..SIDE {
            for column in 0..8 {
                let mut sum = 0_i32;
                for frequency in 0..8 {
                    sum = wa(sum, wm(coefficients[frequency * 8 + column], weights[row][frequency]));
                }
                workspace[row][column] = wa(sum, 1 << (column_shift - 1)) >> column_shift;
            }
        }
        for row in 0..SIDE {
            for column in 0..SIDE {
                let mut sum = 0_i32;
                for frequency in 0..8 {
                    sum = wa(sum, wm(workspace[row][frequency], weights[column][frequency]));
                }
                let sample = wa(sum, 1 << (row_shift - 1)) >> row_shift;
                output[row * stride + column] = clamp(wa(sample, 128));
            }
        }
    }

    fn verify_kernel<const SIDE: usize>(
        weights: &[[i32; 8]; SIDE], col_shift: u32, row_shift: u32,
        full_fn: fn(&mut [i32; 64], &mut [i16], usize),
        sparse_fn: fn(&mut [i32; 64], &mut [i16], usize),
        dc_fn: fn(&mut [i32; 64], &mut [i16], usize)
    ) {
        let stride = SIDE + 3;
        let mut state: u32 = 0x1234_5678 ^ (SIDE as u32);
        let mut next = || -> i32 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 16) as i16) as i32
        };

        // Dense blocks
        for _ in 0..16 {
            let mut coeffs = [0_i32; 64];
            for c in &mut coeffs {
                *c = next() / 8;
            }
            let original = coeffs;
            let mut expected = vec![-99_i16; SIDE * stride];
            let mut actual = vec![-99_i16; SIDE * stride];
            reference_reduced_idct(&coeffs, &mut expected, stride, weights, col_shift, row_shift);
            full_fn(&mut coeffs, &mut actual, stride);
            assert_eq!(actual, expected, "dense mismatch for SIDE={SIDE}");
            assert_eq!(coeffs, original, "dense kernel mutated coefficients for SIDE={SIDE}");
        }

        // Sparse top-left 4x4 blocks
        for _ in 0..16 {
            let mut coeffs = [0_i32; 64];
            for r in 0..4 {
                for c in 0..4 {
                    coeffs[r * 8 + c] = next() / 8;
                }
            }
            let original = coeffs;
            let mut expected = vec![-99_i16; SIDE * stride];
            let mut actual = vec![-99_i16; SIDE * stride];
            reference_reduced_idct(&coeffs, &mut expected, stride, weights, col_shift, row_shift);
            sparse_fn(&mut coeffs, &mut actual, stride);
            assert_eq!(actual, expected, "sparse mismatch for SIDE={SIDE}");
            assert_eq!(coeffs, original, "sparse kernel mutated coefficients for SIDE={SIDE}");
        }

        // DC-only blocks (including 0 and extremes)
        for dc in [0, 1, -1, 128, -128, 1024, -1024, 4096, -4096] {
            let mut coeffs = [0_i32; 64];
            coeffs[0] = dc;
            let mut expected = vec![-99_i16; SIDE * stride];
            let mut actual = vec![-99_i16; SIDE * stride];
            reference_reduced_idct(&coeffs, &mut expected, stride, weights, col_shift, row_shift);
            dc_fn(&mut coeffs, &mut actual, stride);
            assert_eq!(actual, expected, "dc mismatch for SIDE={SIDE}, dc={dc}");
        }
    }

    #[test]
    fn optimized_reduced_idcts_match_reference_bit_for_bit() {
        verify_kernel(
            &FULL_HALF_WEIGHTS,
            12,
            19,
            idct_scaled_4x4,
            idct_scaled_4x4_sparse,
            |c, o, s| idct_scaled_dc(c, o, s, 4, HALF_WEIGHTS[0][0], 12, 19)
        );
        verify_kernel(
            &FULL_QUARTER_WEIGHTS,
            13,
            20,
            idct_scaled_2x2,
            idct_scaled_2x2_sparse,
            |c, o, s| idct_scaled_dc(c, o, s, 2, QUARTER_WEIGHTS[0], 13, 20)
        );
        verify_kernel(
            &BASIS_3,
            11,
            18,
            idct_scaled_3x3,
            idct_scaled_3x3,
            |c, o, s| idct_scaled_dc(c, o, s, 3, 8192, 11, 18)
        );
        verify_kernel(
            &BASIS_5,
            11,
            18,
            idct_scaled_5x5,
            idct_scaled_5x5,
            |c, o, s| idct_scaled_dc(c, o, s, 5, 8192, 11, 18)
        );
        verify_kernel(
            &BASIS_6,
            11,
            18,
            idct_scaled_6x6,
            idct_scaled_6x6,
            |c, o, s| idct_scaled_dc(c, o, s, 6, 8192, 11, 18)
        );
        verify_kernel(
            &BASIS_7,
            11,
            18,
            idct_scaled_7x7,
            idct_scaled_7x7,
            |c, o, s| idct_scaled_dc(c, o, s, 7, 8192, 11, 18)
        );
        verify_kernel(
            &BASIS_10,
            11,
            18,
            idct_scaled_10x10,
            idct_scaled_10x10,
            |c, o, s| idct_scaled_dc(c, o, s, 10, 8192, 11, 18)
        );
        verify_kernel(
            &BASIS_12,
            11,
            18,
            idct_scaled_12x12,
            idct_scaled_12x12,
            |c, o, s| idct_scaled_dc(c, o, s, 12, 8192, 11, 18)
        );
        verify_kernel(
            &BASIS_14,
            11,
            18,
            idct_scaled_14x14,
            idct_scaled_14x14,
            |c, o, s| idct_scaled_dc(c, o, s, 14, 8192, 11, 18)
        );
    }
}
