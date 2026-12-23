/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Edge detection and embossing

use core::f64::consts::PI;

use zune_core::bit_depth::BitType;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::planar_regions::PlanarRegionOut;
use zune_image::traits::{ChannelMaskSupport, OperationColorValues, OperationsTrait};

use crate::equalize::Equalize;
use crate::level::safe_reciprocal;
use crate::macro_utils::for_depth;
use crate::prelude::*;
use crate::traits::NumOps;
use crate::utils::Sample;

/// The widest kernel, larger ones would take too long
const MAX_WIDTH: usize = 255;

/// ImageMagick's kernel width for a radius, or for a Gaussian of `sigma` if the radius is 0:
/// wide enough that the values left out are below one 16 bit level
pub(crate) fn kernel_width(radius: f64, sigma: f64) -> Result<usize, ImageErrors> {
    let width = if radius.is_nan() || sigma.is_nan() {
        3
    } else if radius > 1e-12 {
        2 * (radius.ceil().min(1e9) as usize) + 1
    } else {
        let gamma = sigma.abs();
        if gamma <= 1e-12 || gamma.is_infinite() {
            3
        } else {
            let alpha = safe_reciprocal(2.0 * gamma * gamma);
            let mut sum = 1.0 + 2.0 * (-alpha).exp();
            let mut width = 5;
            loop {
                let j = ((width - 1) / 2) as f64;
                let term = (-(j * j) * alpha).exp();
                sum += 2.0 * term;
                if term / sum < 1.0 / 65535.0 || term / sum < 1e-12 {
                    break width - 2;
                }
                if width > MAX_WIDTH {
                    break width;
                }
                width += 2;
            }
        }
    };
    if width > MAX_WIDTH {
        return Err(ImageErrors::GenericString(format!(
            "the kernel would be {width} pixels wide, the limit is {MAX_WIDTH}"
        )));
    }
    Ok(width)
}

/// `n * pixel - sum of the window` for every pixel of the region, with `n` the pixels of
/// the `2 * radius + 1` square window and edge pixels repeated outside the image. The sum
/// is kept for each column as the window moves down, and for the row as it moves right,
/// so the radius doesn't change the cost.
// image sizes fit in an isize
#[allow(clippy::cast_possible_wrap)]
fn edge_region<T: Sample + NumOps<T>>(region: &mut PlanarRegionOut<'_, T>, radius: usize)
where
    f64: From<T>,
{
    let width = region.width;
    let Some(first) = region.src_channels.first() else {
        return;
    };
    let height = first.len() / width.max(1);
    if width == 0 || height == 0 {
        return;
    }
    let row = |y: isize| y.clamp(0, height as isize - 1) as usize;
    let column = |x: isize| x.clamp(0, width as isize - 1) as usize;
    let r = radius as isize;
    let n = ((2 * radius + 1) * (2 * radius + 1)) as f64;
    let (min, max) = (f64::from(T::min_val()), f64::from(T::max_val()));
    let mut sums = vec![0.0_f64; width];

    for (src, dest) in region
        .src_channels
        .iter()
        .zip(region.dest_channels.iter_mut())
    {
        let sample = |x: usize, y: usize| f64::from(src[y * width + x]);
        let top = region.y_offset as isize;
        // the column sums of the window of the first row
        sums.iter_mut().enumerate().for_each(|(x, sum)| {
            *sum = (top - r..=top + r).map(|y| sample(x, row(y))).sum();
        });
        for local in 0..region.height {
            let y = top + local as isize;
            if local > 0 {
                // move the window down a row
                let (gone, new) = (row(y - r - 1), row(y + r));
                sums.iter_mut().enumerate().for_each(|(x, sum)| {
                    *sum += sample(x, new) - sample(x, gone);
                });
            }
            let mut total: f64 = (-r..=r).map(|x| sums[column(x)]).sum();
            let out = &mut dest[local * width..][..width];
            for x in 0..width {
                if x > 0 {
                    total += sums[column(x as isize + r)] - sums[column(x as isize - r - 1)];
                }
                let value = n * sample(x, row(y)) - total;
                out[x] = T::from_f64(value.clamp(min, max));
            }
        }
    }
}

/// Convolve along the diagonal from the bottom left to the top right with `weights`,
/// edge pixels repeated outside the image
// image sizes fit in an isize
#[allow(clippy::cast_possible_wrap)]
fn diagonal_region<T: Sample + NumOps<T>>(region: &mut PlanarRegionOut<'_, T>, weights: &[f64])
where
    f64: From<T>,
{
    let width = region.width;
    let Some(first) = region.src_channels.first() else {
        return;
    };
    let height = first.len() / width.max(1);
    if width == 0 || height == 0 {
        return;
    }
    let half = (weights.len() / 2) as isize;
    let (min, max) = (f64::from(T::min_val()), f64::from(T::max_val()));
    for (src, dest) in region
        .src_channels
        .iter()
        .zip(region.dest_channels.iter_mut())
    {
        for local in 0..region.height {
            let y = (region.y_offset + local) as isize;
            for x in 0..width {
                let mut sum = 0.0;
                for (i, weight) in weights.iter().enumerate() {
                    // one step down is one step left
                    let v = i as isize - half;
                    let sx = (x as isize - v).clamp(0, width as isize - 1) as usize;
                    let sy = (y + v).clamp(0, height as isize - 1) as usize;
                    sum += weight * f64::from(src[sy * width + sx]);
                }
                dest[local * width + x] = T::from_f64(sum.clamp(min, max));
            }
        }
    }
}

/// Find edges: every pixel becomes how much it differs from the pixels around it, so
/// flat areas become black
///
/// The kernel is `2 * ceil(radius) + 1` pixels wide. A radius of 0 picks a width, 5.
///
/// # Alpha
/// Alpha is only changed if the channel mask names it.
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-edge radius`. ImageMagick also finds the edges of alpha,
/// which makes an opaque image transparent; a channel mask that names alpha does the same
/// here. For images with transparency the colors differ, as ImageMagick weighs them by
/// alpha.
#[derive(Copy, Clone, Debug)]
pub struct Edge {
    radius: f64,
}

impl Edge {
    /// Find edges with a kernel of `radius`
    #[must_use]
    pub fn new(radius: f64) -> Edge {
        Edge { radius }
    }
}

impl OperationsTrait for Edge {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Edge"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let radius = kernel_width(self.radius, 0.5)? / 2;
        let mut dest = image.clone();
        for_depth!(image.depth().bit_type(), self.name(), T => {
            image.par_process_regions_out_of_place::<T, _>(&mut dest, true, |region| {
                edge_region(region, radius);
            })?;
        });
        *image = dest;
        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Any
    }
}

/// Make the image look raised: a convolution along the diagonal from the bottom left to
/// the top right, then [`Equalize`]
///
/// The kernel is `2 * ceil(radius) + 1` pixels wide, or wide enough for `sigma` if the
/// radius is 0.
///
/// # Alpha
/// Alpha is only changed if the channel mask names it.
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-emboss radiusxsigma`, whose sigma is 1 when it is left
/// out. For images with transparency the colors differ, as ImageMagick weighs them by
/// alpha.
#[derive(Copy, Clone, Debug)]
pub struct Emboss {
    radius: f64,
    sigma: f64,
}

impl Emboss {
    /// Emboss with a kernel of `radius` and a Gaussian of `sigma`, `1.0` is a good start
    #[must_use]
    pub fn new(radius: f64, sigma: f64) -> Emboss {
        Emboss { radius, sigma }
    }

    /// The weights along the diagonal, from the bottom left to the top right
    ///
    /// # Errors
    /// If the kernel would be wider than 255 pixels
    #[allow(clippy::cast_possible_wrap)] // at most 255
    pub fn weights(&self) -> Result<Vec<f64>, ImageErrors> {
        let width = kernel_width(self.radius, self.sigma)?;
        let sigma = if self.sigma.abs() < 1e-12 { 1e-12 } else { self.sigma };
        let half = (width / 2) as isize;
        let weights: Vec<f64> = (-half..=half)
            .map(|v| {
                // the middle is positive, the rest negative
                let sign = if v == 0 { 8.0 } else { -8.0 };
                let d = (2 * v * v) as f64;
                sign * (-d / (2.0 * sigma * sigma)).exp() / (2.0 * PI * sigma * sigma)
            })
            .collect();
        let scale = safe_reciprocal(weights.iter().sum());
        Ok(weights.iter().map(|w| w * scale).collect())
    }
}

impl OperationsTrait for Emboss {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Emboss"
    }

    fn supported_colorspaces(&self) -> &'static [zune_core::colorspace::ColorSpace] {
        crate::utils::RGB_COLORSPACES
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let weights = self.weights()?;
        let mut dest = image.clone();
        for_depth!(image.depth().bit_type(), self.name(), T => {
            image.par_process_regions_out_of_place::<T, _>(&mut dest, true, |region| {
                diagonal_region(region, &weights);
            })?;
        });
        Equalize::new().execute_impl(&mut dest)?;
        *image = dest;
        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Any
    }
}

#[cfg(test)]
mod tests {
    use zune_core::colorspace::ColorSpace;

    use super::*;

    #[test]
    fn widths() {
        assert_eq!(kernel_width(1.0, 0.5).unwrap(), 3);
        assert_eq!(kernel_width(2.5, 0.5).unwrap(), 7);
        // from the Gaussian
        assert_eq!(kernel_width(0.0, 0.5).unwrap(), 5);
        assert_eq!(kernel_width(0.0, 1.0).unwrap(), 9);
        assert_eq!(kernel_width(f64::NAN, 1.0).unwrap(), 3);
        assert!(kernel_width(500.0, 1.0).is_err());
        assert!(kernel_width(0.0, 1e9).is_err());
    }

    #[test]
    fn weights() {
        let weights = Emboss::new(1.0, 1.0).weights().unwrap();
        assert_eq!(weights.len(), 3);
        assert!((weights.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!(weights[0] < 0.0 && weights[1] > 0.0 && weights[2] < 0.0);
    }

    /// The edge of a step, against convolving with the kernel directly
    #[test]
    fn edges_like_the_kernel() {
        let (w, h) = (9, 7);
        let pixels: Vec<u8> = (0..w * h)
            .map(|i| ((i % w) * 20 + (i / w) * 7) as u8)
            .collect();
        for radius in [1.0, 2.0, 3.0] {
            let mut image = Image::from_u8(&pixels, w, h, ColorSpace::Luma);
            Edge::new(radius).execute(&mut image).unwrap();
            let out = image.channels_ref(false)[0]
                .reinterpret_as::<u8>()
                .unwrap()
                .to_vec();
            let r = radius as isize;
            let at = |x: isize, y: isize| {
                f64::from(
                    pixels[y.clamp(0, h as isize - 1) as usize * w
                        + x.clamp(0, w as isize - 1) as usize],
                )
            };
            for y in 0..h as isize {
                for x in 0..w as isize {
                    let n = ((2 * r + 1) * (2 * r + 1)) as f64;
                    let sum: f64 = (-r..=r)
                        .flat_map(|v| (-r..=r).map(move |u| (u, v)))
                        .map(|(u, v)| at(x + u, y + v))
                        .sum();
                    let expected = (n * at(x, y) - sum).clamp(0.0, 255.0).round() as u8;
                    assert_eq!(
                        out[y as usize * w + x as usize],
                        expected,
                        "{radius} {x} {y}"
                    );
                }
            }
        }
    }

    #[test]
    fn flat_areas() {
        let mut image = Image::fill(120_u8, ColorSpace::RGB, 20, 10);
        Edge::new(2.0).execute(&mut image).unwrap();
        assert!(image.channels_ref(false)[0]
            .reinterpret_as::<u8>()
            .unwrap()
            .iter()
            .all(|&v| v == 0));

        let mut image = Image::fill(120_u8, ColorSpace::RGB, 20, 10);
        Emboss::new(1.0, 1.0).execute(&mut image).unwrap();
        assert_eq!(image.depth(), zune_core::bit_depth::BitDepth::Eight);
    }
}
