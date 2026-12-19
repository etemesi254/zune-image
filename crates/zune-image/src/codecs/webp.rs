//! WebP decoding and encoding support, via [image-webp](image_webp)
//!
//! Lossy and lossless WebP images are decoded; the encoder writes lossless WebP.
//!
//! An animated WebP decodes to an image with one frame per animation frame,
//! each fully composited, with its delay in milliseconds. The encoder writes
//! the first frame only.
#![cfg(feature = "webp")]

use crate::prelude::*;
use std::io::{BufRead, Seek, Write};

use image_webp::{ColorType, DecodingError, LoopCount, WebPEncoder};
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteReaderTrait, ZByteWriterTrait};
use zune_core::colorspace::ColorSpace;
use zune_core::log::{trace, warn};

use crate::codecs::{create_options_for_encoder, ImageFormat};
use crate::errors::{ImageErrors, ImgEncodeErrors};
use crate::frame::Frame;
use crate::image::Image;
use crate::metadata::{AlphaState, ImageMetadata};
use crate::traits::{DecodeInto, DecoderTrait, EncoderTrait};

/// WebP decoder, used through [`DecoderTrait`]
pub struct ZuneWebpDecoder<T: BufRead + Seek> {
    inner: image_webp::WebPDecoder<T>
}
impl<T: BufRead + Seek> ZuneWebpDecoder<T> {
    /// Read the headers from `r` and prepare to decode
    ///
    /// # Errors
    /// If the data is not a valid WebP image.
    pub fn new(r: T) -> Result<Self, ImageErrors> {
        let decoder = image_webp::WebPDecoder::new(r)
            .map_err(|e| ImageErrors::ImageDecodeErrors(e.to_string()))?;
        Ok(ZuneWebpDecoder { inner: decoder })
    }
}
impl<T: BufRead + Seek> DecoderTrait for ZuneWebpDecoder<T> {
    fn decode(&mut self) -> Result<Image, ImageErrors> {
        let metadata = self.read_headers()?.unwrap();
        let (w, h) = metadata.dimensions();
        let colorspace = metadata.colorspace();
        let mut raw_pixels = vec![
            0_u8;
            self.inner
                .output_buffer_size()
                .expect("Max output size greater than usize max")
        ];

        let mut img = if self.inner.is_animated() {
            let mut frames = Vec::new();
            for number in 0..self.inner.num_frames() {
                // every frame is the whole canvas
                match self.inner.read_frame(&mut raw_pixels) {
                    Ok(milliseconds) => frames.push(Frame::from_u8(
                        &raw_pixels,
                        colorspace,
                        milliseconds as usize,
                        1000
                    )),
                    Err(e) if frames.is_empty() => {
                        return Err(ImageErrors::ImageDecodeErrors(e.to_string()))
                    }
                    Err(e) => {
                        warn!("Frame {} is damaged, keeping the ones before it: {}", number, e);
                        break;
                    }
                }
            }
            // so that the image can be decoded again
            self.inner.reset_animation();
            Image::new_frames(frames, BitDepth::Eight, w, h, colorspace)
        } else {
            self.inner
                .read_image(&mut raw_pixels)
                .map_err(|e| ImageErrors::ImageDecodeErrors(e.to_string()))?;
            Image::from_u8(&raw_pixels, w, h, colorspace)
        };
        img.metadata = metadata;

        Ok(img)
    }

    fn dimensions(&self) -> Option<(usize, usize)> {
        let (w, h) = self.inner.dimensions();

        Some((w as usize, h as usize))
    }

    fn out_colorspace(&self) -> ColorSpace {
        // According to the docs, if image has alpha
        // colorspace is rgba, if not RGB
        match self.inner.has_alpha() {
            true => ColorSpace::RGBA,
            false => ColorSpace::RGB
        }
    }

    fn name(&self) -> &'static str {
        "Webp Decoder (image-rs)"
    }
    fn read_headers(&mut self) -> Result<Option<ImageMetadata>, ImageErrors> {
        let (w, h) = self.dimensions().expect("Failed to determine dimensions");
        Ok(Some(ImageMetadata {
            width: w,
            height: h,
            colorspace: self.out_colorspace(),
            depth: BitDepth::Eight,
            format: Some(ImageFormat::WEBP),
            source_bits: Some(8),
            loop_count: self.inner.is_animated().then(|| match self.inner.loop_count() {
                LoopCount::Forever => 0,
                LoopCount::Times(times) => u32::from(times.get())
            }),
            ..ImageMetadata::default()
        }))
    }
}

/// Lossless WebP encoder, used through [`EncoderTrait`] or
/// [`ImageFormat::encode`](crate::codecs::ImageFormat::encode)
pub struct ZuneWebpImageEncoder {}
impl Default for ZuneWebpImageEncoder {
    fn default() -> Self {
        Self::new()
    }
}

impl ZuneWebpImageEncoder {
    /// A new encoder
    pub fn new() -> Self {
        Self {}
    }
}
impl EncoderTrait for ZuneWebpImageEncoder {
    fn name(&self) -> &'static str {
        "Webp Image Encoder"
    }

    fn encode_inner<T: ZByteWriterTrait>(
        &mut self, image: &Image, mut sink: T
    ) -> Result<usize, ImageErrors> {
        trace!("Starting webp encoder");
        // First make options
        let options = create_options_for_encoder(None, image);
        let data = &image.to_u8()[0];
        let mut output = Vec::with_capacity(data.len());

        let mut encoder = WebPEncoder::new(&mut output);

        #[cfg(feature = "metadata")]
        {
            use exif::experimental::Writer;

            let mut inner_buff = std::io::Cursor::new(Vec::with_capacity(300));
            if !options.strip_metadata() {
                trace!("Writing exif data");
                if let Some(fields) = &image.metadata.exif {
                    let mut writer = Writer::new();

                    for metadatum in fields {
                        writer.push_field(metadatum);
                    }
                    let result = writer.write(&mut inner_buff, false);
                    if result.is_ok() {
                        encoder.set_exif_metadata(inner_buff.into_inner())
                    } else {
                        warn!("Writing exif failed {:?}", result);
                    }
                }
            }
        }

        let color_type = match options.colorspace() {
            ColorSpace::RGBA => ColorType::Rgba8,
            ColorSpace::RGB => ColorType::Rgb8,
            ColorSpace::Luma => ColorType::L8,
            ColorSpace::LumaA => ColorType::La8,
            _ => {
                return Err(ImageErrors::EncodeErrors(
                    ImgEncodeErrors::UnsupportedColorspace(
                        options.colorspace(),
                        self.supported_colorspaces()
                    )
                ))
            }
        };
        encoder
            .encode(
                data,
                options.width() as u32,
                options.height() as u32,
                color_type
            )
            .map_err(|e| ImageErrors::EncodeErrors(ImgEncodeErrors::Generic(e.to_string())))?;

        sink.write_all_bytes(output.as_ref())?;
        Ok(output.len())
    }
    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        &[
            ColorSpace::RGB,
            ColorSpace::RGBA,
            ColorSpace::Luma,
            ColorSpace::LumaA
        ]
    }
    fn format(&self) -> ImageFormat {
        ImageFormat::WEBP
    }
    fn supported_bit_depth(&self) -> &'static [BitDepth] {
        &[BitDepth::Eight]
    }
    fn default_depth(&self, depth: BitDepth) -> BitDepth {
        BitDepth::Eight
    }
}

impl<T> DecodeInto for ZuneWebpDecoder<T>
where
    T: BufRead + Seek
{
    type BufferType = u8;

    fn decode_into(&mut self, buffer: &mut [Self::BufferType]) -> Result<(), ImageErrors> {
        self.inner
            .read_image(buffer)
            .map_err(|e| ImageErrors::ImageDecodeErrors(e.to_string()))?;

        Ok(())
    }

    fn decode_output_buffer_size(&mut self) -> Result<usize, ImageErrors> {
        Ok(self
            .inner
            .output_buffer_size()
            .expect("Max output size greater than usize max"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::ZuneWebpDecoder;
    use crate::traits::DecoderTrait;

    #[test]
    fn all_frames_of_an_animation_are_decoded() {
        let data: &[u8] = include_bytes!("../../../../test-images/webp/anim_5f.webp");
        let mut decoder = ZuneWebpDecoder::new(Cursor::new(data)).unwrap();
        let image = decoder.decode().unwrap();

        assert_eq!(image.dimensions(), (48, 32));
        assert_eq!(image.metadata().loop_count(), Some(3));
        assert_eq!(image.frames_len(), 5);
        for (i, frame) in image.frames_ref().iter().enumerate() {
            assert_eq!((frame.numerator, frame.denominator), (40 * (i + 1), 1000));
            // a rectangle that moves 8 pixels to the right
            let pixels = frame.flatten::<u8>();
            for (at, pixel) in pixels.chunks_exact(4).enumerate() {
                let (x, y) = (at % 48, at / 48);
                if (i * 8..=i * 8 + 9).contains(&x) && (4..=20).contains(&y) {
                    let i = i as u8;
                    assert_eq!(pixel, [250 - 40 * i, 30 * i, 90, 255 - 40 * i], "{x}, {y}");
                } else {
                    assert_eq!(pixel[3], 0, "{x}, {y}");
                }
            }
        }
        assert!(decoder.decode().unwrap() == image);
    }

    #[test]
    fn a_damaged_animation_keeps_the_frames_before() {
        let data: &[u8] = include_bytes!("../../../../test-images/webp/anim_5f.webp");
        let mut data = data.to_vec();
        // the signature of the lossless data of the fourth frame
        let at: Vec<usize> = (0..data.len() - 4)
            .filter(|&i| &data[i..i + 4] == b"VP8L")
            .collect();
        data[at[3] + 8] = 0;
        let image = ZuneWebpDecoder::new(Cursor::new(data)).unwrap().decode().unwrap();
        assert_eq!(image.frames_len(), 3);
    }
}
