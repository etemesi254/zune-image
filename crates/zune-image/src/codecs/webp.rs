//! WebP decoding and encoding support, via [image-webp](image_webp)
//!
//! Lossy and lossless WebP images are decoded; the encoder writes lossless WebP.
//!
//! An animated WebP decodes to an image with one frame per animation frame,
//! each fully composited, with its delay in milliseconds. An image with more
//! than one frame is encoded as an animation: every frame covers the whole
//! canvas, with its delay rounded to milliseconds and the loop count from
//! [`ImageMetadata::loop_count`](crate::metadata::ImageMetadata::loop_count)
//! (forever when it is `None`).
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
        #[allow(unused_mut)]
        let mut exif_data = None;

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
                        exif_data = Some(inner_buff.into_inner());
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
        let (width, height) = (options.width() as u32, options.height() as u32);
        let frames = image.to_u8();

        let output = if frames.len() > 1 {
            encode_animation(image, &frames, width, height, color_type, exif_data)?
        } else {
            let mut output = Vec::with_capacity(frames[0].len());
            let mut encoder = WebPEncoder::new(&mut output);
            if let Some(exif) = exif_data {
                encoder.set_exif_metadata(exif);
            }
            encoder
                .encode(&frames[0], width, height, color_type)
                .map_err(encode_error)?;
            output
        };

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

/// An `image-webp` encoding error as an [`ImageErrors`]
fn encode_error(e: image_webp::EncodingError) -> ImageErrors {
    ImageErrors::EncodeErrors(ImgEncodeErrors::Generic(e.to_string()))
}

/// Encode `frames` as an animated, lossless WebP of `width` x `height`
///
/// `image-webp` encodes still images only, so each frame is encoded on its
/// own and its `VP8L` chunk is moved into an `ANMF` chunk of the extended
/// container.
fn encode_animation(
    image: &Image, frames: &[Vec<u8>], width: u32, height: u32, color_type: ColorType,
    exif: Option<Vec<u8>>
) -> Result<Vec<u8>, ImageErrors> {
    // canvas and frame sizes are stored minus one; the encoder options
    // already reject a size of 0
    let size_minus_one = |n: u32| (n - 1).to_le_bytes();
    let (w, h) = (size_minus_one(width), size_minus_one(height));

    // the RIFF header, its size filled in at the end
    let mut body = b"RIFF\0\0\0\0WEBP".to_vec();

    let mut flags = 1 << 1; // animation
    if matches!(color_type, ColorType::Rgba8 | ColorType::La8) {
        flags |= 1 << 4;
    }
    if exif.is_some() {
        flags |= 1 << 3;
    }
    let mut vp8x = vec![flags, 0, 0, 0];
    vp8x.extend_from_slice(&w[..3]);
    vp8x.extend_from_slice(&h[..3]);
    write_chunk(&mut body, b"VP8X", &vp8x);

    // a transparent background, then the loop count, 0 meaning forever
    let loop_count = image.metadata.loop_count().unwrap_or(0);
    let mut anim = vec![0; 4];
    anim.extend_from_slice(&(loop_count.min(u32::from(u16::MAX)) as u16).to_le_bytes());
    write_chunk(&mut body, b"ANIM", &anim);

    for (frame, data) in image.frames_ref().iter().zip(frames) {
        let mut still = Vec::new();
        WebPEncoder::new(&mut still)
            .encode(data, width, height, color_type)
            .map_err(encode_error)?;
        // without metadata the encoder writes RIFF, its size and WEBP, then
        // the VP8L chunk alone
        let image_chunk = &still[12..];

        // at offset 0, 0, then the frame size, duration and flags
        let mut anmf = vec![0; 6];
        anmf.extend_from_slice(&w[..3]);
        anmf.extend_from_slice(&h[..3]);
        anmf.extend_from_slice(
            &webp_duration(frame.numerator, frame.denominator).to_le_bytes()[..3]
        );
        // don't blend with the frame before, keep it in place
        anmf.push(1 << 1);
        anmf.extend_from_slice(image_chunk);
        write_chunk(&mut body, b"ANMF", &anmf);
    }

    if let Some(exif) = exif {
        write_chunk(&mut body, b"EXIF", &exif);
    }

    // the size counts everything after itself
    let riff_size = u32::try_from(body.len() - 8).map_err(|_| {
        ImageErrors::EncodeErrors(ImgEncodeErrors::Generic(
            "Animated WebP is larger than the 4 GiB a RIFF file can hold".into()
        ))
    })?;
    body[4..8].copy_from_slice(&riff_size.to_le_bytes());
    Ok(body)
}

/// Append a RIFF chunk of type `fourcc` holding `data`, padded to an even size
fn write_chunk(out: &mut Vec<u8>, fourcc: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(fourcc);
    // a size cut off here makes the whole file too large, which is rejected
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

/// A frame delay of `numerator / denominator` seconds in the milliseconds WebP
/// stores, rounded and capped at 24 bits. A denominator of 0 is treated as
/// 1000.
fn webp_duration(numerator: usize, denominator: usize) -> u32 {
    let denominator = if denominator == 0 { 1000 } else { denominator } as u128;
    let milliseconds = (numerator as u128 * 1000 + denominator / 2) / denominator;
    milliseconds.min(0xFF_FFFF) as u32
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

    use super::{webp_duration, ZuneWebpDecoder, ZuneWebpImageEncoder};
    use crate::traits::{DecoderTrait, EncoderTrait};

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
    fn an_animation_survives_a_round_trip() {
        let data: &[u8] = include_bytes!("../../../../test-images/webp/anim_5f.webp");
        let image = ZuneWebpDecoder::new(Cursor::new(data))
            .unwrap()
            .decode()
            .unwrap();

        let mut encoded = Vec::new();
        ZuneWebpImageEncoder::new()
            .encode(&image, &mut encoded)
            .unwrap();
        let decoded = ZuneWebpDecoder::new(Cursor::new(encoded))
            .unwrap()
            .decode()
            .unwrap();

        assert_eq!(decoded.dimensions(), image.dimensions());
        assert_eq!(decoded.metadata().loop_count(), Some(3));
        assert_eq!(decoded.frames_len(), image.frames_len());
        for (a, b) in image.frames_ref().iter().zip(decoded.frames_ref()) {
            assert_eq!((a.numerator, a.denominator), (b.numerator, b.denominator));
            assert_eq!(a.flatten::<u8>(), b.flatten::<u8>());
        }
    }

    #[test]
    fn delays_are_rounded_to_milliseconds() {
        assert_eq!(webp_duration(1, 30), 33);
        assert_eq!(webp_duration(7, 100), 70);
        assert_eq!(webp_duration(5, 0), 5);
        assert_eq!(webp_duration(usize::MAX, 1), 0xFF_FFFF);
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
