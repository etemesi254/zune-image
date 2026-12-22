/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Options for decoding and encoding, and what the headers of an image say

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use zune_core::options::{
    DecoderOptions as ZDecoderOptions, EncoderOptions as ZEncoderOptions, JpegScale as ZJpegScale,
    PngCompression as ZPngCompression
};
use zune_image::metadata::ImageMetadata;

use crate::py_enums::{ColorSpace, ImageDepth, ImageFormat};

/// Sizes a JPEG can be decoded at, which is faster than decoding it whole and resizing
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum JpegScale {
    /// 1/8 of the width and height
    Eighth,
    /// 1/4 of the width and height
    Quarter,
    /// 3/8 of the width and height
    ThreeEighths,
    /// 1/2 of the width and height
    Half,
    /// 5/8 of the width and height
    FiveEighths,
    /// 3/4 of the width and height
    ThreeQuarters,
    /// 7/8 of the width and height
    SevenEighths
}

impl JpegScale {
    fn to_scale(self) -> ZJpegScale {
        match self {
            JpegScale::Eighth => ZJpegScale::Eighth,
            JpegScale::Quarter => ZJpegScale::Quarter,
            JpegScale::ThreeEighths => ZJpegScale::ThreeEighths,
            JpegScale::Half => ZJpegScale::Half,
            JpegScale::FiveEighths => ZJpegScale::FiveEighths,
            JpegScale::ThreeQuarters => ZJpegScale::ThreeQuarters,
            JpegScale::SevenEighths => ZJpegScale::SevenEighths
        }
    }
}

/// How hard the PNG encoder compresses
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum PngCompression {
    /// No compression
    NoCompression,
    /// DEFLATE level 1
    Fastest,
    /// DEFLATE level 3
    Fast,
    /// DEFLATE level 6, the default
    Balanced,
    /// DEFLATE level 9: the smallest files, much slower
    High
}

impl PngCompression {
    fn to_compression(self) -> ZPngCompression {
        match self {
            PngCompression::NoCompression => ZPngCompression::NoCompression,
            PngCompression::Fastest => ZPngCompression::Fastest,
            PngCompression::Fast => ZPngCompression::Fast,
            PngCompression::Balanced => ZPngCompression::Balanced,
            PngCompression::High => ZPngCompression::High
        }
    }
}

/// How images are decoded
///
/// # Arguments
/// - max_width, max_height: Refuse larger images
/// - strict: Whether damaged or non-conforming files are errors, checksums included
/// - animated: Whether to decode every frame of an animation, or only the first
/// - inflate_limit: The most bytes a compressed stream may decompress to
/// - png_strip_to_8bit: Decode 16 bit PNGs as 8 bit ones
/// - png_add_alpha: Give PNGs without alpha an opaque alpha channel
/// - jpeg_colorspace: What JPEGs are decoded to, RGB if left out
/// - jpeg_scale: Decode JPEGs at a fraction of their size
/// - jpeg_max_scans: How many scans a progressive JPEG may have
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub struct DecoderOptions {
    pub(crate) options: ZDecoderOptions
}

#[pymethods]
impl DecoderOptions {
    #[new]
    #[pyo3(signature = (
        *,
        max_width = None,
        max_height = None,
        strict = false,
        animated = true,
        inflate_limit = None,
        png_strip_to_8bit = false,
        png_add_alpha = false,
        jpeg_colorspace = None,
        jpeg_scale = None,
        jpeg_max_scans = None
    ))]
    #[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
    fn new(
        max_width: Option<usize>, max_height: Option<usize>, strict: bool, animated: bool,
        inflate_limit: Option<usize>, png_strip_to_8bit: bool, png_add_alpha: bool,
        jpeg_colorspace: Option<ColorSpace>, jpeg_scale: Option<JpegScale>,
        jpeg_max_scans: Option<usize>
    ) -> DecoderOptions {
        let mut options = ZDecoderOptions::default()
            .set_strict_mode(strict)
            .png_set_decode_animated(animated)
            .gif_set_decode_animated(animated)
            .jxl_set_decode_animated(animated)
            .png_set_strip_to_8bit(png_strip_to_8bit)
            .png_set_add_alpha_channel(png_add_alpha)
            .jpeg_set_scale(jpeg_scale.map(JpegScale::to_scale));
        if let Some(width) = max_width {
            options = options.set_max_width(width);
        }
        if let Some(height) = max_height {
            options = options.set_max_height(height);
        }
        if let Some(limit) = inflate_limit {
            options = options.inflate_set_limit(limit);
        }
        if let Some(colorspace) = jpeg_colorspace {
            options = options.jpeg_set_out_colorspace(colorspace.to_colorspace());
        }
        if let Some(scans) = jpeg_max_scans {
            options = options.jpeg_set_max_scans(scans);
        }
        DecoderOptions { options }
    }
}

/// The options given, or the defaults
pub(crate) fn decoder_options(options: Option<DecoderOptions>) -> ZDecoderOptions {
    options.map_or_else(ZDecoderOptions::default, |o| o.options)
}

/// How images are encoded
///
/// # Arguments
/// - quality: JPEG quality, 1 to 100
/// - effort: How hard GIF, TIFF and JPEG XL encoders work for smaller files
/// - num_threads: How many threads TIFF and JPEG XL encoders may use
/// - strip_metadata: Leave out metadata such as EXIF and the ICC profile
/// - jpeg_progressive: Write progressive JPEGs
/// - jpeg_optimize_huffman: Smaller JPEGs that take longer to encode
/// - png_compression: How hard to compress PNGs
/// - gif_dither: Dither GIF frames of more than 256 colors
/// - intensity_target: How bright white is meant to be shown, in nits (JPEG XL)
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub struct EncoderOptions {
    pub(crate) options: ZEncoderOptions
}

#[pymethods]
impl EncoderOptions {
    #[new]
    #[pyo3(signature = (
        *,
        quality = 80,
        effort = 4,
        num_threads = 4,
        strip_metadata = false,
        jpeg_progressive = false,
        jpeg_optimize_huffman = false,
        png_compression = PngCompression::Balanced,
        gif_dither = false,
        intensity_target = None
    ))]
    #[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
    fn new(
        quality: u8, effort: u8, num_threads: u8, strip_metadata: bool, jpeg_progressive: bool,
        jpeg_optimize_huffman: bool, png_compression: PngCompression, gif_dither: bool,
        intensity_target: Option<f32>
    ) -> PyResult<EncoderOptions> {
        if !(1..=100).contains(&quality) {
            return Err(PyValueError::new_err("quality must be from 1 to 100"));
        }
        let mut options = ZEncoderOptions::default()
            .set_quality(quality)
            .set_effort(effort)
            .set_num_threads(num_threads)
            .set_strip_metadata(strip_metadata)
            .set_jpeg_encode_progressive(jpeg_progressive)
            .set_jpeg_optimized_huffman_tables(jpeg_optimize_huffman)
            .set_png_compression_level(png_compression.to_compression())
            .set_gif_dither(gif_dither);
        if let Some(nits) = intensity_target {
            options = options.set_intensity_target(nits);
        }
        Ok(EncoderOptions { options })
    }
}

/// The options given, or the defaults
pub(crate) fn encoder_options(options: Option<EncoderOptions>) -> ZEncoderOptions {
    options.map_or_else(ZEncoderOptions::default, |o| o.options)
}

/// What the headers of an image say, see `read_info`
#[pyclass(frozen, get_all)]
pub struct ImageInfo {
    width: usize,
    height: usize,
    depth: ImageDepth,
    colorspace: ColorSpace,
    format: ImageFormat,
    /// Bits a sample has in the file, such as 10 or 12
    source_bits: Option<u8>,
    /// The EXIF orientation, 1 to 8
    orientation: Option<u8>
}

impl ImageInfo {
    pub(crate) fn new(metadata: &ImageMetadata) -> ImageInfo {
        let (width, height) = metadata.dimensions();
        ImageInfo {
            width,
            height,
            depth: metadata.depth().into(),
            colorspace: metadata.colorspace().into(),
            format: metadata
                .image_format()
                .map_or(ImageFormat::Unknown, ImageFormat::from),
            source_bits: metadata.source_bits(),
            orientation: metadata.orientation()
        }
    }
}

#[pymethods]
impl ImageInfo {
    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let name = |value: Bound<'_, PyAny>| -> PyResult<String> { Ok(value.repr()?.to_string()) };
        Ok(format!(
            "ImageInfo({}x{}, {}, {}, {})",
            self.width,
            self.height,
            name(Bound::new(py, self.format)?.into_any())?,
            name(Bound::new(py, self.colorspace)?.into_any())?,
            name(Bound::new(py, self.depth)?.into_any())?
        ))
    }
}
