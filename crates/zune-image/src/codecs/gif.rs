/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
#![cfg_attr(feature = "docs", doc(cfg(feature = "gif")))]
#![cfg(feature = "gif")]

//! GIF and animated GIF decoding and encoding, with zune-gif.
//!
//! An animated GIF decodes to an image with one frame per animation frame,
//! each fully composited, with its delay (in hundredths of a second,
//! `delay / 100`). The total number of plays, 0 for forever, goes to
//! [`ImageMetadata::loop_count`](crate::metadata::ImageMetadata::loop_count).
//!
//! An image with more than one frame is encoded as an animated GIF, with each
//! frame's delay and the loop count. GIF stores at most 256 colors per frame
//! and alpha that is either transparent or opaque, so frames with more colors
//! or partial transparency change when saved as GIF; frames that fit are
//! stored exactly. Delays are rounded to hundredths of a second.
//!
//! The decoder honours
//! [`DecoderOptions::gif_decode_animated`](zune_core::options::DecoderOptions::gif_decode_animated)
//! to decode only the first frame.
use crate::prelude::*;
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteReaderTrait, ZByteWriterTrait};
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
pub use zune_gif::GifDecoder;
use zune_gif::{GifDecoderErrors, GifEncoderErrors};

use crate::codecs::{create_options_for_encoder, ImageFormat};
use crate::errors::ImageErrors;
use crate::errors::ImgEncodeErrors::ImageEncodeErrors;
use crate::frame::Frame;
use crate::image::Image;
use crate::metadata::ImageMetadata;
use crate::traits::{DecodeInto, DecoderTrait, EncoderTrait};

impl<T> DecoderTrait for GifDecoder<T>
where
    T: ZByteReaderTrait,
{
    fn decode(&mut self) -> Result<Image, ImageErrors> {
        let metadata = DecoderTrait::read_headers(self)?.unwrap();
        let (width, height) = metadata.dimensions();
        let colorspace = self.colorspace();
        let size = self
            .output_buffer_size()
            .ok_or(ImageErrors::GenericStr("gif: image too large"))?;
        // one canvas, reused for every frame
        let mut canvas = vec![0_u8; size];

        let mut image = if self.is_animated() && self.options().gif_decode_animated() {
            let mut frames = Vec::with_capacity(self.num_frames());
            while self.more_frames() {
                self.decode_headers()?;
                // the file can end earlier than the frame count said
                let Some(info) = self.frame_info() else {
                    break;
                };
                self.decode_into(&mut canvas)?;
                frames.push(Frame::from_u8(
                    &canvas,
                    colorspace,
                    usize::from(info.delay),
                    100,
                ));
            }
            Image::new_frames(frames, BitDepth::Eight, width, height, colorspace)
        } else {
            self.decode_into(&mut canvas)?;
            Image::from_u8(&canvas, width, height, colorspace)
        };
        image.metadata = metadata;
        Ok(image)
    }

    fn dimensions(&self) -> Option<(usize, usize)> {
        self.dimensions()
    }

    fn out_colorspace(&self) -> ColorSpace {
        self.colorspace()
    }

    fn name(&self) -> &'static str {
        "GIF Decoder"
    }

    fn read_headers(&mut self) -> Result<Option<ImageMetadata>, ImageErrors> {
        self.decode_headers()?;
        let (width, height) = self.dimensions().unwrap();
        Ok(Some(ImageMetadata {
            format: Some(ImageFormat::GIF),
            colorspace: self.colorspace(),
            depth: BitDepth::Eight,
            width,
            height,
            loop_count: self.num_plays(),
            source_bits: Some(8),
            ..Default::default()
        }))
    }
}

impl<T> DecodeInto for GifDecoder<T>
where
    T: ZByteReaderTrait,
{
    type BufferType = u8;

    /// Decode the first frame into `buffer`
    fn decode_into(&mut self, buffer: &mut [u8]) -> Result<(), ImageErrors> {
        self.decode_into(buffer)?;
        Ok(())
    }

    fn decode_output_buffer_size(&mut self) -> Result<usize, ImageErrors> {
        self.decode_headers()?;
        self.output_buffer_size()
            .ok_or(ImageErrors::GenericStr("gif: image too large"))
    }
}

impl From<GifDecoderErrors> for ImageErrors {
    fn from(from: GifDecoderErrors) -> Self {
        ImageErrors::ImageDecodeErrors(format!("gif: {from:?}"))
    }
}

impl From<GifEncoderErrors> for ImageErrors {
    fn from(from: GifEncoderErrors) -> Self {
        ImageErrors::EncodeErrors(ImageEncodeErrors(format!("gif: {from:?}")))
    }
}

/// GIF encoder, used through [`EncoderTrait`] or
/// [`ImageFormat::encode`](crate::codecs::ImageFormat::encode).
///
/// Encodes images as GIF, or as animated GIF when they have more than one
/// frame, with each frame's delay and the loop count
/// ([`ImageMetadata::loop_count`](crate::metadata::ImageMetadata::loop_count),
/// forever if unset). After the first frame only the rectangle that changed is
/// stored.
///
/// Frames with at most 256 colors are stored exactly; others are reduced to a
/// palette chosen per frame, dithered if
/// [`EncoderOptions::set_gif_dither`](zune_core::options::EncoderOptions::set_gif_dither)
/// is set. Alpha below 128 becomes transparent, anything else opaque.
#[derive(Default)]
pub struct GifEncoder {
    options: Option<EncoderOptions>,
}

impl GifEncoder {
    /// An encoder with default options
    pub fn new() -> GifEncoder {
        GifEncoder::default()
    }
    /// An encoder with the given options; the image's dimensions, depth and
    /// colorspace are filled in when encoding
    pub fn new_with_options(options: EncoderOptions) -> GifEncoder {
        GifEncoder {
            options: Some(options),
        }
    }
}

impl EncoderTrait for GifEncoder {
    fn name(&self) -> &'static str {
        "GIF encoder"
    }

    fn encode_inner<T: ZByteWriterTrait>(
        &mut self, image: &Image, sink: T,
    ) -> Result<usize, ImageErrors> {
        let options = create_options_for_encoder(self.options, image);
        let frames = image.frames_ref();
        if frames.is_empty() {
            return Err(ImageErrors::EncodeErrors(ImageEncodeErrors(
                "No frame".to_string(),
            )));
        }
        let pixels: Vec<Vec<u8>> = frames.iter().map(|f| f.flatten::<u8>()).collect();

        let mut encoder = zune_gif::GifEncoder::new(&pixels[0], options);
        if frames.len() > 1 {
            // loop as the source did, or forever if it is not known
            let num_plays = image.metadata.loop_count().unwrap_or(0);
            encoder.set_animation(
                num_plays,
                gif_delay(frames[0].numerator, frames[0].denominator),
            );
            for (frame, data) in frames.iter().zip(&pixels).skip(1) {
                encoder.add_frame(data, gif_delay(frame.numerator, frame.denominator));
            }
        }
        Ok(encoder.encode(sink)?)
    }

    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        &[
            ColorSpace::Luma,
            ColorSpace::LumaA,
            ColorSpace::RGB,
            ColorSpace::RGBA,
        ]
    }

    fn format(&self) -> ImageFormat {
        ImageFormat::GIF
    }

    fn supported_bit_depth(&self) -> &'static [BitDepth] {
        &[BitDepth::Eight]
    }

    fn default_depth(&self, _: BitDepth) -> BitDepth {
        BitDepth::Eight
    }

    fn default_colorspace(&self, colorspace: ColorSpace) -> ColorSpace {
        if colorspace.has_alpha() {
            ColorSpace::RGBA
        } else {
            ColorSpace::RGB
        }
    }

    fn set_options(&mut self, opts: EncoderOptions) {
        self.options = Some(opts)
    }

    fn supports_animated_images(&self) -> bool {
        true
    }
}

/// A frame delay of `numerator / denominator` seconds in the hundredths of a
/// second GIF stores, rounded. A denominator of 0 is treated as 100.
fn gif_delay(numerator: usize, denominator: usize) -> u16 {
    let denominator = if denominator == 0 { 100 } else { denominator } as u128;
    let hundredths = (numerator as u128 * 100 + denominator / 2) / denominator;
    u16::try_from(hundredths).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use zune_core::bit_depth::BitDepth;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;

    use super::{gif_delay, GifDecoder, GifEncoder};
    use crate::codecs::png::PngEncoder;
    use crate::codecs::ImageFormat;
    use crate::frame::Frame;
    use crate::image::Image;
    use crate::traits::{DecoderTrait, EncoderTrait};

    fn test_gif(name: &str) -> Vec<u8> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-images/gif/");
        std::fs::read(format!("{path}{name}")).unwrap()
    }

    fn decode_gif(data: &[u8]) -> Image {
        let mut decoder = GifDecoder::new(ZCursor::new(data));
        DecoderTrait::decode(&mut decoder).unwrap()
    }

    fn decode_png(data: &[u8]) -> Image {
        let mut decoder = zune_png::PngDecoder::new(ZCursor::new(data));
        DecoderTrait::decode(&mut decoder).unwrap()
    }

    fn encode_gif(image: &Image) -> Vec<u8> {
        let mut out = Vec::new();
        GifEncoder::new().encode(image, &mut out).unwrap();
        out
    }

    fn encode_png(image: &Image) -> Vec<u8> {
        let mut out = Vec::new();
        PngEncoder::new().encode(image, &mut out).unwrap();
        out
    }

    /// Pixels as RGBA, so RGB and RGBA images compare
    fn rgba(frame: &Frame, colorspace: ColorSpace) -> Vec<u8> {
        let pixels = frame.flatten::<u8>();
        match colorspace {
            ColorSpace::RGBA => pixels,
            ColorSpace::RGB => pixels
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            c => unreachable!("{c:?}"),
        }
    }

    /// Same dimensions, frame count, loop count, delays and pixels, after
    /// RGB is widened to RGBA
    fn assert_same_animation(a: &Image, b: &Image) {
        assert_eq!(a.dimensions(), b.dimensions());
        assert_eq!(a.frames_len(), b.frames_len());
        assert_eq!(a.metadata().loop_count(), b.metadata().loop_count());
        for (i, (x, y)) in a.frames_ref().iter().zip(b.frames_ref()).enumerate() {
            assert!(
                rgba(x, a.colorspace()) == rgba(y, b.colorspace()),
                "frame {i}"
            );
            // delays as the same number of seconds
            assert_eq!(
                x.numerator() * y.denominator().max(1),
                y.numerator() * x.denominator().max(1),
                "frame {i}"
            );
        }
    }

    const ANIMATED: [&str; 4] = [
        "anim_pan_200x120_30f.gif",
        "anim_restore_96x96_24f.gif",
        "anim_sprite_240x240_60f.gif",
        "anim_tiny_64x64_120f.gif",
    ];

    #[test]
    fn animated_gifs_decode_to_frames() {
        for (name, frames, plays) in [
            ("anim_pan_200x120_30f.gif", 30, Some(1)),
            ("anim_restore_96x96_24f.gif", 24, Some(0)),
            ("anim_sprite_240x240_60f.gif", 60, Some(0)),
            ("anim_tiny_64x64_120f.gif", 120, Some(4)),
            ("photo_dither_640x457.gif", 1, None),
        ] {
            let image = decode_gif(&test_gif(name));
            assert_eq!(image.frames_len(), frames, "{name}");
            assert_eq!(image.metadata().loop_count(), plays, "{name}");
            assert_eq!(image.metadata().image_format(), Some(ImageFormat::GIF));
        }
        // only the first frame when asked
        let data = test_gif("anim_sprite_240x240_60f.gif");
        let options = DecoderOptions::default().gif_set_decode_animated(false);
        let mut decoder = GifDecoder::new_with_options(ZCursor::new(&data), options);
        let first = DecoderTrait::decode(&mut decoder).unwrap();
        assert_eq!(first.frames_len(), 1);
        assert!(first.frames_ref()[0].flatten::<u8>() == decode_gif(&data).frames_ref()[0].flatten::<u8>());
    }

    #[test]
    fn gifs_round_trip_through_gif() {
        for name in ANIMATED {
            let image = decode_gif(&test_gif(name));
            let again = decode_gif(&encode_gif(&image));
            assert_same_animation(&image, &again);
        }
    }

    /// GIF -> APNG -> GIF keeps every frame, delay and the loop count exactly
    #[test]
    fn gif_to_apng_and_back() {
        for name in ANIMATED {
            let gif = decode_gif(&test_gif(name));
            let apng = decode_png(&encode_png(&gif));
            assert_same_animation(&gif, &apng);
            let back = decode_gif(&encode_gif(&apng));
            assert_same_animation(&gif, &back);
        }
    }

    /// APNG -> GIF -> APNG: frame count, loop count and delays survive; pixels
    /// are exact where the frames fit in GIF and close otherwise
    #[test]
    fn apng_to_gif_and_back() {
        let files: [(&[u8], &str); 3] = [
            (
                include_bytes!("../../../zune-png/tests/random/animated_ball.png"),
                "animated_ball",
            ),
            (
                include_bytes!("../../../zune-png/tests/random/clock.png"),
                "clock",
            ),
            (
                include_bytes!("../../../zune-png/tests/random/030.png"),
                "030",
            ),
        ];
        for (data, name) in files {
            let apng = decode_png(data);
            assert!(apng.frames_len() > 1);
            let gif = decode_gif(&encode_gif(&apng));
            assert_eq!(gif.frames_len(), apng.frames_len(), "{name}");
            assert_eq!(
                gif.metadata().loop_count(),
                apng.metadata().loop_count(),
                "{name}"
            );
            let back = decode_png(&encode_png(&gif));
            assert_same_animation(&gif, &back);

            for (i, (a, g)) in apng.frames_ref().iter().zip(gif.frames_ref()).enumerate() {
                // delays rounded to hundredths of a second
                let secs = |f: &Frame| f.numerator() as f64 / f.denominator().max(1) as f64;
                assert!((secs(a) - secs(g)).abs() <= 0.005 + 1e-9, "{name} frame {i}");
                // GIF alpha is on or off: compare visible pixels, and alpha by threshold
                let (pa, pg) = (
                    to_rgba8(a, apng.colorspace(), apng.depth()),
                    rgba(g, gif.colorspace()),
                );
                let mut err = 0.0;
                let mut n = 0.0;
                for (p, q) in pa.chunks_exact(4).zip(pg.chunks_exact(4)) {
                    assert_eq!(p[3] >= 128, q[3] == 255, "{name} frame {i} alpha");
                    if p[3] >= 128 {
                        for k in 0..3 {
                            err += (f64::from(p[k]) - f64::from(q[k])).powi(2);
                        }
                        n += 3.0;
                    }
                }
                let mse = if n > 0.0 { err / n } else { 0.0 };
                assert!(mse < 30.0, "{name} frame {i}: mse {mse}");
            }
        }
    }

    fn to_rgba8(frame: &Frame, colorspace: ColorSpace, depth: BitDepth) -> Vec<u8> {
        let samples: Vec<u8> = match depth {
            BitDepth::Sixteen => frame
                .flatten::<u16>()
                .iter()
                .map(|&v| (v >> 8) as u8)
                .collect(),
            _ => frame.flatten::<u8>(),
        };
        match colorspace {
            ColorSpace::RGBA => samples,
            ColorSpace::RGB => samples
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            ColorSpace::LumaA => samples
                .chunks_exact(2)
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            ColorSpace::Luma => samples.iter().flat_map(|&v| [v, v, v, 255]).collect(),
            c => unreachable!("{c:?}"),
        }
    }

    /// A synthetic animation with few colors goes through APNG and GIF
    /// unchanged, with its loop count and delays
    #[test]
    fn exact_animation_converts_both_ways() {
        let (w, h) = (40, 30);
        let mut pixels = vec![0_u8; w * h * 4];
        let mut frames = Vec::new();
        for f in 0..8 {
            for y in 5..15 {
                for x in f * 3..f * 3 + 10 {
                    pixels[(y * w + x) * 4..][..4].copy_from_slice(&[255, f as u8 * 30, 0, 255]);
                }
            }
            frames.push(Frame::from_u8(&pixels, ColorSpace::RGBA, 3 + f, 100));
        }
        let mut image = Image::new_frames(frames, BitDepth::Eight, w, h, ColorSpace::RGBA);
        image.metadata_mut().set_loop_count(Some(5));

        let gif = decode_gif(&encode_gif(&image));
        assert_same_animation(&image, &gif);
        let apng = decode_png(&encode_png(&gif));
        assert_same_animation(&image, &apng);
        let gif_again = decode_gif(&encode_gif(&apng));
        assert_same_animation(&image, &gif_again);
    }

    #[test]
    fn image_api_reads_and_writes_gif() {
        let data = test_gif("anim_tiny_64x64_120f.gif");
        let image = Image::read(ZCursor::new(&data), DecoderOptions::default()).unwrap();
        assert_eq!(image.frames_len(), 120);
        let out = image.write_to_vec(ImageFormat::GIF).unwrap();
        assert_eq!(&out[..6], b"GIF89a");
        assert_eq!(ImageFormat::encoder_for_extension("gif"), Some(ImageFormat::GIF));
        assert!(ImageFormat::GIF.has_encoder() && ImageFormat::GIF.has_decoder());
        let (format, _) = ImageFormat::guess_format(ZCursor::new(&data)).unwrap();
        assert_eq!(format, ImageFormat::GIF);
        // grayscale and 16 bit images are converted
        let gray = Image::fill(40_u16, ColorSpace::Luma, 8, 8);
        let gif = decode_gif(&gray.write_to_vec(ImageFormat::GIF).unwrap());
        assert_eq!(gif.colorspace(), ColorSpace::RGB);
    }

    #[test]
    fn delays_in_hundredths() {
        assert_eq!(gif_delay(1, 10), 10);
        assert_eq!(gif_delay(7, 100), 7);
        assert_eq!(gif_delay(1, 1000), 0);
        assert_eq!(gif_delay(5, 1000), 1);
        assert_eq!(gif_delay(9, 0), 9);
        assert_eq!(gif_delay(100_000, 1), u16::MAX);
    }
}
