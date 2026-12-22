/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Draw shapes, text and more onto images, with [tiny-skia](https://docs.rs/tiny-skia).
//!
//! | To | Use |
//! |---|---|
//! | Draw a shape or SVG path | [`Draw`] with a [`Shape`] and a [`Style`] |
//! | Write text | [`text::DrawText`] (feature `text`) |
//! | Run a drawing in ImageMagick's language | [`mvg::Mvg`] (feature `text`) |
//! | Paint an area of one color | [`FloodFill`] |
//! | Change a color everywhere | [`ReplaceColor`] |
//! | Anything else tiny-skia can do | [`Canvas`] |
//!
//! ```
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::image::Image;
//! use zune_image::traits::OperationsTrait;
//! use zune_imageprocs::draw::{Affine, Draw, Shape, Style};
//!
//! let mut image = Image::fill(255_u8, ColorSpace::RGB, 128, 128);
//! let style = Style {
//!     stroke: [0.0, 0.0, 0.0, 1.0].into(),
//!     stroke_width: 2.0,
//!     transform: Affine::translation(64.0, 64.0).then(&Affine::rotation(15.0)),
//!     ..Style::filled([0.9, 0.3, 0.2, 1.0])
//! };
//! let card = Shape::RoundRectangle((-40.0, -25.0), (40.0, 25.0), (8.0, 8.0));
//! Draw::new(card, style).execute(&mut image)?;
//! # Ok::<(), zune_image::errors::ImageErrors>(())
//! ```
//!
//! # The canvas
//! A [`Canvas`] starts out transparent. Draw on it, then either blend it onto an image
//! ([`Canvas::blend`], or run it as an operation) or make it an image of its own
//! ([`Canvas::into_image`]).
//!
//! [`Canvas::fill`] and [`Canvas::stroke`] cover plain colors. For the rest of
//! tiny-skia (gradients, patterns, masks, transforms), draw on [`Canvas::pixmap_mut`];
//! its types are re-exported as [`tiny_skia`].
//!
//! # Coordinates
//! - On a [`Canvas`] they are tiny-skia's: `(0, 0)` is the top left corner of the top left
//!   pixel, so a `width` x `height` rectangle at `(0, 0)` covers the whole canvas.
//! - Everywhere else they are ImageMagick's: `(0, 0)` is the center of that pixel, and shapes
//!   are filled half a pixel past their edges. A rectangle from `(0, 0)` to `(9, 9)` is 10
//!   pixels wide.
//!
//! # Precision
//! The canvas has 8 bits per channel. It can be blended onto images of any depth.
//!
//! # Example
//! ```
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::image::Image;
//! use zune_image::traits::OperationsTrait;
//! use zune_imageprocs::draw::tiny_skia::{FillRule, PathBuilder, Stroke};
//! use zune_imageprocs::draw::{round_rect, Canvas};
//!
//! let mut image = Image::fill(255_u8, ColorSpace::RGB, 128, 128);
//!
//! let mut canvas = Canvas::new(128, 128)?;
//! let card = round_rect(8.0, 8.0, 112.0, 112.0, 20.0, 20.0).unwrap();
//! canvas.fill(&card, [0.2, 0.4, 0.7, 1.0], FillRule::Winding);
//! let circle = PathBuilder::from_circle(64.0, 64.0, 30.0).unwrap();
//! let stroke = Stroke { width: 4.0, ..Stroke::default() };
//! canvas.stroke(&circle, [1.0, 1.0, 1.0, 0.5], &stroke);
//!
//! canvas.execute(&mut image)?;
//! # Ok::<(), zune_image::errors::ImageErrors>(())
//! ```

pub mod color;
// some of this is only used by text and MVG
#[cfg_attr(not(feature = "text"), allow(dead_code))]
mod flood_fill;
#[cfg(feature = "text")]
pub mod fonts;
#[cfg(feature = "text")]
pub mod mvg;
#[cfg_attr(not(feature = "text"), allow(dead_code))]
mod render;
mod shape;
#[cfg_attr(not(feature = "text"), allow(dead_code))]
mod style;
#[cfg(feature = "text")]
pub mod text;

pub use flood_fill::{FloodFill, ReplaceColor};
pub use shape::{svg_path, Point, Shape};
pub use style::{Affine, Clip, Paint, Style};

pub use tiny_skia;
use tiny_skia::{Color, FillRule, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};
use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::{ChannelMaskSupport, OperationsTrait};

use crate::composite::{Composite, CompositeMethod};
use crate::prelude::*;

/// A transparent surface to draw on, see the [module documentation](self)
///
/// As an operation, it is blended over the image from its top left corner. On an
/// animation it goes onto every frame.
#[derive(Clone)]
pub struct Canvas {
    pixmap: Pixmap,
}

impl Canvas {
    /// Create a transparent canvas
    ///
    /// # Errors
    /// If a dimension is zero, or too large for tiny-skia
    pub fn new(width: usize, height: usize) -> Result<Canvas, ImageErrors> {
        let pixmap = match (u32::try_from(width), u32::try_from(height)) {
            (Ok(width), Ok(height)) => Pixmap::new(width, height),
            _ => None,
        };
        pixmap.map(|pixmap| Canvas { pixmap }).ok_or_else(|| {
            ImageErrors::GenericString(format!("Cannot create a {width}x{height} canvas"))
        })
    }

    /// The tiny-skia surface, to draw on with its own methods
    pub fn pixmap_mut(&mut self) -> &mut Pixmap {
        &mut self.pixmap
    }

    /// Fill `path`, antialiased. `color` is RGBA from 0 to 1, not premultiplied
    pub fn fill(&mut self, path: &Path, color: [f32; 4], rule: FillRule) {
        self.with_limited(path, |pixmap, path| {
            pixmap.fill_path(path, &paint(color), rule, Transform::identity(), None);
        });
    }

    /// Draw the outline of `path`, antialiased. `color` is RGBA from 0 to 1, not
    /// premultiplied
    pub fn stroke(&mut self, path: &Path, color: [f32; 4], stroke: &Stroke) {
        let stroke = Stroke { width: stroke.width.min(shape::LIMIT), ..stroke.clone() };
        self.with_limited(path, |pixmap, path| {
            pixmap.stroke_path(path, &paint(color), &stroke, Transform::identity(), None);
        });
    }

    /// Run `draw` with a path that tiny-skia can take
    fn with_limited(&mut self, path: &Path, draw: impl FnOnce(&mut Pixmap, &Path)) {
        if shape::is_limited(path) {
            draw(&mut self.pixmap, path);
        } else if let Some(path) = shape::limited(path.clone()) {
            draw(&mut self.pixmap, &path);
        }
    }

    /// Make everything drawn so far more transparent: 1 changes nothing, 0 clears it
    pub fn fade(&mut self, opacity: f32) {
        let opacity = opacity.clamp(0.0, 1.0);
        for value in self.pixmap.data_mut() {
            // premultiplied, so colors and alpha scale alike
            *value = (f32::from(*value) * opacity).round() as u8;
        }
    }

    /// The canvas as an 8 bit RGBA image
    #[must_use]
    pub fn into_image(self) -> Image {
        self.to_image(ColorSpace::RGBA)
    }

    /// Blend the canvas onto `image`, its top left corner at `position`
    ///
    /// The image keeps its colorspace and depth. On a grayscale image, colors become
    /// their luma.
    ///
    /// # Errors
    /// If the image is not RGB or grayscale, with or without alpha
    pub fn blend(
        &self, image: &mut Image, method: CompositeMethod, position: (usize, usize),
    ) -> Result<(), ImageErrors> {
        let colorspace = image.colorspace();
        if !self.supported_colorspaces().contains(&colorspace) {
            return Err(ImageErrors::UnsupportedColorspace(
                colorspace,
                self.name(),
                self.supported_colorspaces(),
            ));
        }
        // compositing needs alpha. Converting to these only adds, drops or reorders
        // channels, so the pixels not drawn on don't change
        let working =
            if colorspace.is_grayscale() { ColorSpace::LumaA } else { ColorSpace::RGBA };
        let mut layer = self.to_image(working);
        layer.convert_depth(image.depth())?;
        image.convert_color(working)?;
        Composite::new(method, position).composite(&layer, image)?;
        image.convert_color(colorspace)
    }

    /// The canvas as an RGBA or `LumaA` image, not premultiplied
    fn to_image(&self, colorspace: ColorSpace) -> Image {
        let mut pixels = Vec::with_capacity(self.pixmap.data().len());
        for pixel in self.pixmap.pixels() {
            let c = pixel.demultiply();
            if colorspace == ColorSpace::LumaA {
                let [r, g, b] = [c.red(), c.green(), c.blue()].map(f32::from);
                let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).round() as u8;
                pixels.extend_from_slice(&[luma, c.alpha()]);
            } else {
                pixels.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
            }
        }
        let (width, height) = (self.pixmap.width() as usize, self.pixmap.height() as usize);
        Image::from_u8(&pixels, width, height, colorspace)
    }
}

fn paint(color: [f32; 4]) -> tiny_skia::Paint<'static> {
    let mut paint = tiny_skia::Paint::default();
    paint.set_color(canvas_color(color));
    paint
}

fn canvas_color(color: [f32; 4]) -> Color {
    let [r, g, b, a] = color.map(|v| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) });
    Color::from_rgba(r, g, b, a).unwrap_or(Color::TRANSPARENT)
}

/// Draw a shape onto an image.
///
/// The image keeps its size and depth. Without alpha it stays that way, and a grayscale
/// image becomes RGB if the shape is not gray. On an animation the shape goes onto every
/// frame.
///
/// See the [module documentation](self) for an example.
#[derive(Clone, Debug)]
pub struct Draw {
    shape: Shape,
    style: Style,
}

impl Draw {
    /// Draw `shape`, filled and outlined as in `style`
    #[must_use]
    pub fn new(shape: Shape, style: Style) -> Draw {
        Draw { shape, style }
    }
}

impl OperationsTrait for Draw {
    fn name(&self) -> &'static str {
        "Draw shape"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        render::check_style(image, &self.style)?;
        let path = self.shape.to_path()?;
        render::on_rgba(image, |image| draw_shape(image, path, &self.style))
    }

    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        render::COLORSPACES
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

/// Draw a path in a shape's coordinates onto an RGBA image
fn draw_shape(image: &mut Image, path: Option<Path>, style: &Style) -> Result<(), ImageErrors> {
    // from pixel centers to corners
    let path = path
        .and_then(|p| p.transform(style.transform.transform(0.5)))
        .and_then(shape::limited);
    path.map_or(Ok(()), |path| render::draw_path(image, &path, style))
}

/// A rectangle with round corners, which tiny-skia has no function for. The radii are
/// limited to half the size.
///
/// Returns `None` if a value is not finite, or the size is negative.
#[must_use]
pub fn round_rect(x: f32, y: f32, width: f32, height: f32, rx: f32, ry: f32) -> Option<Path> {
    // how far the control points of a quarter circle are from its ends
    const KAPPA: f32 = 0.552_284_8;
    let rect = Rect::from_xywh(x, y, width, height)?;
    let (rx, ry) = (rx.clamp(0.0, width / 2.0), ry.clamp(0.0, height / 2.0));
    if rx <= 0.0 || ry <= 0.0 {
        return Some(PathBuilder::from_rect(rect));
    }
    let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    // from the corner to the control points
    let (cx, cy) = (rx * (1.0 - KAPPA), ry * (1.0 - KAPPA));

    let mut path = PathBuilder::new();
    path.move_to(left + rx, top);
    path.line_to(right - rx, top);
    path.cubic_to(right - cx, top, right, top + cy, right, top + ry);
    path.line_to(right, bottom - ry);
    path.cubic_to(right, bottom - cy, right - cx, bottom, right - rx, bottom);
    path.line_to(left + rx, bottom);
    path.cubic_to(left + cx, bottom, left, bottom - cy, left, bottom - ry);
    path.line_to(left, top + ry);
    path.cubic_to(left, top + cy, left + cx, top, left + rx, top);
    path.close();
    path.finish()
}

impl OperationsTrait for Canvas {
    fn name(&self) -> &'static str {
        "Draw"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        self.blend(image, CompositeMethod::Over, (0, 0))
    }

    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::Emulated
    }

    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        render::COLORSPACES
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

#[cfg(test)]
mod tests {
    use zune_core::bit_depth::BitDepth;

    use super::*;

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const WHITE: [f32; 4] = [1.0; 4];

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Path {
        PathBuilder::from_rect(Rect::from_xywh(x, y, width, height).unwrap())
    }

    fn filled(size: usize, path: &Path, color: [f32; 4]) -> Canvas {
        let mut canvas = Canvas::new(size, size).unwrap();
        canvas.fill(path, color, FillRule::Winding);
        canvas
    }

    fn channel(image: &Image, index: usize) -> &[u8] {
        image.channels_ref(false)[index].reinterpret_as().unwrap()
    }

    #[test]
    fn into_image_is_not_premultiplied() {
        let image = filled(4, &rect(1.0, 1.0, 2.0, 2.0), [1.0, 0.5, 0.0, 0.5]).into_image();
        assert_eq!((image.colorspace(), image.dimensions()), (ColorSpace::RGBA, (4, 4)));
        let pixels = &image.flatten_to_u8()[0];
        assert_eq!(pixels[..4], [0, 0, 0, 0]);
        let inside = &pixels[5 * 4..6 * 4];
        for (value, expected) in inside.iter().zip([255_u8, 128, 0, 128]) {
            assert!(value.abs_diff(expected) <= 1, "{inside:?}");
        }
    }

    #[test]
    fn blends_onto_every_colorspace_and_depth() {
        let canvas = filled(9, &rect(2.0, 2.0, 5.0, 5.0), RED);
        for colorspace in canvas.supported_colorspaces() {
            for depth in [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32] {
                let mut image = Image::fill(200_u8, ColorSpace::RGBA, 9, 9);
                image.convert_color(*colorspace).unwrap();
                image.convert_depth(depth).unwrap();
                let to_rgba = |image: &Image| {
                    let mut image = image.clone();
                    image.convert_depth(BitDepth::Eight).unwrap();
                    image.convert_color(ColorSpace::RGBA).unwrap();
                    image
                };
                let before = to_rgba(&image);
                canvas.execute(&mut image).unwrap();
                assert_eq!((image.colorspace(), image.depth()), (*colorspace, depth));

                let image = to_rgba(&image);
                let pixel = |i: usize| [0, 1, 2].map(|c| channel(&image, c)[i]);
                assert_eq!(pixel(0), [channel(&before, 0)[0]; 3], "{colorspace:?} {depth:?}");
                let red = if colorspace.is_grayscale() { [54; 3] } else { [255, 0, 0] };
                assert_eq!(pixel(40), red, "{colorspace:?} {depth:?}");
            }
        }
    }

    #[test]
    fn blends_at_a_position_and_is_clipped() {
        let mut image = Image::fill(0_u8, ColorSpace::Luma, 4, 4);
        let canvas = filled(3, &rect(0.0, 0.0, 3.0, 3.0), WHITE);
        canvas.blend(&mut image, CompositeMethod::Over, (2, 3)).unwrap();
        let mut expected = [0; 16];
        expected[14..].fill(255);
        assert_eq!(channel(&image, 0), expected);
    }

    #[test]
    fn half_transparent_color_mixes() {
        let mut image = Image::fill(0_u8, ColorSpace::RGB, 3, 3);
        let canvas = filled(3, &rect(0.0, 0.0, 3.0, 3.0), [1.0, 0.0, 0.0, 0.5]);
        canvas.execute(&mut image).unwrap();
        assert_eq!((channel(&image, 0)[4], channel(&image, 1)[4]), (128, 0));

        let mut faded = filled(3, &rect(0.0, 0.0, 3.0, 3.0), RED);
        faded.fade(0.5);
        assert_eq!(channel(&faded.into_image(), 3)[4], 128);
    }

    #[test]
    fn strokes() {
        let mut canvas = Canvas::new(9, 9).unwrap();
        canvas.stroke(&rect(2.0, 2.0, 5.0, 5.0), WHITE, &Stroke { width: 2.0, ..Stroke::default() });
        let image = canvas.into_image();
        let alpha = channel(&image, 3);
        // outline, middle
        assert_eq!((alpha[4 * 9 + 1], alpha[4 * 9 + 4]), (255, 0));
    }

    #[test]
    fn round_rect_shape() {
        let path = round_rect(0.0, 0.0, 64.0, 64.0, 20.0, 20.0).unwrap();
        let image = filled(64, &path, WHITE).into_image();
        let alpha = channel(&image, 3);
        assert_eq!((alpha[0], alpha[32], alpha[32 * 64 + 32]), (0, 255, 255));
        // area without the corners
        let area: f32 = alpha.iter().map(|&a| f32::from(a) / 255.0).sum();
        let expected = 64.0 * 64.0 - (4.0 - core::f32::consts::PI) * 400.0;
        assert!((area - expected).abs() < 5.0, "{area} {expected}");

        // radii that are too large make an ellipse
        let path = round_rect(0.0, 0.0, 20.0, 10.0, 99.0, 99.0).unwrap();
        assert_eq!(path.bounds(), Rect::from_xywh(0.0, 0.0, 20.0, 10.0).unwrap());
        assert!(round_rect(0.0, f32::NAN, 20.0, 10.0, 1.0, 1.0).is_none());
    }

    /// Coordinates of shapes are pixel centers
    #[test]
    fn shapes_include_their_corners() {
        let mut image = Image::fill(0_u8, ColorSpace::Luma, 5, 4);
        let shape = Shape::Rectangle((3.0, 2.0), (1.0, 1.0));
        Draw::new(shape, Style::filled(WHITE)).execute(&mut image).unwrap();
        #[rustfmt::skip]
        assert_eq!(channel(&image, 0), [
            0, 0, 0, 0, 0,
            0, 255, 255, 255, 0,
            0, 255, 255, 255, 0,
            0, 0, 0, 0, 0,
        ]);
    }

    #[test]
    fn styles() {
        let pixel = |image: &Image, i: usize| [0, 1, 2].map(|c| channel(image, c)[i]);
        let square = || Shape::Rectangle((2.0, 2.0), (6.0, 6.0));
        let draw = |shape: Shape, style: Style| {
            let mut image = Image::fill(255_u8, ColorSpace::RGB, 9, 9);
            Draw::new(shape, style).execute(&mut image).unwrap();
            image
        };
        let outline = draw(square(), Style::outlined(RED, 1.0));
        assert_eq!((pixel(&outline, 38), pixel(&outline, 40)), ([255, 0, 0], [255; 3]));

        // moved to the right
        let transform = Affine::translation(2.0, 0.0);
        let moved = draw(square(), Style { transform, ..Style::filled(RED) });
        assert_eq!((pixel(&moved, 4 * 9 + 2), pixel(&moved, 4 * 9 + 8)), ([255; 3], [255, 0, 0]));

        // every other column
        let stripes = Image::from_u8(&[255, 0, 0, 0, 0, 255], 2, 1, ColorSpace::RGB);
        let tiled = draw(square(), Style::filled(Paint::tile(&stripes).unwrap()));
        assert_ne!(pixel(&tiled, 40), pixel(&tiled, 41));
        assert_eq!(pixel(&tiled, 40), pixel(&tiled, 42));

        // only the left half
        let clip: Vec<u8> = (0..81).map(|i| if i % 9 < 4 { 255 } else { 0 }).collect();
        let clip = Some(Clip::new(9, 9, clip).unwrap());
        let clipped = draw(square(), Style { clip, ..Style::filled(RED) });
        assert_eq!((pixel(&clipped, 39), pixel(&clipped, 40)), ([255, 0, 0], [255; 3]));
    }

    #[test]
    fn drawing_errors() {
        let mut image = Image::fill(0_u8, ColorSpace::RGB, 5, 5);
        for shape in [
            Shape::Circle((0.0, 0.0), -1.0),
            Shape::Arc((0.0, 0.0), (5.0, 5.0), (0.0, 1e12)),
            Shape::Arc((0.0, 0.0), (5.0, 5.0), (0.0, f64::NAN)),
            Shape::Rectangle((f64::NAN, 0.0), (5.0, 5.0)),
            Shape::Line((f64::INFINITY, 0.0), (5.0, 5.0)),
            Shape::Bezier(vec![(0.0, 0.0)]),
            Shape::RoundRectangle((5.0, 5.0), (0.0, 0.0), (1.0, 1.0)),
        ] {
            let error = Draw::new(shape.clone(), Style::default()).execute(&mut image);
            assert!(error.is_err(), "{shape:?}");
        }
        // a clip for another image
        assert!(Clip::new(4, 4, vec![0; 15]).is_err());
        let style = Style { clip: Some(Clip::new(4, 4, vec![0; 16]).unwrap()), ..Style::default() };
        let line = Shape::Line((0.0, 0.0), (4.0, 4.0));
        assert!(Draw::new(line.clone(), style).execute(&mut image).is_err());
        let style = Style::outlined(RED, f64::NAN);
        assert!(Draw::new(line, style).execute(&mut image).is_err());
    }

    #[test]
    fn empty_shapes_draw_nothing() {
        for shape in [
            Shape::Polygon(vec![]),
            Shape::Polyline(vec![]),
            Shape::Circle((2.0, 2.0), 0.0),
        ] {
            let mut image = Image::fill(7_u8, ColorSpace::RGB, 5, 5);
            Draw::new(shape.clone(), Style::filled(WHITE)).execute(&mut image).unwrap();
            assert!(channel(&image, 0).iter().all(|&v| v == 7), "{shape:?}");
        }
    }

    /// tiny-skia runs out of memory with these
    #[test]
    fn canvas_ignores_broken_paths() {
        for bad in [f32::NAN, f32::INFINITY, 1e30] {
            let mut path = PathBuilder::new();
            path.move_to(bad, 0.0);
            path.line_to(5.0, 5.0);
            path.line_to(1.0, 5.0);
            let Some(path) = path.finish() else { continue };
            let mut canvas = Canvas::new(8, 8).unwrap();
            canvas.fill(&path, WHITE, FillRule::Winding);
            canvas.stroke(&path, WHITE, &Stroke::default());
        }
    }

    #[test]
    fn errors() {
        assert!(Canvas::new(0, 5).is_err());
        assert!(Canvas::new(usize::MAX, 5).is_err());
        let mut cmyk = Image::fill(0_u8, ColorSpace::CMYK, 3, 3);
        assert!(Canvas::new(3, 3).unwrap().execute(&mut cmyk).is_err());
    }
}
