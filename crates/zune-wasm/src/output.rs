/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Encoding the result: the output format and its options, and the `info`
//! that comes back with the data.

use std::rc::Rc;

use serde::Serialize;
use zune_core::bit_depth::BitDepth;
use zune_core::options::{EncoderOptions, PngCompression};
use zune_image::codecs::ImageFormat;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;

use crate::color::Rgba;
use crate::ops::{Op, OpReport};
use crate::options::{Delay, FormatOptions};

/// Output formats
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum OutFormat {
    Encoded(ImageFormat),
    Raw,
}

impl OutFormat {
    /// A format from sharp's name for it
    pub fn parse(name: &str) -> Result<OutFormat, String> {
        let format = match name.to_ascii_lowercase().as_str() {
            "jpeg" | "jpg" | "jpe" => ImageFormat::JPEG,
            "png" => ImageFormat::PNG,
            "webp" => ImageFormat::WEBP,
            "gif" => ImageFormat::GIF,
            "tiff" | "tif" => ImageFormat::TIFF,
            "tga" => ImageFormat::TGA,
            "jxl" => ImageFormat::JPEG_XL,
            "qoi" => ImageFormat::QOI,
            "ppm" => ImageFormat::PPM,
            "bmp" => ImageFormat::BMP,
            "hdr" => ImageFormat::HDR,
            "farbfeld" => ImageFormat::Farbfeld,
            "raw" => return Ok(OutFormat::Raw),
            "avif" | "heif" | "heic" | "jp2" | "svg" | "pdf" | "dz" | "v" => {
                return Err(format!(
                    "Unsupported output format {name:?}: zune has no encoder for it"
                ))
            }
            other => return Err(format!("Unsupported output format {other:?}")),
        };
        if !format.has_encoder() {
            return Err(format!(
                "Unsupported output format {name:?}: not compiled in"
            ));
        }
        Ok(OutFormat::Encoded(format))
    }

    pub fn name(self) -> &'static str {
        match self {
            OutFormat::Raw => "raw",
            OutFormat::Encoded(f) => crate::input::format_name(f),
        }
    }
}

/// The output format and how to write it
#[derive(Clone, Default)]
pub struct Output {
    pub format: Option<OutFormat>,
    pub options: FormatOptions,
    pub keep_metadata: bool,
    /// A profile to embed
    pub icc: Option<Rc<Vec<u8>>>,
    /// The depth raw output has unless its options say otherwise
    pub raw_depth: Option<BitDepth>,
}

/// What `toBuffer({ resolveWithObject: true })` reports
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub format: &'static str,
    pub size: usize,
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub premultiplied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_height: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trim_offset_left: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trim_offset_top: Option<i64>,
}

/// sharp's `compressionLevel` (0-9) as zune's PNG compression
fn png_compression(level: f64) -> PngCompression {
    match level.round() as i64 {
        i64::MIN..=0 => PngCompression::NoCompression,
        1 | 2 => PngCompression::Fastest,
        3 => PngCompression::Fast,
        4..=6 => PngCompression::Balanced,
        _ => PngCompression::High,
    }
}

fn clamp_u8(v: f64, lo: f64, hi: f64) -> u8 {
    v.round().clamp(lo, hi) as u8
}

/// Set each frame's delay, in milliseconds
pub fn set_delays(image: &mut Image, delay: &Delay) -> Result<(), ImageErrors> {
    let count = image.frames_len();
    let delays: Vec<f64> = match delay {
        Delay::All(ms) => vec![*ms; count],
        Delay::PerFrame(list) if list.len() == count => list.clone(),
        Delay::PerFrame(list) => {
            return Err(ImageErrors::GenericString(format!(
                "Expected {count} delays, one per frame, but received {}",
                list.len()
            )))
        }
    };
    for (frame, ms) in image.frames_mut().iter_mut().zip(delays) {
        frame.set_duration(ms.max(0.0).round() as usize, 1000);
    }
    Ok(())
}

/// Encode `image`, returning the bytes and what was written. Formats that
/// can hold an animation (GIF, PNG) get every frame; others the first.
pub fn encode(
    mut image: Image, output: &Output, default_format: OutFormat,
) -> Result<(Vec<u8>, Info), ImageErrors> {
    let format = output.format.unwrap_or(default_format);
    let o = &output.options;
    let (width, height) = image.dimensions();
    let pages = image.frames_len();

    if let Some(icc) = &output.icc {
        image.metadata_mut().set_icc_chunk(icc.to_vec());
    }
    if pages > 1 {
        if let Some(loop_count) = o.loop_count {
            // as in sharp, 0 loops forever and n plays
            // the animation n times
            image
                .metadata_mut()
                .set_loop_count(Some(loop_count.max(0.0) as u32));
        }
        if let Some(delay) = &o.delay {
            set_delays(&mut image, delay)?;
        }
    }

    // GIF and PNG hold animations and raw output stacks the pages; the
    // other encoders write the first frame
    let animates = matches!(
        format,
        OutFormat::Raw | OutFormat::Encoded(ImageFormat::GIF | ImageFormat::PNG)
    );
    let pages = if animates { pages } else { 1 };

    let (data, channels) = match format {
        OutFormat::Raw => {
            let depth = match o.depth.as_deref() {
                None => output.raw_depth.unwrap_or(BitDepth::Eight),
                Some("uchar") | Some("char") => BitDepth::Eight,
                Some("ushort") | Some("short") => BitDepth::Sixteen,
                Some("float") => BitDepth::Float32,
                Some(other) => {
                    return Err(ImageErrors::GenericString(format!(
                        "Unsupported raw depth {other:?}"
                    )))
                }
            };
            if image.depth() != depth {
                image.convert_depth(depth)?;
            }
            let channels = image.colorspace().num_components();
            let mut data = Vec::new();
            for frame in image.frames_ref() {
                match depth {
                    BitDepth::Sixteen => {
                        for v in frame.flatten::<u16>() {
                            data.extend_from_slice(&v.to_ne_bytes());
                        }
                    }
                    BitDepth::Float32 => {
                        for v in frame.flatten::<f32>() {
                            data.extend_from_slice(&v.to_ne_bytes());
                        }
                    }
                    _ => data.extend(frame.flatten::<u8>()),
                }
            }
            (data, channels)
        }
        OutFormat::Encoded(f) => {
            if matches!(f, ImageFormat::JPEG | ImageFormat::HDR) && image.colorspace().has_alpha() {
                // formats without alpha get it flattened onto black
                Op::Flatten(Rgba([0.0, 0.0, 0.0, 1.0]))
                    .apply(&mut image, &mut OpReport::default())?;
            }
            // encoders start threads with std, which WebAssembly lacks even with the
            // `threads` feature (that runs rayon on Web Workers): they must not try
            let mut options = EncoderOptions::default()
                .set_strip_metadata(!output.keep_metadata)
                .set_num_threads(0);
            match f {
                ImageFormat::JPEG => {
                    options = options
                        .set_quality(clamp_u8(o.quality.unwrap_or(80.0), 1.0, 100.0))
                        .set_jpeg_encode_progressive(o.progressive.unwrap_or(false))
                        .set_jpeg_optimized_huffman_tables(
                            o.optimise_coding.or(o.optimize_coding).unwrap_or(false),
                        );
                }
                ImageFormat::PNG => {
                    options = options.set_png_compression_level(png_compression(
                        o.compression_level.unwrap_or(6.0),
                    ));
                }
                ImageFormat::GIF => {
                    options = options
                        .set_effort(clamp_u8(o.effort.unwrap_or(7.0), 1.0, 10.0))
                        .set_gif_dither(o.dither.unwrap_or(1.0) > 0.0);
                }
                ImageFormat::TIFF => {
                    options = options.set_effort(clamp_u8(o.effort.unwrap_or(4.0), 0.0, 9.0));
                }
                ImageFormat::WEBP => {
                    options = options
                        .set_quality(clamp_u8(o.quality.unwrap_or(80.0), 1.0, 100.0))
                        .set_effort(clamp_u8(o.effort.unwrap_or(4.0), 0.0, 6.0));
                }
                ImageFormat::JPEG_XL => {
                    options = options.set_effort(clamp_u8(o.effort.unwrap_or(7.0), 1.0, 9.0));
                    if let Some(q) = o.quality {
                        options = options.set_quality(clamp_u8(q, 1.0, 100.0));
                    }
                    if let Some(nits) = o.intensity_target {
                        options = options.set_intensity_target(nits);
                    }
                }
                _ => {}
            }
            let mut out = Vec::new();
            f.encode(&image, options, &mut out)?;
            (out, image.colorspace().num_components())
        }
    };
    let info = Info {
        format: format.name(),
        size: data.len(),
        width,
        // like sharp, the height of every page written
        height: height * pages,
        channels,
        premultiplied: false,
        page_height: (pages > 1).then_some(height),
        pages: (pages > 1).then_some(pages),
        trim_offset_left: None,
        trim_offset_top: None,
    };
    Ok((data, info))
}
