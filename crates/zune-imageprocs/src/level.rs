/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Levels: stretch a range of values to the full range, or the opposite
//!
//! Values are fractions of the largest value of the image's depth, so `0.5` is 128 in an
//! 8 bit image.

use zune_core::bit_depth::BitType;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::{ChannelMaskSupport, OperationColorValues, OperationsTrait};

use crate::macro_utils::for_depth;
use crate::prelude::*;
use crate::traits::NumOps;
use crate::utils::Shared;

/// `1 / x`, but a large number instead of infinity
pub(crate) fn safe_reciprocal(x: f64) -> f64 {
    const EPSILON: f64 = 1e-12;
    if x.abs() >= EPSILON {
        1.0 / x
    } else if x < 0.0 {
        -1.0 / EPSILON
    } else {
        1.0 / EPSILON
    }
}

/// `value ^ gamma`, negative values stay as they are
fn gamma_pow(value: f64, gamma: f64) -> f64 {
    if value < 0.0 {
        value
    } else {
        value.powf(gamma)
    }
}

/// Where every 8 bit value goes
fn table_u8(level: &Level) -> [u8; 256] {
    core::array::from_fn(|i| u8::from_f64(level.map(i as f64 / 255.0).clamp(0.0, 1.0) * 255.0))
}

/// Where every 16 bit value goes
fn table_u16(level: &Level) -> Vec<u16> {
    (0..=u16::MAX)
        .map(|i| u16::from_f64(level.map(f64::from(i) / 65535.0).clamp(0.0, 1.0) * 65535.0))
        .collect()
}

/// Change the channels the mask selects in place, strip by strip in parallel: with
/// `levels[0]` for all, or `levels[n]` for the nth selected channel
pub(crate) fn apply_levels(image: &mut Image, levels: &[Level]) -> Result<(), ImageErrors> {
    if levels.is_empty() {
        return Ok(());
    }
    let last = levels.len() - 1;
    match image.depth().bit_type() {
        BitType::U8 => {
            let tables: Vec<[u8; 256]> = levels.iter().map(table_u8).collect();
            image.par_process_regions::<u8, _>(true, |region| {
                for (n, channel) in region.channels.iter_mut().enumerate() {
                    let table = &tables[n.min(last)];
                    channel.iter_mut().for_each(|v| *v = table[usize::from(*v)]);
                }
            })?;
        }
        BitType::U16 => {
            let tables: Vec<Vec<u16>> = levels.iter().map(table_u16).collect();
            image.par_process_regions::<u16, _>(true, |region| {
                for (n, channel) in region.channels.iter_mut().enumerate() {
                    let table = &tables[n.min(last)];
                    channel.iter_mut().for_each(|v| *v = table[usize::from(*v)]);
                }
            })?;
        }
        BitType::F32 => {
            image.par_process_regions::<f32, _>(true, |region| {
                for (n, channel) in region.channels.iter_mut().enumerate() {
                    let level = &levels[n.min(last)];
                    for v in channel.iter_mut() {
                        *v = level.map(f64::from(*v)).clamp(0.0, 1.0) as f32;
                    }
                }
            })?;
        }
        d => return Err(ImageErrors::ImageOperationNotImplemented("Level", d)),
    }
    Ok(())
}

/// Stretch the values from `black` to `white` to the full range, with a gamma
/// correction. [`Level::inverse`] does the opposite.
///
/// Values below `black` become 0 and above `white` the largest value. A gamma above 1
/// makes the middle values lighter.
///
/// # Alpha
/// Alpha is only changed if the channel mask names it.
///
/// # Example
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::level::Level;
///
/// let mut image = Image::fill(64_u8, ColorSpace::RGB, 4, 4);
/// // 10% and below become black, 90% and above white
/// Level::new(0.1, 0.9, 1.0).execute(&mut image).unwrap();
/// assert_eq!(image.channels_ref(false)[0].reinterpret_as::<u8>().unwrap()[0], 48);
/// ```
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-level black,white,gamma` with percentages, and
/// [`Level::inverse`] to `+level`: `-level 10%,90%,1.2` is `Level::new(0.1, 0.9, 1.2)`.
#[derive(Copy, Clone, Debug)]
pub struct Level {
    black: f64,
    white: f64,
    gamma: f64,
    inverse: bool,
}

impl Level {
    /// Make `black` black and `white` white, both fractions of the largest value
    #[must_use]
    pub fn new(black: f64, white: f64, gamma: f64) -> Level {
        Level {
            black,
            white,
            gamma,
            inverse: false,
        }
    }

    /// The opposite of [`new`](Self::new): black becomes `black` and white becomes
    /// `white`, so the image has less contrast
    #[must_use]
    pub fn inverse(black: f64, white: f64, gamma: f64) -> Level {
        Level {
            black,
            white,
            gamma,
            inverse: true,
        }
    }

    /// Where `value` goes, before it is clamped
    #[must_use]
    pub fn map(&self, value: f64) -> f64 {
        let Level {
            black,
            white,
            gamma,
            ..
        } = *self;
        if self.inverse {
            gamma_pow(value, gamma) * (white - black) + black
        } else {
            let scaled = (value - black) * safe_reciprocal(white - black);
            gamma_pow(scaled, safe_reciprocal(gamma))
        }
    }

    fn check(&self) -> Result<(), ImageErrors> {
        if [self.black, self.white, self.gamma]
            .iter()
            .all(|v| v.is_finite())
        {
            Ok(())
        } else {
            Err(ImageErrors::GenericStr(
                "level values must be finite numbers",
            ))
        }
    }
}

impl OperationsTrait for Level {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Level"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        self.check()?;
        apply_levels(image, &[*self])
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Gamma
    }
}

/// Stretch the image so that its darkest value becomes black and its lightest white
///
/// By default the darkest and lightest values of all selected channels together are
/// used, so colors don't change. [`per_channel`](Self::per_channel) stretches each
/// channel on its own, which also removes a color cast.
///
/// # Alpha
/// Alpha is only changed, and only counts, if the channel mask names it.
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-auto-level`. With `-channel`, it stretches each
/// channel on its own, which is [`per_channel`](Self::per_channel).
#[derive(Copy, Clone, Debug, Default)]
pub struct AutoLevel {
    per_channel: bool,
}

impl AutoLevel {
    /// Stretch all channels together
    #[must_use]
    pub fn new() -> AutoLevel {
        AutoLevel { per_channel: false }
    }

    /// Stretch every channel on its own
    #[must_use]
    pub fn per_channel(mut self, per_channel: bool) -> AutoLevel {
        self.per_channel = per_channel;
        self
    }
}

/// The smallest and largest value of each channel the mask selects, as fractions,
/// found strip by strip in parallel
fn ranges(image: &mut Image) -> Result<Vec<(f64, f64)>, ImageErrors> {
    let count = image.masked_channel_indices(true).len();
    let ranges = Shared::new(vec![(f64::INFINITY, f64::NEG_INFINITY); count]);
    for_depth!(image.depth().bit_type(), "Auto level", T => {
        let max = f64::from(T::max_val());
        image.par_process_regions::<T, _>(true, |region| {
            for (n, channel) in region.channels.iter().enumerate() {
                let Some(&first) = channel.first() else { continue };
                let (low, high) = channel.iter().fold((first, first), |(low, high), &v| {
                    (if v < low { v } else { low }, if v > high { v } else { high })
                });
                ranges.update(|ranges| {
                    let range = &mut ranges[n];
                    range.0 = range.0.min(f64::from(low) / max);
                    range.1 = range.1.max(f64::from(high) / max);
                });
            }
        })?;
    });
    Ok(ranges.into_inner())
}

impl OperationsTrait for AutoLevel {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Auto level"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let ranges = ranges(image)?;
        let level = |(low, high): (f64, f64)| {
            if high - low >= 1e-12 {
                Level::new(low, high, 1.0)
            } else {
                // nothing to stretch
                Level::new(0.0, 1.0, 1.0)
            }
        };
        let levels: Vec<Level> = if self.per_channel {
            ranges.into_iter().map(level).collect()
        } else {
            let all = ranges
                .into_iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |a, b| {
                    (a.0.min(b.0), a.1.max(b.1))
                });
            vec![level(all)]
        };
        apply_levels(image, &levels)
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Gamma
    }
}

#[cfg(test)]
mod tests {
    use zune_core::colorspace::ColorSpace;

    use super::*;

    fn values(image: &Image) -> Vec<u8> {
        image.channels_ref(false)[0]
            .reinterpret_as::<u8>()
            .unwrap()
            .to_vec()
    }

    #[test]
    fn levels() {
        let ramp: Vec<u8> = (0..=255).collect();
        let level = |op: Level| {
            let mut image = Image::from_u8(&ramp, 256, 1, ColorSpace::Luma);
            op.execute(&mut image).unwrap();
            values(&image)
        };
        // values from ImageMagick 7, which rounds a little differently
        let at = [0, 1, 63, 64, 65, 127, 128, 191, 254, 255];
        for (op, expected) in [
            (
                Level::new(0.25, 0.75, 1.0),
                [0, 0, 0, 1, 3, 127, 129, 255, 255, 255],
            ),
            (
                Level::new(0.1, 0.9, 1.7),
                [0, 0, 94, 96, 97, 169, 170, 225, 255, 255],
            ),
            (
                Level::inverse(0.25, 0.75, 1.0),
                [64, 64, 95, 96, 96, 127, 128, 159, 191, 191],
            ),
            (
                Level::inverse(0.1, 0.8, 0.6),
                [26, 32, 103, 103, 104, 143, 144, 176, 204, 204],
            ),
        ] {
            let out = level(op);
            for (i, e) in at.iter().zip(expected) {
                assert!(out[*i].abs_diff(e) <= 1, "{op:?} at {i}: {} {e}", out[*i]);
            }
        }
        // gamma above 1 lightens
        assert!(level(Level::new(0.0, 1.0, 2.0))[64] > 64);
        let out = level(Level::inverse(0.25, 0.75, 1.0));
        assert_eq!((out[0], out[255]), (64, 191));
        assert_eq!(level(Level::new(0.0, 1.0, 1.0)), ramp);
        let mut image = Image::from_u8(&ramp, 256, 1, ColorSpace::Luma);
        assert!(Level::new(f64::NAN, 1.0, 1.0).execute(&mut image).is_err());
    }

    #[test]
    fn auto_levels() {
        let mut image = Image::from_u8(&[50, 100, 150, 20, 40, 60], 2, 1, ColorSpace::RGB);
        AutoLevel::new().execute(&mut image).unwrap();
        // the whole range is 20 to 150
        let c = image.channels_ref(false);
        let px: Vec<u8> = c
            .iter()
            .map(|c| c.reinterpret_as::<u8>().unwrap()[0])
            .collect();
        assert_eq!(px, [59, 157, 255]);

        let mut image = Image::from_u8(&[50, 100, 150, 20, 40, 60], 2, 1, ColorSpace::RGB);
        AutoLevel::new()
            .per_channel(true)
            .execute(&mut image)
            .unwrap();
        let c = image.channels_ref(false);
        let px: Vec<u8> = c
            .iter()
            .map(|c| c.reinterpret_as::<u8>().unwrap()[0])
            .collect();
        assert_eq!(px, [255, 255, 255]);

        // one value: nothing to stretch
        let mut image = Image::fill(77_u8, ColorSpace::Luma, 3, 3);
        AutoLevel::new().execute(&mut image).unwrap();
        assert_eq!(values(&image)[0], 77);
    }
}
