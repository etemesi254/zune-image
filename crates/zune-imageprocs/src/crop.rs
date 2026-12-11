/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Crop an image
//!
//!
//!  # Algorithm
//!
//! We can take cropping as a view into a sub-image
//! which means
//!
//! ```text
//!    width ──────────────────────────────►
//! │ ┌─────────────────────────────────────┐
//! │ │                                     │
//! │ │                                     │
//! │ │   (x,y)     out width               │
//! │ │     ┌────────────────────┐          │
//! │ │   o │                    │          │
//! │ │   u │                    │          │
//! │ │   t │                    │          │
//! │ │     │  CROPPED IMAGE     │          │
//! │ │   h │                    │          │
//! │ │   e │                    │          │
//! │ │   i │                    │          │
//! │ │   g │                    │          │
//! │ │   h └────────────────────┘          │
//! │ │   t                                 │
//! │ │                                     │
//! ▼ │                                     │
//!   └─────────────────────────────────────┘
//! ```
//! So a crop is essentially a weird memory copy starting from
//! (x,y) like a small sub copy !!!
//! That's what we essentialy implement here
//!
//! ## Specific implementation
//!
//! So because we need to skip from 0--y we can use iter.skip(y) to point at y.
//!
//! Since every iterator is moving a single line per height, we only iterate per
//! out_height number of times, so we can achieve this with a `take` iterators.
//! Rust iterators are fun!!
//!
//!
//!

use crate::prelude::*;
use zune_core::bit_depth::BitType;
use zune_image::channel::Channel;
use zune_image::frame::Frame;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::{OperationColorValues, OperationsTrait};


/// Extracts a smaller rectangular sub-region from an image.
///
/// A crop operation reduces the dimensions of an image by selecting a specific
/// window defined by an `(x, y)` origin point and a new `width` and `height`.
///
/// # Algorithm
///
/// Cropping is fundamentally a selective memory copy. It skips the top `y` rows,
/// and then for each remaining row, it copies `width` pixels starting from the
/// `x` offset.
///
/// ```text
///    width ──────────────────────────────►
/// │ ┌─────────────────────────────────────┐
/// │ │                                     │
/// │ │   (x,y)     out width               │
/// │ │     ┌────────────────────┐          │
/// │ │     │                    │          │
/// │ │     │                    │          │
/// │ │     │  CROPPED IMAGE     │          │
/// │ │   h │                    │          │
/// │ │   e │                    │          │
/// │ │   i │                    │          │
/// │ │   g │                    │          │
/// │ │   h └────────────────────┘          │
/// │ │   t                                 │
/// │ │                                     │
/// ▼ │                                     │
///   └─────────────────────────────────────┘
/// ```
///
/// # Example
///
/// Create a 100x100 crop from the center of a 1000x1000 image:
///
/// ```rust
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::errors::ImageErrors;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::crop::Crop;
///
/// let mut image = Image::fill(255_u8, ColorSpace::Luma, 1000, 1000);
/// let (w, h) = image.dimensions();
/// let crop_w = 100;
/// let crop_h = 100;
///
/// // Calculate center offset
/// let start_x = (w / 2) - (crop_w / 2);
/// let start_y = (h / 2) - (crop_h / 2);
///
/// Crop::new(crop_w, crop_h, start_x, start_y).execute(&mut image)?;
/// # Ok::<(), ImageErrors>(())
/// ```
pub struct Crop {
    x:      usize,
    y:      usize,
    width:  usize,
    height: usize
}

impl Crop {
    /// Create a new crop operation
    ///
    /// # Arguments
    /// - width: The width of the new cropped out image
    /// - height: The height of the new cropped out image.
    /// - x: How far from the x origin the image should start from
    /// - y: How far from the y origin the image should start from
    ///
    /// Origin is defined as the image top left corner.
    ///
    /// Executing returns an error if `width` or `height` is zero, or if the
    /// rectangle does not fit inside the image.
    #[must_use]
    pub fn new(width: usize, height: usize, x: usize, y: usize) -> Crop {
        Crop {
            x,
            y,
            width,
            height
        }
    }
}

impl OperationsTrait for Crop {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // moves whole pixels, so every channel must change together
        zune_image::traits::ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Crop"
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Any
    }
    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (old_width, old_height) = image.dimensions();

        // 1. Boundary Validation
        if self.width == 0 || self.height == 0 {
            return Err(ImageErrors::GenericStr(
                "Crop width and height must be greater than zero"
            ));
        }
        let fits = |start: usize, len: usize, max: usize| {
            start.checked_add(len).is_some_and(|end| end <= max)
        };
        if !fits(self.x, self.width, old_width) || !fits(self.y, self.height, old_height) {
            return Err(ImageErrors::GenericStr(
                "Crop boundaries fall outside the dimensions of the original image"
            ));
        }
        let new_dims = self.width * self.height * image.depth().size_of();
        let depth = image.depth().bit_type();
        let colorspace = image.colorspace();

        for frame in image.frames_mut() {
            // the cropped frame, written strip by strip in parallel: each strip
            // copies its rows out of the source
            let num_channels = frame.channels_ref(colorspace, false).len();
            // zeroed allocations, not clones of one: the pages are touched for the
            // first time by the threads that write them
            let mut dest = Frame::new(
                (0..num_channels)
                    .map(|_| Channel::new_with_bit_type(new_dims, depth))
                    .collect(),
            );

            macro_rules! crop_frame {
                ($type:ty) => {{
                    let src = frame
                        .channels_ref(colorspace, false)
                        .iter()
                        .map(|c| c.reinterpret_as::<$type>())
                        .collect::<Result<Vec<&[$type]>, _>>()?;

                    Image::par_process_frame_regions::<$type, _>(
                        &mut dest,
                        self.width,
                        self.height,
                        colorspace,
                        false,
                        |region| {
                            for (c, out_strip) in region.channels.iter_mut().enumerate() {
                                crop::<$type>(
                                    src[c],
                                    old_width,
                                    out_strip,
                                    self.width,
                                    region.height,
                                    self.x,
                                    self.y + region.y_offset
                                );
                            }
                        }
                    )?;
                }};
            }

            // since crop is just bytewise copies, the sample type only needs the
            // right size
            match depth {
                BitType::U8 => crop_frame!(u8),
                BitType::U16 => crop_frame!(u16),
                BitType::F32 => crop_frame!(f32),
                d => return Err(ImageErrors::ImageOperationNotImplemented(self.name(), d))
            }

            for (old, new) in frame
                .channels_mut(colorspace, false)
                .iter_mut()
                .zip(dest.channels_mut(colorspace, false))
            {
                core::mem::swap(old, new);
            }
        }

        // safety: We just changed size of array
        image.set_dimensions(self.width, self.height);

        Ok(())
    }
    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

/// Crop an image channel
///
/// # Arguments
///
/// * `in_image`:   Input image/image channel
/// * `in_width`:   Input width
/// * `out_image`:  Output image/image channel
/// * `out_width`:  Output width
/// * `out_height`: Output height
/// * `x`:  x offset from start(width)
/// * `y`:  y offset from start (height)
///
/// returns: Nothing.
///
/// `out_image` will contain cropped image
///
/// # Notes
/// - If you are cropping an interleaved image using raw bytes,
///   `in_width` is (width*components)
///
/// - If `out_image` is smaller than expected, bottom output will be truncated
///
/// - If `out_width` > `in_width` , does not copy, image will be black. This helps avoid an out of bounds
///   read->panic
pub fn crop<T: Copy>(
    in_image: &[T], in_width: usize, out_image: &mut [T], out_width: usize, out_height: usize,
    x: usize, y: usize
) {
    if in_width == 0 || out_width == 0 {
        // these generate panic paths for chunks_exact so just eliminate them
        return;
    }

    for (single_in_width, single_out_width) in in_image
        .chunks_exact(in_width)
        .skip(y)
        .take(out_height)
        .zip(out_image.chunks_exact_mut(out_width))
    {
        if let Some(v) = single_in_width.get(x..x + out_width) {
            single_out_width.copy_from_slice(v);
        }
    }
}

#[cfg(feature = "benchmarks")]
#[cfg(test)]
mod benchmarks {
    extern crate test;

    use crate::crop::crop;

    #[bench]
    fn crop_bench(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;
        let dimensions = width * height;

        let c1 = vec![0_u16; dimensions];
        let mut c2 = vec![0_u16; dimensions / 4];

        b.iter(|| {
            crop(&c1, width, &mut c2, width / 2, height / 2, 0, 0);
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use zune_core::colorspace::ColorSpace;
    use zune_image::image::Image;
    use zune_image::traits::OperationsTrait;

    use super::Crop;

    #[test]
    fn rejects_empty_and_out_of_bounds_crops() {
        let mut img = Image::fill(7_u8, ColorSpace::RGB, 10, 8);
        assert!(Crop::new(0, 4, 0, 0).execute(&mut img).is_err());
        assert!(Crop::new(4, 0, 0, 0).execute(&mut img).is_err());
        assert!(Crop::new(5, 5, 6, 0).execute(&mut img).is_err());
        assert!(Crop::new(5, 5, usize::MAX, 0).execute(&mut img).is_err());
        assert_eq!(img.dimensions(), (10, 8));
    }

    #[test]
    fn crops_to_the_requested_rectangle() {
        let mut img = Image::from_fn::<u8, _>(10, 8, ColorSpace::Luma, |y, x, p| {
            p[0] = (y * 10 + x) as u8;
        });
        Crop::new(3, 2, 4, 5).execute(&mut img).unwrap();
        assert_eq!(img.dimensions(), (3, 2));
        assert_eq!(img.flatten_to_u8()[0], vec![54, 55, 56, 64, 65, 66]);
    }
}
