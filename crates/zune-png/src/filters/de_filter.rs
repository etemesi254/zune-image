/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
#![allow(dead_code)]

#[cfg(feature = "portable-simd")]
use crate::filters::portable_simd;
#[allow(clippy::manual_memcpy)]
pub fn handle_avg(
    prev_row: &[u8], raw: &[u8], current: &mut [u8], components: usize, use_sse4: bool,
) {
    if raw.len() < components || current.len() < components {
        return;
    }
    // compiled for neon, so the CPU has it; no run-time check, which needs std
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        unsafe {
            match components {
                2 => {
                    return crate::filters::neon::defilter_avg_neon::<2>(prev_row, raw, current)
                }
                3 => {
                    return crate::filters::neon::defilter_avg_neon::<3>(prev_row, raw, current)
                }
                4 => {
                    return crate::filters::neon::defilter_avg_neon::<4>(prev_row, raw, current)
                }
                6 => {
                    return crate::filters::neon::defilter_avg_neon::<6>(prev_row, raw, current)
                }
                8 => {
                    return crate::filters::neon::defilter_avg_neon::<8>(prev_row, raw, current)
                }
                _ => (),
            }
        }
    }

    #[cfg(feature = "portable-simd")]
    {
        match components {
            3 => return portable_simd::defilter_avg_generic::<3>(prev_row, raw, current),
            4 => return portable_simd::defilter_avg_generic::<4>(prev_row, raw, current),
            6 => return portable_simd::defilter_avg_generic::<6>(prev_row, raw, current),
            8 => return portable_simd::defilter_avg_generic::<8>(prev_row, raw, current),
            _ => (),
        }
    }

    #[cfg(feature = "sse")]
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    {
        if use_sse4 {
            use crate::filters::sse4::defilter_avg_sse;
            match components {
                1 => return defilter_avg_sse::<1>(prev_row, raw, current),
                2 => return defilter_avg_sse::<2>(prev_row, raw, current),
                3 => return defilter_avg_sse::<3>(prev_row, raw, current),
                4 => return defilter_avg_sse::<4>(prev_row, raw, current),
                6 => return defilter_avg_sse::<6>(prev_row, raw, current),
                8 => return defilter_avg_sse::<8>(prev_row, raw, current),
                _ => (),
            }
        }
    }

    // no simd, so just do it the old fashioned way

    // handle leftmost byte explicitly
    for i in 0..components {
        current[i] = raw[i].wrapping_add(prev_row[i] >> 1);
    }
    // raw length is one row,so always keep it in check
    let end = current.len().min(raw.len()).min(prev_row.len());

    if components > 8 {
        // optimizer hint to tell the compiler that we don't see this ever happening
        return;
    }

    for i in components..end {
        let a = current[i - components];
        let b = prev_row[i];

        // Every byte waits for the one before it, so this is about the fewest steps and not
        // about vectorizing. The sum needs 9 bits
        let average = (u16::from(a) + u16::from(b)) >> 1;

        current[i] = raw[i].wrapping_add(average as u8);
    }
}

#[allow(clippy::manual_memcpy)]
pub fn handle_sub(raw: &[u8], current: &mut [u8], components: usize, use_sse4: bool) {
    if current.len() < components || raw.len() < components {
        return;
    }

    #[cfg(feature = "portable-simd")]
    {
        match components {
            3 => return portable_simd::defilter_sub_generic::<3>(raw, current),
            4 => return portable_simd::defilter_sub_generic::<4>(raw, current),
            6 => return portable_simd::defilter_sub_generic::<6>(raw, current),
            8 => return portable_simd::defilter_sub_generic::<8>(raw, current),
            _ => (),
        }
    }
    // compiled for neon, so the CPU has it; no run-time check, which needs std
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        use crate::filters::neon::{de_filter_sub_neon, de_filter_sub_small_neon};
        unsafe {
            match components {
                1 => return de_filter_sub_small_neon::<1>(raw, current),
                2 => return de_filter_sub_small_neon::<2>(raw, current),
                3 => return de_filter_sub_small_neon::<3>(raw, current),
                4 => return de_filter_sub_small_neon::<4>(raw, current),
                6 => return de_filter_sub_neon::<6>(raw, current),
                8 => return de_filter_sub_neon::<8>(raw, current),
                _ => (),
            }
        }
    }
    #[cfg(feature = "sse")]
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    {
        if use_sse4 {
            use crate::filters::sse4::de_filter_sub_ssse3;
            match components {
                1 => return de_filter_sub_ssse3::<1>(raw, current),
                2 => return de_filter_sub_ssse3::<2>(raw, current),
                3 => return de_filter_sub_ssse3::<3>(raw, current),
                4 => return de_filter_sub_ssse3::<4>(raw, current),
                6 => return de_filter_sub_ssse3::<6>(raw, current),
                8 => return de_filter_sub_ssse3::<8>(raw, current),
                _ => (),
            }
        }
    }
    // handle leftmost byte explicitly
    for i in 0..components {
        current[i] = raw[i];
    }
    // raw length is one row,so always keep it in check
    let end = current.len().min(raw.len());

    for i in components..end {
        let a = current[i - components];
        current[i] = raw[i].wrapping_add(a);
    }
}

pub fn handle_paeth(
    prev_row: &[u8], raw: &[u8], current: &mut [u8], components: usize, use_sse4: bool,
) {
    // On aarch64 the loop below is faster, the conditional selects there make the usual
    // predictor cheap
    if components == 1 && !cfg!(target_arch = "aarch64") {
        return paeth_one_byte(prev_row, raw, current);
    }
    // compiled for neon, so the CPU has it; no run-time check, which needs std
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        use crate::filters::neon::de_filter_paeth_neon;
        unsafe {
            match components {
                2 => return de_filter_paeth_neon::<2>(prev_row, raw, current),
                3 => return de_filter_paeth_neon::<3>(prev_row, raw, current),
                4 => return de_filter_paeth_neon::<4>(prev_row, raw, current),
                6 => return de_filter_paeth_neon::<6>(prev_row, raw, current),
                8 => return de_filter_paeth_neon::<8>(prev_row, raw, current),
                _ => (),
            }
        }
    }
    #[cfg(feature = "sse")]
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    {
        if use_sse4 {
            match components {
                2 => {
                    return crate::filters::sse4::de_filter_paeth_sse41::<2>(prev_row, raw, current)
                }
                3 => {
                    return crate::filters::sse4::de_filter_paeth_sse41::<3>(prev_row, raw, current)
                }
                4 => {
                    return crate::filters::sse4::de_filter_paeth_sse41::<4>(prev_row, raw, current)
                }
                6 => {
                    return crate::filters::sse4::de_filter_paeth_sse41::<6>(prev_row, raw, current)
                }
                8 => {
                    return crate::filters::sse4::de_filter_paeth_sse41::<8>(prev_row, raw, current)
                }
                _ => (),
            }
        }
    }
    let len = current.len().min(raw.len()).min(prev_row.len());

    macro_rules! paeth_loop {
        ($c:expr, $len:expr, $cur:expr, $r:expr, $p:expr) => {{
            let mut i = $c;

            // The ILP-friendly loop: LLVM will completely unroll the `j` loop
            // since `$c` is a constant. R, G, B, and A will compute in parallel.
            while i + ($c - 1) < $len {
                for j in 0..$c {
                    let a = $cur[i + j - $c];
                    let b = $p[i + j];
                    let c_val = $p[i + j - $c];
                    $cur[i + j] = $r[i + j].wrapping_add(paeth(a, b, c_val));
                }
                i += $c;
            }

            // Tail: handle any remaining bytes one at a time
            while i < $len {
                let a = $cur[i - $c];
                let b = $p[i];
                let c_val = $p[i - $c];
                $cur[i] = $r[i].wrapping_add(paeth(a, b, c_val));
                i += 1;
            }
        }};
    }

    if raw.len() < components || current.len() < components {
        return;
    }

    let len = current.len().min(raw.len()).min(prev_row.len());

    // Explicitly restrict the slices to the identical minimum length.
    // This gives LLVM the global proof it needs to drop inner bounds checks.
    let cur = &mut current[..len];
    let r = &raw[..len];
    let p = &prev_row[..len];

    // Leftmost pixel optimization: Paeth(0, b, 0) == b
    for i in 0..components {
        cur[i] = r[i].wrapping_add(p[i]);
    }

    match components {
        1 => paeth_loop!(1, len, cur, r, p),
        2 => paeth_loop!(2, len, cur, r, p),
        3 => paeth_loop!(3, len, cur, r, p),
        4 => paeth_loop!(4, len, cur, r, p),
        6 => paeth_loop!(6, len, cur, r, p),
        8 => paeth_loop!(8, len, cur, r, p),
        _ => paeth_loop!(components, len, cur, r, p),
    }
}

/// What the paeth predictor gives for any `a`, when `b` and `c` are known
///
/// `a` itself, unless `a` is in `start..=start + width`. In there it is `below` if
/// `a < split`, else `above`, and these two are `b` or `c`.
#[derive(Copy, Clone)]
pub(super) struct PaethBounds {
    start: u8,
    width: u8,
    split: u8,
    below: u8,
    above: u8,
}

impl PaethBounds {
    /// With `d = |b - c|`, moving `a` away from `b` towards `c` and beyond, the closest
    /// to `a + b - c` is `b` up to a distance of `d / 2` from `c`, then `c` up to a
    /// distance of `2 * d`, then `a`. On the other side of `b` it is always `a`.
    #[inline(always)]
    fn new(b: u8, c: u8) -> PaethBounds {
        let c_first = b >= c;
        let d = b.abs_diff(c);
        let reach = d.saturating_add(d).saturating_sub(1);

        let start = if c_first { c.saturating_sub(reach) } else { b };
        let end = if c_first { b } else { c.saturating_add(reach) };

        let last_b = c.saturating_add(d / 2);
        let split = if c_first { c.saturating_sub(d / 2) } else { last_b.saturating_add(1) };
        let below = if c_first { c } else { b };
        // `last_b + 1` does not fit in the split when it is 256, then it is always `b`
        let above = if c_first || last_b == 255 { b } else { c };

        PaethBounds { start, width: end - start, split, below, above }
    }
}

/// Undo the paeth filter for images with one byte per pixel
///
/// There is nothing to do in parallel here, as every byte needs the one before it. The
/// time is set by the steps from one byte to the next, and the usual predictor has seven
/// of them. [`PaethBounds`] doesn't depend on the byte to the left, so it is computed
/// for a block at once (which the compiler vectorizes) and leaves three or four steps.
fn paeth_one_byte(prev_row: &[u8], raw: &[u8], current: &mut [u8]) {
    const BLOCK: usize = 64;

    let len = prev_row.len().min(raw.len()).min(current.len());
    let (prev_row, raw, current) = (&prev_row[..len], &raw[..len], &mut current[..len]);
    if len == 0 {
        return;
    }
    // Paeth(0, b, 0) == b
    current[0] = raw[0].wrapping_add(prev_row[0]);
    let mut a = u32::from(current[0]);

    let mut start = [0_u8; BLOCK];
    let mut width = [0_u8; BLOCK];
    let mut split = [0_u8; BLOCK];
    let mut below = [0_u8; BLOCK];
    let mut above = [0_u8; BLOCK];

    let mut pos = 1;
    while pos + BLOCK <= len {
        let up: &[u8; BLOCK] = prev_row[pos..pos + BLOCK].try_into().unwrap();
        let up_left: &[u8; BLOCK] = prev_row[pos - 1..pos - 1 + BLOCK].try_into().unwrap();
        let raw: &[u8; BLOCK] = raw[pos..pos + BLOCK].try_into().unwrap();
        let out: &mut [u8; BLOCK] = (&mut current[pos..pos + BLOCK]).try_into().unwrap();

        for i in 0..BLOCK {
            let bounds = PaethBounds::new(up[i], up_left[i]);
            start[i] = bounds.start;
            width[i] = bounds.width;
            split[i] = bounds.split;
            below[i] = bounds.below.wrapping_add(raw[i]);
            above[i] = bounds.above.wrapping_add(raw[i]);
        }
        // Selects are done with masks, the compiler would use branches for some of them,
        // and these are hard to predict in noisy images
        let mask = |less: u32, than: u32| ((less.wrapping_sub(than) as i32) >> 31) as u32;

        for i in 0..BLOCK {
            let (below, above) = (u32::from(below[i]), u32::from(above[i]));
            let inside = ((below ^ above) & mask(a, u32::from(split[i]))) ^ above;
            let outside = a + u32::from(raw[i]);

            let distance = a.wrapping_sub(u32::from(start[i])) & 0xFF;
            let is_inside = mask(distance, u32::from(width[i]) + 1);

            a = (((inside ^ outside) & is_inside) ^ outside) & 0xFF;
            out[i] = a as u8;
        }
        pos += BLOCK;
    }
    for i in pos..len {
        current[i] = raw[i].wrapping_add(paeth(current[i - 1], prev_row[i], prev_row[i - 1]));
    }
}

pub fn handle_up(prev_row: &[u8], raw: &[u8], current: &mut [u8]) {
    for ((filt, recon), up) in raw.iter().zip(current).zip(prev_row) {
        *recon = (*filt).wrapping_add(*up)
    }
}

/// Handle images with the first scanline as paeth scanline
///
/// Special in that the above row is treated as zero
#[allow(clippy::manual_memcpy)]
pub fn handle_paeth_first(raw: &[u8], current: &mut [u8], components: usize) {
    if raw.len() < components || current.len() < components {
        return;
    }

    // handle leftmost byte explicitly
    for i in 0..components {
        current[i] = raw[i];
    }
    // raw length is one row,so always keep it in check
    let end = current.len().min(raw.len());

    for i in components..end {
        let paeth_res = paeth(current[i - components], 0, 0);
        current[i] = raw[i].wrapping_add(paeth_res)
    }
}

/// Handle images with the fast scanline as an average scanline
///
/// The above row is treated as zero
#[allow(clippy::manual_memcpy)]
pub fn handle_avg_first(raw: &[u8], current: &mut [u8], components: usize) {
    if raw.len() < components || current.len() < components {
        return;
    }

    // handle leftmost byte explicitly
    for i in 0..components {
        current[i] = raw[i];
    }
    // raw length is one row,so always keep it in check
    let end = current.len().min(raw.len());

    for i in components..end {
        let avg = current[i - components] >> 1;
        current[i] = raw[i].wrapping_add(avg)
    }
}

#[inline(always)]
pub fn paeth(a: u8, b: u8, c: u8) -> u8 {
    // FROM STB
    // This formulation looks very different from the reference in the PNG spec, but is
    // actually equivalent and has favorable data dependencies and admits straightforward
    // generation of branch-free code, which helps performance significantly.

    let a = i32::from(a);
    let b = i32::from(b);
    let c = i32::from(c);
    let thresh = c * 3 - (a + b);
    let lo = if a < b { a } else { b };
    let hi = if a < b { b } else { a };

    let t0 = if hi <= thresh { lo } else { c };
    let t1 = if thresh <= lo { hi } else { t0 };
    t1 as u8
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    /// The predictor as defined in the PNG specification
    fn specification(a: u8, b: u8, c: u8) -> u8 {
        let p = i32::from(a) + i32::from(b) - i32::from(c);
        let distance = |x: u8| (p - i32::from(x)).abs();
        if distance(a) <= distance(b) && distance(a) <= distance(c) {
            a
        } else if distance(b) <= distance(c) {
            b
        } else {
            c
        }
    }

    #[test]
    fn paeth_bounds_match_the_specification_for_every_value() {
        for b in 0..=255_u8 {
            for c in 0..=255_u8 {
                let bounds = PaethBounds::new(b, c);
                for a in 0..=255_u8 {
                    let predicted = if a.wrapping_sub(bounds.start) > bounds.width {
                        a
                    } else if a < bounds.split {
                        bounds.below
                    } else {
                        bounds.above
                    };
                    assert_eq!(predicted, specification(a, b, c), "a {a}, b {b}, c {c}");
                    assert_eq!(paeth(a, b, c), predicted);
                }
            }
        }
    }

    #[test]
    fn paeth_one_byte_matches_the_specification_for_every_width() {
        for len in (0..200).chain([2500]) {
            let prev: Vec<u8> = (0..len).map(|i| (i * 91 + i / 7) as u8).collect();
            let raw: Vec<u8> = (0..len).map(|i| (i * 57 + i / 3) as u8).collect();
            let mut expected = vec![0xAA; len + 3];
            for i in 0..len {
                let (a, c) = if i == 0 { (0, 0) } else { (expected[i - 1], prev[i - 1]) };
                expected[i] = raw[i].wrapping_add(specification(a, prev[i], c));
            }
            let mut out = vec![0xAA; len + 3];
            paeth_one_byte(&prev, &raw, &mut out);
            assert_eq!(out, expected, "{len} pixels");
        }
    }
}
