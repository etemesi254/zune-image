/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! A fast approximate gaussian blur.
//!
//! Rather than convolving with true gaussian coefficients, which is expensive
//! for large radii, the blur is approximated with three successive box blurs,
//! whose cost does not depend on the radius.
//!
//! For the math behind it see <https://blog.ivank.net/fastest-gaussian-blur.html>

use zune_core::bit_depth::BitType;
use zune_core::log::trace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::{OperationColorValues, OperationsTrait};
use crate::blur::fast_gaussian_blur::impl_fast_gaussian_blur;

mod fast_gaussian_blur;

/// Applies a fast Gaussian blur to the image.
///
/// A true Gaussian blur is computationally expensive because it requires convolving the
/// image with a large, mathematically precise bell-curve matrix.
///
/// # Algorithm
///
/// This implementation uses a highly optimized approximation algorithm. Based on the
/// Central Limit Theorem, applying several sequential box blurs mathematically approaches
/// a true Gaussian distribution.
///
/// This filter calculates the ideal box-blur radii for three separate passes to approximate
/// the requested Gaussian standard deviation (`sigma`). Because box blurs operate in $O(1)$
/// time relative to their radius, this makes the Gaussian blur extremely fast, even for
/// massive blur radii.
///
/// *Reference: [Fastest Gaussian Blur by Ivan Kutskir](https://blog.ivank.net/fastest-gaussian-blur.html)*
///
/// # Example
///
/// ```rust
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_image::errors::ImageErrors;
/// use zune_imageprocs::blur::Blur;
///
/// let mut img = Image::fill(255_u8, ColorSpace::RGB, 100, 100);
///
/// // Apply a Gaussian blur with a sigma of 5.0
/// let blur = Blur::new(5.0);
/// blur.execute(&mut img)?;
/// # Ok::<(), ImageErrors>(())
/// ```
#[derive(Default)]
pub struct Blur {
    sigma: f32,
}

impl Blur {
    /// Create a new gaussian blur filter
    ///
    /// # Arguments
    /// - sigma: The standard deviation of the gaussian, in pixels; larger blurs more.
    ///   A sigma of `0.0` or less (or below about `0.46`, too small to have a visible
    ///   effect) leaves the image unchanged. Sigmas above about `208` are rejected,
    ///   as are NaN and infinite values.
    #[must_use]
    pub fn new(sigma: f32) -> Blur {
        Blur { sigma }
    }
}

impl OperationsTrait for Blur {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // each channel is processed on its own through the masked region helpers
        zune_image::traits::ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Gaussian blur"
    }
    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Linear
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        trace!("Running gaussian blur using parallel regions");
        impl_fast_gaussian_blur(self.sigma, image)
    }
    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

#[cfg(test)]
mod tests {
    use zune_core::colorspace::ColorSpace;
    use zune_image::image::Image;
    use zune_image::traits::OperationsTrait;

    use super::Blur;

    fn pattern() -> Image {
        Image::from_fn::<u8, _>(16, 16, ColorSpace::RGB, |y, x, p| {
            p.fill(((x * 13 + y * 7) % 256) as u8);
        })
    }

    #[test]
    fn tiny_or_non_positive_sigma_is_a_no_op() {
        for sigma in [0.0, -3.0, 0.3] {
            let mut img = pattern();
            Blur::new(sigma).execute(&mut img).unwrap();
            assert_eq!(img.flatten_to_u8(), pattern().flatten_to_u8(), "sigma {sigma}");
        }
    }

    #[test]
    fn rejects_non_finite_and_huge_sigma() {
        for sigma in [f32::NAN, f32::INFINITY, 500.0] {
            assert!(Blur::new(sigma).execute(&mut pattern()).is_err(), "sigma {sigma}");
        }
    }

    #[test]
    fn small_sigma_blurs() {
        let mut img = pattern();
        Blur::new(1.0).execute(&mut img).unwrap();
        assert_ne!(img.flatten_to_u8(), pattern().flatten_to_u8());
    }
}
