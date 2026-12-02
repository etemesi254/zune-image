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
    /// - sigma: How much to blur by.
    #[must_use]
    pub fn new(sigma: f32) -> Blur {
        Blur { sigma }
    }
}

impl OperationsTrait for Blur {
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
