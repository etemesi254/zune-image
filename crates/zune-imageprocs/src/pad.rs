/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Methods used for duplicating pixels around the border
//!
//! This contains functions that make borders with specific types, such as constant values
//! or replicating values across the border
//!

use crate::prelude::*;
use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_image::channel::Channel;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;

use crate::utils::rgba_to_channels;


/// Padding method to use
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PadMethod {
    /// Create a border with a constant value
    Constant,
    /// Create a border that duplicates the current pixel
    /// at the original image border to the new border
    ///
    /// ```text
    ///  a,b,c
    ///  d,e,f
    /// ```
    /// Becomes
    /// ```text
    ///   a,b,c
    /// a a,b,c c
    /// d d,e,f f
    ///   d,e,f
    /// ```
    Replicate
}

/// Pad pixels creating a buffer around actual pixels
///
/// This is mainly useful for convolutions and anything that
/// has conditions for edge pixels
///
///```text
///    padded width ──────────────────────────────►
/// │ ┌─────────────────────────────────────┐
/// │ │                                     │
/// │ │          PADDING                    │
/// │ │                                     │
/// │ │   (x,y)     out width               │
/// │ │     ┌────────────────────┐          │
/// │ │   o │                    │          │
/// │ │   u │                    │          │
/// │ │   t │                    │          │
/// │ │     │   IMAGE            │          │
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
///
/// # Arguments
///  - pixels:Un-padded raw pixels
///  - width: Width of raw pixels
///  - height : Height of raw pixels
///  - pad_x: Number of columns to increase the width by.
///    The width is increased on both sides i.e left is padded by
///    pad_x and so is the right.
///  - pad_y: Number of rows to increase the height by
///  - method: Method to use for pad pixels.
///
/// # Returns:
///  - A vec containing padded pixels.
pub fn pad<T: Copy + Default>(
    pixels: &[T], width: usize, height: usize, pad_x: usize, pad_y: usize, method: PadMethod
) -> Vec<T> {
    pad_sides(
        pixels,
        width,
        height,
        (pad_x, pad_y, pad_x, pad_y),
        method,
        T::default()
    )
}

/// Pad pixels with a possibly different amount on each side.
///
/// # Arguments
///  - pixels: Un-padded raw pixels
///  - width: Width of raw pixels
///  - height: Height of raw pixels
///  - (left, top, right, bottom): Number of pixels to add on each side
///  - method: Method used to fill the new pixels
///  - fill: The value used for new pixels when `method` is [`PadMethod::Constant`].
///    Ignored for [`PadMethod::Replicate`]
///
/// # Returns
///  - A vec of `(width + left + right) * (height + top + bottom)` padded pixels.
pub fn pad_sides<T: Copy>(
    pixels: &[T], width: usize, height: usize, sides: (usize, usize, usize, usize),
    method: PadMethod, fill: T
) -> Vec<T> {
    let (left, top, right, bottom) = sides;
    let out_len = (width + left + right) * (height + top + bottom);
    let mut out_pixels = vec![fill; out_len];
    pad_sides_into(pixels, width, height, &mut out_pixels, sides, method);
    out_pixels
}

/// Copy `pixels` into `out_pixels`, padding each side as described by `sides`
/// (left, top, right, bottom).
///
/// `out_pixels` must be `(width + left + right) * (height + top + bottom)` long, and
/// should already contain the fill value when `method` is [`PadMethod::Constant`],
/// since this function only writes the image region for that method.
fn pad_sides_into<T: Copy>(
    pixels: &[T], width: usize, height: usize, out_pixels: &mut [T],
    sides: (usize, usize, usize, usize), method: PadMethod
) {
    let (left, top, _, _) = sides;
    let out_width = width + sides.0 + sides.2;

    if width == 0 || height == 0 || out_width == 0 {
        return;
    }
    let end = left + width;

    for (y, out_row) in out_pixels.chunks_exact_mut(out_width).enumerate() {
        let src_y = match method {
            PadMethod::Constant => {
                if y < top || y >= top + height {
                    continue;
                }
                y - top
            }
            PadMethod::Replicate => y.saturating_sub(top).min(height - 1)
        };
        let in_row = &pixels[src_y * width..(src_y + 1) * width];

        out_row[left..end].copy_from_slice(in_row);

        if let PadMethod::Replicate = method {
            out_row[..left].fill(in_row[0]);
            out_row[end..].fill(in_row[width - 1]);
        }
    }
}

/// Add a border around an image.
///
/// The border can either be a constant value ([`PadMethod::Constant`]) or a replication
/// of the pixels at the edge of the image ([`PadMethod::Replicate`]).
///
/// Each side can be padded by a different amount. For constant padding, the fill value
/// is normalized (`0.0` to `1.0`) and scaled to the image depth, and it is applied to every
/// channel, including alpha. So a fill of `0.0` gives a transparent border on images with
/// an alpha channel, and black on images without.
///
/// # Example
/// ```rust
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::pad::{Pad, PadMethod};
/// use zune_image::errors::ImageErrors;
///
/// let mut image = Image::fill(128_u8, ColorSpace::RGB, 100, 50);
/// // add 10 white pixels to the left and right, and 5 to the top and bottom
/// Pad::new(10, 5, PadMethod::Constant).with_fill(1.0).execute(&mut image)?;
/// assert_eq!(image.dimensions(), (120, 60));
/// # Ok::<(), ImageErrors>(())
/// ```
#[derive(Copy, Clone, Debug)]
pub struct Pad {
    left:   usize,
    top:    usize,
    right:  usize,
    bottom: usize,
    method: PadMethod,
    fill:   PadFill
}

/// The value new pixels get with [`PadMethod::Constant`]
#[derive(Copy, Clone, Debug)]
enum PadFill {
    /// The same normalized value for every channel
    Uniform(f32),
    /// A normalized RGBA color, mapped to the image colorspace
    Rgba([f32; 4])
}

impl Pad {
    /// Pad `pad_x` pixels to the left and right of the image and `pad_y` pixels
    /// to the top and bottom.
    #[must_use]
    pub fn new(pad_x: usize, pad_y: usize, method: PadMethod) -> Pad {
        Pad::new_sides(pad_x, pad_y, pad_x, pad_y, method)
    }
    /// Pad each side by a different amount.
    #[must_use]
    pub fn new_sides(
        left: usize, top: usize, right: usize, bottom: usize, method: PadMethod
    ) -> Pad {
        Pad {
            left,
            top,
            right,
            bottom,
            method,
            fill: PadFill::Uniform(0.0)
        }
    }
    /// Set the fill value used by [`PadMethod::Constant`].
    ///
    /// This is a normalized value between `0.0` and `1.0`, scaled to the image depth
    /// (e.g. `1.0` becomes 255 for 8-bit images). The default is `0.0`.
    #[must_use]
    pub fn with_fill(mut self, fill: f32) -> Pad {
        self.fill = PadFill::Uniform(fill);
        self
    }
    /// Set a color used by [`PadMethod::Constant`].
    ///
    /// The color is normalized RGBA (each component `0.0` to `1.0`). It is mapped to
    /// the image colorspace, so grayscale images get the color's luminance, and images
    /// without an alpha channel ignore the alpha component.
    ///
    /// Only RGB and grayscale colorspaces (with or without alpha, in any channel order)
    /// are supported, other colorspaces return an error when executed.
    #[must_use]
    pub fn with_fill_rgba(mut self, rgba: [f32; 4]) -> Pad {
        self.fill = PadFill::Rgba(rgba);
        self
    }

    /// The fill value for every channel of an image in `colorspace`
    fn channel_fills(&self, colorspace: ColorSpace) -> Result<Vec<f32>, ImageErrors> {
        match self.fill {
            PadFill::Uniform(v) => Ok(vec![v.clamp(0.0, 1.0); colorspace.num_components()]),
            PadFill::Rgba(c) => rgba_to_channels(colorspace, c)
        }
    }
}

impl OperationsTrait for Pad {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // changes the image size, so every channel must change together
        zune_image::traits::ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Pad"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (width, height) = image.dimensions();
        let sides = (self.left, self.top, self.right, self.bottom);

        let new_width = width
            .checked_add(self.left)
            .and_then(|x| x.checked_add(self.right))
            .ok_or(ImageErrors::GenericStr("Padded width overflows"))?;
        let new_height = height
            .checked_add(self.top)
            .and_then(|x| x.checked_add(self.bottom))
            .ok_or(ImageErrors::GenericStr("Padded height overflows"))?;
        let new_len = new_width
            .checked_mul(new_height)
            .ok_or(ImageErrors::GenericStr("Padded dimensions overflow"))?;

        let depth = image.depth().bit_type();
        let fills = self.channel_fills(image.colorspace())?;
        let n_components = fills.len();

        for (i, channel) in image.channels_mut(false).into_iter().enumerate() {
            let fill = fills[i % n_components];

            let new_channel = match depth {
                BitType::U8 => {
                    let mut out = Channel::from_elm(new_len, (fill * 255.0).round() as u8);
                    pad_sides_into::<u8>(
                        channel.reinterpret_as()?,
                        width,
                        height,
                        out.reinterpret_as_mut()?,
                        sides,
                        self.method
                    );
                    out
                }
                BitType::U16 => {
                    let mut out = Channel::from_elm(new_len, (fill * 65535.0).round() as u16);
                    pad_sides_into::<u16>(
                        channel.reinterpret_as()?,
                        width,
                        height,
                        out.reinterpret_as_mut()?,
                        sides,
                        self.method
                    );
                    out
                }
                BitType::F32 => {
                    let mut out = Channel::from_elm(new_len, fill);
                    pad_sides_into::<f32>(
                        channel.reinterpret_as()?,
                        width,
                        height,
                        out.reinterpret_as_mut()?,
                        sides,
                        self.method
                    );
                    out
                }
                d => return Err(ImageErrors::ImageOperationNotImplemented(self.name(), d))
            };
            *channel = new_channel;
        }

        image.set_dimensions(new_width, new_height);
        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use zune_core::colorspace::ColorSpace;
    use zune_image::image::Image;
    use zune_image::traits::OperationsTrait;

    use crate::pad::{pad, pad_sides, Pad, PadMethod};

    #[test]
    fn pad_constant_sides() {
        // 2x2 image
        let px = [1_u8, 2, 3, 4];
        let out = pad_sides(&px, 2, 2, (1, 0, 2, 1), PadMethod::Constant, 9);
        #[rustfmt::skip]
        let expected = [
            9, 1, 2, 9, 9,
            9, 3, 4, 9, 9,
            9, 9, 9, 9, 9
        ];
        assert_eq!(out, expected);
    }

    #[test]
    fn pad_replicate_sides() {
        let px = [1_u8, 2, 3, 4];
        let out = pad_sides(&px, 2, 2, (1, 1, 0, 1), PadMethod::Replicate, 0);
        #[rustfmt::skip]
        let expected = [
            1, 1, 2,
            1, 1, 2,
            3, 3, 4,
            3, 3, 4
        ];
        assert_eq!(out, expected);
    }

    #[test]
    fn pad_symmetric_matches_sides() {
        let px: Vec<u8> = (0..30).collect();
        for method in [PadMethod::Constant, PadMethod::Replicate] {
            assert_eq!(
                pad(&px, 6, 5, 3, 2, method),
                pad_sides(&px, 6, 5, (3, 2, 3, 2), method, 0)
            );
        }
    }

    #[test]
    fn pad_operation_dimensions_and_fill() {
        let mut image = Image::fill(10_u8, ColorSpace::RGB, 4, 3);
        Pad::new_sides(1, 2, 3, 4, PadMethod::Constant)
            .with_fill(1.0)
            .execute(&mut image)
            .unwrap();
        assert_eq!(image.dimensions(), (8, 9));
        let ch = image.channels_ref(false)[0]
            .reinterpret_as::<u8>()
            .unwrap()
            .to_vec();
        assert_eq!(ch[0], 255);
        // first image pixel is at (1, 2)
        assert_eq!(ch[2 * 8 + 1], 10);
    }

    #[test]
    fn pad_rgba_fill() {
        let mut image = Image::fill(10_u8, ColorSpace::RGBA, 2, 2);
        Pad::new(1, 1, PadMethod::Constant)
            .with_fill_rgba([1.0, 0.0, 0.5, 1.0])
            .execute(&mut image)
            .unwrap();
        let first: Vec<u8> = image
            .channels_ref(false)
            .iter()
            .map(|c| c.reinterpret_as::<u8>().unwrap()[0])
            .collect();
        assert_eq!(first, [255, 0, 128, 255]);

        // grayscale gets luminance
        let mut image = Image::fill(10_u8, ColorSpace::Luma, 2, 2);
        Pad::new(1, 1, PadMethod::Constant)
            .with_fill_rgba([1.0, 1.0, 1.0, 1.0])
            .execute(&mut image)
            .unwrap();
        assert_eq!(image.channels_ref(false)[0].reinterpret_as::<u8>().unwrap()[0], 255);

        let mut image = Image::fill(10_u8, ColorSpace::CMYK, 2, 2);
        assert!(Pad::new(1, 1, PadMethod::Constant)
            .with_fill_rgba([1.0; 4])
            .execute(&mut image)
            .is_err());
    }

    #[test]
    fn pad_operation_u16_f32() {
        let mut image = Image::fill(10_u16, ColorSpace::Luma, 4, 3);
        Pad::new(2, 2, PadMethod::Replicate)
            .execute(&mut image)
            .unwrap();
        assert_eq!(image.dimensions(), (8, 7));

        let mut image = Image::fill(0.5_f32, ColorSpace::RGBA, 4, 3);
        Pad::new(1, 1, PadMethod::Constant)
            .execute(&mut image)
            .unwrap();
        assert_eq!(image.dimensions(), (6, 5));
    }
}

#[cfg(feature = "benchmarks")]
#[cfg(test)]
mod benchmarks {
    extern crate test;

    use crate::pad::{pad, PadMethod};

    #[bench]
    fn bench_pad_replicate(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;

        let pixels = vec![0_u8; width * height];
        let new_width = 960;
        let new_height = 1000;

        b.iter(|| {
            pad(
                &pixels,
                width,
                height,
                new_width,
                new_height,
                PadMethod::Replicate
            )
        });
    }

    #[bench]
    fn bench_pad_constant(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;

        let pixels = vec![0_u8; width * height];
        let new_width = 960;
        let new_height = 1000;
        b.iter(|| {
            pad(
                &pixels,
                width,
                height,
                new_width,
                new_height,
                PadMethod::Constant
            )
        });
    }
}
