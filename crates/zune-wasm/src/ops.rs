/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! The operations of a pipeline. Each one is a zune_imageprocs operation (or
//! zune-image's own colorspace and depth conversion) with its arguments
//! translated from the JavaScript options.

use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::frame::Frame;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::affine::AffineTransform;
use zune_imageprocs::blur::Blur;
use zune_imageprocs::brighten::Brighten;
use zune_imageprocs::color_matrix::ColorMatrix;
use zune_imageprocs::composite::{Composite, CompositeMethod};
use zune_imageprocs::convolve::Convolve;
use zune_imageprocs::crop::Crop;
use zune_imageprocs::gamma::Gamma;
use zune_imageprocs::hsv_adjust::HsvAdjust;
use zune_imageprocs::invert::Invert;
use zune_imageprocs::median::MedianBlur;
use zune_imageprocs::pad::{Pad, PadMethod};
use zune_imageprocs::resize::ResizeMethod;
use zune_imageprocs::rotate::Rotate;
use zune_imageprocs::sharpen::Sharpen;
use zune_imageprocs::spatial::SpatialOps;
use zune_imageprocs::spatial_ops::SpatialOperations;
use zune_imageprocs::stretch_contrast::StretchContrast;
use zune_imageprocs::threshold::{Threshold, ThresholdMethod};
use zune_imageprocs::trim::Trim;

use crate::color::Rgba;
use crate::geometry::{ExtendMode, Gravity};

/// Colorspaces `toColourspace` converts to
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Target {
    Srgb,
    Rgb16,
    BlackWhite,
    Grey16,
    Cmyk,
    /// For raw output, as no encoder writes these
    Other(ColorSpace),
}

/// A channel for `extractChannel`
#[derive(Copy, Clone)]
pub enum ChannelSelect {
    Index(usize),
    Alpha,
}

/// One operation
#[derive(Clone)]
pub enum Op {
    Extend {
        sides: [usize; 4],
        mode: ExtendMode,
        background: Rgba,
    },
    Extract {
        left: usize,
        top: usize,
        width: usize,
        height: usize,
    },
    Trim {
        threshold: f32,
        margin: usize,
    },
    /// Rotation by any angle, clockwise
    Rotate {
        angle: f32,
        background: Rgba,
    },
    Affine {
        matrix: [f32; 4],
        odx: f32,
        ody: f32,
    },
    SharpenMild,
    Sharpen {
        sigma: f32,
        threshold: f32,
        amount: f32,
    },
    Median(usize),
    BlurBox,
    BlurGaussian(f32),
    Dilate(usize),
    Erode(usize),
    Flatten(Rgba),
    Gamma(f32),
    Negate {
        alpha: bool,
    },
    Normalise {
        lower: f32,
        upper: f32,
    },
    /// A square kernel of 3, 5 or 7
    Convolve {
        kernel: Vec<f32>,
        scale: f32,
    },
    Threshold {
        threshold: f32,
        greyscale: bool,
        method: ThresholdMethod,
    },
    Linear {
        a: Vec<f32>,
        b: Vec<f32>,
    },
    Recomb(Vec<Vec<f32>>),
    Modulate {
        brightness: f32,
        saturation: f32,
        hue: f32,
        lightness: f32,
    },
    Tint(Rgba),
    RemoveAlpha,
    EnsureAlpha(f32),
    ExtractChannel(ChannelSelect),
}

/// Information operations report back
#[derive(Default, Clone, Copy)]
pub struct OpReport {
    pub trim_offset: Option<(i64, i64)>,
}

impl Op {
    pub fn apply(&self, image: &mut Image, report: &mut OpReport) -> Result<(), ImageErrors> {
        match self {
            Op::Extend {
                sides,
                mode,
                background,
            } => {
                let [left, top, right, bottom] = *sides;
                let method = match mode {
                    ExtendMode::Background => PadMethod::Constant,
                    ExtendMode::Copy => PadMethod::Replicate,
                };
                if *mode == ExtendMode::Background && background.alpha() < 1.0 {
                    add_alpha(image)?;
                }
                Pad::new_sides(left, top, right, bottom, method)
                    .with_fill_rgba(background.0)
                    .execute(image)
            }
            Op::Extract {
                left,
                top,
                width,
                height,
            } => {
                let (w, h) = image.dimensions();
                if *width == 0 || *height == 0 || left + width > w || top + height > h {
                    return Err(ImageErrors::GenericStr("extract_area: bad extract area"));
                }
                Crop::new(*width, *height, *left, *top).execute(image)
            }
            Op::Trim { threshold, margin } => {
                let trim = Trim::new((threshold / 255.0).clamp(0.0, 1.0));
                if let Some((x, y, w, h)) = trim.bounding_box(image)? {
                    let (iw, ih) = image.dimensions();
                    let x0 = x.saturating_sub(*margin);
                    let y0 = y.saturating_sub(*margin);
                    let x1 = (x + w + margin).min(iw);
                    let y1 = (y + h + margin).min(ih);
                    Crop::new(x1 - x0, y1 - y0, x0, y0).execute(image)?;
                    report.trim_offset = Some((-(x0 as i64), -(y0 as i64)));
                }
                Ok(())
            }
            Op::Rotate { angle, background } => {
                let angle = angle.rem_euclid(360.0);
                if angle == 0.0 {
                    return Ok(());
                }
                if angle % 90.0 != 0.0 && background.alpha() < 1.0 {
                    add_alpha(image)?;
                }
                Rotate::new(angle)
                    .with_background_rgba(background.0)
                    .execute(image)
            }
            Op::Affine { matrix, odx, ody } => {
                AffineTransform::new(matrix[0], matrix[1], matrix[2], matrix[3], *odx, *ody)
                    .execute(image)
            }
            Op::SharpenMild => Sharpen::new(0.5, 0, 50).execute(image),
            Op::Sharpen {
                sigma,
                threshold,
                amount,
            } => {
                let max = image.depth().white_level();
                let threshold = (threshold / 100.0 * max).clamp(0.0, f32::from(u16::MAX)) as u16;
                let amount = (amount * 100.0).clamp(0.0, 255.0) as u8;
                Sharpen::new(*sigma, threshold, amount).execute(image)
            }
            Op::Median(size) => MedianBlur::new(size / 2).execute(image),
            Op::BlurBox => Convolve::try_new(vec![1.0; 9], 1.0 / 9.0)?.execute(image),
            Op::BlurGaussian(sigma) => Blur::new(*sigma).execute(image),
            Op::Dilate(width) => SpatialOps::new(*width, SpatialOperations::Maximum).execute(image),
            Op::Erode(width) => SpatialOps::new(*width, SpatialOperations::Minimum).execute(image),
            Op::Flatten(background) => flatten(image, *background),
            Op::Gamma(value) => {
                if (value - 1.0).abs() < 1e-6 {
                    return Ok(());
                }
                Gamma::new(*value).execute(image)
            }
            Op::Negate { alpha } => {
                if *alpha && image.colorspace().has_alpha() {
                    let mut m = [[0.0_f32; 5]; 4];
                    for (i, row) in m.iter_mut().enumerate() {
                        row[i] = -1.0;
                        row[4] = 1.0;
                    }
                    ColorMatrix::new(m).execute(image)
                } else {
                    Invert::new().execute(image)
                }
            }
            Op::Normalise { lower, upper } => {
                let (lo, hi) = luminance_percentiles(image, *lower, *upper)?;
                if hi - lo < 1e-6 {
                    return Ok(());
                }
                let max = image.depth().white_level();
                StretchContrast::new(lo * max, hi * max).execute(image)
            }
            Op::Convolve { kernel, scale } => {
                Convolve::try_new(kernel.clone(), 1.0 / scale)?.execute(image)
            }
            Op::Threshold {
                threshold,
                greyscale,
                method,
            } => {
                if *greyscale {
                    to_grey(image)?;
                }
                let max = image.depth().white_level();
                Threshold::new(threshold / 255.0 * max, *method).execute(image)
            }
            Op::Linear { a, b } => {
                // one value applies to each color channel; arrays go channel
                // by channel, a fourth value applying to alpha
                let len = a.len().max(b.len()).max(1);
                let value = |v: &[f32], c: usize, default: f32| {
                    if v.len() == 1 {
                        v[0]
                    } else {
                        v.get(c).copied().unwrap_or(default)
                    }
                };
                let mut m = identity();
                let count = if len == 1 { 3 } else { len.min(4) };
                for (c, row) in m.iter_mut().enumerate().take(count) {
                    row[c] = value(a, c, 1.0);
                    row[4] = value(b, c, 0.0) / 255.0;
                }
                ColorMatrix::new(m).execute(image)
            }
            Op::Recomb(rows) => {
                let mut m = identity();
                for (r, row) in rows.iter().enumerate() {
                    m[r][..row.len()].copy_from_slice(&row[..]);
                    if row.len() == 3 {
                        m[r][3] = 0.0;
                    }
                }
                ColorMatrix::new(m).execute(image)
            }
            Op::Modulate {
                brightness,
                saturation,
                hue,
                lightness,
            } => {
                HsvAdjust::new(*hue, *saturation, *brightness).execute(image)?;
                if *lightness != 0.0 {
                    Brighten::new((lightness / 100.0).clamp(-1.0, 1.0)).execute(image)?;
                }
                Ok(())
            }
            Op::Tint(color) => {
                // every color channel becomes the pixel's luminance, scaled by
                // the tint color so that luminance is kept
                let weights = [0.2126, 0.7152, 0.0722];
                let tint = [color.red(), color.green(), color.blue()];
                let tint_luma: f32 = tint.iter().zip(weights).map(|(t, w)| t * w).sum();
                let scale = if tint_luma > 0.0 { 1.0 / tint_luma } else { 0.0 };
                let mut m = identity();
                for c in 0..3 {
                    for k in 0..3 {
                        m[c][k] = weights[k] * tint[c] * scale;
                    }
                }
                ColorMatrix::new(m).execute(image)
            }
            Op::RemoveAlpha => {
                let to = match image.colorspace() {
                    ColorSpace::RGBA => ColorSpace::RGB,
                    ColorSpace::LumaA => ColorSpace::Luma,
                    _ => return Ok(()),
                };
                image.convert_color(to)
            }
            Op::EnsureAlpha(alpha) => {
                if image.colorspace().has_alpha() {
                    return Ok(());
                }
                add_alpha(image)?;
                if *alpha < 1.0 {
                    let mut m = identity();
                    m[3][3] = 0.0;
                    m[3][4] = *alpha;
                    ColorMatrix::new(m).execute(image)?;
                }
                Ok(())
            }
            Op::ExtractChannel(select) => extract_channel(image, *select),
        }
    }
}

fn identity() -> [[f32; 5]; 4] {
    let mut m = [[0.0_f32; 5]; 4];
    for (i, row) in m.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    m
}

/// Convert to grey, keeping alpha
pub fn to_grey(image: &mut Image) -> Result<(), ImageErrors> {
    let to = if image.colorspace().has_alpha() {
        ColorSpace::LumaA
    } else {
        ColorSpace::Luma
    };
    if image.colorspace() != to {
        image.convert_color(to)?;
    }
    Ok(())
}

/// Add an opaque alpha channel if there is none
pub fn add_alpha(image: &mut Image) -> Result<(), ImageErrors> {
    let to = match image.colorspace() {
        ColorSpace::Luma => ColorSpace::LumaA,
        ColorSpace::RGBA | ColorSpace::LumaA => return Ok(()),
        _ => ColorSpace::RGBA,
    };
    image.convert_color(to)
}

/// An image of one color, the size, depth and colorspace given
pub fn solid(
    width: usize, height: usize, depth: BitDepth, colorspace: ColorSpace, color: Rgba,
) -> Result<Image, ImageErrors> {
    let mut image = Image::fill(0_u8, ColorSpace::RGBA, width, height);
    let mut m = [[0.0_f32; 5]; 4];
    for (c, row) in m.iter_mut().enumerate() {
        row[4] = color.0[c];
    }
    ColorMatrix::new(m).execute(&mut image)?;
    if depth != BitDepth::Eight {
        image.convert_depth(depth)?;
    }
    if colorspace != ColorSpace::RGBA {
        image.convert_color(colorspace)?;
    }
    Ok(image)
}

/// Merge alpha onto a background color and drop it
fn flatten(image: &mut Image, background: Rgba) -> Result<(), ImageErrors> {
    let without = match image.colorspace() {
        ColorSpace::RGBA => ColorSpace::RGB,
        ColorSpace::LumaA => ColorSpace::Luma,
        _ => return Ok(()),
    };
    let (w, h) = image.dimensions();
    let mut source = image.clone();
    source.convert_color(ColorSpace::RGBA)?;
    let opaque = Rgba([background.red(), background.green(), background.blue(), 1.0]);
    let mut canvas = solid(w, h, image.depth(), ColorSpace::RGBA, opaque)?;
    Composite::new(CompositeMethod::Over, (0, 0)).composite(&source, &mut canvas)?;
    canvas.convert_color(without)?;
    *image = canvas;
    Ok(())
}

/// The `lower` and `upper` percentiles of the image's luminance, 0 to 1
fn luminance_percentiles(image: &Image, lower: f32, upper: f32) -> Result<(f32, f32), ImageErrors> {
    let mut grey = image.clone();
    grey.convert_color(ColorSpace::Luma)?;
    grey.convert_depth(BitDepth::Eight)?;
    let mut histogram = [0_u64; 256];
    for frame in grey.frames_ref() {
        for &v in frame.channels_ref(ColorSpace::Luma, false)[0].reinterpret_as::<u8>()? {
            histogram[usize::from(v)] += 1;
        }
    }
    let total: u64 = histogram.iter().sum();
    let percentile = |pct: f32| -> f32 {
        let target = f64::from(pct) / 100.0 * total as f64;
        let mut sum = 0;
        for (i, &count) in histogram.iter().enumerate() {
            sum += count;
            if sum as f64 >= target {
                return i as f32 / 255.0;
            }
        }
        1.0
    };
    Ok((percentile(lower), percentile(upper)))
}

/// Keep one channel as a grey image
fn extract_channel(image: &mut Image, select: ChannelSelect) -> Result<(), ImageErrors> {
    let colorspace = image.colorspace();
    let n = colorspace.num_components();
    let index = match select {
        ChannelSelect::Alpha | ChannelSelect::Index(3) if colorspace.has_alpha() => n - 1,
        ChannelSelect::Alpha => {
            return Err(ImageErrors::GenericStr(
                "Cannot extract the alpha channel from an image without one",
            ))
        }
        ChannelSelect::Index(i) if i < n => i,
        ChannelSelect::Index(i) => {
            return Err(ImageErrors::GenericString(format!(
                "Cannot extract channel {i} from image with channels 0-{}",
                n - 1
            )))
        }
    };
    let (w, h) = image.dimensions();
    let depth = image.depth();
    let frames: Vec<Frame> = image
        .frames_ref()
        .iter()
        .map(|frame| {
            Frame::new_with_duration(
                vec![frame.channels_ref(colorspace, false)[index].clone()],
                frame.numerator(),
                frame.denominator(),
            )
        })
        .collect();
    let mut out = Image::new_frames(frames, depth, w, h, ColorSpace::Luma);
    *out.metadata_mut() = image.metadata().clone();
    out.metadata_mut().set_colorspace(ColorSpace::Luma);
    *image = out;
    Ok(())
}

/// One image drawn over another by `composite`
#[derive(Clone)]
pub struct Layer {
    pub image: Image,
    pub blend: CompositeMethod,
    pub gravity: Gravity,
    pub position: Option<(i64, i64)>,
    pub tile: bool,
}

/// zune_imageprocs' composite methods, by their sharp names
pub fn blend(name: &str) -> Result<CompositeMethod, String> {
    Ok(match name {
        "clear" => CompositeMethod::Clear,
        "source" => CompositeMethod::Src,
        "over" => CompositeMethod::Over,
        "in" => CompositeMethod::SrcIn,
        "out" => CompositeMethod::SrcOut,
        "atop" => CompositeMethod::SrcAtop,
        "dest" => CompositeMethod::Dst,
        "dest-over" => CompositeMethod::DstOver,
        "dest-in" => CompositeMethod::DstIn,
        "dest-out" => CompositeMethod::DstOut,
        "dest-atop" => CompositeMethod::DstAtop,
        "xor" => CompositeMethod::Xor,
        "add" => CompositeMethod::Add,
        "saturate" => CompositeMethod::Saturate,
        "multiply" => CompositeMethod::Multiply,
        "screen" => CompositeMethod::Screen,
        "overlay" => CompositeMethod::Overlay,
        "darken" => CompositeMethod::Darken,
        "lighten" => CompositeMethod::Lighten,
        "colour-dodge" | "color-dodge" => CompositeMethod::ColorDodge,
        "colour-burn" | "color-burn" => CompositeMethod::ColorBurn,
        "hard-light" => CompositeMethod::HardLight,
        "soft-light" => CompositeMethod::SoftLight,
        "difference" => CompositeMethod::Difference,
        "exclusion" => CompositeMethod::Exclusion,
        other => return Err(format!("Unsupported blend {other:?}"))
    })
}

/// Draw each layer over the image, in order. The result has alpha.
pub fn composite(image: &mut Image, layers: &[Layer]) -> Result<(), ImageErrors> {
    add_alpha(image)?;
    if image.colorspace() == ColorSpace::LumaA {
        image.convert_color(ColorSpace::RGBA)?;
    }
    let (w, h) = image.dimensions();
    for layer in layers {
        let mut overlay = layer.image.clone();
        if overlay.colorspace() != ColorSpace::RGBA {
            overlay.convert_color(ColorSpace::RGBA)?;
        }
        if overlay.depth() != image.depth() {
            overlay.convert_depth(image.depth())?;
        }
        let (ow, oh) = overlay.dimensions();
        if !layer.tile && (ow > w || oh > h) {
            return Err(ImageErrors::GenericStr(
                "Image to composite must have same dimensions or smaller",
            ));
        }
        let mut origins = Vec::new();
        if layer.tile {
            for y in (0..h).step_by(oh.max(1)) {
                for x in (0..w).step_by(ow.max(1)) {
                    origins.push((x, y));
                }
            }
        } else {
            let (x, y) = layer.position.unwrap_or_else(|| {
                layer
                    .gravity
                    .offset((w as i64, h as i64), (ow as i64, oh as i64))
            });
            origins.push((x.max(0) as usize, y.max(0) as usize));
        }
        for origin in origins {
            Composite::new(layer.blend, origin).composite(&overlay, image)?;
        }
    }
    Ok(())
}

/// sharp's kernel names, as zune's resize methods
pub fn kernel(name: &str) -> Result<ResizeMethod, String> {
    Ok(match name {
        "nearest" => ResizeMethod::Nearest,
        "linear" => ResizeMethod::Bilinear,
        "cubic" => ResizeMethod::CatmullRom,
        "mitchell" => ResizeMethod::Mitchell,
        "lanczos2" => ResizeMethod::Lanczos2,
        // not in sharp
        "bicubic" => ResizeMethod::Bicubic,
        "bspline" => ResizeMethod::BSpline,
        "hermite" => ResizeMethod::Hermite,
        "sinc" => ResizeMethod::Sinc,
        "box" => ResizeMethod::Box,
        // zune has no Magic Kernel Sharp; Lanczos 3 is the closest
        "lanczos3" | "mks2013" | "mks2021" => ResizeMethod::Lanczos3,
        other => return Err(format!("Unsupported kernel {other:?}")),
    })
}

/// sharp's gravity names
pub fn gravity(name: &str) -> Result<Gravity, String> {
    Ok(match name {
        "centre" | "center" | "entropy" | "attention" => Gravity::Centre,
        "north" | "top" => Gravity::North,
        "northeast" | "right top" => Gravity::NorthEast,
        "east" | "right" => Gravity::East,
        "southeast" | "right bottom" => Gravity::SouthEast,
        "south" | "bottom" => Gravity::South,
        "southwest" | "left bottom" => Gravity::SouthWest,
        "west" | "left" => Gravity::West,
        "northwest" | "left top" => Gravity::NorthWest,
        other => return Err(format!("Unsupported position {other:?}")),
    })
}
