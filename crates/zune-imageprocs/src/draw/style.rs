/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! What shapes and text are drawn with.

use alloc::sync::Arc;

use tiny_skia::{ColorU8, FillRule, LineCap, LineJoin, Pixmap, PremultipliedColorU8, Transform};
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;

use super::color::Rgba;
use super::shape::Point;
use crate::prelude::*;

/// What to paint with: a color, or an image repeated in both directions
#[derive(Clone)]
pub struct Paint {
    kind: Kind,
}

#[derive(Clone)]
enum Kind {
    Color(Rgba),
    Tile { pixmap: Arc<Pixmap>, opacity: f32 },
}

impl Paint {
    /// Paints nothing
    pub const NONE: Paint = Paint::color([0.0; 4]);

    /// Red, green, blue and alpha from 0 to 1, not premultiplied
    #[must_use]
    pub const fn color(color: Rgba) -> Paint {
        Paint { kind: Kind::Color(color) }
    }

    /// Repeat an image. It is used with 8 bits per channel.
    ///
    /// For shapes it starts a pixel or two above and to the left of the shape, as in
    /// ImageMagick, otherwise in the image's corner.
    ///
    /// # Errors
    /// If the image can't be converted to RGBA, or is too large
    pub fn tile(image: &Image) -> Result<Paint, ImageErrors> {
        let pixmap = Arc::new(to_pixmap(image)?);
        Ok(Paint { kind: Kind::Tile { pixmap, opacity: 1.0 } })
    }

    /// Whether this paints anything
    #[must_use]
    pub fn is_visible(&self) -> bool {
        match &self.kind {
            Kind::Color(color) => color[3] > 0.0,
            Kind::Tile { opacity, .. } => *opacity > 0.0,
        }
    }

    /// Set how opaque it is, from 0 to 1. For a color that is its alpha. Paint that is
    /// not visible stays that way.
    #[must_use]
    pub fn with_opacity(mut self, value: f32) -> Paint {
        let value = value.clamp(0.0, 1.0);
        match &mut self.kind {
            Kind::Color(color) if color[3] > 0.0 => color[3] = value,
            Kind::Color(_) => {}
            Kind::Tile { opacity, .. } => *opacity = value,
        }
        self
    }

    /// The color at a pixel, a tile starting at `(0, 0)`
    pub(super) fn at(&self, x: usize, y: usize) -> Rgba {
        match &self.kind {
            Kind::Color(color) => *color,
            Kind::Tile { pixmap, opacity } => {
                let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
                let c = pixmap.pixels()[(y % h) * w + x % w].demultiply();
                let [r, g, b, a] =
                    [c.red(), c.green(), c.blue(), c.alpha()].map(|v| f32::from(v) / 255.0);
                [r, g, b, a * opacity]
            }
        }
    }

    /// The tile and its opacity, or the color
    pub(super) fn as_tile(&self) -> Result<(&Pixmap, f32), Rgba> {
        match &self.kind {
            Kind::Color(color) => Err(*color),
            Kind::Tile { pixmap, opacity } => Ok((pixmap, *opacity)),
        }
    }
}

impl core::fmt::Debug for Paint {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match &self.kind {
            Kind::Color(color) => f.debug_tuple("Color").field(color).finish(),
            Kind::Tile { pixmap, opacity } => f
                .debug_struct("Tile")
                .field("size", &(pixmap.width(), pixmap.height()))
                .field("opacity", opacity)
                .finish(),
        }
    }
}

impl From<Rgba> for Paint {
    fn from(color: Rgba) -> Paint {
        Paint::color(color)
    }
}

/// Convert to a premultiplied pixmap
fn to_pixmap(image: &Image) -> Result<Pixmap, ImageErrors> {
    let converted;
    let image = if image.colorspace() == ColorSpace::RGBA {
        image
    } else {
        let mut copy = image.clone();
        copy.convert_color(ColorSpace::RGBA)?;
        converted = copy;
        &converted
    };
    let (w, h) = image.dimensions();
    let size = u32::try_from(w).ok().zip(u32::try_from(h).ok());
    let mut pixmap = size
        .and_then(|(w, h)| Pixmap::new(w, h))
        .ok_or("the image is empty or too large to draw with")?;
    let pixels = image.flatten_to_u8().swap_remove(0);
    for (out, p) in pixmap.pixels_mut().iter_mut().zip(pixels.chunks_exact(4)) {
        let c = ColorU8::from_rgba(p[0], p[1], p[2], p[3]).premultiply();
        *out = PremultipliedColorU8::from_rgba(c.red(), c.green(), c.blue(), c.alpha())
            .ok_or("invalid color")?;
    }
    Ok(pixmap)
}

/// Which pixels of an image can be drawn on, and how much
#[derive(Clone)]
pub struct Clip {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) data: Arc<Vec<u8>>,
}

impl Clip {
    /// One value per pixel, row by row: 0 for pixels to keep, 255 for those to draw on.
    /// The size has to be that of the image drawn on.
    ///
    /// # Errors
    /// If `data` doesn't have `width` times `height` values
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Result<Clip, ImageErrors> {
        if width.checked_mul(height) != Some(data.len()) {
            return Err(format!("a {width}x{height} clip can't have {} values", data.len()).into());
        }
        Ok(Clip { width, height, data: Arc::new(data) })
    }

    /// Both together
    #[must_use]
    pub fn and(&self, other: &Clip) -> Clip {
        let both = self.data.iter().zip(other.data.iter());
        let data = both.map(|(a, b)| (u16::from(*a) * u16::from(*b) / 255) as u8).collect();
        Clip { data: Arc::new(data), ..*self }
    }
}

impl core::fmt::Debug for Clip {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Clip({}x{})", self.width, self.height)
    }
}

/// Maps a drawing's coordinates to the image's: `x' = sx x + ry y + tx`,
/// `y' = rx x + sy y + ty`
#[derive(Copy, Clone, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct Affine {
    pub sx: f64,
    pub rx: f64,
    pub ry: f64,
    pub sy: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Default for Affine {
    fn default() -> Affine {
        Affine::IDENTITY
    }
}

impl Affine {
    /// Changes nothing
    pub const IDENTITY: Affine = Affine { sx: 1.0, rx: 0.0, ry: 0.0, sy: 1.0, tx: 0.0, ty: 0.0 };

    /// Moves by `x` and `y`
    #[must_use]
    pub const fn translation(x: f64, y: f64) -> Affine {
        Affine { tx: x, ty: y, ..Affine::IDENTITY }
    }

    /// Scales by `x` and `y`
    #[must_use]
    pub const fn scaling(x: f64, y: f64) -> Affine {
        Affine { sx: x, sy: y, ..Affine::IDENTITY }
    }

    /// Rotates clockwise, `degrees` around `(0, 0)`
    #[must_use]
    pub fn rotation(degrees: f64) -> Affine {
        Affine::axis_rotation(degrees, degrees)
    }

    /// Rotates the x axis by `x` degrees and the y axis by `y`, clockwise. If they are
    /// different, that is a skew.
    #[must_use]
    pub fn axis_rotation(x: f64, y: f64) -> Affine {
        let ((sin_x, cos_x), (sin_y, cos_y)) = (x.to_radians().sin_cos(), y.to_radians().sin_cos());
        Affine { sx: cos_x, rx: sin_x, ry: -sin_y, sy: cos_y, ..Affine::IDENTITY }
    }

    /// `inner` first, then this
    #[must_use]
    pub fn then(&self, inner: &Affine) -> Affine {
        let (x, y) = self.map((inner.tx, inner.ty));
        Affine {
            sx: self.sx * inner.sx + self.ry * inner.rx,
            rx: self.rx * inner.sx + self.sy * inner.rx,
            ry: self.sx * inner.ry + self.ry * inner.sy,
            sy: self.rx * inner.ry + self.sy * inner.sy,
            tx: x,
            ty: y,
        }
    }

    /// Where a point goes
    #[must_use]
    pub fn map(&self, p: Point) -> Point {
        (self.sx * p.0 + self.ry * p.1 + self.tx, self.rx * p.0 + self.sy * p.1 + self.ty)
    }

    /// How much larger things become, for stroke widths
    pub(super) fn scale(&self) -> f64 {
        (self.sx * self.sy - self.rx * self.ry).abs().sqrt()
    }

    /// The same directions from another position
    pub(super) fn at(&self, position: Point) -> Affine {
        Affine { tx: position.0, ty: position.1, ..*self }
    }

    /// For tiny-skia, moved by `offset`
    pub(super) fn transform(&self, offset: f64) -> Transform {
        let [sx, rx, ry, sy] = [self.sx, self.rx, self.ry, self.sy].map(|v| v as f32);
        Transform::from_row(sx, rx, ry, sy, (self.tx + offset) as f32, (self.ty + offset) as f32)
    }
}

/// How to fill and outline a shape or text
///
/// The default fills with black and has no outline.
///
/// # Example
/// ```
/// use zune_imageprocs::draw::Style;
///
/// let style = Style {
///     stroke: [1.0, 0.0, 0.0, 1.0].into(),
///     stroke_width: 3.0,
///     dashes: vec![10.0, 5.0],
///     ..Style::filled([1.0; 4])
/// };
/// ```
#[derive(Clone, Debug)]
pub struct Style {
    /// What to fill with. [`Paint::NONE`] for only an outline.
    pub fill: Paint,
    /// Which parts of a shape that crosses itself are inside
    pub fill_rule: FillRule,
    /// What to draw the outline with
    pub stroke: Paint,
    /// Width of the outline. It is scaled with the shape.
    pub stroke_width: f64,
    /// How the ends of lines look
    pub line_cap: LineCap,
    /// How corners look
    pub line_join: LineJoin,
    /// How far the point of a corner can stick out, in stroke widths, before it is cut off
    pub miter_limit: f64,
    /// Lengths of dashes and gaps, one after the other. Empty for a solid line.
    pub dashes: Vec<f64>,
    /// How far into the dashes the line starts
    pub dash_offset: f64,
    /// Moves, scales and rotates what is drawn
    pub transform: Affine,
    /// Smooth edges
    pub antialias: bool,
    /// Only draw on some of the image
    pub clip: Option<Clip>,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            fill: Paint::color([0.0, 0.0, 0.0, 1.0]),
            fill_rule: FillRule::EvenOdd,
            stroke: Paint::NONE,
            stroke_width: 1.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: 10.0,
            dashes: Vec::new(),
            dash_offset: 0.0,
            transform: Affine::IDENTITY,
            antialias: true,
            clip: None,
        }
    }
}

impl Style {
    /// Filled, without an outline
    #[must_use]
    pub fn filled(paint: impl Into<Paint>) -> Style {
        Style { fill: paint.into(), ..Style::default() }
    }

    /// Only an outline
    #[must_use]
    pub fn outlined(paint: impl Into<Paint>, width: f64) -> Style {
        Style { fill: Paint::NONE, stroke: paint.into(), stroke_width: width, ..Style::default() }
    }
}
