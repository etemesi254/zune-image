/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

#![cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
#![cfg(feature = "sse41")]

#[cfg(all(target_arch = "x86", target_feature = "sse2"))]
use core::arch::x86::*;
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
use core::arch::x86_64::*;

use crate::core_filters::colorspace::grayscale::scalar::convert_rgb_to_grayscale_scalar;

#[target_feature(enable = "sse4.1")]
#[allow(
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap
)]
pub(crate) fn convert_rgb_to_grayscale_u8_sse41(
    r: &[u8], g: &[u8], b: &[u8], gr: &mut [u8]
) {
    // Code is from https://stackoverflow.com/questions/57832444/efficient-c-code-no-libs-for-image-transformation-into-custom-rgb-pixel-grey
    const CHUNK_SIZE: usize = 8;
    // Each coefficient is expanded by 2^15, and rounded to int16 (add 0.5 for rounding).
    let r_coef = _mm_set1_epi16((0.2989 * 32768.0 + 0.5) as i16); //8 coefficients - R scale factor.
    let g_coef = _mm_set1_epi16((0.5870 * 32768.0 + 0.5) as i16); //8 coefficients - G scale factor.
    let b_coef = _mm_set1_epi16((0.1140 * 32768.0 + 0.5) as i16); //8 coefficients - B scale factor.

    for (((r_chunk, g_chunk), b_chunk), out) in r
        .chunks_exact(CHUNK_SIZE)
        .zip(g.chunks_exact(CHUNK_SIZE))
        .zip(b.chunks_exact(CHUNK_SIZE))
        .zip(gr.chunks_exact_mut(CHUNK_SIZE))
    {
        // PS I'm not sure if this is valid, we chunked 8 values
        // which may mean we may have a wrong alignment so I'm not sure about the cast
        // and the cast is to _m128i which is 16 u8's , so I'm not sure what happens
        // when you load 8 of them
        //
        // @ TODO: Confirm this is correct for the above theoretical issue
        let mut r_c = bytemuck::cast([bytemuck::pod_read_unaligned::<u64>(r_chunk), 0]);
        let mut g_c = bytemuck::cast([bytemuck::pod_read_unaligned::<u64>(g_chunk), 0]);
        let mut b_c = bytemuck::cast([bytemuck::pod_read_unaligned::<u64>(b_chunk), 0]);
        // zero extend u8's to u16's
        r_c = _mm_cvtepu8_epi16(r_c);
        g_c = _mm_cvtepu8_epi16(g_c);
        b_c = _mm_cvtepu8_epi16(b_c);
        // Multiply input elements by 64 for improved accuracy.
        r_c = _mm_slli_epi16::<6>(r_c);
        g_c = _mm_slli_epi16::<6>(g_c);
        b_c = _mm_slli_epi16::<6>(b_c);

        //Use the special intrinsic _mm_mulhrs_epi16 that calculates round(r*r_coef/2^15).
        //Calculate Y = 0.2989*R + 0.5870*G + 0.1140*B (use fixed point computations)
        let mut g_out = _mm_add_epi16(
            _mm_add_epi16(_mm_mulhrs_epi16(r_c, r_coef), _mm_mulhrs_epi16(g_c, g_coef)),
            _mm_mulhrs_epi16(b_c, b_coef)
        );
        // Divide by 64
        g_out = _mm_srli_epi16::<6>(g_out);
        // pack converting them to u8's
        g_out = _mm_packus_epi16(g_out, g_out);
        //store
        out.copy_from_slice(&bytemuck::bytes_of(&g_out)[..8]);
    }

    // remainders
    if r.len() % CHUNK_SIZE != 0 {
        // the channels are planar, so the remainder starts at the same
        // pixel in every one of them
        let start = r.len() - r.len() % CHUNK_SIZE;

        convert_rgb_to_grayscale_scalar(
            &r[start..],
            &g[start..],
            &b[start..],
            &mut gr[start..],
            255
        );
    }
}
