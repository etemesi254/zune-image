//! Linear contrast stretching.
//!
//! See [`StretchContrast`].
/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
use crate::prelude::*;
use zune_core::bit_depth::BitType;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::planar_regions::PlanarRegionMut;
use zune_image::traits::{OperationColorValues, OperationsTrait};

/// Linearly stretches the contrast of an image.
///
/// This filter remaps the pixel values of an image so that a specified `lower` bound
/// becomes the absolute minimum (e.g., `0`), and an `upper` bound becomes the absolute
/// maximum (e.g., `255`, `65535`, or `1.0`).
///
/// This is highly effective for normalizing images that suffer from poor lighting or
/// atmospheric haze, stretching their limited color range across the entire available
/// spectrum.
///
/// # Algorithm
///
/// For each pixel:
/// * If `pixel <= lower`, it is clamped to the minimum value.
/// * If `pixel >= upper`, it is clamped to the maximum value (integer images only).
/// * Otherwise, it is scaled linearly: `new_pixel = (pixel - lower) / (upper - lower) * MAX`
///
/// `f32` images have no maximum value: pixels above `upper` are scaled like the others and
/// become larger than `1.0`.
///
/// # Units
///
/// `lower` and `upper` are in the image's own sample range: `0..=255` for 8-bit,
/// `0..=65535` for 16-bit and `0.0..=1.0` for `f32` images. Use
/// `image.depth().white_level()` to scale values chosen for one depth to another.
///
/// # Example
///
/// ```rust
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::stretch_contrast::StretchContrast;
/// use zune_image::errors::ImageErrors;
///
/// // Create an image
/// let mut img = Image::fill(128_u8, ColorSpace::RGB, 100, 100);
///
/// // Stretch the contrast so that any pixel <= 50 becomes 0,
/// // and any pixel >= 200 becomes 255.
/// let stretch = StretchContrast::new(50.0, 200.0);
/// stretch.execute(&mut img)?;
/// # Ok::<(), ImageErrors>(())
/// ```
#[derive(Default)]
pub struct StretchContrast {
    lower: f32,
    upper: f32,
}

impl StretchContrast {
    /// Create a new stretch contrast filter
    ///
    /// # Arguments
    /// - lower: Samples at or below this become black (the minimum value)
    /// - upper: Samples at this become white (the maximum value), and so do larger
    ///   ones, except in `f32` images, where they become more than 1.0.
    ///   Must be greater than `lower`.
    ///
    /// Both are in the image's own sample range; see [Units](StretchContrast#units).
    #[must_use]
    pub fn new(lower: f32, upper: f32) -> StretchContrast {
        StretchContrast { lower, upper }
    }
}

impl OperationsTrait for StretchContrast {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // each channel is processed on its own through the masked region helpers
        zune_image::traits::ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Stretch Contrast"
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        if self.lower.is_nan() || self.upper.is_nan() || self.upper <= self.lower {
            return Err(ImageErrors::GenericStr("upper must be strictly greater than lower"));
        }

        let depth = image.depth();
        let ignore_alpha = true; // Contrast usually ignores the alpha channel

        match depth.bit_type() {
            BitType::U8 => {
                // 1. Build the LUT once (256 elements)
                let lut = build_lut_u8(self.lower as u8, self.upper as u8);

                image.par_process_regions::<u8, _>(ignore_alpha, |region| {
                    apply_lut_region(region, &lut);
                })?;
            }
            BitType::U16 => {
                // 1. Build the LUT once (65536 elements)
                let lut = build_lut_u16(self.lower as u16, self.upper as u16);

                image.par_process_regions::<u16, _>(ignore_alpha, |region| {
                    apply_lut_region(region, &lut);
                })?;
            }
            BitType::F32 => {
                // F32 has millions of possible values, so we process it mathematically
                let lower = self.lower;
                let upper = self.upper;

                image.par_process_regions::<f32, _>(ignore_alpha, |region| {
                    stretch_contrast_region_f32(region, lower, upper);
                })?;
            }
            d => return Err(ImageErrors::ImageOperationNotImplemented(self.name(), d)),
        }

        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Gamma
    }
}

/// Map `i` from `lower..=upper` onto `0..=max`, clamping outside that range.
fn stretch_value(i: u32, lower: u32, upper: u32, max: u32) -> u32 {
    if i <= lower {
        0
    } else if i >= upper {
        max
    } else {
        let range = upper - lower;
        // rounded integer division; fits in u32 as (i - lower) < 65536 and max <= 65535
        ((i - lower) * max + range / 2) / range
    }
}

fn build_lut_u8(lower: u8, upper: u8) -> [u8; 256] {
    let mut lut = [0u8; 256];
    for (i, item) in lut.iter_mut().enumerate() {
        *item = stretch_value(i as u32, u32::from(lower), u32::from(upper), 255) as u8;
    }
    lut
}

fn build_lut_u16(lower: u16, upper: u16) -> Vec<u16> {
    // 65536 elements take ~131 KB. We use a Vec to avoid blowing up the stack.
    let mut lut = vec![0u16; 65536];
    for (i, item) in lut.iter_mut().enumerate() {
        *item = stretch_value(i as u32, u32::from(lower), u32::from(upper), 65535) as u16;
    }
    lut
}

fn apply_lut_region<T>(region: &mut PlanarRegionMut<'_, T>, lut: &[T])
where
    T: Copy + Default + Send + Sync,
    usize: From<T>, // Allows us to use the pixel value as an array index safely
{
    for channel in region.channels.iter_mut() {
        for px in channel.iter_mut() {
            *px = lut[usize::from(*px)];
        }
    }
}

/// Computes the stretch directly on the f32 values. Those below `lower` become 0.0,
/// those above `upper` more than 1.0
fn stretch_contrast_region_f32(region: &mut PlanarRegionMut<'_, f32>, lower: f32, upper: f32) {
    let inv_range = 1.0 / (upper - lower);

    for channel in region.channels.iter_mut() {
        for pixel in channel.iter_mut() {
            *pixel = ((*pixel - lower) * inv_range).max(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use zune_core::bit_depth::BitDepth;
    use zune_core::colorspace::ColorSpace;
    use zune_image::image::Image;
    use zune_image::traits::OperationsTrait;

    use super::{build_lut_u16, build_lut_u8, StretchContrast};

    #[test]
    fn full_range_luts_are_identity() {
        let lut = build_lut_u8(0, 255);
        assert!(lut.iter().enumerate().all(|(i, v)| usize::from(*v) == i));
        let lut = build_lut_u16(0, 65535);
        assert!(lut.iter().enumerate().all(|(i, v)| usize::from(*v) == i));
    }

    #[test]
    fn lut_maps_range_ends_and_middle() {
        let lut = build_lut_u8(50, 150);
        assert_eq!(lut[0], 0);
        assert_eq!(lut[50], 0);
        assert_eq!(lut[100], 128); // 50 * 255 / 100 = 127.5, rounded
        assert_eq!(lut[150], 255);
        assert_eq!(lut[255], 255);
    }

    #[test]
    fn f32_is_only_clamped_at_black() {
        let mut img = Image::from_fn::<u8, _>(4, 1, ColorSpace::Luma, |_, x, p| {
            p[0] = [0, 60, 128, 255][x];
        });
        img.convert_depth(BitDepth::Float32).unwrap();
        StretchContrast::new(0.25, 0.75).execute(&mut img).unwrap();

        let channel = &img.frames_ref()[0].channels_ref(ColorSpace::Luma, false)[0];
        let px = channel.reinterpret_as::<f32>().unwrap();
        assert_eq!(px[0], 0.0);
        assert_eq!(px[1], 0.0);
        assert!((px[2] - 0.5039).abs() < 1e-3, "{}", px[2]);
        // (1.0 - 0.25) / 0.5, as bright pixels are kept apart
        assert_eq!(px[3], 1.5);
    }

    #[test]
    fn rejects_empty_or_invalid_range() {
        let mut img = Image::fill(10_u8, ColorSpace::Luma, 4, 4);
        assert!(StretchContrast::new(100.0, 100.0).execute(&mut img).is_err());
        assert!(StretchContrast::new(100.0, 50.0).execute(&mut img).is_err());
        assert!(StretchContrast::new(f32::NAN, 50.0).execute(&mut img).is_err());
    }
}
