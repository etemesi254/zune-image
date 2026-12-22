/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Speckle removal with Crimmins' hull algorithm

use zune_core::bit_depth::BitType;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::planar_regions::PlanarRegionOut;
use zune_image::traits::{ChannelMaskSupport, OperationColorValues, OperationsTrait};

use crate::macro_utils::for_depth;
use crate::prelude::*;
use crate::utils::Sample;

/// Reduce speckle noise while keeping edges
///
/// Single pixels that are lighter or darker than their neighbours are moved towards them,
/// one 8 bit level per step, in four directions. Outside the image is black, so the edges
/// get a little darker. Each channel is changed on its own.
///
/// # Alpha
/// Alpha is only changed if the channel mask names it.
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-despeckle`.
#[derive(Copy, Clone, Debug, Default)]
pub struct Despeckle;

impl Despeckle {
    /// Despeckle every selected channel
    #[must_use]
    pub fn new() -> Despeckle {
        Despeckle
    }
}

/// The directions of the hulls
const DIRECTIONS: [(isize, isize); 4] = [(0, 1), (1, 0), (1, 1), (-1, 1)];

/// Arithmetic on samples without losing range: `i32` for integers, `f32` for floats
trait Wide: Sample {
    type W: Copy
        + PartialOrd
        + core::ops::Add<Output = Self::W>
        + core::ops::Sub<Output = Self::W>
        + core::ops::Mul<Output = Self::W>
        + Send
        + Sync;
    /// One 8 bit level
    const STEP: Self::W;
    const ZERO: Self::W;
    fn wide(self) -> Self::W;
    fn narrow(value: Self::W) -> Self;
}

impl Wide for u8 {
    type W = i32;
    const STEP: i32 = 1;
    const ZERO: i32 = 0;
    fn wide(self) -> i32 {
        i32::from(self)
    }
    fn narrow(value: i32) -> u8 {
        // a step only moves towards a neighbour, so it stays in range
        value as u8
    }
}

impl Wide for u16 {
    type W = i32;
    const STEP: i32 = 257;
    const ZERO: i32 = 0;
    fn wide(self) -> i32 {
        i32::from(self)
    }
    fn narrow(value: i32) -> u16 {
        value as u16
    }
}

impl Wide for f32 {
    type W = f32;
    const STEP: f32 = 1.0 / 255.0;
    const ZERO: f32 = 0.0;
    fn wide(self) -> f32 {
        self
    }
    fn narrow(value: f32) -> f32 {
        value
    }
}

/// The row `dy` rows from `y`, `None` outside the image
#[inline]
fn row<T>(src: &[T], width: usize, height: usize, y: usize, dy: isize) -> Option<&[T]> {
    let y = y.checked_add_signed(dy).filter(|&y| y < height)?;
    Some(&src[y * width..][..width])
}

/// The new value of one sample, see [`hull_half`]
#[inline(always)]
fn hull_sample<T: Wide>(value: T, forward: T::W, backward: T::W, lighter: bool, second: bool) -> T {
    let v = value.wide();
    let twice = T::STEP + T::STEP;
    // differences in the direction of the hull
    let (forward, backward) =
        if lighter { (forward - v, backward - v) } else { (v - forward, v - backward) };
    let moved = if second { forward > T::ZERO && backward >= twice } else { forward >= twice };
    let change = if moved { T::STEP } else { T::ZERO };
    T::narrow(if lighter { v + change } else { v - change })
}

/// One half of a hull step. The first half moves a value one 8 bit level towards its
/// neighbour at `d` if that differs by two levels. The second moves it if the neighbour
/// at `-d` differs by two levels and the one at `d` by any amount. Outside the image is
/// black.
// image sizes fit in an isize
#[allow(clippy::cast_possible_wrap)]
fn hull_half<T: Wide>(
    region: &mut PlanarRegionOut<'_, T>, (dx, dy): (isize, isize), lighter: bool, second: bool,
) {
    let width = region.width;
    let Some(first) = region.src_channels.first() else {
        return;
    };
    let height = first.len() / width.max(1);
    let zeros = vec![T::default(); width];
    // the columns whose neighbours at `dx` and `-dx` are outside the image
    let edge = dx.unsigned_abs().min(width);
    let len = width.saturating_sub(2 * edge);
    let start = |shift: isize| (edge as isize + shift) as usize;
    let near = |row: &[T], x: usize, dx: isize| {
        x.checked_add_signed(dx)
            .and_then(|x| row.get(x))
            .map_or(T::ZERO, |v| v.wide())
    };
    for (src, dest) in region
        .src_channels
        .iter()
        .zip(region.dest_channels.iter_mut())
    {
        for local in 0..region.height {
            let y = region.y_offset + local;
            let line = &src[y * width..][..width];
            let ahead = row(src, width, height, y, dy).unwrap_or(&zeros);
            let behind = row(src, width, height, y, -dy).unwrap_or(&zeros);
            let out = &mut dest[local * width..][..width];
            for x in (0..edge).chain(width.saturating_sub(edge).max(edge)..width) {
                out[x] = hull_sample(
                    line[x],
                    near(ahead, x, dx),
                    near(behind, x, -dx),
                    lighter,
                    second,
                );
            }
            // the rest without bounds checks, lined up so the loop can use SIMD
            let middle = out[edge..][..len].iter_mut().zip(&line[edge..][..len]);
            let neighbours = ahead[start(dx)..][..len]
                .iter()
                .zip(&behind[start(-dx)..][..len]);
            for ((o, &value), (&forward, &backward)) in middle.zip(neighbours) {
                *o = hull_sample(value, forward.wide(), backward.wide(), lighter, second);
            }
        }
    }
}

/// Crimmins' algorithm on the channels the mask selects: for each direction a lighter
/// and a darker hull, both ways, each in two halves. The halves go from `image` to
/// `other` and back, so `image` has the result.
fn despeckle<T: Wide>(image: &mut Image) -> Result<(), ImageErrors> {
    let mut other = image.clone();
    for (dx, dy) in DIRECTIONS {
        let hulls = [
            ((dx, dy), true),
            ((-dx, -dy), true),
            ((-dx, -dy), false),
            ((dx, dy), false),
        ];
        for (d, lighter) in hulls {
            image.par_process_regions_out_of_place::<T, _>(&mut other, true, |region| {
                hull_half(region, d, lighter, false);
            })?;
            other.par_process_regions_out_of_place::<T, _>(image, true, |region| {
                hull_half(region, d, lighter, true);
            })?;
        }
    }
    Ok(())
}

impl OperationsTrait for Despeckle {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Despeckle"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (columns, rows) = image.dimensions();
        if columns == 0 || rows == 0 {
            return Ok(());
        }
        for_depth!(image.depth().bit_type(), self.name(), T => despeckle::<T>(image)?);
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
    fn removes_a_speckle() {
        let mut pixels = vec![100_u8; 9 * 9];
        pixels[4 * 9 + 4] = 200;
        let mut image = Image::from_u8(&pixels, 9, 9, ColorSpace::Luma);
        Despeckle::new().execute(&mut image).unwrap();
        let out = image.channels_ref(false)[0]
            .reinterpret_as::<u8>()
            .unwrap()
            .to_vec();
        assert!(out[4 * 9 + 4] < 200, "{}", out[4 * 9 + 4]);
        // a flat area inside the image stays the same, the edges get darker
        assert_eq!(out[2 * 9 + 2], 100);
        assert!(out[0] < 100);
    }
}
