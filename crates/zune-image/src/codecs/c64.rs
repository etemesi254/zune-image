/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Commodore 64 picture decoding support: Koala Painter, Advanced Art Studio,
//! Art Studio and Doodle
//!
//! These files have no signature, so [`Image::read`] can't recognise them;
//! [`Image::open`] picks the decoder from the file's extension instead.
//!
//! This uses the delegate library [`zune-c64`](zune_c64)
#![cfg(feature = "c64")]
#![cfg_attr(feature = "docs", doc(cfg(feature = "c64")))]

pub use zune_c64::*;
use zune_core::bytestream::ZByteReaderTrait;
use zune_core::colorspace::ColorSpace;

use crate::codecs::ImageFormat;
use crate::errors::ImageErrors;
use crate::image::Image;
use crate::metadata::ImageMetadata;
use crate::prelude::*;
use crate::traits::{DecodeInto, DecoderTrait};

impl<T> DecoderTrait for C64Decoder<T>
where
    T: ZByteReaderTrait
{
    fn decode(&mut self) -> Result<Image, ImageErrors> {
        let pixels = self.decode()?;
        let mut image = Image::from_u8(&pixels, WIDTH, HEIGHT, self.colorspace());

        image.metadata.format = Some(ImageFormat::C64);
        image.metadata.source_bits = Some(8);

        Ok(image)
    }

    fn dimensions(&self) -> Option<(usize, usize)> {
        self.dimensions()
    }

    fn out_colorspace(&self) -> ColorSpace {
        self.colorspace()
    }

    fn name(&self) -> &'static str {
        "C64 Decoder"
    }

    fn read_headers(&mut self) -> Result<Option<ImageMetadata>, ImageErrors> {
        self.decode_headers()?;

        let metadata = ImageMetadata {
            format: Some(ImageFormat::C64),
            colorspace: self.colorspace(),
            depth: self.bit_depth(),
            width: WIDTH,
            height: HEIGHT,
            source_bits: Some(8),
            ..Default::default()
        };

        Ok(Some(metadata))
    }
}

impl From<C64DecodeErrors> for ImageErrors {
    fn from(error: C64DecodeErrors) -> Self {
        ImageErrors::ImageDecodeErrors(format!("c64: {error:?}"))
    }
}

impl<T> DecodeInto for C64Decoder<T>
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

        Ok(self.output_buffer_size())
    }
}
