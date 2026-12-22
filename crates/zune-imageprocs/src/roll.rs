/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Move an image and wrap it around

use zune_core::bit_depth::BitType;
use zune_image::channel_mask::ChannelMask;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::{ChannelMaskSupport, OperationColorValues, OperationsTrait};

use crate::macro_utils::for_depth;

/// Move the image `x` pixels to the right and `y` down. What moves out on one side comes
/// back on the other. Negative values move left and up.
///
/// # Example
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::roll::Roll;
///
/// let mut image = Image::from_u8(&[1, 2, 3], 3, 1, ColorSpace::Luma);
/// Roll::new(1, 0).execute(&mut image).unwrap();
/// assert_eq!(image.channels_ref(false)[0].reinterpret_as::<u8>().unwrap(), [3, 1, 2]);
/// ```
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-roll +x+y`.
#[derive(Copy, Clone, Debug)]
pub struct Roll {
    x: i64,
    y: i64,
}

impl Roll {
    /// Move by `x` and `y`
    #[must_use]
    pub fn new(x: i64, y: i64) -> Roll {
        Roll { x, y }
    }
}

impl OperationsTrait for Roll {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        // moves whole pixels
        ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Roll"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (columns, rows) = image.dimensions();
        if columns == 0 || rows == 0 {
            return Ok(());
        }
        let wrap = |offset: i64, size: usize| {
            let size = i64::try_from(size).unwrap_or(i64::MAX);
            offset.rem_euclid(size) as usize
        };
        let (x, y) = (wrap(self.x, columns), wrap(self.y, rows));
        // whole pixels move, so every channel does
        let mask = image.set_channel_mask(ChannelMask::ALL);
        let result = (|| -> Result<(), ImageErrors> {
            for_depth!(image.depth().bit_type(), self.name(), T => {
                if x != 0 {
                    // along each row, strips of rows in parallel
                    image.par_process_regions::<T, _>(false, |region| {
                        for channel in region.channels.iter_mut() {
                            channel.chunks_exact_mut(columns).for_each(|row| row.rotate_right(x));
                        }
                    })?;
                }
                if y != 0 {
                    // whole rows, in place
                    for channel in image.channels_mut(false) {
                        channel.reinterpret_as_mut::<T>()?.rotate_right(y * columns);
                    }
                }
            });
            Ok(())
        })();
        image.set_channel_mask(mask);
        result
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
    fn wraps_around() {
        let rolled = |x, y| {
            let mut image = Image::from_u8(&(0..12).collect::<Vec<u8>>(), 4, 3, ColorSpace::Luma);
            Roll::new(x, y).execute(&mut image).unwrap();
            image.channels_ref(false)[0]
                .reinterpret_as::<u8>()
                .unwrap()
                .to_vec()
        };
        assert_eq!(rolled(1, 1), [11, 8, 9, 10, 3, 0, 1, 2, 7, 4, 5, 6]);
        assert_eq!(rolled(-1, 0), [1, 2, 3, 0, 5, 6, 7, 4, 9, 10, 11, 8]);
        assert_eq!(rolled(4, -3), (0..12).collect::<Vec<u8>>());
        assert_eq!(rolled(i64::MIN, 0), rolled(0, 0));
    }
}
