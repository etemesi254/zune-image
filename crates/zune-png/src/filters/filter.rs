/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Filtering algorithms for png encoder

pub fn sub_filter(input: &[u8], output: &mut [u8], components: usize) {
    let n = input.len().min(output.len());
    let c = components.min(n);
    output[..c].copy_from_slice(&input[..c]);
    for ((out, &x), &left) in output[c..n]
        .iter_mut()
        .zip(&input[c..n])
        .zip(&input[..n - c])
    {
        *out = x.wrapping_sub(left);
    }
}

pub fn up_filter(input: &[u8], up: &[u8], output: &mut [u8]) {
    debug_assert_eq!(input.len(), up.len());
    debug_assert_eq!(up.len(), output.len());

    for ((in_, up), x) in input.iter().zip(up).zip(output) {
        *x = (*in_).wrapping_sub(*up)
    }
}

// The filters below compute every byte from the unfiltered rows only, so the
// loops have no dependency between bytes and are written over zipped slices,
// which lets the compiler vectorize them.

/// Average: each byte minus the mean of the byte to its left and the byte above.
pub fn average_filter(input: &[u8], up: &[u8], output: &mut [u8], components: usize) {
    let n = input.len();
    let c = components.min(n);
    for ((out, &x), &above) in output[..c].iter_mut().zip(&input[..c]).zip(&up[..c]) {
        *out = x.wrapping_sub(above >> 1);
    }
    for (((out, &x), &left), &above) in output[c..n]
        .iter_mut()
        .zip(&input[c..n])
        .zip(&input[..n - c])
        .zip(&up[c..n])
    {
        let avg = ((u16::from(left) + u16::from(above)) >> 1) as u8;
        *out = x.wrapping_sub(avg);
    }
}

/// Paeth: each byte minus whichever of left, above and upper left is closest to
/// `left + above - upper left`.
pub fn paeth_filter(input: &[u8], up: &[u8], output: &mut [u8], components: usize) {
    let n = input.len();
    let c = components.min(n);
    // with nothing to the left, the predictor is the byte above
    for ((out, &x), &above) in output[..c].iter_mut().zip(&input[..c]).zip(&up[..c]) {
        *out = x.wrapping_sub(above);
    }
    for ((((out, &x), &left), &above), &upper_left) in output[c..n]
        .iter_mut()
        .zip(&input[c..n])
        .zip(&input[..n - c])
        .zip(&up[c..n])
        .zip(&up[..n - c])
    {
        *out = x.wrapping_sub(super::de_filter::paeth(left, above, upper_left));
    }
}
