/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Simple spatial operations implemented for images
use crate::prelude::*;
use core::fmt::Debug;
use core::ops::Sub;

use crate::traits::NumOps;

/// Spatial operations implemented for images
#[derive(Copy, Clone, Debug, PartialOrd, PartialEq)]
#[non_exhaustive]
pub enum SpatialOperations {
    /// Michelson contrast `(max - min) / (max + min)`, scaled to the full sample range
    Contrast,
    /// max
    Maximum,
    /// max-min
    Gradient,
    /// min
    Minimum,
    /// sum(pix)/len
    Mean,
}

impl SpatialOperations {
    /// Parse an operation name: `contrast`, `maximum`/`max`, `gradient`,
    /// `minimum`/`min` or `mean`/`avg`.
    ///
    /// # Errors
    /// Returns a message listing the accepted names if `input` is not one of them.
    pub fn from_string_result(input: &str) -> Result<Self, String> {
        match input
        {
            "contrast" => Ok(Self::Contrast),
            "maximum" | "max" => Ok(Self::Maximum),
            "gradient" => Ok(Self::Gradient),
            "minimum" | "min" => Ok(Self::Minimum),
            "mean" | "avg" => Ok(Self::Mean),
            _ => Err(
                "Unknown statistic type,accepted values are contrast,(maximum|max),gradient,(minimum|min),mean"
                    .to_string()
            )
        }
    }
}

pub(crate) fn find_min<T: PartialOrd + Copy + NumOps<T>>(data: &[T]) -> T {
    let mut minimum = T::max_val();
    for datum in data {
        if *datum < minimum {
            minimum = *datum;
        }
    }
    minimum
}

pub(crate) fn find_max<T: PartialOrd + Copy + NumOps<T>>(data: &[T]) -> T {
    let mut maximum = T::min_val();
    for datum in data {
        if *datum > maximum {
            maximum = *datum;
        }
    }
    maximum
}

pub(crate) fn find_gradient<T>(data: &[T]) -> T
where
    T: PartialOrd + Copy + NumOps<T> + Sub<Output = T>,
{
    find_max(data) - find_min(data)
}

/// Michelson contrast `(max - min) / (max + min)` of the window, scaled to the
/// full sample range. Computed in `f32`: in integer types the sum can overflow and
/// the ratio, always below 1, would truncate to 0.
pub(crate) fn find_contrast<T>(data: &[T]) -> T
where
    T: PartialOrd + Copy + NumOps<T>,
{
    let minimum = find_min(data).to_f32();
    let maximum = find_max(data).to_f32();
    let sum = maximum + minimum;
    if sum <= 0.0 {
        return T::from_f32(0.0);
    }
    T::from_f32((maximum - minimum) / sum * T::max_val().to_f32())
}

#[allow(clippy::cast_possible_truncation)]
pub(crate) fn find_mean<T>(data: &[T]) -> T
where
    T: Default + Copy + NumOps<T>,
    u64: core::convert::From<T>,
{
    let mut sum = u64::default();
    let len = data.len() as u64;
    for datum in data {
        sum += u64::from(*datum);
    }
    // round to the nearest value rather than down
    T::from_u64((sum + len / 2) / len)
}

#[cfg(test)]
mod tests {
    use super::find_contrast;

    #[test]
    fn mean_rounds_to_nearest() {
        use super::find_mean;
        // 1.5 rounds up, 1.25 rounds down
        assert_eq!(find_mean::<u8>(&[1, 2]), 2);
        assert_eq!(find_mean::<u8>(&[1, 1, 1, 2]), 1);
        assert_eq!(find_mean::<u16>(&[65535, 65534]), 65535);
    }

    #[test]
    fn contrast_uses_the_full_range_without_overflowing() {
        // (200 - 100) / (200 + 100) = 1/3 of 255
        assert_eq!(find_contrast::<u8>(&[100, 200, 150]), 85);
        assert_eq!(find_contrast::<u8>(&[0, 255]), 255);
        assert_eq!(find_contrast::<u8>(&[0, 0]), 0);
        assert_eq!(find_contrast::<u8>(&[90, 90]), 0);
        assert_eq!(find_contrast::<u16>(&[30_000, 60_000]), 21_845);
    }
}
