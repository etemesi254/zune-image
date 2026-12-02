/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_lossless,
    clippy::cast_possible_wrap
)]
//! Various operations useful for generic image processing.
//!
//!
//! NB: Everything with an implementation should have `#[inline(always)]` attribute. as
//! this massively speeds up a lot of vectorizable implementations

/// Various number traits useful for generic image
/// processing.
pub trait NumOps<T> {
    /// Maximum value supported by this type
    const MAX_VAL: T;
    /// Minimum value supported by this type
    const MIN_VAL: T;
    /// Return the maximum value possible for this
    /// type
    fn max_val() -> T;
    /// Return the minimum value possible for this
    /// type
    fn min_val() -> T;

    /// Convert a u8 to type T
    /// using an `as` cast
    fn from_u8(x: u8) -> T;
    /// Convert a u32 to type T
    /// using an `as` cast
    fn from_u32(x: u32) -> T;

    /// Convert an f64 to type T
    /// using an `as` cast
    fn from_f64(x: f64) -> T;

    /// Convert an f32 to type T using an
    /// `as` cast
    fn from_f32(x: f32) -> T;

    /// Convert a usize to type T
    /// using an `as` cast
    fn from_usize(x: usize) -> T;

    /// Convert an i32 to type T
    /// using an `as` cast
    fn from_i32(x: i32) -> T;

    /// Convert an i64 to type T
    /// using an `as` cast
    fn from_i64(x: i64) -> T;

    /// Convert an u64 to type T
    /// using an `as` cast
    fn from_u64(x: u64) -> T;

    /// Saturating addition.
    ///
    /// Computes self + other, saturating at the relevant high
    /// boundary of the type.
    fn saturating_add(self, other: T) -> T;

    /// Saturating subtraction.
    ///
    /// Computes self - other, saturating at the relevant high
    /// boundary of the type.
    fn saturating_sub(self, other: T) -> T;

    /// Returns `1` representation as type T
    fn one() -> T;

    /// Clamp this value to `min..=max`.
    fn zclamp(self, min: T, max: T) -> T;

    /// Return this as number casted
    /// to usize
    fn to_usize(self) -> usize;

    /// Return this number casted to
    /// f64
    fn to_f64(self) -> f64;

    /// Return this number casted to
    /// f32
    fn to_f32(self) -> f32;

    /// Return this number casted to
    /// i32
    fn to_i32(self) -> i32;

    /// Return this number casted to
    /// i64
    fn to_i64(self) -> i64;
}

/// A trait implemented only for floats
///
/// Can be used to bind operations which require floats to work
pub trait ZFloat {}

impl ZFloat for f32 {}

impl ZFloat for f64 {}

macro_rules! numops_for_int {
    ($int:tt) => {
        impl NumOps<$int> for $int {
            const MAX_VAL: $int = $int::MAX;
            const MIN_VAL: $int = $int::MIN;

            #[inline(always)]
            fn max_val() -> $int {
                $int::MAX
            }
            #[inline(always)]
            fn min_val() -> $int {
                $int::MIN
            }
            #[inline(always)]
            fn from_u32(x: u32) -> $int {
                x as $int
            }
            #[inline(always)]
            fn from_f64(x: f64) -> $int {
                (x + 0.5) as $int
            }
            #[inline(always)]
            fn from_f32(x: f32) -> $int {
                (x + 0.5) as $int
            }
            #[inline(always)]
            fn one() -> $int {
                1 as $int
            }
            #[inline(always)]
            fn from_u8(x: u8) -> $int {
                x as $int
            }

            #[inline(always)]
            fn from_usize(x: usize) -> $int {
                x as $int
            }
            #[inline(always)]
            fn from_i32(x: i32) -> $int {
                x as $int
            }
            #[inline(always)]
            fn from_u64(x: u64) -> $int {
                x as $int
            }
            #[inline(always)]
            fn from_i64(x: i64) -> $int {
                x as $int
            }
            #[inline(always)]
            fn saturating_add(self, other: $int) -> $int {
                self.saturating_add(other)
            }
            #[inline(always)]
            fn saturating_sub(self, other: $int) -> $int {
                self.saturating_sub(other)
            }
            #[inline(always)]
            fn to_usize(self) -> usize {
                self as usize
            }
            #[inline(always)]
            fn to_f64(self) -> f64 {
                f64::from(self)
            }

            #[inline(always)]
            fn to_f32(self) -> f32 {
                self as f32
            }
            #[inline(always)]
            fn zclamp(self, min: $int, max: $int) -> $int {
                <$int>::clamp(self, min, max)
            }
            #[inline(always)]
            fn to_i32(self) -> i32 {
                self as i32
            }
            #[inline(always)]
            fn to_i64(self) -> i64 {
                self as i64
            }
        }
    };
}

numops_for_int!(u8);
numops_for_int!(u16);
numops_for_int!(i32);

impl NumOps<f32> for f32 {
    const MAX_VAL: f32 = 1.0;
    const MIN_VAL: f32 = 0.0;
    #[inline(always)]
    fn max_val() -> f32 {
        1.0
    }
    #[inline(always)]
    fn min_val() -> f32 {
        0.0
    }
    #[inline(always)]
    fn from_u8(x: u8) -> f32 {
        f32::from(x)
    }
    #[inline(always)]
    fn from_u32(x: u32) -> f32 {
        x as f32
    }
    #[inline(always)]
    fn from_f64(x: f64) -> f32 {
        x as f32
    }
    #[inline(always)]
    fn from_f32(x: f32) -> f32 {
        x
    }
    #[inline(always)]
    fn from_usize(x: usize) -> f32 {
        x as f32
    }
    #[inline(always)]
    fn from_i64(x: i64) -> f32 {
        x as f32
    }
    #[inline(always)]
    fn from_i32(x: i32) -> f32 {
        x as f32
    }
    #[inline(always)]
    fn from_u64(x: u64) -> f32 {
        x as f32
    }
    #[inline(always)]
    fn saturating_add(self, other: f32) -> f32 {
        self + other
    }
    #[inline(always)]
    fn saturating_sub(self, other: f32) -> f32 {
        self - other
    }
    #[inline(always)]
    fn one() -> f32 {
        1.0
    }
    #[inline(always)]
    fn zclamp(self, min: f32, max: f32) -> f32 {
        self.clamp(min, max)
    }

    #[inline(always)]
    #[allow(clippy::cast_sign_loss)]
    fn to_usize(self) -> usize {
        self as _
    }
    #[inline(always)]
    fn to_f64(self) -> f64 {
        f64::from(self)
    }
    #[inline(always)]
    fn to_f32(self) -> f32 {
        self
    }
    #[inline(always)]
    fn to_i32(self) -> i32 {
        self as i32
    }
    #[inline(always)]
    fn to_i64(self) -> i64 {
        self as i64
    }
}
