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
/// chain of instructions from `a` to the result. Two things keep it short:
///
/// - `3*c - b` doesn't need `a`. It is computed as `(6*c - 2*b) / 2` with a halving
///   subtract, since the compiler rewrites separate operations to `3*c - (a + b)`
///   with a multiply inside the chain, and that is slower than the scalar code.
/// - `raw` is added to the three candidates before selecting one, not after.
#[inline]
#[target_feature(enable = "neon")]
fn paeth_pixel_neon(a: int16x8_t, b: uint8x8_t, c: uint8x8_t, raw: uint8x8_t) -> int16x8_t {
    let b = vreinterpretq_s16_u16(vmovl_u8(b));
    let c = vreinterpretq_s16_u16(vmovl_u8(c));
    let raw = vreinterpretq_u8_u16(vmovl_u8(raw));

    let three_c_minus_b = vhsubq_s16(vmulq_n_s16(c, 6), vshlq_n_s16::<1>(b));
    let thresh = vsubq_s16(three_c_minus_b, a);

    let lo = vminq_s16(a, b);
    let hi = vmaxq_s16(a, b);

    // add modulo 256, the high byte of every lane is zero
    let lo_out = vreinterpretq_s16_u8(vaddq_u8(vreinterpretq_u8_s16(lo), raw));
    let hi_out = vreinterpretq_s16_u8(vaddq_u8(vreinterpretq_u8_s16(hi), raw));
    let c_out = vreinterpretq_s16_u8(vaddq_u8(vreinterpretq_u8_s16(c), raw));

    let lo_or_c = vbslq_s16(vcgtq_s16(hi, thresh), c_out, lo_out);
    vbslq_s16(vcgtq_s16(thresh, lo), lo_or_c, hi_out)
}

#[target_feature(enable = "neon")]
pub fn de_filter_paeth_neon<const SIZE: usize>(prev_row: &[u8], raw: &[u8], current: &mut [u8]) {
    let width = access_width(SIZE);

    let len = prev_row.len().min(raw.len()).min(current.len());
    let len = len - len % SIZE;
    let (prev_row, raw, current) = (&prev_row[..len], &raw[..len], &mut current[..len]);

    // a = left, c = upper left
    let mut a = vdupq_n_s16(0);
    let mut c = vdup_n_u8(0);
    let mut pos = 0;

    while pos + width <= len {
        let b = load_pixel::<SIZE>(&prev_row[pos..pos + width]);
        let x = load_pixel::<SIZE>(&raw[pos..pos + width]);

        a = paeth_pixel_neon(a, b, c, x);
        c = b;

        let pixel = to_bytes(vmovn_u16(vreinterpretq_u16_s16(a)));
        current[pos..pos + width].copy_from_slice(&pixel[..width]);
        pos += SIZE;
    }

    // the last 3 or 6 byte pixel has no room for the wider read and write
    if pos < len {
        let b = load_last_pixel::<SIZE>(&prev_row[pos..]);
        let x = load_last_pixel::<SIZE>(&raw[pos..]);

        a = paeth_pixel_neon(a, b, c, x);
        let pixel = to_bytes(vmovn_u16(vreinterpretq_u16_s16(a)));
        current[pos..].copy_from_slice(&pixel[..SIZE]);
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
                // two pixels, the first one sets the left and upper left of the second
                let prev = [c, c, c, c, c, c, c, c, b, b, b, b, b, b, b, b];
                for a in (0..=255_u8).step_by(8) {
                    let left: [u8; 8] = core::array::from_fn(|i| a + i as u8);
                    let mut raw = [0; 16];
                    for (raw, left) in raw.iter_mut().zip(left) {
                        *raw = left.wrapping_sub(c);
                    }
                    let mut out = [0; 16];
                    // SAFETY: this file is only compiled for targets with neon
                    unsafe { de_filter_paeth_neon::<8>(&prev, &raw, &mut out) };
                    assert_eq!(out[..8], left);
                    assert_eq!(out[8..], left.map(|a| paeth(a, b, c)), "b {b}, c {c}");
                }
            }
        }
    }

    /// Short rows and the last pixel must be right and stay in bounds
    #[test]
    fn filters_match_the_specification_for_every_width() {
        fn check<const SIZE: usize>() {
            for pixels in 1..70 {
                let len = pixels * SIZE;
                let prev: Vec<u8> = (0..len).map(|i| (i * 91 + i / 7) as u8).collect();
                let raw: Vec<u8> = (0..len).map(|i| (i * 57 + i / 3) as u8).collect();
                let mut expected = vec![0xAA; len + 5];
                let mut out = vec![0xAA; len + 5];

                // SAFETY: this file is only compiled for targets with neon
                reference(&prev, &raw, &mut expected, SIZE, paeth);
                unsafe { de_filter_paeth_neon::<SIZE>(&prev, &raw, &mut out) };
                assert_eq!(out, expected, "paeth, {SIZE} bytes, {pixels} pixels");

                reference(&prev, &raw, &mut expected, SIZE, average);
                unsafe { defilter_avg_neon::<SIZE>(&prev, &raw, &mut out) };
                assert_eq!(out, expected, "average, {SIZE} bytes, {pixels} pixels");
            }
        }
        check::<3>();
        check::<4>();
        check::<6>();
        check::<8>();
    }
}
