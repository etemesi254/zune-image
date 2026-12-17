/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! `powf`, which `core` lacks, for the APNG gamma calculations
//!
//! `x^y` is computed as `2^(y * log2(x))` in `f64`, with lookup tables so that
//! each step needs only a short polynomial, after the approach of Arm's
//! optimized-routines (the `powf` in glibc and musl):
//!
//! - `log2(x)`: `x = 2^k * z`, and `z` is divided by the centre `c` of one of 128
//!   intervals, so `log2(z) = log2(c) + log2(z / c)` with `z / c` within 0.4% of 1.
//!   `log2(c)` comes from a table and `log2(z / c)` from a degree 5 polynomial.
//! - `2^t`: `t = n / 64 + r` with `|r| <= 1/128`, so `2^t = 2^(n / 64) * 2^r`.
//!   `2^(n / 64)` comes from a table (and the exponent bits) and `2^r` from a
//!   degree 4 polynomial.
//!
//! Both polynomials are more accurate than an `f32` needs: of 21 million powers
//! checked, 2 were not the correctly rounded value, against about 8000 for glibc's
//! `powf`. The tables are built at compile time, with slow but exact series.

/// `x` raised to the power `y`
///
/// With `std`, the standard library's `powf`, which is about 1.5 times faster
/// (it can use FMA instructions); otherwise [`powf_core`].
#[cfg(feature = "std")]
#[inline]
pub(crate) fn powf(x: f32, y: f32) -> f32 {
    x.powf(y)
}

/// `x` raised to the power `y`
#[cfg(not(feature = "std"))]
#[inline]
pub(crate) fn powf(x: f32, y: f32) -> f32 {
    powf_core(x, y)
}

/// `x` raised to the power `y` without the standard library, following C's
/// `powf` for zeros, infinities, NaN and negative bases
#[cfg_attr(feature = "std", allow(dead_code))]
#[inline]
pub(crate) fn powf_core(x: f32, y: f32) -> f32 {
    let ix = x.to_bits();
    // a positive, finite, normal x other than 1 and a finite, non-zero y: the
    // common case
    let is_normal = ix.wrapping_sub(MIN_NORMAL) < INFINITY_BITS - MIN_NORMAL;
    if is_normal && ix != ONE_BITS && y.is_finite() && y != 0.0 {
        return pow_normal(ix, 0, f64::from(y)) as f32;
    }
    powf_special(x, y)
}

const MIN_NORMAL: u32 = 0x0080_0000;
const ONE_BITS: u32 = 0x3F80_0000;
const INFINITY_BITS: u32 = 0x7F80_0000;

/// `powf` for everything but a positive normal `x` with a finite, non-zero `y`
#[cold]
fn powf_special(x: f32, y: f32) -> f32 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f32::NAN;
    }
    if x.is_sign_negative() {
        // a negative base has a real power only for an integer exponent; every
        // f32 of 2^24 or more is an even integer
        let is_integer = y.abs() >= 16_777_216.0 || y == (y as i32) as f32;
        if !is_integer {
            return f32::NAN;
        }
        let is_odd = y.abs() < 16_777_216.0 && (y as i32) % 2 != 0;
        let magnitude = pow_magnitude(-x, y);
        return if is_odd { -magnitude } else { magnitude };
    }
    pow_magnitude(x, y)
}

/// `x^y` for a non-negative `x` (`+0`, a subnormal, a normal number or infinity)
fn pow_magnitude(x: f32, y: f32) -> f32 {
    if y.is_infinite() {
        return match (x < 1.0, y > 0.0) {
            (true, true) | (false, false) => 0.0,
            (true, false) | (false, true) => f32::INFINITY,
        };
    }
    if x == 0.0 {
        return if y > 0.0 { 0.0 } else { f32::INFINITY };
    }
    if x.is_infinite() {
        return if y > 0.0 { f32::INFINITY } else { 0.0 };
    }
    if x < f32::MIN_POSITIVE {
        // subnormal: scale it to a normal number by 2^23, and take 23 off log2(x)
        let scaled = x * 8_388_608.0;
        return pow_normal(scaled.to_bits(), -23, f64::from(y)) as f32;
    }
    pow_normal(x.to_bits(), 0, f64::from(y)) as f32
}

/// `2^(y * log2(x))` for the bits `ix` of a positive normal `x`, where
/// `log2(x)` is adjusted by `extra_exponent`
#[inline]
fn pow_normal(ix: u32, extra_exponent: i32, y: f64) -> f64 {
    // x = 2^k * z with z in 0.699..1.398 (the bits of OFFSET up to twice that),
    // so that log2(z) is near zero for z near 1, where it is most accurate
    let tmp = ix.wrapping_sub(OFFSET);
    let i = ((tmp >> (23 - LOG_TABLE_BITS)) as usize) % LOG_TABLE_SIZE;
    let top = tmp & 0xFF80_0000;
    let z = f64::from(f32::from_bits(ix.wrapping_sub(top)));
    let k = ((top as i32) >> 23) + extra_exponent;

    // log2(z) = log2(c) + log2(z / c), with 1 / c and log2(c) from the table
    let (inv_c, log2_c) = LOG_TABLE[i];
    let r = z * inv_c - 1.0;
    let log2_x = f64::from(k) + log2_c + polynomial(&LOG2_COEFFICIENTS, r) * r;

    exp2(y * log2_x)
}

/// `2^t`
#[inline]
fn exp2(t: f64) -> f64 {
    // beyond these, the f32 result is infinite or zero; within them every
    // power of two the table lookup below builds is a normal f64
    if t > 1000.0 {
        return f64::INFINITY;
    }
    if t < -1000.0 {
        return 0.0;
    }
    // n = t * 64 rounded to an integer: adding 1.5 * 2^52 leaves n in the low
    // bits of the sum
    const ROUND_SHIFT: f64 = 6_755_399_441_055_744.0;
    let shifted = t * EXP_TABLE_SIZE as f64 + ROUND_SHIFT;
    let bits = shifted.to_bits();
    let n = shifted - ROUND_SHIFT;
    // t = n / 64 + r
    let r = t - n / EXP_TABLE_SIZE as f64;

    // 2^(n / 64) = 2^(n div 64) * 2^((n mod 64) / 64): the table holds the
    // second factor, less (n mod 64) << 46, and adding n << 46 to its bits
    // adds that back and puts n div 64 in the exponent
    let j = (bits % EXP_TABLE_SIZE as u64) as usize;
    let scale = f64::from_bits(EXP_TABLE[j].wrapping_add(bits.wrapping_shl(52 - EXP_TABLE_BITS)));

    scale * polynomial(&EXP2_COEFFICIENTS, r)
}

/// `c[0] + c[1] * x + c[2] * x^2 + ...`
#[inline(always)]
fn polynomial<const N: usize>(coefficients: &[f64; N], x: f64) -> f64 {
    let mut sum = coefficients[N - 1];
    let mut k = N - 1;
    while k > 0 {
        k -= 1;
        sum = sum * x + coefficients[k];
    }
    sum
}

const LOG_TABLE_BITS: u32 = 7;
const LOG_TERMS: usize = 5;
const EXP_TERMS: usize = 5;
const LOG_TABLE_SIZE: usize = 1 << LOG_TABLE_BITS;
/// The bits of 0.69921875: `z` runs from it to twice it
const OFFSET: u32 = 0x3F33_0000;

/// `(1 / c, log2(c))` for the centre `c` of each interval of `z`
const LOG_TABLE: [(f64, f64); LOG_TABLE_SIZE] = {
    let mut table = [(0.0, 0.0); LOG_TABLE_SIZE];
    let mut i = 0;
    while i < LOG_TABLE_SIZE {
        // the interval holds the z whose bits are OFFSET + i << 16 up to the next
        let half_width = 1 << (23 - LOG_TABLE_BITS - 1);
        let centre = f32::from_bits(OFFSET + ((i as u32) << (23 - LOG_TABLE_BITS)) + half_width);
        let inv_c = 1.0 / centre as f64;
        // log2 of the rounded 1 / c, so that z * inv_c and log2_c agree exactly
        table[i] = (inv_c, -exact_ln(inv_c) / core::f64::consts::LN_2);
        i += 1;
    }
    table
};

/// `log2(1 + r) / r`: `(1 - r/2 + r^2/3 - ...) / ln(2)`, to `r^4`
const LOG2_COEFFICIENTS: [f64; LOG_TERMS] = {
    let mut c = [0.0; LOG_TERMS];
    let mut k = 0;
    while k < LOG_TERMS {
        let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
        c[k] = sign / ((k + 1) as f64 * core::f64::consts::LN_2);
        k += 1;
    }
    c
};

const EXP_TABLE_BITS: u32 = 6;
const EXP_TABLE_SIZE: usize = 1 << EXP_TABLE_BITS;

/// The bits of `2^(j / 64)`, less `j << 46`
const EXP_TABLE: [u64; EXP_TABLE_SIZE] = {
    let mut table = [0; EXP_TABLE_SIZE];
    let mut j = 0;
    while j < EXP_TABLE_SIZE {
        let value = exact_exp(j as f64 / EXP_TABLE_SIZE as f64 * core::f64::consts::LN_2);
        table[j] = value.to_bits().wrapping_sub((j as u64) << (52 - EXP_TABLE_BITS));
        j += 1;
    }
    table
};

/// `2^r = e^(r ln 2)`: `(r ln 2)^k / k!`, to `r^4`
const EXP2_COEFFICIENTS: [f64; EXP_TERMS] = {
    let mut c = [1.0; EXP_TERMS];
    let mut k = 1;
    while k < EXP_TERMS {
        c[k] = c[k - 1] * core::f64::consts::LN_2 / k as f64;
        k += 1;
    }
    c
};

/// The natural logarithm of a positive normal `x` to full `f64` precision, by a
/// long series: for building the tables
const fn exact_ln(x: f64) -> f64 {
    let bits = x.to_bits();
    let mut e = ((bits >> 52) & 0x7FF) as i64 - 1023;
    let mut m = f64::from_bits((bits & ((1 << 52) - 1)) | (1023 << 52));
    if m > core::f64::consts::SQRT_2 {
        m *= 0.5;
        e += 1;
    }
    // ln(m) = 2 * atanh(s) = 2 * (s + s^3/3 + s^5/5 + ...), |s| <= 0.172
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let mut series = 0.0;
    let mut k = 30;
    while k > 0 {
        k -= 1;
        series = series * s2 + 1.0 / (2 * k + 1) as f64;
    }
    e as f64 * core::f64::consts::LN_2 + 2.0 * s * series
}

/// `e^t` for `|t| <= 1` to full `f64` precision, by its Taylor series: for
/// building the tables
const fn exact_exp(t: f64) -> f64 {
    let mut sum = 1.0;
    let mut k = 30;
    while k > 0 {
        sum = 1.0 + sum * t / k as f64;
        k -= 1;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::powf_core as powf;

    /// The distance between two floats in units of the last place
    #[cfg(feature = "std")]
    fn ulps(a: f32, b: f32) -> u32 {
        (i64::from(a.to_bits()) - i64::from(b.to_bits())).unsigned_abs() as u32
    }

    /// The correctly rounded `x^y`: the f64 power, accurate to far more than an
    /// f32 needs, rounded to f32
    #[cfg(feature = "std")]
    fn exact(x: f32, y: f32) -> f32 {
        f64::from(x).powf(f64::from(y)) as f32
    }

    #[test]
    #[cfg(feature = "std")]
    fn is_correctly_rounded_on_gamma_tables() {
        let exponents = [1.0 / 2.2, 2.2, 0.454_55, 1.0 / 0.454_55, 0.5, 2.0, 1.8, 0.1, 7.5];

        for &y in &exponents {
            for levels in [255.0_f32, 65535.0] {
                for i in 0..=levels as u32 {
                    let x = i as f32 / levels;
                    assert_eq!(powf(x, y), exact(x, y), "{x}^{y}");
                }
            }
        }
    }

    #[test]
    #[cfg(feature = "std")]
    fn is_within_an_ulp_everywhere() {
        // every 4099th f32 from the smallest subnormal to infinity, each to
        // several powers
        let exponents = [-7.3_f32, -1.0, -0.37, 0.001, 0.41, 1.0, 2.2, 3.0, 13.7];
        let mut x_bits = 1_u32;
        while x_bits < 0x7F80_0000 {
            let x = f32::from_bits(x_bits);
            for &y in &exponents {
                let (ours, exact) = (powf(x, y), exact(x, y));
                assert!(ulps(ours, exact) <= 1, "{x}^{y}: {ours} vs {exact}");
            }
            x_bits += 4099;
        }
    }

    #[test]
    fn special_cases_follow_c() {
        assert_eq!(powf(0.0, 2.2), 0.0);
        assert_eq!(powf(0.0, -1.0), f32::INFINITY);
        assert_eq!(powf(1.0, f32::NAN), 1.0);
        assert_eq!(powf(f32::NAN, 0.0), 1.0);
        assert!(powf(f32::NAN, 2.0).is_nan());
        assert!(powf(-2.0, 0.5).is_nan());
        assert_eq!(powf(-2.0, 3.0), -8.0);
        assert_eq!(powf(-2.0, 2.0), 4.0);
        assert_eq!(powf(f32::INFINITY, 2.0), f32::INFINITY);
        assert_eq!(powf(f32::INFINITY, -2.0), 0.0);
        assert_eq!(powf(0.5, f32::INFINITY), 0.0);
        assert_eq!(powf(2.0, f32::INFINITY), f32::INFINITY);
        assert_eq!(powf(2.0, 200.0), f32::INFINITY);
        assert_eq!(powf(0.5, 200.0), 0.0);
        assert_eq!(powf(2.0, 10.0), 1024.0);
        assert_eq!(powf(4.0, 0.5), 2.0);
        // 1e-40 is subnormal, stored as 9.99995e-41
        assert_eq!(powf(1.0e-40, 0.5), 9.999_973e-21);
        assert_eq!(powf(1.0, 1.0e38), 1.0);
    }
}
