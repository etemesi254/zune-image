#![cfg(all(target_arch = "aarch64", target_feature = "neon"))]

use core::arch::aarch64::*;

#[inline]
#[target_feature(enable = "neon")]
pub unsafe fn de_filter_sub_neon<const SIZE: usize>(raw: &[u8], current: &mut [u8]) {
    let len = raw.len();
    let full_chunks = len / SIZE;
    let remainder = len % SIZE;

    let mut a = vdupq_n_u8(0);

    // Chunks where we have >= 16 bytes from chunk start in both `raw` and `current`.
    let safe_chunks = if len >= 16 { (len - 16) / SIZE } else { 0 };

    // Safe interior: safe slicing guarantees we don't exceed the slice bounds.
    for i in 0..safe_chunks {
        let start = i * SIZE;

        let raw_slice = &raw[start..];
        let out_slice = &mut current[start..];

        unsafe {
            let d = vld1q_u8(raw_slice.as_ptr());
            a = vaddq_u8(d, a);
            vst1q_u8(out_slice.as_mut_ptr(), a);
        }
    }

    // Remaining chunks (last full chunk(s) + remainder): use staging buffer
    let mut zero = [0u8; 16];

    for i in safe_chunks..full_chunks {
        let start = i * SIZE;
        let end = start + SIZE;

        zero[..SIZE].copy_from_slice(&raw[start..end]);

        unsafe {
            let d = vld1q_u8(zero.as_ptr());
            a = vaddq_u8(d, a);
            vst1q_u8(zero.as_mut_ptr(), a);
        }

        current[start..end].copy_from_slice(&zero[..SIZE]);
    }

    // Remainder (< SIZE bytes)
    if remainder > 0 {
        zero = [0u8; 16];
        let start = full_chunks * SIZE;

        zero[..remainder].copy_from_slice(&raw[start..]);

        unsafe {
            let d = vld1q_u8(zero.as_ptr());
            a = vaddq_u8(d, a);
            vst1q_u8(zero.as_mut_ptr(), a);
        }

        current[start..].copy_from_slice(&zero[..remainder]);
    }
}

/// Load 16 bytes
#[inline]
#[target_feature(enable = "neon")]
fn load_16(bytes: &[u8; 16]) -> uint8x16_t {
    // SAFETY: the array has the 16 bytes that are read, and there is no alignment
    // requirement
    unsafe { vld1q_u8(bytes.as_ptr()) }
}

/// Drop the first pixel of `SIZE` bytes and move the others down.
///
/// The dropped pixel ends up at the top, it is not used there
#[inline]
#[target_feature(enable = "neon")]
fn next_pixel<const SIZE: usize>(pixels: uint8x16_t) -> uint8x16_t {
    match SIZE {
        2 => vextq_u8::<2>(pixels, pixels),
        3 => vextq_u8::<3>(pixels, pixels),
        4 => vextq_u8::<4>(pixels, pixels),
        6 => vextq_u8::<6>(pixels, pixels),
        8 => vextq_u8::<8>(pixels, pixels),
        _ => unreachable!(),
    }
}

/// Undo the sub filter, 16 bytes at a time: every pixel is the sum of all the ones
/// before it in the row.
///
/// After adding the vector to itself moved by 1, 2, 4.. pixels every pixel holds the sum
/// of the ones before it in the vector, and the last pixel of the previous vector is
/// added to all of them.
///
/// That is less work up to four bytes per pixel. For larger pixels there are only two in
/// a vector, and [`de_filter_sub_neon`] is faster (measured on Apple silicon).
#[target_feature(enable = "neon")]
pub fn de_filter_sub_small_neon<const SIZE: usize>(raw: &[u8], current: &mut [u8]) {
    let len = raw.len().min(current.len());
    let (raw, current) = (&raw[..len], &mut current[..len]);

    // whole pixels in 16 bytes
    let step = 16 - 16 % SIZE;
    // repeats the last whole pixel
    let mut repeat_last = [0_u8; 16];
    for (i, index) in repeat_last.iter_mut().enumerate() {
        *index = (step - SIZE + i % SIZE) as u8;
    }
    let repeat_last = load_16(&repeat_last);

    let zero = vdupq_n_u8(0);
    let mut previous = zero;
    let mut pos = 0;

    macro_rules! add_moved {
        // 16 - number of bytes to move by
        ($sum:ident, $($rest:literal),+) => {{
            $($sum = vaddq_u8($sum, vextq_u8::<$rest>(zero, $sum));)+
        }};
    }

    while pos + 16 <= len {
        let mut sum = load_16(raw[pos..pos + 16].try_into().unwrap());
        match SIZE {
            1 => add_moved!(sum, 15, 14, 12, 8),
            2 => add_moved!(sum, 14, 12, 8),
            3 => add_moved!(sum, 13, 10, 4),
            4 => add_moved!(sum, 12, 8),
            _ => unreachable!(),
        }
        sum = vaddq_u8(sum, previous);
        previous = vqtbl1q_u8(sum, repeat_last);

        // for 3 byte pixels the last byte is part of the next pixel, and is overwritten
        let out: &mut [u8; 16] = (&mut current[pos..pos + 16]).try_into().unwrap();
        // SAFETY: the array has the 16 bytes that are written
        unsafe { vst1q_u8(out.as_mut_ptr(), sum) };
        pos += step;
    }
    for i in pos..len {
        let left = if i < SIZE { 0 } else { current[i - SIZE] };
        current[i] = raw[i].wrapping_add(left);
    }
}

/// Load one pixel of `SIZE` bytes
///
/// Reads 4 bytes for pixels up to 4 bytes, and 8 bytes for larger ones. The extra
/// bytes end up in lanes that the next pixel overwrites
#[inline]
#[target_feature(enable = "neon")]
fn load_pixel<const SIZE: usize>(bytes: &[u8]) -> uint8x8_t {
    let pixel = if SIZE <= 4 {
        u64::from(u32::from_le_bytes(bytes[..4].try_into().unwrap()))
    } else {
        u64::from_le_bytes(bytes[..8].try_into().unwrap())
    };
    vcreate_u8(pixel)
}

/// Load the last pixel of a row, which has no bytes after it
#[inline]
#[target_feature(enable = "neon")]
fn load_last_pixel<const SIZE: usize>(bytes: &[u8]) -> uint8x8_t {
    let mut pixel = [0_u8; 8];
    pixel[..SIZE].copy_from_slice(bytes);
    load_pixel::<SIZE>(&pixel)
}

#[inline]
#[target_feature(enable = "neon")]
fn to_bytes(pixel: uint8x8_t) -> [u8; 8] {
    vget_lane_u64::<0>(vreinterpret_u64_u8(pixel)).to_le_bytes()
}

/// Bytes read and written per pixel
///
/// For 3 and 6 byte pixels this spills into the next pixel, which is then
/// overwritten. Going through a buffer instead would stall on every load, as it was
/// just written in smaller pieces
const fn access_width(pixel_size: usize) -> usize {
    if pixel_size <= 4 {
        4
    } else {
        8
    }
}

#[target_feature(enable = "neon")]
pub fn defilter_avg_neon<const SIZE: usize>(prev_row: &[u8], raw: &[u8], current: &mut [u8]) {
    let width = access_width(SIZE);

    let len = prev_row.len().min(raw.len()).min(current.len());
    let len = len - len % SIZE;
    let (prev_row, raw, current) = (&prev_row[..len], &raw[..len], &mut current[..len]);

    // a = left
    let mut a = vdup_n_u8(0);
    let mut pos = 0;

    while pos + width <= len {
        let b = load_pixel::<SIZE>(&prev_row[pos..pos + width]);
        let x = load_pixel::<SIZE>(&raw[pos..pos + width]);

        // NEON MAGIC: vhadd_u8 natively computes floor((a+b)/2)!
        // This avoids the XOR rounding fix required in SSE.
        a = vadd_u8(x, vhadd_u8(a, b));

        current[pos..pos + width].copy_from_slice(&to_bytes(a)[..width]);
        pos += SIZE;
    }

    // the last 3 or 6 byte pixel has no room for the wider read and write
    if pos < len {
        let b = load_last_pixel::<SIZE>(&prev_row[pos..]);
        let x = load_last_pixel::<SIZE>(&raw[pos..]);

        a = vadd_u8(x, vhadd_u8(a, b));
        current[pos..].copy_from_slice(&to_bytes(a)[..SIZE]);
    }
}

/// Undo the paeth filter
///
/// Every pixel waits for the one on its left, so the speed is set by the longest chain of
/// instructions from one pixel to the next. The usual predictor compares `a` (left) with
/// things that depend on `a` themselves, which takes four of them.
///
/// But for known `b` (up) and `c` (upper left) the predictor is `a`, unless `a` is in an
/// interval `start..=start + width`. In there it is one of `b` and `c` below `split` and
/// the other one from there on. These bounds, derived in
/// [`PaethBounds`](super::de_filter::PaethBounds), don't need `a`. They are computed for
/// 16 bytes at once, which leaves three instructions in the chain: a subtraction, a
/// comparison and a select.
#[target_feature(enable = "neon")]
pub fn de_filter_paeth_neon<const SIZE: usize>(prev_row: &[u8], raw: &[u8], current: &mut [u8]) {
    let len = prev_row.len().min(raw.len()).min(current.len());
    let (prev_row, raw, current) = (&prev_row[..len], &raw[..len], &mut current[..len]);
    if len < SIZE {
        return;
    }
    // Paeth(0, b, 0) == b
    let mut first = [0_u8; 8];
    for i in 0..SIZE {
        current[i] = raw[i].wrapping_add(prev_row[i]);
        first[i] = current[i];
    }
    let mut a = vcreate_u8(u64::from_le_bytes(first));

    // whole pixels in 16 bytes
    let step = 16 - 16 % SIZE;
    // For 3 byte pixels write one more byte, which the next pixel overwrites
    let width = if SIZE == 3 { 4 } else { SIZE };

    let mut pos = SIZE;
    while pos + 16 <= len {
        let b = load_16(prev_row[pos..pos + 16].try_into().unwrap());
        let c = load_16(prev_row[pos - SIZE..pos - SIZE + 16].try_into().unwrap());
        let mut x = load_16(raw[pos..pos + 16].try_into().unwrap());

        // the same as PaethBounds::new
        let c_first = vcgeq_u8(b, c);
        let d = vabdq_u8(b, c);
        let half = vshrq_n_u8::<1>(d);
        let one = vdupq_n_u8(1);
        let reach = vqsubq_u8(vqaddq_u8(d, d), one);

        let mut start = vbslq_u8(c_first, vqsubq_u8(c, reach), b);
        let end = vbslq_u8(c_first, b, vqaddq_u8(c, reach));
        let mut interval = vsubq_u8(end, start);

        let last_b = vqaddq_u8(c, half);
        let mut split = vbslq_u8(c_first, vqsubq_u8(c, half), vqaddq_u8(last_b, one));
        let always_b = vorrq_u8(c_first, vceqq_u8(last_b, vdupq_n_u8(255)));

        // `raw` is added before selecting, after that it would be part of the chain
        let mut below = vaddq_u8(vbslq_u8(c_first, c, b), x);
        let mut above = vaddq_u8(vbslq_u8(always_b, b, c), x);

        let out: &mut [u8; 16] = (&mut current[pos..pos + 16]).try_into().unwrap();
        let mut i = 0;
        while i < step {
            let inside = vbsl_u8(
                vclt_u8(a, vget_low_u8(split)),
                vget_low_u8(below),
                vget_low_u8(above),
            );
            let outside = vadd_u8(a, vget_low_u8(x));
            let distance = vsub_u8(a, vget_low_u8(start));
            a = vbsl_u8(vcge_u8(vget_low_u8(interval), distance), inside, outside);

            out[i..i + width].copy_from_slice(&to_bytes(a)[..width]);
            i += SIZE;

            start = next_pixel::<SIZE>(start);
            interval = next_pixel::<SIZE>(interval);
            split = next_pixel::<SIZE>(split);
            below = next_pixel::<SIZE>(below);
            above = next_pixel::<SIZE>(above);
            x = next_pixel::<SIZE>(x);
        }
        pos += step;
    }
    for i in pos..len {
        let (a, b, c) = (current[i - SIZE], prev_row[i], prev_row[i - SIZE]);
        current[i] = raw[i].wrapping_add(super::de_filter::paeth(a, b, c));
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    /// The predictors as defined in the PNG specification
    fn average(a: u8, b: u8, _: u8) -> u8 {
        ((u16::from(a) + u16::from(b)) / 2) as u8
    }

    fn sub(a: u8, _: u8, _: u8) -> u8 {
        a
    }

    fn paeth(a: u8, b: u8, c: u8) -> u8 {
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

    /// Undo a filter one byte at a time
    fn reference(
        prev: &[u8], raw: &[u8], out: &mut [u8], size: usize, predict: fn(u8, u8, u8) -> u8,
    ) {
        for i in 0..raw.len() {
            let (a, c) = if i < size { (0, 0) } else { (out[i - size], prev[i - size]) };
            out[i] = raw[i].wrapping_add(predict(a, prev[i], c));
        }
    }

    #[test]
    fn paeth_matches_the_specification_for_every_value() {
        for c in 0..=255_u8 {
            for b in 0..=255_u8 {
                // Three pixels, the first one sets the left and upper left of the second.
                // The last one is only there to have 16 bytes after the first
                let mut prev = [c; 24];
                prev[8..].fill(b);
                for a in (0..=255_u8).step_by(8) {
                    let left: [u8; 8] = core::array::from_fn(|i| a + i as u8);
                    let mut raw = [0; 24];
                    for (raw, left) in raw.iter_mut().zip(left) {
                        *raw = left.wrapping_sub(c);
                    }
                    let mut out = [0; 24];
                    // SAFETY: this file is only compiled for targets with neon
                    unsafe { de_filter_paeth_neon::<8>(&prev, &raw, &mut out) };
                    assert_eq!(out[..8], left);
                    assert_eq!(out[8..16], left.map(|a| paeth(a, b, c)), "b {b}, c {c}");
                }
            }
        }
    }

    /// Short rows and the last pixel must be right and stay in bounds
    #[test]
    fn filters_match_the_specification_for_every_width() {
        type Filter = unsafe fn(&[u8], &[u8], &mut [u8]);

        fn check<const SIZE: usize>(name: &str, filter: Filter, predict: fn(u8, u8, u8) -> u8) {
            for pixels in 1..70 {
                let len = pixels * SIZE;
                let prev: Vec<u8> = (0..len).map(|i| (i * 91 + i / 7) as u8).collect();
                let raw: Vec<u8> = (0..len).map(|i| (i * 57 + i / 3) as u8).collect();
                let mut expected = vec![0xAA; len + 5];
                let mut out = vec![0xAA; len + 5];

                reference(&prev, &raw, &mut expected, SIZE, predict);
                // SAFETY: this file is only compiled for targets with neon
                unsafe { filter(&prev, &raw, &mut out) };
                assert_eq!(out, expected, "{name}, {SIZE} bytes, {pixels} pixels");
            }
        }
        check::<2>("paeth", de_filter_paeth_neon::<2>, paeth);
        check::<3>("paeth", de_filter_paeth_neon::<3>, paeth);
        check::<4>("paeth", de_filter_paeth_neon::<4>, paeth);
        check::<6>("paeth", de_filter_paeth_neon::<6>, paeth);
        check::<8>("paeth", de_filter_paeth_neon::<8>, paeth);

        check::<2>("average", defilter_avg_neon::<2>, average);
        check::<3>("average", defilter_avg_neon::<3>, average);
        check::<4>("average", defilter_avg_neon::<4>, average);
        check::<6>("average", defilter_avg_neon::<6>, average);
        check::<8>("average", defilter_avg_neon::<8>, average);

        // SAFETY (all of these): this file is only compiled for targets with neon
        check::<1>(
            "sub",
            |_, raw, out| unsafe { de_filter_sub_small_neon::<1>(raw, out) },
            sub,
        );
        check::<2>(
            "sub",
            |_, raw, out| unsafe { de_filter_sub_small_neon::<2>(raw, out) },
            sub,
        );
        check::<3>(
            "sub",
            |_, raw, out| unsafe { de_filter_sub_small_neon::<3>(raw, out) },
            sub,
        );
        check::<4>(
            "sub",
            |_, raw, out| unsafe { de_filter_sub_small_neon::<4>(raw, out) },
            sub,
        );
        check::<6>(
            "sub",
            |_, raw, out| unsafe { de_filter_sub_neon::<6>(raw, out) },
            sub,
        );
        check::<8>(
            "sub",
            |_, raw, out| unsafe { de_filter_sub_neon::<8>(raw, out) },
            sub,
        );
    }
}
