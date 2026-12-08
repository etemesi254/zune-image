/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use crate::core_filters::colorspace::grayscale::scalar::{
    convert_rgb_to_grayscale_scalar, convert_rgb_to_grayscale_scalar_f32,
    convert_rgb_to_grayscale_scalar_u16
};

#[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
mod avx2;
mod scalar;
#[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
mod sse41;

pub fn rgb_to_grayscale_u16(r: &[u16], g: &[u16], b: &[u16], out: &mut [u16], max_value: u16) {
    convert_rgb_to_grayscale_scalar_u16(r, g, b, out, max_value);
}

pub fn rgb_to_grayscale_u8(r: &[u8], g: &[u8], b: &[u8], out: &mut [u8], max_value: u8) {
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    {
        #[cfg(feature = "avx2")]
        {
            use crate::core_filters::colorspace::grayscale::avx2::convert_rgb_to_grayscale_u8_avx2;

            if x86_feature!("avx2") {
                unsafe {
                    return convert_rgb_to_grayscale_u8_avx2(r, g, b, out);
                }
            }
        }

        #[cfg(feature = "sse41")]
        {
            use crate::core_filters::colorspace::grayscale::sse41::convert_rgb_to_grayscale_u8_sse41;

            if x86_feature!("sse4.1") {
                unsafe {
                    return convert_rgb_to_grayscale_u8_sse41(r, g, b, out);
                }
            }
        }
    }
    convert_rgb_to_grayscale_scalar(r, g, b, out, max_value);
}

pub fn rgb_to_grayscale_f32(r: &[f32], g: &[f32], b: &[f32], out: &mut [f32], max_value: f32) {
    convert_rgb_to_grayscale_scalar_f32(r, g, b, out, max_value);
}

#[cfg(feature = "benchmarks")]
#[cfg(test)]
mod benchmarks {
    extern crate test;

    use crate::core_filters::colorspace::grayscale::scalar::convert_rgb_to_grayscale_scalar_u16;

    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    #[cfg(feature = "sse41")]
    #[bench]
    fn convert_rgb_to_grayscale_sse41_bench(b: &mut test::Bencher) {
        use crate::core_filters::colorspace::grayscale::sse41::convert_rgb_to_grayscale_u8_sse41;
        let width = 800;
        let height = 800;
        let dimensions = width * height;

        let c1 = vec![0; dimensions];
        let c2 = vec![0; dimensions];
        let c3 = vec![0; dimensions];

        let mut c4 = vec![255; dimensions];
        b.iter(|| {
            unsafe {
                convert_rgb_to_grayscale_u8_sse41(&c1, &c2, &c3, &mut c4);
            };
        });
    }

    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    #[cfg(feature = "avx2")]
    #[bench]
    fn convert_rgb_to_grayscale_avx2_bench(b: &mut test::Bencher) {
        use crate::core_filters::colorspace::grayscale::avx2::convert_rgb_to_grayscale_u8_avx2;
        let width = 800;
        let height = 800;
        let dimensions = width * height;

        let c1 = vec![0; dimensions];
        let c2 = vec![0; dimensions];
        let c3 = vec![0; dimensions];

        let mut c4 = vec![255; dimensions];
        b.iter(|| {
            unsafe {
                convert_rgb_to_grayscale_u8_avx2(&c1, &c2, &c3, &mut c4);
            };
        });
    }

    #[bench]
    fn convert_rgb_to_grayscale_scalar_bench(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;
        let dimensions = width * height;

        let c1 = vec![0_u16; dimensions];
        let c2 = vec![0_u16; dimensions];
        let c3 = vec![0_u16; dimensions];

        let mut c4 = vec![255; dimensions];
        b.iter(|| {
            convert_rgb_to_grayscale_scalar_u16(&c1, &c2, &c3, &mut c4, 255);
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use crate::core_filters::colorspace::grayscale::scalar::convert_rgb_to_grayscale_scalar;

    /// Planar test channels of `len` pixels
    fn channels(len: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let r = (0..len).map(|i| (i * 37 % 256) as u8).collect();
        let g = (0..len).map(|i| (i * 101 % 256) as u8).collect();
        let b = (0..len).map(|i| (255 - i * 13 % 256) as u8).collect();
        (r, g, b)
    }

    /// Every SIMD kernel must match the scalar one, including lengths that leave a
    /// remainder after the last full chunk
    #[test]
    fn simd_matches_scalar_for_every_length() {
        for len in 0..100 {
            let (r, g, b) = channels(len);
            let mut expected = vec![0; len];
            convert_rgb_to_grayscale_scalar(&r, &g, &b, &mut expected, 255);

            let mut out = vec![0; len];
            super::rgb_to_grayscale_u8(&r, &g, &b, &mut out, 255);
            assert_eq!(out, expected, "dispatched kernel, length {len}");

            #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
            {
                #[cfg(feature = "avx2")]
                if x86_feature!("avx2") {
                    let mut out = vec![0; len];
                    unsafe { super::avx2::convert_rgb_to_grayscale_u8_avx2(&r, &g, &b, &mut out) };
                    assert_eq!(out, expected, "avx2, length {len}");
                }
                #[cfg(feature = "sse41")]
                if x86_feature!("sse4.1") {
                    let mut out = vec![0; len];
                    unsafe { super::sse41::convert_rgb_to_grayscale_u8_sse41(&r, &g, &b, &mut out) };
                    assert_eq!(out, expected, "sse4.1, length {len}");
                }
            }
        }
    }
}
