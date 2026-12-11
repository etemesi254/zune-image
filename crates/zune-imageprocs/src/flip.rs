/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Flip filter: Flip an image by reflecting pixels around the x-axis.
//!
use zune_core::bit_depth::BitType;
use zune_image::planar_regions::PlanarRegionMut;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;


/// The direction in which to flip the image.
#[derive(Copy, Clone, Debug)]
pub enum FlipDirection {
    /// Creates a horizontal mirror image by reflecting the pixels around the central vertical (Y) axis.
    ///
    /// ```text
    /// Old Image      New Image
    /// ┌─────────┐   ┌─────────┐
    /// │ a b c d │   │ d c b a │
    /// │ e f g h │   │ h g f e │
    /// └─────────┘   └─────────┘
    /// ```
    Horizontal,

    /// Creates a vertical mirror image by reflecting the pixels around the central horizontal (X) axis.
    ///
    /// ```text
    /// Old Image      New Image
    /// ┌─────────┐   ┌─────────┐
    /// │ a b c d │   │ e f g h │
    /// │ e f g h │   │ a b c d │
    /// └─────────┘   └─────────┘
    /// ```
    Vertical,

    /// Rotates the image by 180 degrees.
    ///
    /// This is equivalent to applying both a Horizontal and Vertical flip
    /// (reflecting across the origin).
    ///
    /// ```text
    /// Old Image      New Image
    /// ┌─────────┐   ┌─────────┐
    /// │ a b c d │   │ h g f e │
    /// │ e f g h │   │ d c b a │
    /// └─────────┘   └─────────┘
    /// ```
    Rotate180,
}

/// Flips or rotates an image geometrically.
pub struct Flip {
    flip_direction: FlipDirection
}


impl Flip {
    /// Create a new flip operation
    #[must_use]
    pub fn new(flip_direction: FlipDirection) -> Flip {
        Self { flip_direction }
    }
}

impl OperationsTrait for Flip {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // moves whole pixels, so every channel must change together
        zune_image::traits::ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Flip"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let depth = image.depth().bit_type();
        let width = image.dimensions().0;

        if matches!(self.flip_direction, FlipDirection::Horizontal) {
            // each row is reversed on its own, so the strips of the region helper
            // can be processed in parallel, in place
            match depth {
                BitType::U8 => image.par_process_regions::<u8, _>(false, flop_region)?,
                BitType::U16 => image.par_process_regions::<u16, _>(false, flop_region)?,
                BitType::F32 => image.par_process_regions::<f32, _>(false, flop_region)?,
                d => return Err(ImageErrors::ImageOperationNotImplemented(self.name(), d)),
            }
            return Ok(());
        }

        // vertical flips and 180 degree rotations swap rows from both ends of the
        // image, which strips cannot do in place, so they run on one thread
        for channel in image.channels_mut(false) {
            match (self.flip_direction, depth) {
                (FlipDirection::Vertical, BitType::U8) => {
                    vertical_flip(channel.reinterpret_as_mut::<u8>()?, width);
                }
                (FlipDirection::Vertical, BitType::U16) => {
                    vertical_flip(channel.reinterpret_as_mut::<u16>()?, width);
                }
                (FlipDirection::Vertical, BitType::F32) => {
                    vertical_flip(channel.reinterpret_as_mut::<f32>()?, width);
                }
                (_, BitType::U8) => flip(channel.reinterpret_as_mut::<u8>()?),
                (_, BitType::U16) => flip(channel.reinterpret_as_mut::<u16>()?),
                (_, BitType::F32) => flip(channel.reinterpret_as_mut::<f32>()?),
                (_, d) => return Err(ImageErrors::ImageOperationNotImplemented(self.name(), d)),
            }
        }
        Ok(())
    }
    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

/// Flip an image
///
/// ```text
///
///old image     new image
/// ┌─────────┐   ┌──────────┐
/// │a b c d e│   │j i h g f │
/// │f g h i j│   │e d c b a │
/// └─────────┘   └──────────┘
/// ```
pub fn flip<T: Copy>(in_out_image: &mut [T]) {
    in_out_image.reverse();
}

/// Flip an image on the vertical axis
///
///
/// ```text
///
///old image     new image
/// ┌─────────┐   ┌──────────┐
/// │a b c d e│   │f g h i j │
/// │f g h i j│   │a b c d e │
/// └─────────┘   └──────────┘
/// ```
///
pub fn vertical_flip<T: Copy>(channel: &mut [T], width: usize) {
    let len = channel.len();
    let (top, bottom) = channel.split_at_mut(len / 2);

    for (t, b) in top
        .chunks_exact_mut(width)
        .zip(bottom.rchunks_exact_mut(width))
    {
        // This swaps the chunks in-place, perfectly safely, with zero allocations.
        t.swap_with_slice(b);
    }
}

/// [`flop`] every channel of a strip
fn flop_region<T: Copy>(region: &mut PlanarRegionMut<'_, T>) {
    for channel in region.channels.iter_mut() {
        flop(channel, region.width);
    }
}

/// Flop an image
///
///```text
///old image     new image
///┌─────────┐   ┌──────────┐
///│a b c d e│   │e d b c a │
///│f g h i j│   │j i h g f │
///└─────────┘   └──────────┘
///```
///
pub fn flop<T: Copy>(in_out_image: &mut [T], width: usize) {
    assert_eq!(
        in_out_image.len() % width,
        0,
        "Width does not evenly divide image"
    );

    for width_chunks in in_out_image.chunks_exact_mut(width) {
        // Reverses just this specific row in place
        width_chunks.reverse();
    }
}
#[cfg(feature = "benchmarks")]
#[cfg(test)]
mod benchmarks {
    extern crate test;

    use crate::flip::flip;

    #[bench]
    fn flip_scalar(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;
        let dimensions = width * height;

        let mut c1 = vec![0_u16; dimensions];

        b.iter(|| {
            flip(&mut c1);
        });
    }
}
