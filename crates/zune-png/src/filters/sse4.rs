/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Sse capable defilter routines.
//!
//! These techniques enable faster png de-filtering in
//! situations where sse is available i.e on x86 arch
//!
//! They are derived from the amazing [spng](https://github.com/randy408/libspng)
//!
//! which derived them from libpng and hence they are governed by that license

// COPYRIGHT NOTICE, DISCLAIMER, and LICENSE
// =========================================
//
// PNG Reference Library License version 2
// ---------------------------------------
//
//  * Copyright (c) 1995-2022 The PNG Reference Library Authors.
//  * Copyright (c) 2018-2022 Cosmin Truta.
//  * Copyright (c) 2000-2002, 2004, 2006-2018 Glenn Randers-Pehrson.
//  * Copyright (c) 1996-1997 Andreas Dilger.
//  * Copyright (c) 1995-1996 Guy Eric Schalnat, Group 42, Inc.
//
// The software is supplied "as is", without warranty of any kind,
// express or implied, including, without limitation, the warranties
// of merchantability, fitness for a particular purpose, title, and
// non-infringement.  In no event shall the Copyright owners, or
// anyone distributing the software, be liable for any damages or
// other liability, whether in contract, tort or otherwise, arising
// from, out of, or in connection with the software, or the use or
// other dealings in the software, even if advised of the possibility
// of such damage.
//
// Permission is hereby granted to use, copy, modify, and distribute
// this software, or portions hereof, for any purpose, without fee,
// subject to the following restrictions:
//
//  1. The origin of this software must not be misrepresented; you
//     must not claim that you wrote the original software.  If you
//     use this software in a product, an acknowledgment in the product
//     documentation would be appreciated, but is not required.
//
//  2. Altered source versions must be plainly marked as such, and must
//     not be misrepresented as being the original software.
//
//  3. This Copyright notice may not be removed or altered from any
//     source or altered source distribution.
//
//
// PNG Reference Library License version 1 (for libpng 0.5 through 1.6.35)
// -----------------------------------------------------------------------
//
// libpng versions 1.0.7, July 1, 2000, through 1.6.35, July 15, 2018 are
// Copyright (c) 2000-2002, 2004, 2006-2018 Glenn Randers-Pehrson, are
// derived from libpng-1.0.6, and are distributed according to the same
// disclaimer and license as libpng-1.0.6 with the following individuals
// added to the list of Contributing Authors:
//
//     Simon-Pierre Cadieux
//     Eric S. Raymond
//     Mans Rullgard
//     Cosmin Truta
//     Gilles Vollant
//     James Yu
//     Mandar Sahastrabuddhe
//     Google Inc.
//     Vadim Barkov
//
// and with the following additions to the disclaimer:
//
//     There is no warranty against interference with your enjoyment of
//     the library or against infringement.  There is no warranty that our
//     efforts or the library will fulfill any of your particular purposes
//     or needs.  This library is provided with all faults, and the entire
//     risk of satisfactory quality, performance, accuracy, and effort is
//     with the user.
//
// Some files in the "contrib" directory and some configure-generated
// files that are distributed with libpng have other copyright owners, and
// are released under other open source licenses.
//
// libpng versions 0.97, January 1998, through 1.0.6, March 20, 2000, are
// Copyright (c) 1998-2000 Glenn Randers-Pehrson, are derived from
// libpng-0.96, and are distributed according to the same disclaimer and
// license as libpng-0.96, with the following individuals added to the
// list of Contributing Authors:
//
//     Tom Lane
//     Glenn Randers-Pehrson
//     Willem van Schaik
//
// libpng versions 0.89, June 1996, through 0.96, May 1997, are
// Copyright (c) 1996-1997 Andreas Dilger, are derived from libpng-0.88,
// and are distributed according to the same disclaimer and license as
// libpng-0.88, with the following individuals added to the list of
// Contributing Authors:
//
//     John Bowler
//     Kevin Bracey
//     Sam Bushell
//     Magnus Holmgren
//     Greg Roelofs
//     Tom Tanner
//
// Some files in the "scripts" directory have other copyright owners,
// but are released under this license.
//
// libpng versions 0.5, May 1995, through 0.88, January 1996, are
// Copyright (c) 1995-1996 Guy Eric Schalnat, Group 42, Inc.
//
// For the purposes of this copyright and license, "Contributing Authors"
// is defined as the following set of individuals:
//
//     Andreas Dilger
//     Dave Martindale
//     Guy Eric Schalnat
//     Paul Schmidt
//     Tim Wegner
//
// The PNG Reference Library is supplied "AS IS".  The Contributing
// Authors and Group 42, Inc. disclaim all warranties, expressed or
// implied, including, without limitation, the warranties of
// merchantability and of fitness for any purpose.  The Contributing
// Authors and Group 42, Inc. assume no liability for direct, indirect,
// incidental, special, exemplary, or consequential damages, which may
// result from the use of the PNG Reference Library, even if advised of
// the possibility of such damage.
//
// Permission is hereby granted to use, copy, modify, and distribute this
// source code, or portions hereof, for any purpose, without fee, subject
// to the following restrictions:
//
//  1. The origin of this source code must not be misrepresented.
//
//  2. Altered versions must be plainly marked as such and must not
//     be misrepresented as being the original source.
//
//  3. This Copyright notice may not be removed or altered from any
//     source or altered source distribution.
//
// The Contributing Authors and Group 42, Inc. specifically permit,
// without fee, and encourage the use of this source code as a component
// to supporting the PNG file format in commercial products.  If you use
// this source code in a product, acknowledgment is not required but would
// be appreciated.

//  Safety of Platform specific intrinsics
// ---------------------------------------------
//
// To correctly support non std variants we depend on compilation strategies
// , when zune-core is compiled, it either chooses dynamic platform detection using
// is_x86_feature_detected!!() if we link to std or we choose based on compilation strategies
//
// Here we offer another check to see if we have the features, but that only works for non-std variants
// since the feature detection needs linking to std.
//
//

#![cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
#![cfg(feature = "sse")]

#[cfg(all(target_arch = "x86", target_feature = "sse2"))]
use core::arch::x86::*;
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
use core::arch::x86_64::*;

/// Undo the sub filter: every pixel is the sum of all the ones before it in the row.
///
/// Adds up 16 bytes at once: after adding the vector to itself moved by 1, 2, 4..
/// pixels every pixel holds the sum of the ones before it in the vector, and the last
/// pixel of the previous vector is added to all of them.
#[target_feature(enable = "ssse3")]
fn de_filter_sub_ssse3_inner<const SIZE: usize>(raw: &[u8], current: &mut [u8]) {
    let len = raw.len().min(current.len());
    let (raw, current) = (&raw[..len], &mut current[..len]);

    // whole pixels in 16 bytes
    let step = 16 - 16 % SIZE;
    // repeats the last whole pixel
    let mut repeat_last = [0_u8; 16];
    for (i, index) in repeat_last.iter_mut().enumerate() {
        *index = (step - SIZE + i % SIZE) as u8;
    }
    let repeat_last: __m128i = bytemuck::cast(repeat_last);

    let mut previous = _mm_setzero_si128();
    let mut pos = 0;

    macro_rules! add_shifted {
        ($sum:ident, $($bytes:literal),+) => {{
            $($sum = _mm_add_epi8($sum, _mm_slli_si128::<$bytes>($sum));)+
        }};
    }

    while pos + 16 <= len {
        let mut sum: __m128i = bytemuck::pod_read_unaligned(&raw[pos..pos + 16]);
        match SIZE {
            1 => add_shifted!(sum, 1, 2, 4, 8),
            2 => add_shifted!(sum, 2, 4, 8),
            3 => add_shifted!(sum, 3, 6, 12),
            4 => add_shifted!(sum, 4, 8),
            6 => add_shifted!(sum, 6),
            8 => add_shifted!(sum, 8),
            _ => unreachable!(),
        }
        sum = _mm_add_epi8(sum, previous);
        previous = _mm_shuffle_epi8(sum, repeat_last);

        // for 3 and 6 byte pixels the last bytes are part of the next pixel, and are
        // overwritten
        current[pos..pos + 16].copy_from_slice(bytemuck::bytes_of(&sum));
        pos += step;
    }
    for i in pos..len {
        let left = if i < SIZE { 0 } else { current[i - SIZE] };
        current[i] = raw[i].wrapping_add(left);
    }
}

pub fn de_filter_sub_ssse3<const SIZE: usize>(raw: &[u8], current: &mut [u8]) {
    #[cfg(feature = "std")]
    {
        if !is_x86_feature_detected!("ssse3") {
            panic!("Internal error, calling platform specific function where not supported")
        }
    }
    unsafe { de_filter_sub_ssse3_inner::<SIZE>(raw, current) }
}

/// Load one pixel of `SIZE` bytes
///
/// Reads 4 bytes for pixels up to 4 bytes, and 8 bytes for larger ones. The extra
/// bytes end up in lanes that the next pixel overwrites
#[inline]
#[target_feature(enable = "sse2")]
fn load_pixel<const SIZE: usize>(bytes: &[u8]) -> __m128i {
    let pixel = if SIZE <= 4 {
        u64::from(u32::from_le_bytes(bytes[..4].try_into().unwrap()))
    } else {
        u64::from_le_bytes(bytes[..8].try_into().unwrap())
    };
    bytemuck::cast([pixel, 0])
}

/// Undo the paeth filter for one pixel
///
/// `a` (left) and the result have 16 bits per lane, `b` (up), `c` (upper left) and
/// `raw` are bytes.
///
/// The predictor is the one from stb_image.h (by Fabian Giesen), see
/// [`paeth`](super::de_filter::paeth) for the scalar version:
///
/// ```text
/// thresh = 3*c - b - a
/// if thresh <= min(a, b) => max(a, b)
/// else if thresh >= max(a, b) => min(a, b)
/// else => c
/// ```
///
/// Every pixel waits for the one on its left, so the speed is set by the longest
/// chain of instructions from `a` to the result. `3*c - b` doesn't need `a` and has
/// to stay out of that chain. It is a `maddubs` since the compiler rewrites separate
/// additions and subtractions to `3*c - (a + b)`, which puts one more in the chain
#[inline]
#[target_feature(enable = "sse4.1")]
fn paeth_pixel_sse41(a: __m128i, b: __m128i, c: __m128i, raw: __m128i) -> __m128i {
    let zero = _mm_setzero_si128();
    // bytes (3, -1) in every lane
    let weights = _mm_set1_epi16(i16::from_le_bytes([3, 0xff]));
    let three_c_minus_b = _mm_maddubs_epi16(_mm_unpacklo_epi8(c, b), weights);
    let thresh = _mm_sub_epi16(three_c_minus_b, a);

    let b = _mm_unpacklo_epi8(b, zero);
    let c = _mm_unpacklo_epi8(c, zero);
    let raw = _mm_unpacklo_epi8(raw, zero);

    let lo = _mm_min_epi16(a, b);
    let hi = _mm_max_epi16(a, b);

    let lo_or_c = _mm_blendv_epi8(lo, c, _mm_cmpgt_epi16(hi, thresh));
    let nearest = _mm_blendv_epi8(hi, lo_or_c, _mm_cmpgt_epi16(thresh, lo));

    // add modulo 256, the high byte of every lane is zero
    _mm_add_epi8(raw, nearest)
}

#[target_feature(enable = "sse4.1")]
fn de_filter_paeth_sse41_inner<const SIZE: usize>(
    prev_row: &[u8], raw: &[u8], current: &mut [u8],
) {
    // Bytes read and written per pixel. For 3 and 6 byte pixels this spills into
    // the next pixel, which is then overwritten. Going through a 16 byte buffer
    // instead would stall on every load, as it was just written in smaller pieces
    let width = if SIZE <= 4 { 4 } else { 8 };

    let len = prev_row.len().min(raw.len()).min(current.len());
    let len = len - len % SIZE;
    let (prev_row, raw, current) = (&prev_row[..len], &raw[..len], &mut current[..len]);

    // a = left, c = upper left
    let mut a = _mm_setzero_si128();
    let mut c = _mm_setzero_si128();
    let mut pos = 0;

    while pos + width <= len {
        let b = load_pixel::<SIZE>(&prev_row[pos..pos + width]);
        let x = load_pixel::<SIZE>(&raw[pos..pos + width]);

        a = paeth_pixel_sse41(a, b, c, x);
        c = b;

        let pixel: [u8; 16] = bytemuck::cast(_mm_packus_epi16(a, a));
        current[pos..pos + width].copy_from_slice(&pixel[..width]);
        pos += SIZE;
    }

    // the last pixels have no room for the wider read and write
    while pos < len {
        let (mut up, mut last) = ([0_u8; 8], [0_u8; 8]);
        up[..SIZE].copy_from_slice(&prev_row[pos..pos + SIZE]);
        last[..SIZE].copy_from_slice(&raw[pos..pos + SIZE]);
        let b = load_pixel::<SIZE>(&up);

        a = paeth_pixel_sse41(a, b, c, load_pixel::<SIZE>(&last));
        c = b;

        let pixel: [u8; 16] = bytemuck::cast(_mm_packus_epi16(a, a));
        current[pos..pos + SIZE].copy_from_slice(&pixel[..SIZE]);
        pos += SIZE;
    }
}

pub fn de_filter_paeth_sse41<const SIZE: usize>(prev_row: &[u8], raw: &[u8], current: &mut [u8]) {
    #[cfg(feature = "std")]
    {
        if !is_x86_feature_detected!("sse4.1") {
            panic!("Internal error, calling platform specific function where not supported")
        }
    }
    unsafe {
        de_filter_paeth_sse41_inner::<SIZE>(prev_row, raw, current);
    }
}

/// Undo the average filter, `out = raw + (left + up) / 2`
///
/// SSE only has an average that rounds up. Correcting it takes more instructions, and
/// every pixel has to wait for the one on its left. But rounding up the average of the
/// inverted values is the inverse of rounding down: `!((a + b) / 2) == avg(!a, !b)`.
/// So keep the left pixel inverted, then the next inverted pixel is
/// `!(raw + !avg(!a, !b)) == avg(!a, !b) - raw`, which is only two instructions.
#[target_feature(enable = "sse2")]
fn defilter_avg_sse2_inner<const SIZE: usize>(
    prev_row: &[u8], raw: &[u8], current: &mut [u8]
) {
    // see `de_filter_paeth_sse41_inner`
    let width = if SIZE <= 4 { 4 } else { 8 };

    let len = prev_row.len().min(raw.len()).min(current.len());
    let (prev_row, raw, current) = (&prev_row[..len], &raw[..len], &mut current[..len]);

    let ones = _mm_set1_epi8(-1);
    let mut inverted = ones;
    let mut pos = 0;

    while pos + width <= len {
        let up = load_pixel::<SIZE>(&prev_row[pos..pos + width]);
        let x = load_pixel::<SIZE>(&raw[pos..pos + width]);

        inverted = _mm_sub_epi8(_mm_avg_epu8(inverted, _mm_xor_si128(up, ones)), x);

        let pixel: [u8; 16] = bytemuck::cast(_mm_xor_si128(inverted, ones));
        current[pos..pos + width].copy_from_slice(&pixel[..width]);
        pos += SIZE;
    }
    for i in pos..len {
        let left = if i < SIZE { 0 } else { current[i - SIZE] };
        let average = (u16::from(left) + u16::from(prev_row[i])) / 2;
        current[i] = raw[i].wrapping_add(average as u8);
    }
}

pub fn defilter_avg_sse<const SIZE: usize>(prev_row: &[u8], raw: &[u8], current: &mut [u8]) {
    #[cfg(feature = "std")]
    {
        if !is_x86_feature_detected!("sse2") {
            panic!("Internal error, calling platform specific function where not supported")
        }
    }
    unsafe {
        defilter_avg_sse2_inner::<SIZE>(prev_row, raw, current);
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use crate::filters::de_filter::handle_paeth;

    /// Run every (a, b, c) through the kernel, against the definition in the PNG
    /// specification
    #[test]
    fn paeth_matches_the_specification() {
        fn specification(a: u8, b: u8, c: u8) -> u8 {
            let (pa, pb, pc) = (i32::from(a), i32::from(b), i32::from(c));
            let p = pa + pb - pc;
            let (pa, pb, pc) = ((p - pa).abs(), (p - pb).abs(), (p - pc).abs());
            if pa <= pb && pa <= pc {
                a
            } else if pb <= pc {
                b
            } else {
                c
            }
        }
        if !is_x86_feature_detected!("sse4.1") {
            return;
        }
        for c in 0..=255_u8 {
            for b in 0..=255_u8 {
                // two pixels, the first one sets the left and upper left of the second
                let prev = [c, c, c, c, c, c, c, c, b, b, b, b, b, b, b, b];
                for a in (0..=255_u8).step_by(8) {
                    let left: [u8; 8] = core::array::from_fn(|i| a + i as u8);
                    let mut raw = [0; 16];
                    for (raw, left) in raw.iter_mut().zip(left) {
                        *raw = left.wrapping_sub(c);
                    }
                    let mut out = [0; 16];
                    de_filter_paeth_sse41::<8>(&prev, &raw, &mut out);
                    assert_eq!(out[..8], left);
                    assert_eq!(out[8..], left.map(|a| specification(a, b, c)), "b {b}, c {c}");
                }
            }
        }
    }

    /// Short rows and the last pixel must match the scalar loop and stay in bounds
    #[test]
    fn paeth_matches_scalar_for_every_width() {
        fn check<const SIZE: usize>() {
            for pixels in 1..70 {
                let len = pixels * SIZE;
                let prev: Vec<u8> = (0..len).map(|i| (i * 91 + i / 7) as u8).collect();
                let raw: Vec<u8> = (0..len).map(|i| (i * 57 + i / 3) as u8).collect();
                let mut expected = vec![0xAA; len + 5];
                handle_paeth(&prev, &raw, &mut expected, SIZE, false);
                let mut out = vec![0xAA; len + 5];
                de_filter_paeth_sse41::<SIZE>(&prev, &raw, &mut out);
                assert_eq!(out, expected, "{SIZE} bytes, {pixels} pixels");
            }
        }
        if !is_x86_feature_detected!("sse4.1") {
            return;
        }
        check::<2>();
        check::<3>();
        check::<4>();
        check::<6>();
        check::<8>();
    }

    #[test]
    fn sub_and_average_match_the_specification_for_every_width() {
        fn check<const SIZE: usize>() {
            for pixels in 1..70 {
                let len = pixels * SIZE;
                let prev: Vec<u8> = (0..len).map(|i| (i * 91 + i / 7) as u8).collect();
                let raw: Vec<u8> = (0..len).map(|i| (i * 57 + i / 3) as u8).collect();
                let mut sub = vec![0xAA; len + 5];
                let mut average = vec![0xAA; len + 5];
                for i in 0..len {
                    let (a, b) = if i < SIZE { (0, 0) } else { (sub[i - SIZE], average[i - SIZE]) };
                    sub[i] = raw[i].wrapping_add(a);
                    average[i] =
                        raw[i].wrapping_add(((u16::from(b) + u16::from(prev[i])) / 2) as u8);
                }
                let mut out = vec![0xAA; len + 5];
                defilter_avg_sse::<SIZE>(&prev, &raw, &mut out);
                assert_eq!(out, average, "average, {SIZE} bytes, {pixels} pixels");

                if is_x86_feature_detected!("ssse3") {
                    let mut out = vec![0xAA; len + 5];
                    de_filter_sub_ssse3::<SIZE>(&raw, &mut out);
                    assert_eq!(out, sub, "sub, {SIZE} bytes, {pixels} pixels");
                }
            }
        }
        check::<1>();
        check::<2>();
        check::<3>();
        check::<4>();
        check::<6>();
        check::<8>();
    }
}
