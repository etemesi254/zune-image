/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
use crate::prelude::*;
use zune_core::colorspace::ColorSpace;
use zune_image::channel::Channel;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;

/// Prefetch data at offset position
///
/// This uses prefetch intrinsics for a specific
/// platform to hint the CPU  that the data at that position
/// will be needed at a later time.
///
/// # Platform specific behaviour
/// - On x86, we use `_MM_HINT_T0` which prefetches to all levels of cache
///   hence it may cause cache pollution
///
/// # Arguments
///  - data: A long slice with some data not in the cache
///  - position: The position of data we expect to fetch that we think
///    is not in the cache.
#[inline(always)]
#[allow(dead_code, unused_variables)]
pub fn z_prefetch<T>(data: &[T], position: usize) {
    #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
    {
        #[cfg(all(target_arch = "x86", target_feature = "sse2"))]
        use core::arch::x86::*;
        #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
        use core::arch::x86_64::*;
        unsafe {
            // we don't need to worry for this failing
            let ptr_position = data.as_ptr().add(position).cast::<i8>();

            _mm_prefetch::<_MM_HINT_T0>(ptr_position);
        }
    }
}

/// The position of the source image on the destination
#[derive(Copy, Clone, Debug)]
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
    };
}
/// A simple helper function to execute on threads
pub fn execute_on<T: Fn(&mut Channel) -> Result<(), ImageErrors> + Send + Sync>(
    function: T, image: &mut Image, ignore_alpha: bool,
) -> Result<(), ImageErrors> {
    #[cfg(feature = "threads")]
    {
        std::thread::scope(|s| {
            let mut t_results = vec![];
            for channel in image.channels_mut(ignore_alpha) {
                let result = s.spawn(|| function(channel));
                t_results.push(result);
            }

            t_results
                .into_iter()
                .map(|x| x.join().unwrap())
                .collect::<Result<Vec<()>, ImageErrors>>()
        })?;

        Ok(())
    }
    #[cfg(not(feature = "threads"))]
    {
        for channel in image.channels_mut(ignore_alpha) {
            function(channel)?;
        }
        Ok(())
    }
}

/// A mutable array impl that matches core::slice::as_mut_array but can be used on
/// lower msrv ( the core was stabilized in 1.93 and the crate msrv is 1.78)
pub(crate) fn as_mut_array<T: Copy, const N: usize>(array: &mut [T]) -> Option<&mut [T; N]> {
    if array.len() == N {
        let ptr = array.as_mut_ptr().cast();
        // SAFETY: The underlying array of a slice can be reinterpreted as an actual array `[T; N]` if `N` is not greater than the slice's length.
        let me = unsafe { &mut *ptr };
        Some(me)
    } else {
        None
    }
}
/// Map a normalized RGBA color to a value per channel of an image in `colorspace`.
///
/// Grayscale images get the color's Rec. 709 luminance, and images without an
/// alpha channel ignore the alpha component. Only RGB and grayscale layouts are
/// supported.
pub(crate) fn rgba_to_channels(colorspace: ColorSpace, rgba: [f32; 4]) -> Result<Vec<f32>, ImageErrors> {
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
        _ => {
            return Err(ImageErrors::GenericString(format!(
                "Filling with a color is not supported for {colorspace:?} images, convert to RGB first"
            )))
        }
    })
}
