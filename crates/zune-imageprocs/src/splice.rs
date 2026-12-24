/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Insert or remove rows and columns

use zune_core::bit_depth::BitType;
use zune_image::channel::Channel;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::{ChannelMaskSupport, OperationColorValues, OperationsTrait};

use crate::macro_utils::for_depth;
use crate::prelude::*;
use crate::traits::NumOps;
use crate::utils::rgba_to_channels;

/// Insert a cross into every channel, or take one out: `width` columns from `x` and
/// `height` rows from `y`. Inserted pixels get the value of `fill` for their channel.
/// Rows are copied whole, into a channel of the new size.
fn cross(
    image: &mut Image, (x, y): (usize, usize), (width, height): (usize, usize),
    insert: Option<&[f32]>,
) -> Result<(), ImageErrors> {
    let (columns, rows) = image.dimensions();
    let too_large = || ImageErrors::GenericStr("the image would be too large");
    let (out_columns, out_rows) = if insert.is_some() {
        (
            columns.checked_add(width).ok_or_else(too_large)?,
            rows.checked_add(height).ok_or_else(too_large)?,
        )
    } else {
        (columns - width, rows - height)
    };
    let depth = image.depth().bit_type();
    let colorspace = image.colorspace();
    // a size that can't be had is an error, not an abort
    let bytes = out_columns
        .checked_mul(out_rows)
        .and_then(|n| n.checked_mul(image.depth().size_of()))
        .ok_or_else(too_large)?;
    Vec::<u8>::new()
        .try_reserve_exact(bytes)
        .map_err(|_| too_large())?;

    let max = match depth {
        BitType::U8 => 255.0,
        BitType::U16 => 65535.0,
        _ => 1.0,
    };
    for frame in image.frames_mut() {
        for (c, channel) in frame.channels_mut(colorspace, false).iter_mut().enumerate() {
            for_depth!(depth, "Splice", T => {
                let src = channel.reinterpret_as::<T>()?;
                let mut out = Channel::new_with_length::<T>(bytes);
                let lines = out.reinterpret_as_mut::<T>()?.chunks_exact_mut(out_columns.max(1));
                if let Some(fill) = insert {
                    let fill = T::from_f32(fill[c] * max);
                    for (out_y, line) in lines.enumerate() {
                        let source = if out_y < y {
                            Some(out_y)
                        } else if out_y < y + height {
                            None
                        } else {
                            Some(out_y - height)
                        };
                        match source {
                            Some(sy) => {
                                let row = &src[sy * columns..][..columns];
                                line[..x].copy_from_slice(&row[..x]);
                                line[x..x + width].fill(fill);
                                line[x + width..].copy_from_slice(&row[x..]);
                            }
                            None => line.fill(fill),
                        }
                    }
                } else {
                    let kept = (0..rows).filter(|r| !(y..y + height).contains(r));
                    for (line, sy) in lines.zip(kept) {
                        let row = &src[sy * columns..][..columns];
                        line[..x].copy_from_slice(&row[..x]);
                        line[x..].copy_from_slice(&row[x + width..]);
                    }
                }
                *channel = out;
            });
        }
    }
    image.set_dimensions(out_columns, out_rows);
    Ok(())
}

/// Insert `width` columns at `x` and `height` rows at `y`, filled with a color
///
/// The image becomes `width` wider and `height` higher. `x` and `y` are where the new
/// columns and rows start, they are limited to the image's size.
///
/// # Example
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::splice::Splice;
///
/// let mut image = Image::from_u8(&[1, 2], 2, 1, ColorSpace::Luma);
/// Splice::new(1, 0, 1, 0).execute(&mut image).unwrap();
/// assert_eq!(image.channels_ref(false)[0].reinterpret_as::<u8>().unwrap(), [1, 255, 2]);
/// ```
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-splice widthxheight+x+y` with `-background color`,
/// without `-gravity`.
#[derive(Copy, Clone, Debug)]
pub struct Splice {
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    color: [f32; 4],
}

impl Splice {
    /// Insert white columns and rows
    #[must_use]
    pub fn new(width: usize, height: usize, x: usize, y: usize) -> Splice {
        Splice {
            width,
            height,
            x,
            y,
            color: [1.0; 4],
        }
    }

    /// Fill with `color`: red, green, blue and alpha from 0 to 1. Alpha is ignored for
    /// images without it, and gray images get the color's brightness.
    #[must_use]
    pub fn with_color(mut self, color: [f32; 4]) -> Splice {
        self.color = color;
        self
    }
}

impl OperationsTrait for Splice {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Splice"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (columns, rows) = image.dimensions();
        let fill = rgba_to_channels(image.colorspace(), self.color)?;
        let at = (self.x.min(columns), self.y.min(rows));
        cross(image, at, (self.width, self.height), Some(&fill))
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Any
    }
}

/// Remove `width` columns starting at `x` and `height` rows starting at `y`
///
/// What would be outside the image is not removed.
///
/// # Errors
/// If nothing would be left, or `x` or `y` are past the image
///
/// # Example
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::splice::Chop;
///
/// let mut image = Image::from_u8(&[1, 2, 3], 3, 1, ColorSpace::Luma);
/// Chop::new(1, 0, 1, 0).execute(&mut image).unwrap();
/// assert_eq!(image.channels_ref(false)[0].reinterpret_as::<u8>().unwrap(), [1, 3]);
/// ```
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-chop widthxheight+x+y` without `-gravity`. ImageMagick
/// warns and leaves the image as it is where this returns an error.
#[derive(Copy, Clone, Debug)]
pub struct Chop {
    width: usize,
    height: usize,
    x: usize,
    y: usize,
}

impl Chop {
    /// Remove a `width` x `height` cross at `x`, `y`
    #[must_use]
    pub fn new(width: usize, height: usize, x: usize, y: usize) -> Chop {
        Chop {
            width,
            height,
            x,
            y,
        }
    }
}

impl OperationsTrait for Chop {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Chop"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (columns, rows) = image.dimensions();
        if self.x > columns || self.y > rows {
            return Err(ImageErrors::GenericStr(
                "the area to chop is outside the image",
            ));
        }
        let (w, h) = (
            self.width.min(columns - self.x),
            self.height.min(rows - self.y),
        );
        if w >= columns || h >= rows {
            return Err(ImageErrors::GenericStr(
                "chopping would leave nothing of the image",
            ));
        }
        cross(image, (self.x, self.y), (w, h), None)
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

    fn grid() -> Image {
        Image::from_u8(&(0..12).collect::<Vec<u8>>(), 4, 3, ColorSpace::Luma)
    }

    fn values(image: &Image) -> Vec<u8> {
        image.channels_ref(false)[0]
            .reinterpret_as::<u8>()
            .unwrap()
            .to_vec()
    }

    fn values16(image: &Image) -> Vec<u16> {
        image.channels_ref(false)[0]
            .reinterpret_as::<u16>()
            .unwrap()
            .to_vec()
    }

    #[test]
    fn splices() {
        let mut image = grid();
        Splice::new(1, 1, 1, 1)
            .with_color([0.0, 0.0, 0.0, 1.0])
            .execute(&mut image)
            .unwrap();
        assert_eq!(image.dimensions(), (5, 4));
        assert_eq!(
            values(&image),
            [0, 0, 1, 2, 3, 0, 0, 0, 0, 0, 4, 0, 5, 6, 7, 8, 0, 9, 10, 11]
        );
        // at the end
        let mut image = grid();
        Splice::new(1, 0, 99, 0).execute(&mut image).unwrap();
        assert_eq!(values(&image)[..5], [0, 1, 2, 3, 255]);
        // in color
        let mut image = Image::fill(0_u8, ColorSpace::RGBA, 2, 2);
        Splice::new(1, 0, 0, 0)
            .with_color([1.0, 0.5, 0.0, 0.0])
            .execute(&mut image)
            .unwrap();
        let px: Vec<u8> = image
            .channels_ref(false)
            .iter()
            .map(|c| c.reinterpret_as::<u8>().unwrap()[0])
            .collect();
        assert_eq!(px, [255, 128, 0, 0]);
    }

    #[test]
    fn chops() {
        let mut image = grid();
        Chop::new(2, 1, 1, 1).execute(&mut image).unwrap();
        assert_eq!(
            (image.dimensions(), values(&image)),
            ((2, 2), vec![0, 3, 8, 11])
        );
        // only what is inside the image
        let mut image = grid();
        Chop::new(9, 0, 3, 0).execute(&mut image).unwrap();
        assert_eq!(image.dimensions(), (3, 3));
        for (w, h, x, y) in [(4, 0, 0, 0), (0, 3, 0, 0), (1, 1, 5, 0)] {
            assert!(Chop::new(w, h, x, y).execute(&mut grid()).is_err());
        }
    }

    #[test]
    fn chops_and_splices_16_bit() {
        // the same values as `grid()`
        let pixels: Vec<u16> = (0..12).collect();
        let mut image = Image::from_u16(&pixels, 4, 3, ColorSpace::Luma);
        Chop::new(2, 1, 1, 1).execute(&mut image).unwrap();
        assert_eq!(
            (image.dimensions(), values16(&image)),
            ((2, 2), vec![0, 3, 8, 11])
        );

        let mut image = Image::from_u16(&pixels, 4, 3, ColorSpace::Luma);
        Splice::new(1, 1, 1, 1)
            .with_color([0.0, 0.0, 0.0, 1.0])
            .execute(&mut image)
            .unwrap();
        assert_eq!(image.dimensions(), (5, 4));
        assert_eq!(
            values16(&image),
            [0, 0, 1, 2, 3, 0, 0, 0, 0, 0, 4, 0, 5, 6, 7, 8, 0, 9, 10, 11]
        );
    }
}
