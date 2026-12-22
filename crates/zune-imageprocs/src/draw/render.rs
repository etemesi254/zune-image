/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Puts paths and gradients onto an RGBA image.

use tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Mask, Path, PathSegment, Pattern, Rect, SpreadMode,
    Stroke, StrokeDash, Transform,
};
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;

use super::color::Rgba;
use super::shape::{closed, limited, LIMIT};
use super::style::{Clip, Paint, Style};
use super::{canvas_color, Canvas};
use crate::composite::{Composite, CompositeMethod};
use crate::prelude::*;

pub(super) type Res<T = ()> = Result<T, ImageErrors>;

/// The colorspaces drawing works on
pub(super) const COLORSPACES: &[ColorSpace] = &[
    ColorSpace::RGB,
    ColorSpace::RGBA,
    ColorSpace::BGR,
    ColorSpace::BGRA,
    ColorSpace::ARGB,
    ColorSpace::Luma,
    ColorSpace::LumaA,
];

/// Run `f` with the image as RGBA. After that, a grayscale image is grayscale again if it
/// has only grays, and an image without alpha has none again if it is still opaque.
pub(super) fn on_rgba(image: &mut Image, f: impl FnOnce(&mut Image) -> Res) -> Res {
    let original = image.colorspace();
    let convert = |image: &mut Image, to: ColorSpace| image.convert_color(to);
    if original != ColorSpace::RGBA {
        convert(image, ColorSpace::RGBA)?;
    }
    f(image)?;

    let mut frames = image.frames_ref().iter().map(|f| f.channels_ref(ColorSpace::RGBA, false));
    let gray = original.is_grayscale() && frames.clone().all(|c| c[0] == c[1] && c[1] == c[2]);
    let alpha = original.has_alpha() || {
        let opaque = |bytes: &[u8]| match image.depth().size_of() {
            4 => bytes.chunks_exact(4).all(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]]) >= 1.0),
            _ => bytes.iter().all(|&b| b == 255),
        };
        !frames.all(|c| opaque(c[3].as_bytes()))
    };
    if gray {
        // the conversion rounds, the gray is already there
        let grays: Vec<_> = image
            .frames_ref()
            .iter()
            .map(|f| f.channels_ref(ColorSpace::RGBA, false)[0].clone())
            .collect();
        let to = if alpha { ColorSpace::LumaA } else { ColorSpace::Luma };
        convert(image, to)?;
        for (frame, gray) in image.frames_mut().iter_mut().zip(grays) {
            frame.channels_mut(to, false)[0] = gray;
        }
        return Ok(());
    }
    match original {
        ColorSpace::BGR if !alpha => convert(image, original),
        ColorSpace::BGR => convert(image, ColorSpace::BGRA),
        ColorSpace::BGRA | ColorSpace::ARGB => convert(image, original),
        _ if !alpha => convert(image, ColorSpace::RGB),
        _ => Ok(()),
    }
}

/// Which pixel ImageMagick starts a tile at: the first one it looks at for a shape with
/// `bounds`, where `half_stroke` is half the stroke's width
fn tile_origin(bounds: Rect, half_stroke: f64) -> (i64, i64) {
    // half a pixel for the different coordinates. The bounds are not exact.
    let start = |v: f32| (f64::from(v) - 0.5 - half_stroke - 1.5 - 1e-3).ceil().max(0.0) as i64;
    (start(bounds.left()), start(bounds.top()))
}

/// A shape to fill and stroke, `path` in the image's pixels
pub(super) fn draw_path(image: &mut Image, path: &Path, style: &Style) -> Res {
    let clip = style.clip.as_ref();
    let scale = style.transform.scale();
    let width = (style.stroke_width * scale).min(f64::from(LIMIT));
    // without antialiasing, a pixel is filled from a third of ImageMagick's (1 - d)^2 on
    let grow = if style.antialias { 0.5 } else { 0.42 };
    if style.fill.is_visible() {
        let fill = Fill {
            rule: style.fill_rule,
            grow,
            antialias: style.antialias,
            origin: tile_origin(path.bounds(), width / 2.0),
            clip,
        };
        fill_path(image, path, &style.fill, &fill)?;
    }
    if style.stroke.is_visible() && width > 0.0 {
        let mut dashes: Vec<f32> = style.dashes.iter().map(|d| (d * scale) as f32).collect();
        if dashes.len() % 2 == 1 {
            dashes.extend_from_within(..);
        }
        // dashes much smaller than a pixel look solid, and very many of them, which are
        // mostly outside of the image, take too long
        let bounds = path.bounds();
        let count = (bounds.width() + bounds.height()) / dashes.iter().sum::<f32>();
        let too_small = dashes.iter().any(|&d| d < 0.1) || count > 20_000.0;
        // ImageMagick draws these by the distance to the path, which makes them round and
        // not wider than they say
        let closed = matches!(path.segments().last(), Some(PathSegment::Close));
        let round =
            (closed || style.line_cap == LineCap::Round) && style.line_join == LineJoin::Round;
        let by_distance = dashes.is_empty() && (width <= 2.0 || round);
        let stroke = Stroke {
            width: width as f32,
            miter_limit: style.miter_limit.max(1.0) as f32,
            line_cap: if by_distance { LineCap::Round } else { style.line_cap },
            line_join: if by_distance { LineJoin::Round } else { style.line_join },
            dash: if too_small || dashes.is_empty() {
                None
            } else {
                StrokeDash::new(dashes, (style.dash_offset * scale) as f32)
            },
        };
        let dashed = stroke.dash.as_ref().and_then(|dash| path.dash(dash, 1.0));
        let outline = dashed.as_ref().unwrap_or(path).stroke(&stroke, 1.0);
        if let Some(outline) = outline.and_then(limited) {
            let fill = Fill {
                rule: FillRule::Winding,
                // the others are filled as shapes. Between whole pixels, an even width ends
                // on pixel centers and covers those too, an odd one ends between them.
                grow: match width {
                    _ if by_distance => 0.0,
                    w if w % 2.0 < 0.01 => grow,
                    _ => grow / 2.0,
                },
                antialias: style.antialias,
                origin: tile_origin(outline.bounds(), 0.0),
                clip,
            };
            fill_path(image, &outline, &style.stroke, &fill)?;
        }
    }
    Ok(())
}

/// How to fill a path
pub(super) struct Fill<'a> {
    pub rule: FillRule,
    /// How far to fill past the edges. ImageMagick does that for shapes.
    pub grow: f32,
    pub antialias: bool,
    /// Which pixel the paint's tile starts at
    pub origin: (i64, i64),
    pub clip: Option<&'a Clip>,
}

/// An error if a number in the style is not finite, or the clip is for another image
pub(super) fn check_style(image: &Image, style: &Style) -> Res {
    let t = style.transform;
    let numbers = [
        t.sx,
        t.rx,
        t.ry,
        t.sy,
        t.tx,
        t.ty,
        style.stroke_width,
        style.miter_limit,
        style.dash_offset,
    ];
    if !numbers.iter().chain(&style.dashes).all(|v| v.is_finite()) {
        return Err("the numbers of a style have to be finite".into());
    }
    check_clip(image, style.clip.as_ref())
}

/// An error if the clip is for an image of another size
pub(super) fn check_clip(image: &Image, clip: Option<&Clip>) -> Res {
    match clip {
        Some(c) if (c.width, c.height) != image.dimensions() => {
            let (w, h) = image.dimensions();
            Err(format!("the clip is {}x{}, the image {w}x{h}", c.width, c.height).into())
        }
        _ => Ok(()),
    }
}

/// Fill `path`, given in the image's pixels, `(0, 0)` being the corner of the first one
pub(super) fn fill_path(image: &mut Image, path: &Path, paint: &Paint, fill: &Fill) -> Res {
    let (width, height) = image.dimensions();
    let bounds = path.bounds();
    // the part of the image to paint on
    let span = |from: f32, to: f32, size: usize| {
        let start = (from.floor() - 1.0).max(0.0) as usize;
        let end = ((to.ceil() + 1.0).max(0.0) as usize).min(size);
        (start < end).then(|| (start, end - start))
    };
    let (Some((x, w)), Some((y, h))) =
        (span(bounds.left(), bounds.right(), width), span(bounds.top(), bounds.bottom(), height))
    else {
        return Ok(());
    };

    let mut mask = Mask::new(w as u32, h as u32).ok_or("the image is too large to draw on")?;
    let position = Transform::from_translate(-(x as f32), -(y as f32));
    mask.fill_path(path, fill.rule, fill.antialias, position);
    if fill.grow > 0.0 {
        let stroke = Stroke {
            width: 2.0 * fill.grow,
            line_join: LineJoin::Miter,
            // right angles stay sharp, smaller ones don't become spikes
            miter_limit: 1.5,
            line_cap: LineCap::Square,
            dash: None,
        };
        if let Some(outline) = closed(path).and_then(|p| p.stroke(&stroke, 1.0)) {
            mask.fill_path(&outline, FillRule::Winding, fill.antialias, position);
        }
    }
    apply_clip(mask.data_mut(), fill.clip, width, (x, y), w);

    let mut canvas = Canvas::new(w, h)?;
    let mut source = tiny_skia::Paint { anti_alias: false, ..tiny_skia::Paint::default() };
    match paint.as_tile() {
        Ok((tile, opacity)) => {
            let (ox, oy) = (fill.origin.0 - x as i64, fill.origin.1 - y as i64);
            source.shader = Pattern::new(
                tile.as_ref(),
                SpreadMode::Repeat,
                FilterQuality::Nearest,
                opacity,
                Transform::from_translate(ox as f32, oy as f32),
            );
        }
        Err(color) => source.set_color(canvas_color(color)),
    }
    let area = Rect::from_xywh(0.0, 0.0, w as f32, h as f32).ok_or("invalid size")?;
    canvas.pixmap_mut().fill_rect(area, &source, Transform::identity(), Some(&mask));
    canvas.blend(image, CompositeMethod::Over, (x, y))
}

/// Multiply a part `width` pixels wide at `position` by the clip of the whole image
fn apply_clip(
    part: &mut [u8], clip: Option<&Clip>, image_width: usize, position: (usize, usize),
    width: usize,
) {
    let Some(clip) = clip else { return };
    for (row, y) in part.chunks_exact_mut(width).zip(position.1..) {
        let start = y * image_width + position.0;
        for (value, clip) in row.iter_mut().zip(&clip.data[start..]) {
            *value = ((u16::from(*value) * u16::from(*clip) + 127) / 255) as u8;
        }
    }
}

/// Run `$body` with `$t` as the image's sample type and `$max` as its white
macro_rules! for_samples {
    ($image:expr, $t:ident, $max:ident => $body:expr) => {
        match $image.depth().bit_type() {
            BitType::U8 => {
                type $t = u8;
                let $max = 255.0_f32;
                $body
            }
            BitType::U16 => {
                type $t = u16;
                let $max = 65535.0_f32;
                $body
            }
            BitType::F32 => {
                type $t = f32;
                let $max = 1.0_f32;
                $body
            }
            other => return Err(format!("drawing on {other:?} images is not supported").into()),
        }
    };
}

pub(super) trait Sample: Copy {
    fn level(self) -> f32;
    fn from_level(v: f32) -> Self;
}
impl Sample for u8 {
    fn level(self) -> f32 {
        f32::from(self)
    }
    fn from_level(v: f32) -> u8 {
        v.round() as u8
    }
}
impl Sample for u16 {
    fn level(self) -> f32 {
        f32::from(self)
    }
    fn from_level(v: f32) -> u16 {
        v.round() as u16
    }
}
impl Sample for f32 {
    fn level(self) -> f32 {
        self
    }
    fn from_level(v: f32) -> f32 {
        v
    }
}

/// A color and where it is, from 0 to 1
pub(super) type Stop = (Rgba, f32);

/// Fill the image with a gradient: from the center outwards, or from top to bottom (left
/// to right if it is one pixel high), which are the directions ImageMagick has
pub(super) fn gradient(image: &mut Image, stops: &[Stop], radial: bool) -> Res {
    let mut stops = stops.to_vec();
    stops.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (w, h) = image.dimensions();
    let (mx, my) = (w as f32 - 1.0, h as f32 - 1.0);
    let color_at = |offset: f32| -> Rgba {
        let next = stops.iter().position(|s| offset < s.1).unwrap_or(stops.len());
        if next == 0 {
            return stops[0].0;
        }
        let (a, a_at) = stops[next - 1];
        let Some(&(b, b_at)) = stops.get(next) else { return a };
        let t = (offset - a_at) / (b_at - a_at);
        // mixed by how visible each one is
        let alpha = a[3] + (b[3] - a[3]) * t;
        let mix = |c: usize| (a[c] * a[3] * (1.0 - t) + b[c] * b[3] * t) / alpha.max(1e-6);
        [mix(0), mix(1), mix(2), alpha]
    };
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (x, y) = (x as f32, y as f32);
            let offset = if radial {
                let radius = (mx.max(my) / 2.0).max(1e-6);
                (x - mx / 2.0).hypot(y - my / 2.0) / radius
            } else if h > 1 {
                y / my
            } else {
                x / mx.max(1.0)
            };
            pixels.extend(color_at(offset));
        }
    }
    let mut layer = Image::from_f32(&pixels, w, h, ColorSpace::RGBA);
    layer.convert_depth(image.depth())?;
    Composite::new(CompositeMethod::Over, (0, 0)).composite(&layer, image)
}

pub(super) use for_samples;
