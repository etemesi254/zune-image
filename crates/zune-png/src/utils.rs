/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Utilities required by multiple implementations
//! that help to do small things
use zune_core::bit_depth::BitDepth;

use crate::decoder::PLTEEntry;
use crate::enums::PngColor;

/// Return true if the system is little endian
pub const fn is_le() -> bool {
    // see if le and be conversion return the same number
    cfg!(target_endian = "little")
}

pub(crate) fn expand_palette(
    input: &[u8], out: &mut [u8], palette: &[PLTEEntry; 256], components: usize,
) {
    if components == 3 {
        // Eight pixels at a time, every pixel is written as four bytes and the next one
        // overwrites the extra byte. The fixed sizes leave one bounds check per block.
        //
        // The last pixel of a block writes one byte of the next one, so the final
        // pixels are written by the loop below
        const PIXELS: usize = 8;
        const BLOCK: usize = PIXELS * 3 + 1;

        let pixels = input.len().min(out.len() / 3);
        let mut done = 0;

        while done + PIXELS < pixels {
            let (Some(in_px), Some(px)) = (
                input[done..].first_chunk::<PIXELS>(),
                out[done * 3..].first_chunk_mut::<BLOCK>(),
            ) else {
                break;
            };
            macro_rules! write_pixels {
                ($($i:literal)*) => {
                    $(px[$i * 3..$i * 3 + 4].copy_from_slice(&palette[usize::from(in_px[$i])].0);)*
                };
            }
            write_pixels!(0 1 2 3 4 5 6 7);
            done += PIXELS;
        }

        for (in_px, px) in input[done..pixels]
            .iter()
            .zip(out[done * 3..].chunks_exact_mut(3))
        {
            px.copy_from_slice(&palette[usize::from(*in_px)].0[..3]);
        }
    } else if components == 4 {
        let mut out_chunks = out.chunks_exact_mut(8);
        let mut input_iter = input.chunks_exact(2);

        for (in_px, px) in input_iter.by_ref().zip(out_chunks.by_ref()) {
            let entry0 = palette[usize::from(in_px[0])];
            let entry1 = palette[usize::from(in_px[1])];

            px[0..4].copy_from_slice(&entry0.0);
            px[4..8].copy_from_slice(&entry1.0);
        }

        let rem_in = input_iter.remainder();
        let rem_out = out_chunks.into_remainder();
        for (in_px, px) in rem_in.iter().zip(rem_out.chunks_exact_mut(4)) {
            let entry = palette[usize::from(*in_px)];
            px.copy_from_slice(&entry.0)
        }
    }
}

pub(crate) fn expand_palette_sub_byte(
    input: &[u8],
    out: &mut [u8],
    palette: &[PLTEEntry; 256],
    components: usize,
    depth: u8,
    width: usize, // We need width to avoid over-writing trailing padding bits
) {
    let mut px_processed = 0;

    if depth == 4 {
        let out_bytes_per_loop = components * 2; // 2 pixels per byte
        let mut out_chunks = out.chunks_mut(out_bytes_per_loop);

        for (&in_byte, out_chunk) in input.iter().zip(out_chunks.by_ref()) {
            if px_processed >= width {
                break;
            }

            let entry0 = &palette[usize::from((in_byte >> 4) & 0x0F)];
            let entry1 = &palette[usize::from(in_byte & 0x0F)];

            out_chunk[0..3].copy_from_slice(&entry0.0[0..3]);

            if components == 4 {
                out_chunk[3] = entry0.0[3];
            }

            let offset = components;
            if px_processed + 1 < width {
                out_chunk[offset..offset + 3].copy_from_slice(&entry1.0[..3]);

                if components == 4 {
                    out_chunk[offset + 3] = entry1.0[3];
                }
            }
            px_processed += 2;
        }
    } else if depth == 2 {
        let out_bytes_per_loop = components * 4; // 4 pixels per byte
        let mut out_chunks = out.chunks_mut(out_bytes_per_loop);

        for (&in_byte, out_chunk) in input.iter().zip(out_chunks.by_ref()) {
            if px_processed >= width {
                break;
            }

            for i in 0..4 {
                if px_processed + i >= width {
                    break;
                }
                let shift = 6 - (i * 2);
                let entry = &palette[usize::from((in_byte >> shift) & 0x03)];
                let offset = i * components;

                out_chunk[offset..offset + 3].copy_from_slice(&entry.0[..3]);

                if components == 4 {
                    out_chunk[offset + 3] = entry.0[3];
                }
            }
            px_processed += 4;
        }
    } else if depth == 1 {
        let out_bytes_per_loop = components * 8; // 8 pixels per byte
        let mut out_chunks = out.chunks_mut(out_bytes_per_loop);

        for (&in_byte, out_chunk) in input.iter().zip(out_chunks.by_ref()) {
            if px_processed >= width {
                break;
            }

            for i in 0..8 {
                if px_processed + i >= width {
                    break;
                }
                let shift = 7 - i;
                let entry = &palette[usize::from((in_byte >> shift) & 0x01)];

                let offset = i * components;
                out_chunk[offset..offset + 3].copy_from_slice(&entry.0[..3]);

                if components == 4 {
                    out_chunk[offset + 3] = entry.0[3];
                }
            }
            px_processed += 8;
        }
    }
}
/// Expand an image filling the tRNS chunks
///
/// # Arguments
///
/// * `out`:  The output we are to expand
/// * `color`: Input color space
/// * `trns_bytes`:  The tRNS bytes present for the images
/// * `depth`:  The depth of the image
///
pub fn expand_trns<const SIXTEEN_BITS: bool>(
    input: &[u8], out: &mut [u8], color: PngColor, trns_bytes: [u16; 4], depth: u8,
) {
    const DEPTH_SCALE_TABLE: [u8; 9] = [0, 0xff, 0x55, 0, 0x11, 0, 0, 0, 0x01];

    // for images whose color types are not paletted
    // presence of a tRNS chunk indicates that the image
    // has transparency.
    //
    // When the pixel specified  in the tRNS chunk is encountered in the resulting stream,
    // it is to be treated as fully transparent.
    // We indicate that by replacing the pixel with pixel+alpha and setting alpha to be zero;
    // to indicate fully transparent.
    if SIXTEEN_BITS {
        match color {
            PngColor::Luma => {
                let trns_byte = trns_bytes[0].to_be_bytes();

                for (in_chunk, chunk) in input.chunks_exact(2).zip(out.chunks_exact_mut(4)) {
                    chunk[..2].copy_from_slice(in_chunk);

                    if trns_byte != &in_chunk[0..2] {
                        chunk[2] = 255;
                        chunk[3] = 255;
                    } else {
                        chunk[2] = 0;
                        chunk[3] = 0;
                    }
                }
            }
            PngColor::RGB => {
                let r = trns_bytes[0].to_be_bytes();
                let g = trns_bytes[1].to_be_bytes();
                let b = trns_bytes[2].to_be_bytes();

                // copy all trns chunks into one big vector
                let mut all: [u8; 6] = [0; 6];

                all[0..2].copy_from_slice(&r);
                all[2..4].copy_from_slice(&g);
                all[4..6].copy_from_slice(&b);

                for (in_chunk, chunk) in input.chunks_exact(6).zip(out.chunks_exact_mut(8)) {
                    chunk[..6].copy_from_slice(in_chunk);

                    // the read does not match the bytes
                    // so set it to opaque
                    if all != &in_chunk[..6] {
                        chunk[6] = 255;
                        chunk[7] = 255;
                    } else {
                        chunk[6] = 0;
                        chunk[7] = 0;
                    }
                }
            }
            _ => unreachable!(),
        }
    } else {
        match color {
            PngColor::Luma => {
                let scale = DEPTH_SCALE_TABLE[usize::from(depth)];

                let depth_mask = (1_u16 << depth) - 1;
                let trns_byte = (((trns_bytes[0]) & 255 & depth_mask) as u8) * scale;

                for (in_byte, chunk) in input.iter().zip(out.chunks_exact_mut(2)) {
                    chunk[0] = *in_byte;
                    chunk[1] = u8::from(*in_byte != trns_byte) * 255;
                }
            }
            PngColor::RGB => {
                let depth_mask = (1_u16 << depth) - 1;

                let scale = DEPTH_SCALE_TABLE[usize::from(depth)];

                let r = (trns_bytes[0] & 255 & depth_mask) as u8 * scale;
                let g = (trns_bytes[1] & 255 & depth_mask) as u8 * scale;
                let b = (trns_bytes[2] & 255 & depth_mask) as u8 * scale;

                let r_matrix = [r, g, b];

                for (in_chunk, chunk) in input.chunks_exact(3).zip(out.chunks_exact_mut(4)) {
                    let mask = &in_chunk[0..3] != &r_matrix;

                    chunk[0..3].copy_from_slice(in_chunk);
                    chunk[3] = 255 * u8::from(mask);
                }
            }
            _ => unreachable!(),
        }
    }
}

/// Expand bits to bytes expand images with less than 8 bpp
pub(crate) fn expand_bits_to_byte(
    width: usize, depth: usize, out_n: usize, plte_present: bool, input: &[u8], out: &mut [u8],
) {
    let scale = if plte_present {
        // When a palette is used we only separate the indexes in this pass,
        // the palette pass will convert indexes to the right colors later.
        1
    } else {
        match depth {
            1 => 0xFF,
            2 => 0x55,
            4 => 0x11,
            _ => return,
        }
    };

    let out = &mut out[..width * out_n];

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

/// Add an alpha channel to an image with no alpha
///
/// This feels the alpha channel with 255 or 65535 depending on image depth
pub(crate) fn add_alpha(input: &[u8], output: &mut [u8], colorspace: PngColor, depth: BitDepth) {
    match (colorspace, depth) {
        (PngColor::Luma, BitDepth::Eight) => {
            for (in_array, out_chunk) in input.iter().zip(output.chunks_exact_mut(2)) {
                out_chunk[0] = *in_array;
                out_chunk[1] = 255;
            }
        }
        (PngColor::Luma, BitDepth::Sixteen) => {
            for (in_array, out_chunk) in input.chunks_exact(2).zip(output.chunks_exact_mut(4)) {
                out_chunk[0..2].copy_from_slice(in_array);
                out_chunk[2] = 255;
                out_chunk[3] = 255;
            }
        }
        (PngColor::RGB, BitDepth::Eight) => {
            for (in_array, out_chunk) in input.chunks_exact(3).zip(output.chunks_exact_mut(4)) {
                out_chunk[0..3].copy_from_slice(in_array);
                out_chunk[3] = 255;
            }
        }
        (PngColor::RGB, BitDepth::Sixteen) => {
            for (in_array, out_chunk) in input.chunks_exact(6).zip(output.chunks_exact_mut(8)) {
                out_chunk[0..6].copy_from_slice(in_array);
                out_chunk[6] = 255;
                out_chunk[7] = 255;
            }
        }
        (a, b) => {
            panic!("Unknown combination of depth {a:?} and color type for expand alpha {b:?}")
        }
    }
}

pub fn convert_u16_to_u8_slice(slice: &mut [u16]) -> &mut [u8] {
    bytemuck::cast_slice_mut(slice)
}

#[cfg(test)]
mod palette_tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::expand_palette;
    use crate::decoder::PLTEEntry;

    /// The block loop writes past each pixel, every width has to end at the right byte
    #[test]
    fn palette_expansion_matches_a_lookup_per_pixel() {
        let mut palette = [PLTEEntry::default(); 256];
        for (i, entry) in palette.iter_mut().enumerate() {
            let i = i as u8;
            entry.0 = [i, i.wrapping_mul(7), i ^ 0x5A, i.wrapping_add(99)];
        }
        for components in [3, 4] {
            for width in 0..70 {
                let input: Vec<u8> = (0..width).map(|x| (x * 37 + 11) as u8).collect();
                let expected: Vec<u8> = input
                    .iter()
                    .flat_map(|x| palette[usize::from(*x)].0[..components].to_vec())
                    .collect();
                let mut out = vec![0; width * components];
                expand_palette(&input, &mut out, &palette, components);
                assert_eq!(out, expected, "width {width}, components {components}");
            }
        }
    }
}
