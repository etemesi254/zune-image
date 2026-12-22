/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Where pixels come from: encoded bytes, raw pixels or a blank image; and
//! what `metadata()` and `stats()` report about them.

use std::num::NonZeroU32;
use std::rc::Rc;

use serde::Serialize;
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, JpegScale};
use zune_image::codecs::ImageFormat;
use zune_image::errors::ImageErrors;
use zune_image::frame::Frame;
use zune_image::image::Image;
use zune_image::metadata::ImageMetadata;

use crate::options::{ConstructorOptions, CreateOptions, NumberOrBool, RawOptions};
use zune_image::traits::OperationsTrait;
use zune_imageprocs::convolve::Convolve;

/// sharp's default pixel limit, 0x3FFF * 0x3FFF
pub const DEFAULT_PIXEL_LIMIT: u64 = 268_402_689;

#[derive(Clone)]
pub enum Source {
    Encoded(Rc<Vec<u8>>),
    Raw(Rc<Vec<u8>>, RawOptions),
    Create(CreateOptions),
    Image(Rc<Image>),
}

/// An input and how to read it
#[derive(Clone)]
pub struct Input {
    pub source: Source,
    pub strict: bool,
    /// 0 for no limit
    pub pixel_limit: u64,
    /// Frames to read, -1 for all
    pub pages: i64,
    pub page: usize,
    pub auto_orient: bool,
    /// Eighths of the size to decode JPEGs at
    pub jpeg_scale: Option<JpegScale>,
}

fn colorspace_for_channels(channels: u8) -> Result<ColorSpace, String> {
    Ok(match channels {
        1 => ColorSpace::Luma,
        2 => ColorSpace::LumaA,
        3 => ColorSpace::RGB,
        4 => ColorSpace::RGBA,
        n => match NonZeroU32::new(u32::from(n)) {
            Some(bands) => ColorSpace::MultiBand(bands),
            None => return Err("Expected at least 1 channel but received 0".to_string()),
        },
    })
}

/// Split pixels stacked vertically into frames of `page_height` rows
fn split_pages(
    pixels: &[u8], width: usize, height: usize, colorspace: ColorSpace, depth: BitDepth,
    page_height: Option<usize>,
) -> Result<Image, String> {
    let page_height = page_height.unwrap_or(height);
    if page_height == 0 || !height.is_multiple_of(page_height) {
        return Err(format!(
            "Expected pageHeight to divide the height {height} but received {page_height}"
        ));
    }
    let page_bytes = width * page_height * colorspace.num_components() * depth.size_of();
    let frames: Vec<Frame> = pixels
        .chunks_exact(page_bytes)
        .map(|page| match depth {
            BitDepth::Sixteen => {
                let samples: Vec<u16> =
                    page.chunks_exact(2).map(|s| u16::from_ne_bytes([s[0], s[1]])).collect();
                Frame::from_u16(&samples, colorspace, 0, 1)
            }
            BitDepth::Float32 => {
                let samples: Vec<f32> = page
                    .chunks_exact(4)
                    .map(|s| f32::from_ne_bytes([s[0], s[1], s[2], s[3]]))
                    .collect();
                Frame::from_f32(&samples, colorspace, 0, 1)
            }
            _ => Frame::from_u8(page, colorspace, 0, 1),
        })
        .collect();
    Ok(Image::new_frames(
        frames,
        depth,
        width,
        page_height,
        colorspace,
    ))
}

impl Input {
    pub fn new(source: Source, options: &ConstructorOptions) -> Result<Input, String> {
        let strict = match options.fail_on.as_deref() {
            None | Some("warning") | Some("error") => true,
            Some("none") | Some("truncated") => false,
            Some(other) => {
                return Err(format!(
                "Expected failOn to be none, truncated, error or warning but received {other:?}"
            ))
            }
        };
        let pixel_limit = match options.limit_input_pixels {
            None | Some(NumberOrBool::Bool(true)) => DEFAULT_PIXEL_LIMIT,
            Some(NumberOrBool::Bool(false)) => 0,
            Some(NumberOrBool::Number(n)) if n >= 0.0 && n.fract() == 0.0 => n as u64,
            Some(NumberOrBool::Number(n)) => {
                return Err(format!(
                    "Expected a non-negative integer for limitInputPixels but received {n}"
                ))
            }
        };
        let pages = if options.animated == Some(true) { -1 } else { options.pages.unwrap_or(1) };
        if pages == 0 || pages < -1 {
            return Err(format!(
                "Expected -1 or a positive integer for pages but received {pages}"
            ));
        }
        let jpeg_scale = match options.jpeg_scale.map(|scale| scale * 8.0) {
            None => None,
            Some(8.0) => None,
            Some(1.0) => Some(JpegScale::Eighth),
            Some(2.0) => Some(JpegScale::Quarter),
            Some(3.0) => Some(JpegScale::ThreeEighths),
            Some(4.0) => Some(JpegScale::Half),
            Some(5.0) => Some(JpegScale::FiveEighths),
            Some(6.0) => Some(JpegScale::ThreeQuarters),
            Some(7.0) => Some(JpegScale::SevenEighths),
            Some(other) => {
                return Err(format!(
                    "Expected jpegScale to be a multiple of 1/8 up to 1 but received {}",
                    other / 8.0
                ))
            }
        };
        Ok(Input {
            source,
            strict,
            pixel_limit,
            pages,
            page: options.page.unwrap_or(0) as usize,
            auto_orient: options.auto_orient.unwrap_or(false),
            jpeg_scale,
        })
    }

    fn decoder_options(&self) -> DecoderOptions {
        let animated = self.pages != 1 || self.page != 0;
        DecoderOptions::default()
            .set_num_threads(1)
            .set_strict_mode(self.strict)
            .set_max_width(1 << 26)
            .set_max_height(1 << 26)
            .png_set_decode_animated(animated)
            .gif_set_decode_animated(animated)
            .jxl_set_decode_animated(animated)
            .jpeg_set_scale(self.jpeg_scale)
    }

    fn check_limit(&self, width: usize, height: usize) -> Result<(), ImageErrors> {
        if self.pixel_limit != 0 && (width as u64) * (height as u64) > self.pixel_limit {
            return Err(ImageErrors::GenericString(format!(
                "Input image exceeds pixel limit: {width}x{height} is more than {} pixels",
                self.pixel_limit
            )));
        }
        Ok(())
    }

    /// The format of encoded input
    pub fn format(&self) -> Option<ImageFormat> {
        match &self.source {
            Source::Encoded(bytes) => {
                ImageFormat::guess_format(ZCursor::new(&bytes[..])).map(|(f, _)| f)
            }
            _ => None,
        }
    }

    pub fn is_raw(&self) -> bool {
        matches!(self.source, Source::Raw(..) | Source::Create(_))
    }

    /// Decode the input, keeping the frames asked for
    pub fn decode(&self) -> Result<Image, ImageErrors> {
        let image = match &self.source {
            Source::Encoded(bytes) => {
                let format = self.format().ok_or(ImageErrors::GenericStr(
                    "Input buffer contains unsupported image format",
                ))?;
                let mut decoder = format
                    .decoder_with_options(ZCursor::new(&bytes[..]), self.decoder_options())?;
                if let Some((w, h)) = decoder.dimensions() {
                    self.check_limit(w, h)?;
                } else if let Some(meta) = decoder.read_headers()? {
                    let (w, h) = meta.dimensions();
                    self.check_limit(w, h)?;
                }
                let mut image = decoder.decode()?;
                if format == ImageFormat::GIF {
                    drop_opaque_alpha(&mut image)?;
                }
                image
            }
            Source::Raw(data, raw) => {
                self.check_limit(raw.width, raw.height)?;
                let colorspace =
                    colorspace_for_channels(raw.channels).map_err(ImageErrors::GenericString)?;
                let depth = match raw.depth.as_deref() {
                    None | Some("uchar") => BitDepth::Eight,
                    Some("ushort") => BitDepth::Sixteen,
                    Some("float") => BitDepth::Float32,
                    Some(other) => {
                        return Err(ImageErrors::GenericString(format!(
                            "Unsupported raw depth {other:?}"
                        )))
                    }
                };
                let expected =
                    raw.width * raw.height * usize::from(raw.channels) * depth.size_of();
                if data.len() != expected {
                    return Err(ImageErrors::GenericString(format!(
                        "Expected {expected} bytes of raw pixels for {}x{}x{} but received {}",
                        raw.width,
                        raw.height,
                        raw.channels,
                        data.len()
                    )));
                }
                split_pages(data, raw.width, raw.height, colorspace, depth, raw.page_height)
                    .map_err(ImageErrors::GenericString)?
            }
            Source::Create(create) => {
                self.check_limit(create.width, create.height)?;
                let c = create.background;
                let to255 = |v: f32| (v * 255.0).round() as u8;
                let pixel: Vec<u8> = match create.channels {
                    3 => vec![to255(c.red()), to255(c.green()), to255(c.blue())],
                    4 => vec![
                        to255(c.red()),
                        to255(c.green()),
                        to255(c.blue()),
                        to255(c.alpha()),
                    ],
                    n => {
                        return Err(ImageErrors::GenericString(format!(
                            "Expected 3 or 4 channels for create but received {n}"
                        )))
                    }
                };
                let colorspace =
                    colorspace_for_channels(create.channels).map_err(ImageErrors::GenericString)?;
                let pixels = pixel.repeat(create.width * create.height);
                split_pages(
                    &pixels,
                    create.width,
                    create.height,
                    colorspace,
                    BitDepth::Eight,
                    create.page_height,
                )
                .map_err(ImageErrors::GenericString)?
            }
            Source::Image(image) => Image::clone(image),
        };
        self.select_pages(image)
    }

    /// Keep frames `page..page + pages`
    fn select_pages(&self, image: Image) -> Result<Image, ImageErrors> {
        let total = image.frames_len();
        if self.page == 0 && (self.pages == -1 || self.pages as usize >= total) {
            return Ok(image);
        }
        if self.page >= total {
            return Err(ImageErrors::GenericString(format!(
                "Page {} is out of range, the image has {total} frames",
                self.page
            )));
        }
        let end = if self.pages == -1 {
            total
        } else {
            (self.page + self.pages as usize).min(total)
        };
        let (w, h) = image.dimensions();
        let frames: Vec<Frame> = image.frames_ref()[self.page..end].to_vec();
        let mut selected = Image::new_frames(frames, image.depth(), w, h, image.colorspace());
        *selected.metadata_mut() = image.metadata().clone();
        Ok(selected)
    }
}

/// What `metadata()` returns
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<usize>,
    pub width: usize,
    pub height: usize,
    pub space: &'static str,
    pub channels: usize,
    pub depth: &'static str,
    pub has_alpha: bool,
    pub has_profile: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_progressive: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_palette: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bits_per_sample: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chroma_subsampling: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution_unit: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_height: Option<usize>,
    #[serde(rename = "loop", skip_serializing_if = "Option::is_none")]
    pub loop_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay: Option<Vec<u32>>,
    pub auto_orient: Size,
    #[serde(skip)]
    pub icc: Option<Vec<u8>>,
    #[serde(skip)]
    pub exif: Option<Vec<u8>>,
    #[serde(skip)]
    pub xmp: Option<Vec<u8>>,
}

/// A background color from the header
#[derive(Serialize)]
pub struct Background {
    pub r: u16,
    pub g: u16,
    pub b: u16,
}

/// GIF decodes to RGBA; keep alpha only if a pixel uses it
fn drop_opaque_alpha(image: &mut Image) -> Result<(), ImageErrors> {
    if image.colorspace() != ColorSpace::RGBA || image.depth() != BitDepth::Eight {
        return Ok(());
    }
    let opaque = image.frames_ref().iter().all(|frame| {
        frame.channels_ref(ColorSpace::RGBA, false)[3]
            .reinterpret_as::<u8>()
            .map(|alpha| alpha.iter().all(|&a| a == 255))
            .unwrap_or(false)
    });
    if opaque {
        image.convert_color(ColorSpace::RGB)?;
    }
    Ok(())
}

#[derive(Serialize, Default)]
pub struct Size {
    pub width: usize,
    pub height: usize,
}

/// sharp's name for a format
pub fn format_name(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::JPEG => "jpeg",
        ImageFormat::PNG => "png",
        ImageFormat::GIF => "gif",
        ImageFormat::TIFF => "tiff",
        ImageFormat::TGA => "tga",
        ImageFormat::WEBP => "webp",
        ImageFormat::JPEG_XL => "jxl",
        ImageFormat::HEIC => "heif",
        ImageFormat::JPEG_2000 => "jp2",
        ImageFormat::BMP => "bmp",
        ImageFormat::PPM => "ppm",
        ImageFormat::PSD => "psd",
        ImageFormat::QOI => "qoi",
        ImageFormat::Farbfeld => "farbfeld",
        ImageFormat::HDR => "hdr",
        _ => "unknown",
    }
}

fn media_type(format: ImageFormat) -> Option<&'static str> {
    Some(match format {
        ImageFormat::JPEG => "image/jpeg",
        ImageFormat::PNG => "image/png",
        ImageFormat::GIF => "image/gif",
        ImageFormat::TIFF => "image/tiff",
        ImageFormat::TGA => "image/x-tga",
        ImageFormat::WEBP => "image/webp",
        ImageFormat::JPEG_XL => "image/jxl",
        ImageFormat::HEIC => "image/heif",
        ImageFormat::JPEG_2000 => "image/jp2",
        ImageFormat::BMP => "image/bmp",
        ImageFormat::PPM => "image/x-portable-pixmap",
        ImageFormat::PSD => "image/vnd.adobe.photoshop",
        ImageFormat::QOI => "image/qoi",
        ImageFormat::HDR => "image/vnd.radiance",
        _ => return None,
    })
}

/// sharp's names for colorspaces and depths
pub fn space_name(colorspace: ColorSpace, depth: BitDepth) -> &'static str {
    let sixteen = depth == BitDepth::Sixteen;
    match colorspace {
        ColorSpace::Luma | ColorSpace::LumaA if sixteen => "grey16",
        ColorSpace::Luma | ColorSpace::LumaA => "b-w",
        ColorSpace::CMYK | ColorSpace::YCCK => "cmyk",
        ColorSpace::HSL | ColorSpace::HSV => "hsv",
        _ if sixteen => "rgb16",
        _ if depth == BitDepth::Float32 => "scrgb",
        _ => "srgb",
    }
}

pub fn depth_name(depth: BitDepth) -> &'static str {
    match depth {
        BitDepth::Sixteen => "ushort",
        BitDepth::Float32 => "float",
        _ => "uchar",
    }
}

fn orientation(metadata: &ImageMetadata) -> Option<u32> {
    metadata
        .exif()?
        .iter()
        .find(|f| f.tag == exif::Tag::Orientation)
        .and_then(|f| f.value.get_uint(0))
}

/// Frame delays in milliseconds
fn delays_ms(image: &Image) -> Vec<u32> {
    image
        .frames_ref()
        .iter()
        .map(|f| {
            let den = if f.denominator() == 0 { 100 } else { f.denominator() };
            ((f.numerator() as f64 * 1000.0) / den as f64).round() as u32
        })
        .collect()
}

impl Input {
    /// What the input is, read from the header where possible
    pub fn metadata(&self) -> Result<Metadata, ImageErrors> {
        let mut out = Metadata::default();
        let mut gif_delay = None;
        let (meta, animated) = match &self.source {
            Source::Encoded(bytes) => {
                let format = self.format().ok_or(ImageErrors::GenericStr(
                    "Input buffer contains unsupported image format",
                ))?;
                out.format = Some(format_name(format));
                out.media_type = media_type(format);
                out.size = Some(bytes.len());
                let facts = crate::header::read(bytes);
                out.is_progressive = facts.is_progressive;
                out.is_palette = facts.is_palette;
                out.bits_per_sample = facts.bits_per_sample;
                out.chroma_subsampling = facts.chroma_subsampling;
                out.density = facts.density;
                out.resolution_unit = facts.resolution_unit;
                out.background = facts.background.map(|[r, g, b]| Background { r, g, b });
                out.exif = facts.exif;
                out.xmp = facts.xmp;
                gif_delay = facts.first_delay_ms;
                let mut decoder = format
                    .decoder_with_options(ZCursor::new(&bytes[..]), self.decoder_options())?;
                let meta = decoder
                    .read_headers()?
                    .ok_or(ImageErrors::GenericStr("Could not read the image headers"))?;
                // GIF is decoded whole, to report pages, delays and
                // loop for every GIF, and alpha only if it is used
                let animated = meta.loop_count().is_some() || format == ImageFormat::GIF;
                (meta, animated)
            }
            _ => {
                let image = self.decode()?;
                out.format = Some("raw");
                let animated = image.frames_len() > 1;
                (image.metadata().clone(), animated)
            }
        };
        let (width, height) = meta.dimensions();
        out.width = width;
        out.height = height;
        out.space = space_name(meta.colorspace(), meta.depth());
        out.channels = meta.colorspace().num_components();
        out.depth = depth_name(meta.depth());
        out.has_alpha = meta.colorspace().has_alpha();
        let is_gif = out.format == Some("gif");
        out.icc = meta.icc_chunk().cloned();
        out.has_profile = out.icc.is_some();
        out.orientation = orientation(&meta);
        let swap = matches!(out.orientation, Some(5..=8));
        out.auto_orient = if swap {
            Size {
                width: height,
                height: width,
            }
        } else {
            Size { width, height }
        };
        if animated {
            // every frame is needed to count frames and delays
            let mut all = self.clone();
            all.pages = -1;
            all.page = 0;
            let image = all.decode()?;
            out.pages = Some(image.frames_len());
            // as sharp, no page height for GIF
            out.page_height = (!is_gif).then_some(height);
            out.loop_count = image.metadata().loop_count().or(meta.loop_count());
            if is_gif {
                out.loop_count = out.loop_count.or(Some(1));
                out.channels = image.colorspace().num_components();
                out.has_alpha = image.colorspace().has_alpha();
            }
            out.delay = Some(delays_ms(&image));
            if is_gif && image.frames_len() == 1 {
                // a single frame is not decoded as an animation
                out.delay = Some(vec![gif_delay.unwrap_or(0)]);
            }
        }
        Ok(out)
    }

    /// Per-channel statistics of the input's first frame
    pub fn stats(&self) -> Result<Stats, ImageErrors> {
        let mut first = self.clone();
        first.pages = 1;
        let image = first.decode()?;
        let (w, h) = image.dimensions();
        let max = f64::from(image.depth().white_level());
        let colorspace = image.colorspace();

        let samples =
            |image: &Image, colorspace: ColorSpace| -> Result<Vec<Vec<f32>>, ImageErrors> {
                let mut copy = image.clone();
                copy.convert_depth(BitDepth::Float32)?;
                copy.frames_ref()[0]
                    .channels_ref(colorspace, false)
                    .iter()
                    .map(|c| {
                        c.reinterpret_as::<f32>()
                            .map(<[f32]>::to_vec)
                            .map_err(Into::into)
                    })
                    .collect()
            };

        let planes = samples(&image, colorspace)?;
        let channels = planes
            .iter()
            .map(|plane| {
                let (mut min, mut max_v) = (f64::MAX, f64::MIN);
                let (mut min_i, mut max_i) = (0, 0);
                let (mut sum, mut squares) = (0.0_f64, 0.0_f64);
                for (i, &v) in plane.iter().enumerate() {
                    let v = (f64::from(v) * max).round();
                    if v < min {
                        min = v;
                        min_i = i;
                    }
                    if v > max_v {
                        max_v = v;
                        max_i = i;
                    }
                    sum += v;
                    squares += v * v;
                }
                let n = plane.len() as f64;
                let mean = sum / n;
                let variance = if n > 1.0 { (squares - sum * sum / n) / (n - 1.0) } else { 0.0 };
                ChannelStats {
                    min,
                    max: max_v,
                    sum,
                    squares_sum: squares,
                    mean,
                    stdev: variance.max(0.0).sqrt(),
                    min_x: min_i % w,
                    min_y: min_i / w,
                    max_x: max_i % w,
                    max_y: max_i / w,
                }
            })
            .collect();
        let is_opaque =
            !colorspace.has_alpha() || planes[planes.len() - 1].iter().all(|&a| a >= 1.0);

        // entropy of the 8-bit greyscale histogram
        let mut grey = image.clone();
        grey.convert_color(ColorSpace::Luma)?;
        grey.convert_depth(BitDepth::Eight)?;
        let mut histogram = [0_u64; 256];
        for &v in
            grey.frames_ref()[0].channels_ref(ColorSpace::Luma, false)[0].reinterpret_as::<u8>()?
        {
            histogram[usize::from(v)] += 1;
        }
        let n = (w * h) as f64;
        let entropy = histogram
            .iter()
            .filter(|&&c| c > 0)
            .map(|&c| {
                let p = c as f64 / n;
                -p * p.log2()
            })
            .sum();

        // standard deviation of the greyscale Laplacian. zune's convolution
        // clamps to 0..=1, so the positive and negative halves are taken
        // separately, each scaled by a quarter so neither clips
        grey.convert_depth(BitDepth::Float32)?;
        let kernel = [0.0, 1.0, 0.0, 1.0, -4.0, 1.0, 0.0, 1.0, 0.0];
        let half = |sign: f32| -> Result<Vec<f32>, ImageErrors> {
            let mut copy = grey.clone();
            Convolve::try_new(kernel.iter().map(|k| k * sign).collect(), 0.25)?
                .execute(&mut copy)?;
            Ok(
                copy.frames_ref()[0].channels_ref(ColorSpace::Luma, false)[0]
                    .reinterpret_as::<f32>()?
                    .to_vec(),
            )
        };
        let (positive, negative) = (half(1.0)?, half(-1.0)?);
        // in 0-255 units, the kernel scaled by 1/9 as sharp's is
        let scale = 4.0 * 255.0 / 9.0;
        let (lap_sum, lap_sq) =
            positive
                .iter()
                .zip(&negative)
                .fold((0.0_f64, 0.0_f64), |(s, q), (&p, &m)| {
                    let v = f64::from(p - m) * scale;
                    (s + v, q + v * v)
                });
        let sharpness = if n > 1.0 {
            ((lap_sq - lap_sum * lap_sum / n) / (n - 1.0))
                .max(0.0)
                .sqrt()
        } else {
            0.0
        };

        // most common color in a 16x16x16 histogram
        let mut rgb = image.clone();
        rgb.convert_color(ColorSpace::RGB)?;
        let rgb = samples(&rgb, ColorSpace::RGB)?;
        let mut bins = vec![0_u32; 4096];
        let q = |v: f32| ((v.clamp(0.0, 1.0) * 255.0) as usize) >> 4;
        for i in 0..w * h {
            bins[(q(rgb[0][i]) << 8) | (q(rgb[1][i]) << 4) | q(rgb[2][i])] += 1;
        }
        let best = bins
            .iter()
            .enumerate()
            .max_by_key(|(i, &c)| (c, core::cmp::Reverse(*i)))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let centre = |q: usize| (q * 16 + 8) as u8;
        let dominant = Dominant {
            r: centre(best >> 8),
            g: centre((best >> 4) & 15),
            b: centre(best & 15),
        };
        Ok(Stats {
            channels,
            is_opaque,
            entropy,
            sharpness,
            dominant,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelStats {
    pub min: f64,
    pub max: f64,
    pub sum: f64,
    pub squares_sum: f64,
    pub mean: f64,
    pub stdev: f64,
    pub min_x: usize,
    pub min_y: usize,
    pub max_x: usize,
    pub max_y: usize,
}

#[derive(Serialize)]
pub struct Dominant {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub channels: Vec<ChannelStats>,
    pub is_opaque: bool,
    pub entropy: f64,
    pub sharpness: f64,
    pub dominant: Dominant,
}
