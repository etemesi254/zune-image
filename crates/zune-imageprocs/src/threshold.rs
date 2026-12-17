/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Threshold filter: Binarize an image
use crate::prelude::*;
use zune_core::bit_depth::BitType;
use zune_core::log::warn;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;

use crate::traits::NumOps;

/// Thresholding methods available for image binarization and truncation.
///
/// These behaviors mirror the standard thresholding operations found in OpenCV.
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
pub enum ThresholdMethod {
    /// If the pixel is greater than the threshold, it is set to the maximum value.
    /// Otherwise, it is set to 0.
    Binary,
    /// If the pixel is greater than the threshold, it is set to 0.
    /// Otherwise, it is set to the maximum value.
    BinaryInv,
    /// If the pixel is greater than the threshold, it is truncated to exactly the threshold value.
    /// Otherwise, it remains unchanged.
    ThreshTrunc,
    /// If the pixel is greater than the threshold, it remains unchanged.
    /// Otherwise, it is set to 0.
    ThreshToZero
}

impl ThresholdMethod {
    /// Parse a method name: `binary`, `binary_inv`, `thresh_trunc` or `thresh_to_zero`.
    ///
    /// # Errors
    /// Returns a message listing the accepted names if `input` is not one of them.
    pub fn from_string_result(input: &str) -> Result<Self, String> {
        match input
        {
            "binary" => Ok(Self::Binary),
            "binary_inv" => Ok(Self::BinaryInv),
            "thresh_trunc" => Ok(Self::ThreshTrunc),
            "thresh_to_zero" => Ok(Self::ThreshToZero),
            _ => Err("Unknown threshold type,accepted values are binary,binary_inv,thresh_trunc,thresh_to_zero".to_string()),
        }
    }
}

/// Applies a fixed-level threshold to an image.
///
/// Thresholding is typically used to separate foreground objects from their background,
/// or to drop low-intensity noise.
///
/// # Color Channels
///
/// Thresholding operates independently on every pixel in every channel. While this is
/// mathematically correct, running a binary threshold on an RGB image can result in
/// harsh cyan, magenta, yellow, or white banding. It is highly recommended to convert
/// your image to a grayscale colorspace (like `Luma`) before applying this filter.
///
/// # Example
///
/// ```rust
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::threshold::{Threshold, ThresholdMethod};
/// use zune_image::errors::ImageErrors;
///
/// // Create a grayscale image
/// let mut img = Image::fill(100_u8, ColorSpace::Luma, 100, 100);
///
/// // Binarize the image: anything > 128 becomes 255, else 0.
/// let threshold = Threshold::new(128.0, ThresholdMethod::Binary);
/// threshold.execute(&mut img)?;
/// # Ok::<(), ImageErrors>(())
/// ```
pub struct Threshold {
    method:    ThresholdMethod,
    threshold: f32
}
impl Threshold {
    /// Create a new threshold filter
    ///
    /// # Arguments
    /// - threshold: f32 The maximum value, this is type casted to the appropriate bit depth
    ///   for 8 bit images it saturates at u8::MAX, for 16 bit images at u16::MAX, for float images
    ///   the value is treated as is
    /// - method: Threshold method to use, matches opencv methods
    #[must_use]
    pub fn new(threshold: f32, method: ThresholdMethod) -> Threshold {
        Threshold { method, threshold }
    }
}

impl OperationsTrait for Threshold {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // each channel is processed on its own through the masked region helpers
        zune_image::traits::ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Threshold"
    }

    #[allow(
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation
    )]
    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        if !image.colorspace().is_grayscale() {
            warn!("Threshold works well with grayscale images, results may be something you don't expect");
        }
        // each sample is thresholded on its own, so the strips of the region
        // helper can be processed in parallel, in place
        match image.depth().bit_type() {
            BitType::U16 => {
                let value = self.threshold.clamp(0., 65535.) as u16;
                image.par_process_regions::<u16, _>(true, |region| {
                    for channel in region.channels.iter_mut() {
                        threshold(channel, value, self.method);
                    }
                })?;
            }
            BitType::U8 => {
                let value = self.threshold.clamp(0., 255.) as u8;
                image.par_process_regions::<u8, _>(true, |region| {
                    for channel in region.channels.iter_mut() {
                        threshold(channel, value, self.method);
                    }
                })?;
            }
            BitType::F32 => {
                image.par_process_regions::<f32, _>(true, |region| {
                    for channel in region.channels.iter_mut() {
                        threshold(channel, self.threshold, self.method);
                    }
                })?;
            }
            d => return Err(ImageErrors::ImageOperationNotImplemented("threshold", d)),
        }
        Ok(())
    }
    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}
/// Threshold a channel in place against `threshold` using `method`.
#[rustfmt::skip]
pub fn threshold<T>(in_channel: &mut [T], threshold: T, method: ThresholdMethod)
    where
        T: NumOps<T> + Copy + PartialOrd
{
    let max = T::max_val();
    let min = T::min_val();

    match method {
        ThresholdMethod::Binary => {
            for x in in_channel.iter_mut() {
                *x = if *x > threshold { max } else { min };
            }
        }
        ThresholdMethod::BinaryInv => {
            for x in in_channel.iter_mut() {
                *x = if *x > threshold { min } else { max };
            }
        }
        ThresholdMethod::ThreshTrunc => {
            for x in in_channel.iter_mut() {
                if *x > threshold {
                    *x = threshold; // Only write if we need to truncate
                }
            }
        }
        ThresholdMethod::ThreshToZero => {
            for x in in_channel.iter_mut() {
                if *x <= threshold {
                    *x = min; // Only write to zero out shadows
                }
            }
        }
    }
}

#[cfg(feature = "benchmarks")]
#[cfg(test)]
mod benchmarks {
    extern crate test;

    #[bench]
    fn threshold_scalar_u8(b: &mut test::Bencher) {
        use crate::threshold::threshold;

        let width = 800;
        let height = 800;
        let dimensions = width * height;

        let mut c1 = vec![0_u8; dimensions];

        b.iter(|| {
            threshold(&mut c1, 10, crate::threshold::ThresholdMethod::BinaryInv);
        });
    }

    #[bench]
    fn threshold_scalar_u16(b: &mut test::Bencher) {
        use crate::threshold::threshold;

        let width = 800;
        let height = 800;
        let dimensions = width * height;

        let mut c1 = vec![0_u16; dimensions];

        b.iter(|| {
            threshold(&mut c1, 10, crate::threshold::ThresholdMethod::BinaryInv);
        });
    }
}
