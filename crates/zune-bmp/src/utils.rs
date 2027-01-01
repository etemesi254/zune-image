/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

pub(crate) fn expand_bits_to_byte(depth: usize, plte_present: bool, input: &[u8], out: &mut [u8]) {
    let scale = if plte_present {
        // When a palette is used we only separate the indexes in this pass,
        // the palette pass will convert indexes to the right colors later.
        1
    } else {
        match depth {
            1 => 0xFF,
            2 => 0x55,
            4 => 0x11,
            _ => return
        }
    };

    if depth == 1 {
        let mut in_iter = input.iter();
        let mut out_iter = out.chunks_exact_mut(8);

        // process in batches of 8 to make use of autovectorization,
        // or failing that - instruction-level parallelism.
        //
        // The ordering of the iterators is important:
        // `out_iter` must come before `in_iter` so that `in_iter` is not advanced
        // when `out_iter` is less than 8 bytes long
        (&mut out_iter)
            .zip(&mut in_iter)
            .for_each(|(out_vals, in_val)| {
                // make sure we only perform the bounds check once
                let cur: &mut [u8; 8] = out_vals.try_into().unwrap();
                // perform the actual expansion
                cur[0] = scale * ((in_val >> 7) & 0x01);
                cur[1] = scale * ((in_val >> 6) & 0x01);
                cur[2] = scale * ((in_val >> 5) & 0x01);
                cur[3] = scale * ((in_val >> 4) & 0x01);
                cur[4] = scale * ((in_val >> 3) & 0x01);
                cur[5] = scale * ((in_val >> 2) & 0x01);
                cur[6] = scale * ((in_val >> 1) & 0x01);
                cur[7] = scale * ((in_val) & 0x01);
            });

        // handle the remainder at the end where the output is less than 8 bytes long
        if let Some(in_val) = in_iter.next() {
            let remainder_iter = out_iter.into_remainder().iter_mut();
            remainder_iter.enumerate().for_each(|(pos, out_val)| {
                let shift = (7_usize).wrapping_sub(pos);
                *out_val = scale * ((in_val >> shift) & 0x01);
            });
        }
    } else if depth == 2 {
        let mut in_iter = input.iter();
        let mut out_iter = out.chunks_exact_mut(4);

        // same as above but adjusted to expand into 4 bytes instead of 8
        (&mut out_iter)
            .zip(&mut in_iter)
            .for_each(|(out_vals, in_val)| {
                let cur: &mut [u8; 4] = out_vals.try_into().unwrap();

                cur[0] = scale * ((in_val >> 6) & 0x03);
                cur[1] = scale * ((in_val >> 4) & 0x03);
                cur[2] = scale * ((in_val >> 2) & 0x03);
                cur[3] = scale * ((in_val) & 0x03);
            });

        // handle the remainder at the end where the output is less than 4 bytes long
        if let Some(in_val) = in_iter.next() {
            let remainder_iter = out_iter.into_remainder().iter_mut();
            remainder_iter.enumerate().for_each(|(pos, out_val)| {
                let shift = (6_usize).wrapping_sub(pos * 2);
                *out_val = scale * ((in_val >> shift) & 0x03);
            });
        }
    } else if depth == 4 {
        let mut in_iter = input.iter();
        let mut out_iter = out.chunks_exact_mut(2);

        // same as above but adjusted to expand into 2 bytes instead of 8
        (&mut out_iter)
            .zip(&mut in_iter)
            .for_each(|(out_vals, in_val)| {
                let cur: &mut [u8; 2] = out_vals.try_into().unwrap();

                cur[0] = scale * ((in_val >> 4) & 0x0f);
                cur[1] = scale * ((in_val) & 0x0f);
            });

        // handle the remainder at the end
        if let Some(in_val) = in_iter.next() {
            let remainder_iter = out_iter.into_remainder().iter_mut();
            remainder_iter.enumerate().for_each(|(pos, out_val)| {
                let shift = (4_usize).wrapping_sub(pos * 4);
                *out_val = scale * ((in_val >> shift) & 0x0f);
            });
        }
    }
}

/// The least linear value, in units of 1/8192, that is nearer in sRGB to each
/// byte above zero than to the byte below it
#[rustfmt::skip]
const SRGB_STEPS: [i16; 255] = [
    2, 4, 7, 9, 12, 14, 17, 19, 22, 24, 27, 29, 32, 35, 38, 41, 45, 48, 52, 56, 60, 64, 68,
    73, 78, 83, 88, 93, 98, 104, 110, 116, 122, 128, 135, 142, 149, 156, 163, 170, 178, 186,
    194, 203, 211, 220, 229, 238, 247, 257, 267, 277, 287, 297, 308, 319, 330, 341, 353,
    365, 377, 389, 401, 414, 427, 440, 454, 467, 481, 495, 509, 524, 539, 554, 569, 585,
    600, 617, 633, 649, 666, 683, 700, 718, 736, 754, 772, 791, 809, 828, 848, 867, 887,
    907, 928, 948, 969, 990, 1012, 1034, 1055, 1078, 1100, 1123, 1146, 1169, 1193, 1217,
    1241, 1266, 1290, 1315, 1341, 1366, 1392, 1418, 1444, 1471, 1498, 1525, 1553, 1581,
    1609, 1637, 1666, 1695, 1724, 1754, 1784, 1814, 1844, 1875, 1906, 1938, 1969, 2001,
    2034, 2066, 2099, 2132, 2166, 2199, 2233, 2268, 2303, 2338, 2373, 2409, 2444, 2481,
    2517, 2554, 2591, 2629, 2667, 2705, 2743, 2782, 2821, 2860, 2900, 2940, 2981, 3021,
    3062, 3104, 3145, 3187, 3229, 3272, 3315, 3358, 3402, 3446, 3490, 3535, 3580, 3625,
    3670, 3716, 3763, 3809, 3856, 3903, 3951, 3999, 4047, 4096, 4145, 4194, 4244, 4294,
    4344, 4394, 4445, 4497, 4548, 4600, 4653, 4706, 4759, 4812, 4866, 4920, 4974, 5029,
    5084, 5140, 5196, 5252, 5308, 5365, 5423, 5480, 5538, 5597, 5655, 5714, 5774, 5833,
    5894, 5954, 6015, 6076, 6138, 6200, 6262, 6325, 6388, 6451, 6515, 6579, 6643, 6708,
    6773, 6839, 6905, 6971, 7038, 7105, 7173, 7240, 7309, 7377, 7446, 7515, 7585, 7655,
    7725, 7796, 7867, 7939, 8011, 8083, 8156
];

/// The byte of sRGB nearest to a linear sample of a 64 bit image, in which 8192 is
/// 1.0. One below zero or above that is cut to it
pub(crate) fn linear_to_srgb(sample: i16) -> u8 {
    SRGB_STEPS.partition_point(|step| *step <= sample) as u8
}

/// The byte nearest to the alpha of a 64 bit image, in which 8192 is 1.0
pub(crate) fn fixed_to_byte(sample: i16) -> u8 {
    ((i32::from(sample).clamp(0, 8192) * 255 + 4096) / 8192) as u8
}
