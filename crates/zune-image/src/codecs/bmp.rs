/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
#![cfg_attr(feature = "docs", doc(cfg(feature = "bmp")))]
#![cfg(feature = "bmp")]

//! BMP decoding and encoding support
//!
//! Decoding and encoding are done by the delegate library [zune-bmp](zune_bmp)

use crate::prelude::*;
pub use zune_bmp::*;
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteReaderTrait, ZByteWriterTrait};
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;

use crate::codecs::{create_options_for_encoder, ImageFormat};
use crate::errors::{ImageErrors, ImgEncodeErrors};
use crate::image::Image;
use crate::metadata::ImageMetadata;
use crate::traits::{DecodeInto, DecoderTrait, EncoderTrait};

impl<T> DecoderTrait for BmpDecoder<T>
where
    T: ZByteReaderTrait
{
    fn decode(&mut self) -> Result<Image, ImageErrors> {
        let pixels = self.decode()?;
        let (width, height) = self.dimensions().unwrap();
        let colorspace = self.colorspace().unwrap();

        let mut image = Image::from_u8(&pixels, width, height, colorspace);
        image.metadata.source_bits = Some(8);
        Ok(image)
    }

    fn dimensions(&self) -> Option<(usize, usize)> {
        self.dimensions()
    }

    fn out_colorspace(&self) -> ColorSpace {
        self.colorspace().unwrap_or(ColorSpace::Unknown)
    }

    fn name(&self) -> &'static str {
        "BMP Decoder"
    }

    fn read_headers(&mut self) -> Result<Option<ImageMetadata>, ImageErrors> {
        self.decode_headers()?;

        let (width, height) = self.dimensions().unwrap();
        let depth = self.depth();

        let metadata = ImageMetadata {
            format: Some(ImageFormat::BMP),
            colorspace: self.colorspace().expect("Impossible"),
            depth: depth,
            width: width,
            height: height,
            icc_chunk: self.icc_profile().cloned(),
            source_bits: Some(8),
            ..Default::default()
        };

        Ok(Some(metadata))
    }
}

/// BMP encoder, used through [`EncoderTrait`] or [`ImageFormat::encode`](crate::codecs::ImageFormat::encode)
///
/// Premultiplied images are stored with straight alpha. This happens after the
/// conversion to 8 bits, so nearly transparent pixels of deeper images lose
/// precision; unpremultiply such an image first to avoid that.
#[derive(Copy, Clone, Default)]
pub struct BmpEncoder {
    options: Option<EncoderOptions>
}

impl BmpEncoder {
    /// An encoder with default options
    pub fn new() -> BmpEncoder {
        BmpEncoder::default()
    }

    /// An encoder with the given options; the image's dimensions, depth and
    /// colorspace are filled in when encoding
    pub fn new_with_options(options: EncoderOptions) -> BmpEncoder {
        BmpEncoder {
            options: Some(options)
        }
    }
}

impl EncoderTrait for BmpEncoder {
    fn name(&self) -> &'static str {
        "BMP Encoder"
    }

    fn encode_inner<T: ZByteWriterTrait>(
        &mut self, image: &Image, sink: T
    ) -> Result<usize, ImageErrors> {
        let options = create_options_for_encoder(self.options, image);

        let mut data = image.to_u8().swap_remove(0);
        if image.metadata.is_premultiplied_alpha() && options.colorspace() == ColorSpace::RGBA {
            unpremultiply(&mut data);
        }

        let encoder = zune_bmp::BmpEncoder::new(&data, options);
        let bytes_written = encoder
            .encode(sink)
            .map_err(<BmpEncodeErrors as Into<ImgEncodeErrors>>::into)?;

        Ok(bytes_written)
    }

    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        &zune_bmp::SUPPORTED_COLORSPACES
    }

    fn format(&self) -> ImageFormat {
        ImageFormat::BMP
    }

    fn supported_bit_depth(&self) -> &'static [BitDepth] {
        &[BitDepth::Eight]
    }

    fn default_depth(&self, _: BitDepth) -> BitDepth {
        BitDepth::Eight
    }

    fn default_colorspace(&self, colorspace: ColorSpace) -> ColorSpace {
        // keep the alpha channel if there is one
        if colorspace == ColorSpace::Luma {
            ColorSpace::Luma
        } else if colorspace.has_alpha() {
            ColorSpace::RGBA
        } else {
            ColorSpace::RGB
        }
    }

    fn set_options(&mut self, opts: EncoderOptions) {
        self.options = Some(opts)
    }
}

/// Convert RGBA pixels to straight alpha, the only kind BMP readers expect
fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        for color in &mut pixel[..3] {
            // rounded to nearest; a transparent pixel has no color
            *color = (u32::from(*color) * 255 + alpha / 2)
                .checked_div(alpha)
                .map_or(0, |value| value.min(255) as u8);
        }
    }
}

impl From<BmpDecoderErrors> for ImageErrors {
    fn from(value: BmpDecoderErrors) -> Self {
        Self::ImageDecodeErrors(format!("bmp: {:?}", value))
    }
}

impl From<BmpEncodeErrors> for ImgEncodeErrors {
    fn from(error: BmpEncodeErrors) -> Self {
        ImgEncodeErrors::Generic(format!("bmp: {error:?}"))
    }
}

impl<T> DecodeInto for BmpDecoder<T>
where
    T: ZByteReaderTrait
{
    type BufferType = u8;

    fn decode_into(&mut self, buffer: &mut [Self::BufferType]) -> Result<(), ImageErrors> {
        self.decode_into(buffer)
            .map_err(<BmpDecoderErrors as Into<ImageErrors>>::into)?;

        Ok(())
    }

    fn decode_output_buffer_size(&mut self) -> Result<usize, ImageErrors> {
        self.decode_headers()
            .map_err(<BmpDecoderErrors as Into<ImageErrors>>::into)?;

        // unwrap is okay because we successfully decoded image headers
        Ok(self.output_buf_size().unwrap())
    }
}
