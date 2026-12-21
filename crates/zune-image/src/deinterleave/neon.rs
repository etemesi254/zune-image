/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! De-interleaving with the NEON structure loads.
//!
//! `ld3` and `ld4` load three or four registers and split the channels while doing so,
//! which is all the work there is, no shuffles are needed.
//!
//! The unrolling for three channels matters. rustc already turns the scalar loops into
//! `ld3`/`ld4`, with two `ld3` per iteration. On Apple silicon one `ld3` per iteration is
//! slower than that, four are a bit faster. For four channels one `ld4` is enough, two
//! per iteration run at the same speed.

#![cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#![cfg(feature = "simd")]

use core::arch::aarch64::*;

use crate::deinterleave::scalar::{
    de_interleave_four_channels_scalar, de_interleave_three_channels_scalar
};

macro_rules! de_interleave_three_channels {
    ($name:ident, $type:ty, $lanes:literal, $load:ident, $store:ident) => {
        /// De-interleave 3 channel data to different channels
        ///
        /// # Panics
        /// If the length of `source` isn't three times the length of each output
        #[target_feature(enable = "neon")]
        pub(crate) fn $name(
            source: &[$type], c1: &mut [$type], c2: &mut [$type], c3: &mut [$type]
        ) {
            const LANES: usize = $lanes;
            // pixels per iteration
            const BLOCK: usize = LANES * 4;

            let pixels = c1.len();
            assert_eq!(source.len(), pixels * 3, "Source must be 3x the output");
            assert_eq!(pixels, c2.len(), "Out sources must be of equal size");
            assert_eq!(pixels, c3.len(), "Out sources must be of equal size");

            let in_blocks = pixels - pixels % BLOCK;
            let (source, source_rest) = source.split_at(in_blocks * 3);
            let (c1, c1_rest) = c1.split_at_mut(in_blocks);
            let (c2, c2_rest) = c2.split_at_mut(in_blocks);
            let (c3, c3_rest) = c3.split_at_mut(in_blocks);

            for (((source, a), b), c) in source
                .chunks_exact(BLOCK * 3)
                .zip(c1.chunks_exact_mut(BLOCK))
                .zip(c2.chunks_exact_mut(BLOCK))
                .zip(c3.chunks_exact_mut(BLOCK))
            {
                // SAFETY: each load reads LANES * 3 items, the last one ends at BLOCK * 3,
                // the length of `source`. Each store writes LANES items, the last one ends
                // at BLOCK, the length of `a`, `b` and `c`.
                unsafe {
                    let source = source.as_ptr();
                    let p0 = $load(source);
                    let p1 = $load(source.add(LANES * 3));
                    let p2 = $load(source.add(LANES * 6));
                    let p3 = $load(source.add(LANES * 9));

                    let a = a.as_mut_ptr();
                    $store(a, p0.0);
                    $store(a.add(LANES), p1.0);
                    $store(a.add(LANES * 2), p2.0);
                    $store(a.add(LANES * 3), p3.0);

                    let b = b.as_mut_ptr();
                    $store(b, p0.1);
                    $store(b.add(LANES), p1.1);
                    $store(b.add(LANES * 2), p2.1);
                    $store(b.add(LANES * 3), p3.1);

                    let c = c.as_mut_ptr();
                    $store(c, p0.2);
                    $store(c.add(LANES), p1.2);
                    $store(c.add(LANES * 2), p2.2);
                    $store(c.add(LANES * 3), p3.2);
                }
            }
            de_interleave_three_channels_scalar(source_rest, c1_rest, c2_rest, c3_rest);
        }
    };
}

macro_rules! de_interleave_four_channels {
    ($name:ident, $type:ty, $lanes:literal, $load:ident, $store:ident) => {
        /// De-interleave 4 channel data to different channels
        ///
        /// # Panics
        /// If the length of `source` isn't four times the length of each output
        #[target_feature(enable = "neon")]
        pub(crate) fn $name(
            source: &[$type], c1: &mut [$type], c2: &mut [$type], c3: &mut [$type],
            c4: &mut [$type]
        ) {
            const LANES: usize = $lanes;

            let pixels = c1.len();
            assert_eq!(source.len(), pixels * 4, "Source must be 4x the output");
            assert_eq!(pixels, c2.len(), "Out sources must be of equal size");
            assert_eq!(pixels, c3.len(), "Out sources must be of equal size");
            assert_eq!(pixels, c4.len(), "Out sources must be of equal size");

            let in_vectors = pixels - pixels % LANES;
            let (source, source_rest) = source.split_at(in_vectors * 4);
            let (c1, c1_rest) = c1.split_at_mut(in_vectors);
            let (c2, c2_rest) = c2.split_at_mut(in_vectors);
            let (c3, c3_rest) = c3.split_at_mut(in_vectors);
            let (c4, c4_rest) = c4.split_at_mut(in_vectors);

            for ((((source, a), b), c), d) in source
                .chunks_exact(LANES * 4)
                .zip(c1.chunks_exact_mut(LANES))
                .zip(c2.chunks_exact_mut(LANES))
                .zip(c3.chunks_exact_mut(LANES))
                .zip(c4.chunks_exact_mut(LANES))
            {
                // SAFETY: the load reads LANES * 4 items, the length of `source`. Each store
                // writes LANES items, the length of `a`, `b`, `c` and `d`.
                unsafe {
                    let split = $load(source.as_ptr());

                    $store(a.as_mut_ptr(), split.0);
                    $store(b.as_mut_ptr(), split.1);
                    $store(c.as_mut_ptr(), split.2);
                    $store(d.as_mut_ptr(), split.3);
                }
            }
            de_interleave_four_channels_scalar(source_rest, c1_rest, c2_rest, c3_rest, c4_rest);
        }
    };
}

de_interleave_three_channels!(
    de_interleave_three_channels_neon_u8,
    u8,
    16,
    vld3q_u8,
    vst1q_u8
);
de_interleave_three_channels!(
    de_interleave_three_channels_neon_u16,
    u16,
    8,
    vld3q_u16,
    vst1q_u16
);
de_interleave_three_channels!(
    de_interleave_three_channels_neon_f32,
    f32,
    4,
    vld3q_f32,
    vst1q_f32
);

de_interleave_four_channels!(
    de_interleave_four_channels_neon_u8,
    u8,
    16,
    vld4q_u8,
    vst1q_u8
);
de_interleave_four_channels!(
    de_interleave_four_channels_neon_u16,
    u16,
    8,
    vld4q_u16,
    vst1q_u16
);
de_interleave_four_channels!(
    de_interleave_four_channels_neon_f32,
    f32,
    4,
    vld4q_f32,
    vst1q_f32
);
