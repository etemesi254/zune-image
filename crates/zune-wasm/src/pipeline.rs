/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! What a pipeline will do.
//!
//! Every method adds a step, and the steps run in the order they were added,
//! sharp's methods and zune's own alike: `extend` before `resize` pads the
//! original, after it the resized image. Only the output settings, the
//! colourspace and depth that `toColourspace` and `toDepth` ask for, apply at
//! the end, after every step. [`Baton`] holds the steps and [`Baton::run`]
//! runs them.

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
use crate::ops::{add_alpha, composite, to_grey, Layer, Op, OpReport, Target};

/// One step of a pipeline
#[derive(Clone)]
pub enum Stage {
    /// An operation of sharp's that [`Op`] carries out
    Op(Op),
    Resize(ResizeSpec),
    /// A rotation, clockwise; multiples of 90 degrees turn the image exactly
    Rotate {
        angle: f64,
        background: Rgba,
    },
    Flip(FlipDirection),
    AutoOrient,
    Greyscale,
    Composite(Vec<Layer>),
    /// One of zune's own operations
    Extra(Step),
}

/// The steps of a pipeline and its output settings; see the module docs
#[derive(Clone, Default)]
pub struct Baton {
    pub steps: Vec<Stage>,
    /// The output's colourspace
    pub colourspace: Option<Target>,
    /// The output's depth
    pub depth: Option<BitDepth>,
}

/// What running a pipeline reports to the encoder
#[derive(Default, Clone, Copy)]
pub struct Report {
    pub trim_offset: Option<(i64, i64)>,
}

impl Baton {
    pub fn push(&mut self, stage: Stage) {
        self.steps.push(stage);
    }

    /// Run every step, in the order they were added
    pub fn run(&self, image: &mut Image, auto_orient: bool) -> Result<Report, ImageErrors> {
        let mut ops = OpReport::default();
        // `{ autoOrient: true }` when opening applies to the input itself
        if auto_orient {
            AutoOrient.execute(image)?;
        }
        for stage in &self.steps {
            match stage {
                Stage::Op(op) => op.apply(image, &mut ops)?,
                Stage::Resize(spec) => {
                    let (w, h) = image.dimensions();
                    let size = spec.scaled(w, h);
                    if size != (w, h) {
                        Resize::new(ResizeDimensions::Exact(size.0, size.1), spec.kernel)
                            .execute(image)?;
                    }
                    crop_or_embed(image, spec)?;
                }
                Stage::Rotate { angle, background } => {
                    let quarter = angle.fract() == 0.0 && (*angle as i64) % 90 == 0;
                    if quarter {
                        let a = (*angle as i64).rem_euclid(360);
                        if a != 0 {
                            Rotate::new(a as f32).execute(image)?;
                        }
                    } else {
                        Op::Rotate {
                            angle: *angle as f32,
                            background: *background,
                        }
                        .apply(image, &mut ops)?;
                    }
                }
                Stage::Flip(direction) => Flip::new(*direction).execute(image)?,
                Stage::AutoOrient => AutoOrient.execute(image)?,
                Stage::Greyscale => to_grey(image)?,
                Stage::Composite(layers) => composite(image, layers)?,
                Stage::Extra(step) => step(image)?,
            }
        }
        // a channel mask is for the steps; the output conversion is for every channel
        image.set_channel_mask(ChannelMask::ALL);
        to_output_colourspace(image, self.colourspace, self.depth)?;
        Ok(Report {
            trim_offset: ops.trim_offset,
        })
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

#[cfg(test)]
mod tests {
    use zune_core::colorspace::ColorSpace;
    use zune_image::image::Image;
    use zune_imageprocs::flip::FlipDirection;

    use super::{Baton, Stage};
    use crate::color::Rgba;
    use crate::geometry::{ExtendMode, Fit, ResizeSpec};
    use crate::ops::{gravity, kernel, Op};

    fn extend(n: usize) -> Stage {
        Stage::Op(Op::Extend {
            sides: [n; 4],
            mode: ExtendMode::Background,
            background: Rgba::BLACK,
        })
    }

    fn width(w: usize) -> Stage {
        Stage::Resize(ResizeSpec {
            width: Some(w),
            height: None,
            fit: Fit::parse("cover").unwrap(),
            position: gravity("centre").unwrap(),
            background: Rgba::BLACK,
            kernel: kernel("lanczos3").unwrap(),
            without_enlargement: false,
            without_reduction: false,
        })
    }

    fn run(steps: Vec<Stage>) -> Image {
        let mut image = Image::fill(200_u8, ColorSpace::RGB, 100, 50);
        let baton = Baton {
            steps,
            ..Baton::default()
        };
        baton.run(&mut image, false).unwrap();
        image
    }

    #[test]
    fn steps_run_in_the_order_they_were_added() {
        // padded then resized, or resized then padded
        assert_eq!(run(vec![extend(10), width(60)]).dimensions().0, 60);
        assert_eq!(run(vec![width(60), extend(10)]).dimensions(), (80, 50));
        // a rotation after a resize turns the resized image
        let turned = run(vec![
            width(60),
            Stage::Rotate {
                angle: 90.0,
                background: Rgba::BLACK,
            },
        ]);
        assert_eq!(turned.dimensions(), (30, 60));
    }

    #[test]
    fn a_step_added_twice_runs_twice() {
        assert_eq!(run(vec![extend(5), extend(5)]).dimensions(), (120, 70));
    }

    #[test]
    fn flips_and_rotations_follow_the_calls() {
        let mut image = Image::fill(0_u8, ColorSpace::Luma, 3, 2);
        // a marker in the top-left corner
        image.frames_mut()[0].channels_vec()[0]
            .reinterpret_as_mut::<u8>()
            .unwrap()[0] = 255;
        let corner = |steps: Vec<Stage>| {
            let mut copy = image.clone();
            Baton {
                steps,
                ..Baton::default()
            }
            .run(&mut copy, false)
            .unwrap();
            let pixels = copy.flatten_to_u8().remove(0);
            let w = copy.dimensions().0;
            pixels
                .iter()
                .position(|&p| p == 255)
                .map(|i| (i % w, i / w))
        };
        let quarter = || Stage::Rotate {
            angle: 90.0,
            background: Rgba::BLACK,
        };
        // flipped to the bottom-left, then turned clockwise: top-left
        assert_eq!(
            corner(vec![Stage::Flip(FlipDirection::Vertical), quarter()]),
            Some((0, 0))
        );
        // turned to the top-right, then flipped: bottom-right
        assert_eq!(
            corner(vec![quarter(), Stage::Flip(FlipDirection::Vertical)]),
            Some((1, 2))
        );
    }
}
