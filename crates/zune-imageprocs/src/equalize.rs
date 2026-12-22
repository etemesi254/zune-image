/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Histogram equalization

use zune_core::bit_depth::BitType;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::{ChannelMaskSupport, OperationColorValues, OperationsTrait};

use crate::macro_utils::for_depth;
use crate::prelude::*;
use crate::traits::NumOps;
use crate::utils::{luma, rgb_positions, Sample, Shared, RGB_COLORSPACES};

/// Spread the values so that each part of the range is used by about as many pixels
///
/// The histogram is of the brightness of the pixels (Rec. 709 luma of
/// the values as they are), and every channel is changed with it. That keeps the colors
/// close to what they were. [`per_channel`](Self::per_channel) equalizes each channel with
/// its own histogram. Levels below the darkest are 0, and the lightest and above the
/// largest value. The histogram has 256 levels for 8 bit images, 65536 for others.
///
/// # Alpha
/// Alpha is only changed if the channel mask names it.
///
/// # Example
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::equalize::Equalize;
///
/// let mut image = Image::from_u8(&[10, 20, 30, 40], 4, 1, ColorSpace::Luma);
/// Equalize::new().execute(&mut image).unwrap();
/// // a gray image has its own values as the brightness
/// assert_eq!(image.channels_ref(false)[0].reinterpret_as::<u8>().unwrap(), [64, 128, 191, 255]);
/// ```
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-equalize`. With `-channel`, it gives each channel its
/// own histogram, which is [`per_channel`](Self::per_channel).
#[derive(Copy, Clone, Debug, Default)]
pub struct Equalize {
    per_channel: bool,
}

impl Equalize {
    /// Equalize every selected channel with the histogram of the brightness
    #[must_use]
    pub fn new() -> Equalize {
        Equalize { per_channel: false }
    }

    /// Give every channel its own histogram
    #[must_use]
    pub fn per_channel(mut self, per_channel: bool) -> Equalize {
        self.per_channel = per_channel;
        self
    }
}

/// The level of a value: itself for 8 and 16 bits, one of 65536 for floats
trait Level: Copy {
    /// How many levels there are
    const LEVELS: usize;
    fn level(self) -> usize;
    /// The value of a fraction
    fn from_fraction(fraction: f64) -> Self;
}

impl Level for u8 {
    const LEVELS: usize = 256;
    fn level(self) -> usize {
        usize::from(self)
    }
    fn from_fraction(fraction: f64) -> u8 {
        u8::from_f64(fraction * 255.0)
    }
}

impl Level for u16 {
    const LEVELS: usize = 65536;
    fn level(self) -> usize {
        usize::from(self)
    }
    fn from_fraction(fraction: f64) -> u16 {
        u16::from_f64(fraction * 65535.0)
    }
}

impl Level for f32 {
    const LEVELS: usize = 65536;
    fn level(self) -> usize {
        // NaN is 0
        (self.clamp(0.0, 1.0) * 65535.0 + 0.5) as usize
    }
    fn from_fraction(fraction: f64) -> f32 {
        fraction as f32
    }
}

/// What every level becomes, from how many values there are of each. The values at
/// level 0 stay black. `None` if they are all at one level, as nothing changes then.
fn equalize_table<T: Level>(histogram: &[u64]) -> Option<Vec<T>> {
    let total: u64 = histogram.iter().sum();
    let black = histogram[0];
    if black == total {
        return None;
    }
    let range = (total - black) as f64;
    let mut sum = 0;
    let table = histogram
        .iter()
        .map(|&count| {
            sum += count;
            T::from_fraction((sum - black) as f64 / range)
        })
        .collect();
    Some(table)
}

/// Add strip histograms together
fn add(histogram: &mut [u64], strip: &[u64]) {
    histogram.iter_mut().zip(strip).for_each(|(h, s)| *h += s);
}

/// A histogram for each channel the mask selects, made strip by strip in parallel
fn channel_histograms<T>(image: &mut Image) -> Result<Vec<Vec<u64>>, ImageErrors>
where
    T: Level + Sample,
{
    let count = image.masked_channel_indices(true).len();
    let histograms = Shared::new(vec![vec![0_u64; T::LEVELS]; count]);
    image.par_process_regions::<T, _>(true, |region| {
        for (n, channel) in region.channels.iter().enumerate() {
            let mut strip = vec![0_u64; T::LEVELS];
            channel.iter().for_each(|v| strip[v.level()] += 1);
            histograms.update(|h| add(&mut h[n], &strip));
        }
    })?;
    Ok(histograms.into_inner())
}

/// A histogram of the brightness of every pixel, made strip by strip in parallel
fn brightness_histogram<T>(image: &mut Image) -> Result<Vec<u64>, ImageErrors>
where
    T: Level + Sample + NumOps<T>,
    f32: From<T>,
{
    let colorspace = image.colorspace();
    let positions = rgb_positions(colorspace).ok_or(ImageErrors::GenericStr(
        "equalizing by brightness needs gray or RGB images",
    ))?;
    // the color channels, without alpha, in the order of the colorspace
    let alpha = colorspace.alpha_position();
    let [r, g, b] = positions.map(|p| p - usize::from(alpha.is_some_and(|a| a < p)));
    let max = f32::from(T::max_val());

    let histogram = Shared::new(vec![0_u64; T::LEVELS]);
    let mask = image.set_channel_mask(zune_image::channel_mask::ChannelMask::ALL);
    let result = image.par_process_regions::<T, _>(true, |region| {
        let mut strip = vec![0_u64; T::LEVELS];
        let c = &region.channels;
        for ((r, g), b) in c[r].iter().zip(c[g].iter()).zip(c[b].iter()) {
            let brightness = luma(f32::from(*r), f32::from(*g), f32::from(*b)) / max;
            strip[T::from_fraction(f64::from(brightness)).level()] += 1;
        }
        histogram.update(|h| add(h, &strip));
    });
    image.set_channel_mask(mask);
    result?;
    Ok(histogram.into_inner())
}

/// Equalize the channels the mask selects with `tables[0]` for all, or `tables[n]` for
/// the nth, in place and in parallel. A channel without a table stays as it is.
fn apply<T>(image: &mut Image, tables: &[Option<Vec<T>>]) -> Result<(), ImageErrors>
where
    T: Level + Sample,
{
    let last = tables.len().saturating_sub(1);
    image.par_process_regions::<T, _>(true, |region| {
        for (n, channel) in region.channels.iter_mut().enumerate() {
            if let Some(table) = &tables[n.min(last)] {
                channel.iter_mut().for_each(|v| *v = table[v.level()]);
            }
        }
    })?;
    Ok(())
}

impl OperationsTrait for Equalize {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Equalize"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        for_depth!(image.depth().bit_type(), self.name(), T => {
            let histograms = if self.per_channel {
                channel_histograms::<T>(image)?
            } else {
                vec![brightness_histogram::<T>(image)?]
            };
            let tables: Vec<Option<Vec<T>>> =
                histograms.iter().map(|h| equalize_table::<T>(h)).collect();
            apply(image, &tables)?;
        });
        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    fn supported_colorspaces(&self) -> &'static [zune_core::colorspace::ColorSpace] {
        RGB_COLORSPACES
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Gamma
    }
}

#[cfg(test)]
mod tests {
    use zune_core::bit_depth::BitDepth;
    use zune_core::colorspace::ColorSpace;

    use super::*;

    #[test]
    fn equalizes() {
        let equalized = |values: &[u8]| {
            let mut image = Image::from_u8(values, values.len(), 1, ColorSpace::Luma);
            Equalize::new()
                .per_channel(values[0] == 1)
                .execute(&mut image)
                .unwrap();
            image.channels_ref(false)[0]
                .reinterpret_as::<u8>()
                .unwrap()
                .to_vec()
        };
        // zeros stay black
        assert_eq!(equalized(&[0, 128, 153, 179, 204]), [0, 64, 128, 191, 255]);
        // as in ImageMagick, one level that is not 0 becomes white
        assert_eq!(equalized(&[9, 9, 9]), [255, 255, 255]);
        assert_eq!(equalized(&[0, 0]), [0, 0]);
        assert_eq!(equalized(&[1, 1, 200, 250]), [128, 128, 191, 255]);

        // the same levels in other depths
        for depth in [BitDepth::Sixteen, BitDepth::Float32] {
            let mut image = Image::from_u8(&[10, 20, 30, 40], 4, 1, ColorSpace::Luma);
            image.convert_depth(depth).unwrap();
            Equalize::new()
                .per_channel(depth == BitDepth::Sixteen)
                .execute(&mut image)
                .unwrap();
            image.convert_depth(BitDepth::Eight).unwrap();
            let out = image.channels_ref(false)[0]
                .reinterpret_as::<u8>()
                .unwrap()
                .to_vec();
            assert_eq!(out, [64, 128, 191, 255], "{depth:?}");
        }
    }

    #[test]
    fn brightness_for_all_channels() {
        // red is dark, so all of its values are above the brightness of every pixel
        let mut image = Image::from_u8(&[200, 0, 0, 250, 0, 0], 2, 1, ColorSpace::RGB);
        Equalize::new().execute(&mut image).unwrap();
        let reds = image.channels_ref(false)[0]
            .reinterpret_as::<u8>()
            .unwrap()
            .to_vec();
        assert_eq!(reds, [255, 255]);
        let mut image = Image::from_u8(&[200, 0, 0, 250, 0, 0], 2, 1, ColorSpace::RGB);
        Equalize::new()
            .per_channel(true)
            .execute(&mut image)
            .unwrap();
        let reds = image.channels_ref(false)[0]
            .reinterpret_as::<u8>()
            .unwrap()
            .to_vec();
        assert_eq!(reds, [128, 255]);
    }
}
