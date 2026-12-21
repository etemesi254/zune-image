/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! What a pipeline will do, and the order it does it in.
//!
//! As in sharp, each method sets one option, a later call replacing an
//! earlier one, and the image goes through the steps in a fixed order: a
//! resize, rotation or extend means the same thing wherever it is called.
//! [`Baton`] holds the options and [`Baton::run`] runs the steps.

use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_image::channel_mask::ChannelMask;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::auto_orient::AutoOrient;
use zune_imageprocs::crop::Crop;
use zune_imageprocs::flip::{Flip, FlipDirection};
use zune_imageprocs::pad::{Pad, PadMethod};
use zune_imageprocs::resize::{Resize, ResizeDimensions};
use zune_imageprocs::rotate::Rotate;

use crate::color::Rgba;
use crate::extra::Step;
use crate::geometry::{Canvas, ResizeSpec};
use crate::ops::{add_alpha, composite, to_grey, ChannelSelect, Layer, Op, OpReport, Target};

/// The options of a pipeline, one per step; see the module docs
#[derive(Clone, Default)]
pub struct Baton {
    /// A rotation by a multiple of 90 degrees
    pub angle: i32,
    /// A rotation by any other angle, and the background it shows
    pub rotation: Option<(f32, Rgba)>,
    /// Rotate (and flip) before trim, extract and resize
    pub rotate_before: bool,
    pub flip: bool,
    pub flop: bool,
    pub trim: Option<Op>,
    pub extract_pre: Option<Op>,
    pub extract_post: Option<Op>,
    pub resize: Option<ResizeSpec>,
    pub flatten: Option<Rgba>,
    pub gamma: Option<f32>,
    pub greyscale: bool,
    pub affine: Option<Op>,
    pub extend: Option<Op>,
    pub median: Option<Op>,
    pub threshold: Option<Op>,
    pub dilate: Option<Op>,
    pub erode: Option<Op>,
    pub blur: Option<Op>,
    pub convolve: Option<Op>,
    pub recomb: Option<Op>,
    pub modulate: Option<Op>,
    pub sharpen: Option<Op>,
    pub composite: Vec<Layer>,
    pub linear: Option<Op>,
    pub normalise: Option<Op>,
    pub tint: Option<Op>,
    pub remove_alpha: bool,
    pub ensure_alpha: Option<f32>,
    pub extract_channel: Option<ChannelSelect>,
    pub colourspace: Option<Target>,
    pub negate: Option<Op>,
    /// Operations sharp doesn't have, run in this order
    pub extra: Vec<Step>,
    /// The output's depth
    pub depth: Option<BitDepth>,
}

/// What running a pipeline reports to the encoder
#[derive(Default, Clone, Copy)]
pub struct Report {
    pub trim_offset: Option<(i64, i64)>,
}

impl Baton {
    fn rotation_expected(&self) -> bool {
        self.angle.rem_euclid(360) != 0 || self.rotation.is_some()
    }

    pub fn set_resize(&mut self, spec: ResizeSpec) {
        self.resize = Some(spec);
        if self.rotation_expected() {
            self.rotate_before = true;
        }
    }

    /// `rotate(angle)`: a later rotation replaces an earlier one
    pub fn set_rotate(&mut self, angle: f64, background: Rgba) {
        self.angle = 0;
        self.rotation = None;
        if angle.fract() == 0.0 && (angle as i64) % 90 == 0 {
            self.angle = ((angle as i64) % 360) as i32;
        } else {
            self.rotation = Some((angle as f32, background));
        }
    }

    /// `extract(region)`: before the resize if none is set yet, else after
    pub fn set_extract(&mut self, op: Op) {
        if self.resize.is_some() || self.extract_pre.is_some() {
            self.extract_post = Some(op);
        } else {
            self.extract_pre = Some(op);
            if self.rotation_expected() {
                self.rotate_before = true;
            }
        }
    }

    pub fn set_trim(&mut self, op: Op) {
        self.trim = Some(op);
        if self.rotation_expected() {
            self.rotate_before = true;
        }
    }

    /// Run every step in order
    pub fn run(&self, image: &mut Image, auto_orient: bool) -> Result<Report, ImageErrors> {
        let mut report = Report::default();
        let mut ops = OpReport::default();

        if auto_orient {
            AutoOrient.execute(image)?;
        }
        let rotate_step = |image: &mut Image| -> Result<(), ImageErrors> {
            if self.flip {
                Flip::new(FlipDirection::Vertical).execute(image)?;
            }
            if self.flop {
                Flip::new(FlipDirection::Horizontal).execute(image)?;
            }
            match self.angle.rem_euclid(360) {
                0 => {}
                a => Rotate::new(a as f32).execute(image)?,
            }
            if let Some((angle, background)) = self.rotation {
                Op::Rotate { angle, background }.apply(image, &mut OpReport::default())?;
            }
            Ok(())
        };
        if self.rotate_before {
            rotate_step(image)?;
        }
        if let Some(op) = &self.trim {
            op.apply(image, &mut ops)?;
            report.trim_offset = ops.trim_offset;
        }
        if let Some(op) = &self.extract_pre {
            op.apply(image, &mut ops)?;
        }
        if let Some(background) = self.flatten {
            Op::Flatten(background).apply(image, &mut ops)?;
        }
        if let Some(gamma) = self.gamma {
            Op::Gamma(gamma).apply(image, &mut ops)?;
        }
        if self.greyscale {
            to_grey(image)?;
        }
        if let Some(spec) = &self.resize {
            let (w, h) = image.dimensions();
            let size = spec.scaled(w, h);
            if size != (w, h) {
                Resize::new(ResizeDimensions::Exact(size.0, size.1), spec.kernel).execute(image)?;
            }
        }
        if !self.rotate_before {
            rotate_step(image)?;
        }
        if let Some(spec) = &self.resize {
            crop_or_embed(image, spec)?;
        }
        let steps = [
            &self.extract_post,
            &self.affine,
            &self.extend,
            &self.median,
            &self.threshold,
            &self.dilate,
            &self.erode,
            &self.blur,
            &self.convolve,
            &self.recomb,
            &self.modulate,
            &self.sharpen,
        ];
        for op in steps.into_iter().flatten() {
            op.apply(image, &mut ops)?;
        }
        if !self.composite.is_empty() {
            composite(image, &self.composite)?;
        }
        for op in [&self.linear, &self.normalise, &self.tint]
            .into_iter()
            .flatten()
        {
            op.apply(image, &mut ops)?;
        }
        if self.remove_alpha {
            Op::RemoveAlpha.apply(image, &mut ops)?;
        }
        if let Some(alpha) = self.ensure_alpha {
            Op::EnsureAlpha(alpha).apply(image, &mut ops)?;
        }
        for step in &self.extra {
            step(image)?;
        }
        // the mask is for the operations above
        image.set_channel_mask(ChannelMask::ALL);
        to_output_colourspace(image, self.colourspace, self.depth)?;
        if let Some(select) = self.extract_channel {
            Op::ExtractChannel(select).apply(image, &mut ops)?;
        }
        if let Some(op) = &self.negate {
            op.apply(image, &mut ops)?;
        }
        Ok(report)
    }
}

/// The second half of a resize: crop (cover) or embed (contain) to the
/// requested size
fn crop_or_embed(image: &mut Image, spec: &ResizeSpec) -> Result<(), ImageErrors> {
    let (w, h) = image.dimensions();
    let tw = spec.width.unwrap_or(w);
    let th = spec.height.unwrap_or(h);
    if (w, h) == (tw, th) {
        return Ok(());
    }
    match spec.fit.canvas() {
        Canvas::Embed => {
            let (ow, oh) = (w.max(tw), h.max(th));
            let (x, y) = spec
                .position
                .offset((ow as i64, oh as i64), (w as i64, h as i64));
            let (left, top) = (x.max(0) as usize, y.max(0) as usize);
            if spec.background.alpha() < 1.0 {
                add_alpha(image)?;
            }
            Pad::new_sides(left, top, ow - w - left, oh - h - top, PadMethod::Constant)
                .with_fill_rgba(spec.background.0)
                .execute(image)
        }
        Canvas::Crop => {
            let (cw, ch) = (tw.min(w), th.min(h));
            let (x, y) = spec
                .position
                .offset((w as i64, h as i64), (cw as i64, ch as i64));
            Crop::new(cw, ch, x.max(0) as usize, y.max(0) as usize).execute(image)
        }
        _ => Ok(()),
    }
}

/// Output is 8-bit unless `toDepth` asks for another depth, or `toColourspace`
/// for 16-bit
fn to_output_colourspace(
    image: &mut Image, target: Option<Target>, depth: Option<BitDepth>,
) -> Result<(), ImageErrors> {
    let alpha = image.colorspace().has_alpha();
    let colorspace = match target {
        None => None,
        Some(Target::Srgb | Target::Rgb16) => {
            Some(if alpha { ColorSpace::RGBA } else { ColorSpace::RGB })
        }
        Some(Target::BlackWhite | Target::Grey16) => {
            Some(if alpha { ColorSpace::LumaA } else { ColorSpace::Luma })
        }
        Some(Target::Cmyk) => Some(ColorSpace::CMYK),
        Some(Target::Other(colorspace)) => Some(colorspace),
    };
    if let Some(to) = colorspace {
        if matches!(to, ColorSpace::HSL | ColorSpace::HSV) {
            image.convert_depth(BitDepth::Float32)?;
        }
        if image.colorspace() != to {
            image.convert_color(to)?;
        }
    }
    let depth = depth.unwrap_or(match target {
        Some(Target::Rgb16 | Target::Grey16) => BitDepth::Sixteen,
        _ => BitDepth::Eight,
    });
    if image.depth() != depth {
        image.convert_depth(depth)?;
    }
    Ok(())
}
