/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! TGA (Truevision Targa) decoding and encoding support
//!
//! This uses the delegate library [`zune-tga`](zune_tga)
//! for encoding and decoding images
#![cfg(feature = "tga")]
#![cfg_attr(feature = "docs", doc(cfg(feature = "tga")))]

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteReaderTrait, ZByteWriterTrait};
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
pub use zune_tga::*;

use crate::codecs::{create_options_for_encoder, ImageFormat};
use crate::errors::{ImageErrors, ImgEncodeErrors};
use crate::image::Image;
use crate::metadata::ImageMetadata;
use crate::prelude::*;
use crate::traits::{DecodeInto, DecoderTrait, EncoderTrait};

impl<T> DecoderTrait for TgaDecoder<T>
where
    T: ZByteReaderTrait
{
    fn decode(&mut self) -> Result<Image, ImageErrors> {
        let pixels = self.decode()?;
        // set once the headers are decoded
        let colorspace = self.colorspace().unwrap();
        let (width, height) = self.dimensions().unwrap();

        let mut image = Image::from_u8(&pixels, width, height, colorspace);

        image.metadata.format = Some(ImageFormat::TGA);
        image.metadata.source_bits = self.source_bits();

        Ok(image)
    }

    fn dimensions(&self) -> Option<(usize, usize)> {
        self.dimensions()
    }

    fn out_colorspace(&self) -> ColorSpace {
        self.colorspace().unwrap_or(ColorSpace::Unknown)
    }

    fn name(&self) -> &'static str {
        "TGA Decoder"
    }

    fn read_headers(&mut self) -> Result<Option<ImageMetadata>, ImageErrors> {
        self.decode_headers()?;

        let (width, height) = self.dimensions().unwrap();

        let metadata = ImageMetadata {
            format: Some(ImageFormat::TGA),
            colorspace: self.colorspace().unwrap(),
            depth: self.bit_depth(),
            width,
            height,
            source_bits: self.source_bits(),
            ..Default::default()
        };

        Ok(Some(metadata))
    }
}

/// TGA encoder, used through [`EncoderTrait`] or [`ImageFormat::encode`](crate::codecs::ImageFormat::encode)
#[derive(Copy, Clone, Default)]
pub struct TgaEncoder {
    options: Option<EncoderOptions>
}

impl TgaEncoder {
    /// An encoder with default options
    pub fn new() -> TgaEncoder {
        TgaEncoder::default()
    }

    /// An encoder with the given options; the image's dimensions, depth and
    /// colorspace are filled in when encoding
    pub fn new_with_options(options: EncoderOptions) -> TgaEncoder {
        TgaEncoder {
            options: Some(options)
        }
    }
}

impl EncoderTrait for TgaEncoder {
    fn name(&self) -> &'static str {
        "TGA Encoder"
    }

    fn encode_inner<T: ZByteWriterTrait>(
        &mut self, image: &Image, sink: T
    ) -> Result<usize, ImageErrors> {
        let options = create_options_for_encoder(self.options, image);

        let data = &image.to_u8()[0];

        let bytes_written = zune_tga::TgaEncoder::new(data, options)
            .encode(sink)
            .map_err(<TgaEncodeErrors as Into<ImgEncodeErrors>>::into)?;

        Ok(bytes_written)
    }

    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        &zune_tga::SUPPORTED_COLORSPACES
    }

    fn format(&self) -> ImageFormat {
        ImageFormat::TGA
    }

    fn supported_bit_depth(&self) -> &'static [BitDepth] {
        &[BitDepth::Eight]
    }

    fn default_depth(&self, _: BitDepth) -> BitDepth {
        BitDepth::Eight
    }

    fn default_colorspace(&self, colorspace: ColorSpace) -> ColorSpace {
        // keep the alpha channel if there is one
        if colorspace.has_alpha() {
            ColorSpace::RGBA
        } else {
            ColorSpace::RGB
        }
    }

    fn set_options(&mut self, opts: EncoderOptions) {
        self.options = Some(opts)
    }
}

impl From<TgaDecodeErrors> for ImageErrors {
    fn from(error: TgaDecodeErrors) -> Self {
        ImageErrors::ImageDecodeErrors(format!("tga: {error:?}"))
    }
}

impl From<TgaEncodeErrors> for ImgEncodeErrors {
    fn from(error: TgaEncodeErrors) -> Self {
        ImgEncodeErrors::Generic(format!("tga: {error:?}"))
    }
}

impl<T> DecodeInto for TgaDecoder<T>
where
    T: ZByteReaderTrait
{
    type BufferType = u8;

    fn decode_into(&mut self, buffer: &mut [Self::BufferType]) -> Result<(), ImageErrors> {
        self.decode_into(buffer)?;

        Ok(())
    }

    fn decode_output_buffer_size(&mut self) -> Result<usize, ImageErrors> {
        self.decode_headers()?;

        // set once the headers are decoded
        Ok(self.output_buffer_size().unwrap())
    }
}
