/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Change pixels by their color: [`FloodFill`] and [`ReplaceColor`].

use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;

use super::color::Rgba;
use super::render::{check_clip, for_samples, on_rgba, Res, Sample, COLORSPACES};
use super::style::{Clip, Paint};
use crate::prelude::*;

/// Paint the area around a pixel: everything of the same color that is connected to it
/// left, right, up or down.
///
/// The pixels are replaced, not blended, so a transparent paint makes them transparent.
/// An image without alpha gets it if that happens, and a grayscale image becomes RGB if
/// the paint is not gray.
///
/// # Example
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::draw::FloodFill;
///
/// // make a white background transparent, from the corner inwards
/// let mut image = Image::fill(255_u8, ColorSpace::RGB, 16, 16);
/// FloodFill::new((0, 0), [0.0; 4]).with_fuzz(0.1).execute(&mut image).unwrap();
/// assert_eq!(image.colorspace(), ColorSpace::RGBA);
/// ```
#[derive(Clone, Debug)]
pub struct FloodFill {
    select: Select,
    paint: Paint,
    alpha_only: bool,
    clip: Option<Clip>,
}

impl FloodFill {
    /// Paint the area around a pixel, from its color. A position outside of the image
    /// does nothing.
    #[must_use]
    pub fn new(position: (i64, i64), paint: impl Into<Paint>) -> FloodFill {
        FloodFill {
            select: Select::new(Method::Connected, position),
            paint: paint.into(),
            alpha_only: false,
            clip: None,
        }
    }

    /// Paint the area of this color, whatever the color at the position is. If that is
    /// another one, nothing changes.
    #[must_use]
    pub fn of_color(mut self, color: Rgba) -> FloodFill {
        self.select.target = Some(color);
        self
    }

    /// Paint everything around the position, up to a border of this color
    #[must_use]
    pub fn up_to(mut self, border: Rgba) -> FloodFill {
        self.select.method = Method::UpTo(border);
        self
    }

    /// How different a color can be and still count as the same, from 0 to 1
    #[must_use]
    pub fn with_fuzz(mut self, fuzz: f32) -> FloodFill {
        self.select.fuzz = fuzz;
        self
    }

    /// Only change alpha, to that of the paint
    #[must_use]
    pub fn alpha_only(mut self) -> FloodFill {
        self.alpha_only = true;
        self
    }

    /// Only paint on some of the image
    #[must_use]
    pub fn with_clip(mut self, clip: Clip) -> FloodFill {
        self.clip = Some(clip);
        self
    }
}

/// Paint every pixel of a color, wherever it is.
///
/// As with [`FloodFill`], pixels are replaced and the image can get alpha or color.
///
/// # Example
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::draw::ReplaceColor;
///
/// // white to red
/// let mut image = Image::fill(255_u8, ColorSpace::RGB, 16, 16);
/// ReplaceColor::new([1.0; 4], [1.0, 0.0, 0.0, 1.0]).execute(&mut image).unwrap();
/// assert_eq!(image.flatten_to_u8()[0][..3], [255, 0, 0]);
/// ```
#[derive(Clone, Debug)]
pub struct ReplaceColor {
    select: Select,
    paint: Paint,
    alpha_only: bool,
    clip: Option<Clip>,
}

impl ReplaceColor {
    /// Paint pixels of a color
    #[must_use]
    pub fn new(color: Rgba, paint: impl Into<Paint>) -> ReplaceColor {
        let mut op = ReplaceColor::at((0, 0), paint);
        op.select.target = Some(color);
        op
    }

    /// Paint pixels of the color that is at a position
    #[must_use]
    pub fn at(position: (i64, i64), paint: impl Into<Paint>) -> ReplaceColor {
        ReplaceColor {
            select: Select::new(Method::Like, position),
            paint: paint.into(),
            alpha_only: false,
            clip: None,
        }
    }

    /// Paint all the other pixels
    #[must_use]
    pub fn inverted(mut self) -> ReplaceColor {
        self.select.invert = !self.select.invert;
        self
    }

    /// How different a color can be and still count as the same, from 0 to 1
    #[must_use]
    pub fn with_fuzz(mut self, fuzz: f32) -> ReplaceColor {
        self.select.fuzz = fuzz;
        self
    }

    /// Only change alpha, to that of the paint
    #[must_use]
    pub fn alpha_only(mut self) -> ReplaceColor {
        self.alpha_only = true;
        self
    }

    /// Only paint on some of the image
    #[must_use]
    pub fn with_clip(mut self, clip: Clip) -> ReplaceColor {
        self.clip = Some(clip);
        self
    }
}

macro_rules! operation {
    ($name:ident, $text:literal) => {
        impl OperationsTrait for $name {
            fn name(&self) -> &'static str {
                $text
            }

            fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
                check_clip(image, self.clip.as_ref())?;
                on_rgba(image, |image| {
                    paint_pixels(
                        image,
                        &self.select,
                        &self.paint,
                        self.alpha_only,
                        self.clip.as_ref(),
                    )
                })
            }

            fn supported_colorspaces(&self) -> &'static [ColorSpace] {
                COLORSPACES
            }

            fn supported_types(&self) -> &'static [BitType] {
                &[BitType::U8, BitType::U16, BitType::F32]
            }
        }
    };
}
operation!(FloodFill, "Flood fill");
operation!(ReplaceColor, "Replace color");

#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) enum Method {
    /// The pixel at the position
    Point,
    /// Every pixel like the target
    Like,
    /// The ones like it that are connected to the position
    Connected,
    /// The ones connected to the position, up to this color
    UpTo(Rgba),
    /// All of them
    All,
}

/// Which pixels to change
#[derive(Clone, Debug)]
pub(super) struct Select {
    pub method: Method,
    pub position: (i64, i64),
    /// The color at the position without it
    pub target: Option<Rgba>,
    pub invert: bool,
    pub fuzz: f32,
}

impl Select {
    pub fn new(method: Method, position: (i64, i64)) -> Select {
        Select { method, position, target: None, invert: false, fuzz: 0.0 }
    }
}

/// Whether two colors are the same, or closer than `fuzz`, by ImageMagick's formula. It
/// allows more when both colors are from the image than for a color that was given.
fn similar(a: Rgba, b: Rgba, fuzz: f32, given: bool) -> bool {
    // rounding differences between depths don't count
    let limit = if given { 3.0 } else { 6.0 } * fuzz * fuzz + 1e-9;
    let alpha = 3.0 * (a[3] - b[3]).powi(2);
    let color: f32 = (0..3).map(|c| (a[c] - b[c]).powi(2)).sum();
    alpha <= limit && alpha + color * a[3] * b[3] <= limit
}

/// Set the selected pixels of an RGBA image to the paint, or only their alpha
pub(super) fn paint_pixels(
    image: &mut Image, select: &Select, paint: &Paint, alpha_only: bool, clip: Option<&Clip>,
) -> Res {
    let (width, height) = image.dimensions();
    let count = width * height;
    let (x, y) = select.position;
    let inside = x >= 0 && y >= 0 && x < width as i64 && y < height as i64;
    let seed = inside.then(|| y as usize * width + x as usize);
    let given = select.target.is_some();

    for_samples!(image, T, max => {
        for frame in image.frames_mut() {
            let mut channels = Vec::with_capacity(4);
            for channel in frame.channels_mut(ColorSpace::RGBA, false) {
                channels.push(channel.reinterpret_as_mut::<T>()?);
            }
            let color = |i: usize| -> Rgba { [0, 1, 2, 3].map(|c| channels[c][i].level() / max) };
            let target = select.target.or_else(|| seed.map(color));
            let like = |i: usize, target: Rgba| similar(color(i), target, select.fuzz, given);

            let selected: Vec<bool> = match (select.method, seed, target) {
                (Method::All, ..) => vec![true; count],
                (Method::Point, Some(seed), _) => (0..count).map(|i| i == seed).collect(),
                (Method::Like, _, Some(target)) => {
                    (0..count).map(|i| like(i, target) != select.invert).collect()
                }
                (Method::Connected, Some(seed), Some(target)) => {
                    connected(width, height, seed, |i| like(i, target))
                }
                (Method::UpTo([r, g, b, _]), Some(seed), _) => {
                    // the border's alpha doesn't matter
                    let border = [r, g, b, color(seed)[3]];
                    connected(width, height, seed, |i| !like(i, border))
                }
                // the position is outside of the image
                _ => return Ok(()),
            };
            for i in (0..count).filter(|&i| selected[i]) {
                let value = paint.at(i % width, i / width);
                let visible = clip.map_or(1.0, |c| f32::from(c.data[i]) / 255.0);
                for c in if alpha_only { 3..4 } else { 0..4 } {
                    let old = channels[c][i].level();
                    channels[c][i] =
                        <T as Sample>::from_level(old + (value[c] * max - old) * visible);
                }
            }
        }
    });
    Ok(())
}

/// The pixels reached from `seed` going left, right, up and down through `fits`
fn connected(width: usize, height: usize, seed: usize, fits: impl Fn(usize) -> bool) -> Vec<bool> {
    let mut found = vec![false; width * height];
    if !fits(seed) {
        return found;
    }
    found[seed] = true;
    let mut stack = vec![seed];
    while let Some(i) = stack.pop() {
        let (x, y) = (i % width, i / width);
        let neighbors = [
            (x > 0).then(|| i - 1),
            (x + 1 < width).then(|| i + 1),
            (y > 0).then(|| i - width),
            (y + 1 < height).then(|| i + width),
        ];
        for next in neighbors.into_iter().flatten() {
            if !found[next] && fits(next) {
                found[next] = true;
                stack.push(next);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLUE: Rgba = [0.0, 0.0, 1.0, 1.0];
    const RED: Rgba = [1.0, 0.0, 0.0, 1.0];

    /// Two 2x2 blocks of a gray level on black, 7x4
    fn blocks(level: u8) -> Image {
        let on = |i: usize| matches!(i % 7, 1 | 2 | 4 | 5) && matches!(i / 7, 1 | 2);
        let pixels: Vec<u8> = (0..28).flat_map(|i| [if on(i) { level } else { 0 }; 3]).collect();
        Image::from_u8(&pixels, 7, 4, ColorSpace::RGB)
    }

    fn changed(op: &dyn OperationsTrait) -> usize {
        let mut image = blocks(200);
        let before = image.flatten_to_u8().remove(0);
        op.execute(&mut image).unwrap();
        image.convert_color(ColorSpace::RGB).unwrap();
        let after = image.flatten_to_u8().remove(0);
        before.chunks_exact(3).zip(after.chunks_exact(3)).filter(|(a, b)| a != b).count()
    }

    #[test]
    fn areas() {
        let gray = [200.0 / 255.0, 200.0 / 255.0, 200.0 / 255.0, 1.0];
        assert_eq!(changed(&FloodFill::new((1, 1), RED)), 4);
        assert_eq!(changed(&FloodFill::new((0, 0), RED)), 20);
        assert_eq!(changed(&FloodFill::new((0, 0), RED).with_fuzz(1.0)), 28);
        // the color at the position is another one
        assert_eq!(changed(&FloodFill::new((0, 0), RED).of_color(gray)), 0);
        assert_eq!(changed(&FloodFill::new((1, 1), RED).up_to([0.0, 0.0, 0.0, 1.0])), 4);
        assert_eq!(changed(&FloodFill::new((-1, 99), RED)), 0);

        assert_eq!(changed(&ReplaceColor::new(gray, BLUE)), 8);
        assert_eq!(changed(&ReplaceColor::at((1, 1), BLUE)), 8);
        assert_eq!(changed(&ReplaceColor::new(gray, BLUE).inverted()), 20);
        assert_eq!(changed(&ReplaceColor::at((99, 0), BLUE)), 0);

        let clip = Clip::new(7, 4, (0..28).map(|i| if i % 7 == 1 { 255 } else { 0 }).collect());
        assert_eq!(changed(&FloodFill::new((1, 1), RED).with_clip(clip.unwrap())), 2);
    }

    #[test]
    fn transparency_adds_alpha() {
        let mut image = blocks(255);
        ReplaceColor::new([1.0; 4], Paint::NONE).alpha_only().execute(&mut image).unwrap();
        assert_eq!(image.colorspace(), ColorSpace::RGBA);
        // the color is still there
        assert_eq!(image.flatten_to_u8()[0][8 * 4..9 * 4], [255, 255, 255, 0]);
    }
}
