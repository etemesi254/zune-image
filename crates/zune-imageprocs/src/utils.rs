/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
use crate::prelude::*;
#[cfg(not(feature = "std"))]
use spin::Mutex;
#[cfg(feature = "std")]
use std::sync::Mutex;
use zune_core::colorspace::ColorSpace;
use zune_image::channel::Channel;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;

/// The position of the source image on the destination
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gravity {
    /// Place the image so that it seems like it's from the
    /// center of the canvas
    Center,
    /// Place the image so that it is from the top end of the canvas
    TopLeft,
    /// Place the src image so that it appears from the right of the canvas
    TopRight,
    /// Place the image so that it appears from the bottom left of the canvas
    BottomLeft,
    /// Place the image so that it appears from the bottom right of the canvas
    BottomRight,
    /// Place the image in the middle of the top edge of the canvas
    Top,
    /// Place the image in the middle of the left edge of the canvas
    Left,
    /// Place the image in the middle of the right edge of the canvas
    Right,
    /// Place the image in the middle of the bottom edge of the canvas
    Bottom,
}

pub fn calculate_gravity(src_image: &Image, dst_image: &Image, gravity: Gravity) -> (usize, usize) {
    let (src_width, src_height) = src_image.dimensions();
    let (dst_width, dst_height) = dst_image.dimensions();

    return match gravity {
        Gravity::Center => {
            let dst_center_x = dst_width / 2;
            let dst_center_y = dst_height / 2;

            let src_center_x = src_width / 2;
            let src_center_y = src_height / 2;

            let orig_y = dst_center_y.saturating_sub(src_center_y);
            let orig_x = dst_center_x.saturating_sub(src_center_x);

            (orig_x, orig_y)
        }
        Gravity::TopLeft => (0, 0),
        Gravity::TopRight => (dst_width.saturating_sub(src_width), 0),
        Gravity::BottomLeft => (0, dst_height.saturating_sub(src_height)),
        Gravity::BottomRight => (
            dst_width.saturating_sub(src_width),
            dst_height.saturating_sub(src_height),
        ),
        Gravity::Top => (dst_width.saturating_sub(src_width) / 2, 0),
        Gravity::Bottom => (
            dst_width.saturating_sub(src_width) / 2,
            dst_height.saturating_sub(src_height),
        ),
        Gravity::Left => (0, dst_height.saturating_sub(src_height) / 2),
        Gravity::Right => (
            dst_width.saturating_sub(src_width),
            dst_height.saturating_sub(src_height) / 2,
        ),
    };
}
/// Run `function` on each channel, one after another
///
/// For operations that work on whole channels and do not fit the strips of
/// zune-image's region helpers; those helpers are where the threads are.
pub fn execute_on<T: Fn(&mut Channel) -> Result<(), ImageErrors>>(
    function: T, image: &mut Image, ignore_alpha: bool,
) -> Result<(), ImageErrors> {
    for channel in image.channels_mut(ignore_alpha) {
        function(channel)?;
    }
    Ok(())
}

/// A mutable array impl that matches core::slice::as_mut_array but can be used on
/// lower msrv ( the core was stabilized in 1.93 and the crate msrv is 1.78)
pub(crate) fn as_mut_array<T: Copy, const N: usize>(array: &mut [T]) -> Option<&mut [T; N]> {
    array.try_into().ok()
}
/// Map a normalized RGBA color to a value per channel of an image in `colorspace`.
///
/// Grayscale images get the color's Rec. 709 luminance, and images without an
/// alpha channel ignore the alpha component. Only RGB and grayscale layouts are
/// supported.
pub(crate) fn rgba_to_channels(
    colorspace: ColorSpace, rgba: [f32; 4],
) -> Result<Vec<f32>, ImageErrors> {
    let [r, g, b, a] = rgba.map(|x| x.clamp(0.0, 1.0));
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    Ok(match colorspace {
        ColorSpace::RGB => vec![r, g, b],
        ColorSpace::RGBA => vec![r, g, b, a],
        ColorSpace::BGR => vec![b, g, r],
        ColorSpace::BGRA => vec![b, g, r, a],
        ColorSpace::ARGB => vec![a, r, g, b],
        ColorSpace::Luma => vec![luma],
        ColorSpace::LumaA => vec![luma, a],
        _ => return Err(ImageErrors::GenericString(format!(
            "Filling with a color is not supported for {colorspace:?} images, convert to RGB first"
        ))),
    })
}

/// The positions of red, green and blue in `colorspace`, gray three times for gray
/// images. `None` for colorspaces without them.
pub(crate) fn rgb_positions(colorspace: ColorSpace) -> Option<[usize; 3]> {
    match colorspace {
        ColorSpace::Luma | ColorSpace::LumaA => Some([0; 3]),
        ColorSpace::RGB | ColorSpace::RGBA => Some([0, 1, 2]),
        ColorSpace::BGR | ColorSpace::BGRA => Some([2, 1, 0]),
        ColorSpace::ARGB => Some([1, 2, 3]),
        _ => None,
    }
}

/// The colorspaces [`rgb_positions`] knows
pub(crate) const RGB_COLORSPACES: &[ColorSpace] = &[
    ColorSpace::Luma,
    ColorSpace::LumaA,
    ColorSpace::RGB,
    ColorSpace::RGBA,
    ColorSpace::BGR,
    ColorSpace::BGRA,
    ColorSpace::ARGB,
];

/// Brightness as Rec. 709 luma of the values as they are
#[inline]
pub(crate) fn luma(r: f32, g: f32, b: f32) -> f32 {
    0.212_656 * r + 0.715_158 * g + 0.072_186 * b
}

/// What the region helpers of [`Image`] take as samples: `u8`, `u16` and `f32`
pub(crate) trait Sample:
    zune_image::traits::ZuneInts<Self>
    + Default
    + Copy
    + 'static
    + zune_image::channel::Pod
    + Send
    + Sync
{
}

impl<T> Sample for T where
    T: zune_image::traits::ZuneInts<T>
        + Default
        + Copy
        + 'static
        + zune_image::channel::Pod
        + Send
        + Sync
{
}

/// A value that the strips of a region helper add to from several threads
pub(crate) struct Shared<T>(Mutex<T>);

impl<T> Shared<T> {
    pub(crate) fn new(value: T) -> Shared<T> {
        Shared(Mutex::new(value))
    }

    pub(crate) fn update(&self, f: impl FnOnce(&mut T)) {
        #[cfg(feature = "std")]
        let mut guard = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        #[cfg(not(feature = "std"))]
        let mut guard = self.0.lock();
        f(&mut guard);
    }

    pub(crate) fn into_inner(self) -> T {
        #[cfg(feature = "std")]
        return self
            .0
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        #[cfg(not(feature = "std"))]
        return self.0.into_inner();
    }
}
