/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Remove borders that are the same color as the corner.

use crate::prelude::*;
use zune_core::bit_depth::BitType;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::{OperationColorValues, OperationsTrait};

use crate::crop::Crop;

/// Remove the edges of an image that match the color of its top left pixel.
///
/// This finds the smallest rectangle containing every pixel that differs from the
/// top left pixel, and crops the image to it. It is useful for removing a uniform
/// border or background around a subject.
///
/// Two colors are considered the same when the root mean square of their channel
/// differences (normalized, `0.0` to `1.0`, including alpha) is at most `fuzz`.
/// With an alpha channel, colors are weighted by their alpha first, so fully
/// transparent pixels match each other whatever their color.
/// A fuzz of `0.0` only matches exactly the same color, while a small fuzz such as
/// `0.05` also trims borders with a little noise or compression artifacts.
///
/// If every pixel matches, the image becomes the single top left pixel.
///
/// # Example
///
/// ```rust
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::trim::Trim;
/// use zune_image::errors::ImageErrors;
///
/// // an image with a uniform border
/// let mut image = Image::fill(0_u8, ColorSpace::Luma, 10, 10);
/// let mut channels = image.channels_mut(false);
/// let pixels = channels[0].reinterpret_as_mut::<u8>()?;
/// pixels[3 * 10 + 4] = 255; // (4, 3)
/// pixels[6 * 10 + 7] = 255; // (7, 6)
///
/// Trim::new(0.0).execute(&mut image)?;
/// assert_eq!(image.dimensions(), (4, 4));
/// # Ok::<(), ImageErrors>(())
/// ```
#[derive(Copy, Clone, Debug)]
pub struct Trim {
    fuzz: f32
}

impl Trim {
    /// Create a trim operation, where `fuzz` (`0.0` to `1.0`) is how different a
    /// color can be from the corner and still be trimmed.
    #[must_use]
    pub fn new(fuzz: f32) -> Trim {
        Trim { fuzz }
    }

    /// The rectangle (x, y, width, height) that would be kept, or `None` if every
    /// pixel matches the corner.
    ///
    /// # Errors
    /// If the image depth is not supported
    pub fn bounding_box(&self, image: &Image) -> Result<Option<(usize, usize, usize, usize)>, ImageErrors> {
        let (w, h) = image.dimensions();
        if w == 0 || h == 0 {
            return Ok(None);
        }
        // the first frame decides, as for animated images all frames share a size
        let channels = image.channels_ref(false);
        let n = image.colorspace().num_components().min(channels.len());
        let channels = &channels[..n];
        let fuzz = self.fuzz.clamp(0.0, 1.0);
        let alpha = image.colorspace().alpha_position();

        match image.depth().bit_type() {
            BitType::U8 => {
                let c: Vec<&[u8]> = channels.iter().map(|c| c.reinterpret_as()).collect::<Result<_, _>>()?;
                Ok(bounding_box(&c, w, h, |v| f32::from(v) / 255.0, fuzz, alpha))
            }
            BitType::U16 => {
                let c: Vec<&[u16]> = channels.iter().map(|c| c.reinterpret_as()).collect::<Result<_, _>>()?;
                Ok(bounding_box(&c, w, h, |v| f32::from(v) / 65535.0, fuzz, alpha))
            }
            BitType::F32 => {
                let c: Vec<&[f32]> = channels.iter().map(|c| c.reinterpret_as()).collect::<Result<_, _>>()?;
                Ok(bounding_box(&c, w, h, |v| v, fuzz, alpha))
            }
            d => Err(ImageErrors::ImageOperationNotImplemented("Trim", d))
        }
    }
}

/// Smallest rectangle (x, y, width, height) of pixels that differ from the pixel at (0, 0)
fn bounding_box<T: Copy>(
    channels: &[&[T]], w: usize, h: usize, to_f32: impl Fn(T) -> f32, fuzz: f32,
    alpha: Option<usize>
) -> Option<(usize, usize, usize, usize)> {
    let n = channels.len() as f32;
    let limit = fuzz * fuzz * n + 1e-9;
    let alpha = alpha.filter(|&a| a < channels.len());

    // channel values at a pixel, colors weighted by alpha
    let pixel = |idx: usize, out: &mut [f32]| {
        for (o, c) in out.iter_mut().zip(channels) {
            *o = to_f32(c[idx]);
        }
        if let Some(a) = alpha {
            let weight = out[a];
            for (i, o) in out.iter_mut().enumerate() {
                if i != a {
                    *o *= weight;
                }
            }
        }
    };
    let mut reference = vec![0.0; channels.len()];
    pixel(0, &mut reference);

    let differs = |x: usize, y: usize| -> bool {
        let mut values = [0.0_f32; 8];
        let values = &mut values[..channels.len().min(8)];
        pixel(y * w + x, values);
        let d: f32 = values
            .iter()
            .zip(&reference)
            .map(|(v, r)| (v - r) * (v - r))
            .sum();
        d > limit
    };
    let row_differs = |y: usize| (0..w).any(|x| differs(x, y));

    let top = (0..h).find(|&y| row_differs(y))?;
    let bottom = (top..h).rev().find(|&y| row_differs(y))?;

    let mut left = w;
    let mut right = 0;
    for y in top..=bottom {
        if let Some(x) = (0..left).find(|&x| differs(x, y)) {
            left = x;
        }
        if let Some(x) = (right..w).rev().find(|&x| differs(x, y)) {
            right = right.max(x);
        }
    }
    Some((left, top, right - left + 1, bottom - top + 1))
}

impl OperationsTrait for Trim {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // changes the image size, so every channel must change together
        zune_image::traits::ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Trim"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (x, y, w, h) = self.bounding_box(image)?.unwrap_or((0, 0, 1, 1));
        if (w, h) == image.dimensions() {
            return Ok(());
        }
        Crop::new(w, h, x, y).execute_impl(image)
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Any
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

    use crate::trim::Trim;

    fn with_pixels(points: &[(usize, usize, u8)]) -> Image {
        let mut image = Image::fill(10_u8, ColorSpace::RGB, 20, 10);
        for channel in image.channels_mut(false) {
            let px = channel.reinterpret_as_mut::<u8>().unwrap();
            for &(x, y, v) in points {
                px[y * 20 + x] = v;
            }
        }
        image
    }

    #[test]
    fn trims_to_content() {
        let mut image = with_pixels(&[(5, 2, 200), (12, 7, 200)]);
        Trim::new(0.0).execute(&mut image).unwrap();
        assert_eq!(image.dimensions(), (8, 6));
    }

    #[test]
    fn fuzz_ignores_small_differences() {
        // 12 is within 5% of 10, 200 is not
        let mut image = with_pixels(&[(1, 1, 12), (5, 2, 200), (12, 7, 200)]);
        Trim::new(0.05).execute(&mut image).unwrap();
        assert_eq!(image.dimensions(), (8, 6));

        let mut image = with_pixels(&[(1, 1, 12), (5, 2, 200), (12, 7, 200)]);
        Trim::new(0.0).execute(&mut image).unwrap();
        assert_eq!(image.dimensions(), (12, 7));
    }

    #[test]
    fn uniform_image_becomes_one_pixel() {
        let mut image = with_pixels(&[]);
        Trim::new(0.0).execute(&mut image).unwrap();
        assert_eq!(image.dimensions(), (1, 1));
    }

    #[test]
    fn transparent_pixels_match_whatever_their_color() {
        let mut image = Image::fill(0_u8, ColorSpace::RGBA, 6, 4);
        {
            let mut channels = image.channels_mut(false);
            // a red transparent pixel in the border, and an opaque pixel inside
            channels[0].reinterpret_as_mut::<u8>().unwrap()[1] = 255;
            for c in channels.iter_mut() {
                c.reinterpret_as_mut::<u8>().unwrap()[2 * 6 + 3] = 255;
            }
        }
        Trim::new(0.0).execute(&mut image).unwrap();
        assert_eq!(image.dimensions(), (1, 1));
    }

    #[test]
    fn nothing_to_trim() {
        let mut image = with_pixels(&[(0, 0, 200), (19, 9, 200)]);
        Trim::new(0.0).execute(&mut image).unwrap();
        assert_eq!(image.dimensions(), (20, 10));
    }
}
