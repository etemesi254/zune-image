/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
#![cfg_attr(feature = "docs", doc(cfg(feature = "png")))]
#![cfg(feature = "png")]
#![allow(unused_variables)]

//! PNG and animated PNG (APNG) decoding and encoding, with zune-png.
//!
//! An animated PNG decodes to an image with one frame per animation frame, each
//! fully composited, with its delay; the loop count goes to
//! [`ImageMetadata::loop_count`](crate::metadata::ImageMetadata::loop_count).
//! An image with more than one frame is encoded as an animated PNG, so animations
//! round trip.
use crate::prelude::*;

use zune_core::bit_depth::{BitDepth, BitType};
use zune_core::bytestream::{ZByteReaderTrait, ZByteWriterTrait};
use zune_core::colorspace::{ColorCharacteristics, ColorPrimaries, ColorSpace, SingleColorPrimary};
use zune_core::log::warn;
use zune_core::options::EncoderOptions;
use zune_core::result::DecodingResult;
use zune_png::error::PngDecodeErrors;
use zune_png::*;

use crate::codecs::{create_options_for_encoder, ImageFormat};
use crate::errors::ImageErrors;
use crate::errors::ImageErrors::ImageDecodeErrors;
use crate::errors::ImgEncodeErrors::ImageEncodeErrors;
use crate::frame::{Endianness, Frame};
use crate::image::Image;
use crate::metadata::ImageMetadata;
use crate::traits::{DecodeInto, DecoderTrait, EncoderTrait};
pub use zune_png::PngDecoder;

impl<T> DecoderTrait for PngDecoder<T>
where
    T: ZByteReaderTrait,
{
    fn decode(&mut self) -> Result<Image, ImageErrors> {
        let metadata = self.read_headers()?.unwrap();

        let depth = self.depth().unwrap();
        let (width, height) = self.dimensions().unwrap();
        let colorspace = self.colorspace().unwrap();

        if self.is_animated() && self.options().png_decode_animated() {
            return decode_animated(self, metadata, depth, width, height, colorspace);
        }
        let pixels = self
            .decode()
            .map_err(<error::PngDecodeErrors as Into<ImageErrors>>::into)?;

        let mut image = match pixels {
            DecodingResult::U8(data) => Image::from_u8(&data, width, height, colorspace),
            DecodingResult::U16(data) => Image::from_u16(&data, width, height, colorspace),
            _ => unreachable!(),
        };
        // metadata
        image.metadata = metadata;

        Ok(image)
    }
    fn dimensions(&self) -> Option<(usize, usize)> {
        self.dimensions()
    }

    fn out_colorspace(&self) -> ColorSpace {
        self.colorspace().unwrap_or(ColorSpace::Unknown)
    }

    fn name(&self) -> &'static str {
        "PNG Decoder"
    }

    fn read_headers(&mut self) -> Result<Option<ImageMetadata>, crate::errors::ImageErrors> {
        self.decode_headers()
            .map_err(<error::PngDecodeErrors as Into<ImageErrors>>::into)?;

        let (width, height) = self.dimensions().unwrap();
        let depth = self.depth().unwrap();

        let info = self.info().unwrap();
        // 1. Map the cICP transfer function
        let transfer_curve = info
            .cicp_info
            .as_ref()
            .map(|cicp| cicp_transfer_characteristics(cicp.transfer_function));

        // 2. Map the cHRM chunk to ColorPrimaries struct
        let color_primaries = info.chrm_info.as_ref().map(|chrm| ColorPrimaries {
            red: SingleColorPrimary {
                x: chrm.red_x as f64 / 100_000.0,
                y: chrm.red_y as f64 / 100_000.0,
                z: 0.0,
            },
            green: SingleColorPrimary {
                x: chrm.green_x as f64 / 100_000.0,
                y: chrm.green_y as f64 / 100_000.0,
                z: 0.0,
            },
            blue: SingleColorPrimary {
                x: chrm.blue_x as f64 / 100_000.0,
                y: chrm.blue_y as f64 / 100_000.0,
                z: 0.0,
            },
            white_point: SingleColorPrimary {
                x: chrm.white_point_x as f64 / 100_000.0,
                y: chrm.white_point_y as f64 / 100_000.0,
                z: 0.0,
            },
        });

        // 3. Extract the Brightness limits
        let max_cll = info.clli_info.as_ref().map(|clli| clli.max_cll);
        let mut metadata = ImageMetadata {
            format: Some(ImageFormat::PNG),
            colorspace: self.colorspace().unwrap(),
            depth,
            width,
            height,
            color_trc: transfer_curve,
            color_primaries,
            max_cll,
            color_standard: info.cicp_info.as_ref().map(|c| c.color_primaries),
            default_gamma: self.info().unwrap().gamma,
            loop_count: self.num_plays(),
            source_bits: self.significant_bits(),
            ..Default::default()
        };
        #[cfg(feature = "metadata")]
        {
            let info = self.info().unwrap();
            // see if we have an exif chunk
            if let Some(exif) = &info.exif {
                metadata.parse_raw_exif(exif)
            }
        }
        // load icc
        if let Some(icc) = &self.info().unwrap().icc_profile {
            metadata.set_icc_chunk(icc.to_owned());
        }

        Ok(Some(metadata))
    }
}

/// Map a cICP transfer characteristics code point to the transfer function
/// it names, see Rec. ITU-T H.273, table 3.
fn cicp_transfer_characteristics(value: u8) -> ColorCharacteristics {
    match value {
        // BT.709, BT.601 and BT.2020 (10 and 12 bit) use the same curve
        1 | 6 | 14 | 15 => ColorCharacteristics::Rec709,
        4 => ColorCharacteristics::Gamma2p2,
        5 => ColorCharacteristics::Gamma2p8,
        7 => ColorCharacteristics::Smpte240,
        8 => ColorCharacteristics::Linear,
        9 => ColorCharacteristics::Log100,
        10 => ColorCharacteristics::Log100Sqrt10,
        11 => ColorCharacteristics::Iec61966,
        12 => ColorCharacteristics::Bt1361,
        13 => ColorCharacteristics::sRGB,
        16 => ColorCharacteristics::PQ,
        17 => ColorCharacteristics::Smpte428,
        18 => ColorCharacteristics::HLG,
        v => ColorCharacteristics::Unknown(v),
    }
}

impl From<zune_png::error::PngDecodeErrors> for ImageErrors {
    fn from(from: zune_png::error::PngDecodeErrors) -> Self {
        let err = format!("png: {from:?}");

        ImageErrors::ImageDecodeErrors(err)
    }
}

#[derive(Default)]
/// PNG encoder, used through [`EncoderTrait`] or [`ImageFormat::encode`](crate::codecs::ImageFormat::encode)
/// Encodes images as PNG, or as animated PNG when they have more than one frame.
///
/// For an animation, each frame after the first is written as the rectangle that
/// changed from the frame before, which keeps files small; the frames decode back
/// exactly. Frame delays and the loop count
/// ([`ImageMetadata::loop_count`](crate::metadata::ImageMetadata::loop_count),
/// forever if unset) are written too.
pub struct PngEncoder {
    options: Option<EncoderOptions>,
}

impl PngEncoder {
    /// An encoder with default options
    pub fn new() -> PngEncoder {
        PngEncoder::default()
    }
    /// An encoder with the given options; the image's dimensions, depth and
    /// colorspace are filled in when encoding
    pub fn new_with_options(options: EncoderOptions) -> PngEncoder {
        PngEncoder {
            options: Some(options),
        }
    }
}

impl EncoderTrait for PngEncoder {
    fn name(&self) -> &'static str {
        "PNG encoder"
    }

    fn encode_inner<T: ZByteWriterTrait>(
        &mut self, image: &Image, sink: T,
    ) -> Result<usize, ImageErrors> {
        let options = create_options_for_encoder(self.options, image);

        let frames = image.frames_ref();
        let Some(frame) = frames.first() else {
            return Err(ImageErrors::EncodeErrors(ImageEncodeErrors(
                "No frame".to_string(),
            )));
        };
        let depth = image.depth();
        let pixels = frame_bytes(frame, depth)?;

        // An image with more frames is written as an animated PNG. Each frame
        // after the first is written as the rectangle that changed from the
        // frame before, which replaces those pixels (BlendOp::Source) and is
        // kept for the next frame (DisposeOp::None), so the frames decode back
        // exactly as they are. With alpha, when every changed pixel is opaque,
        // the unchanged ones are made transparent and the frame is blended
        // over the last (BlendOp::Over): the result is the same, and the
        // transparent pixels compress better.
        let mut animation_frames = Vec::with_capacity(frames.len().saturating_sub(1));
        if frames.len() > 1 {
            let (width, height) = image.dimensions();
            let bytes_per_pixel = image.colorspace().num_components() * depth.size_of();
            let alpha_bytes = if image.colorspace().has_alpha() { depth.size_of() } else { 0 };
            let mut previous = pixels.clone();
            for frame in &frames[1..] {
                let current = frame_bytes(frame, depth)?;
                let (x, y, w, h) =
                    changed_region(&previous, &current, width, height, bytes_per_pixel);
                let rect = (x, y, w, h);
                let mut region = crop(&current, width, bytes_per_pixel, rect);
                let (delay_num, delay_denom) = png_delay(frame.numerator, frame.denominator);
                let mut info = FrameInfo::new(w, h, delay_num, delay_denom);
                info.x_offset = x;
                info.y_offset = y;
                if alpha_bytes > 0 {
                    let before = crop(&previous, width, bytes_per_pixel, rect);
                    if clear_unchanged(&mut region, &before, bytes_per_pixel, alpha_bytes) {
                        info.blend_op = BlendOp::Over;
                    }
                }
                animation_frames.push((region, info));
                previous = current;
            }
        }

        let mut encoder = zune_png::PngEncoder::new(&pixels, options);
        if frames.len() > 1 {
            let (width, height) = image.dimensions();
            let (delay_num, delay_denom) = png_delay(frame.numerator, frame.denominator);
            // loop as the source did, or forever if it is not known
            let num_plays = image.metadata.loop_count().unwrap_or(0);
            encoder.set_animation(num_plays, FrameInfo::new(width, height, delay_num, delay_denom));
            for (region, info) in &animation_frames {
                encoder.add_frame(region, *info);
            }
        }

        if !options.strip_metadata() {
            if let Some(icc) = image.metadata.icc_chunk() {
                encoder.add_icc_profile(icc);
            }
        }

        // outlives the encoder, which borrows the exif written to it
        #[cfg(feature = "metadata")]
        let mut buf = std::io::Cursor::new(Vec::new());

        #[cfg(feature = "metadata")]
        {
            use exif::experimental::Writer;

            if !options.strip_metadata() {
                if let Some(fields) = &image.metadata.exif {
                    let mut writer = Writer::new();

                    for metadatum in fields {
                        writer.push_field(metadatum);
                    }
                    let result = writer.write(&mut buf, false);
                    if result.is_ok() {
                        encoder.add_exif_segment(buf.get_ref());
                    } else {
                        warn!("Writing exif failed {:?}", result);
                    }
                }
            }
        }
        encoder
            .encode(sink)
            .map_err(|e| ImageErrors::EncodeErrors(ImageEncodeErrors(format!("{:?}", e))))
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
        ImageFormat::PNG
    }

    fn supported_bit_depth(&self) -> &'static [BitDepth] {
        &[BitDepth::Eight, BitDepth::Sixteen]
    }

    fn default_depth(&self, depth: BitDepth) -> BitDepth {
        match depth {
            BitDepth::Sixteen | BitDepth::Float32 => BitDepth::Sixteen,
            _ => BitDepth::Eight,
        }
    }
    fn set_options(&mut self, opts: EncoderOptions) {
        self.options = Some(opts)
    }

    fn supports_animated_images(&self) -> bool {
        true
    }
}

/// The bytes of a frame as PNG stores them: 8 bit samples, or 16 bit big endian.
fn frame_bytes(frame: &Frame, depth: BitDepth) -> Result<Vec<u8>, ImageErrors> {
    match depth {
        BitDepth::Eight => Ok(frame.flatten::<u8>()),
        BitDepth::Sixteen => Ok(frame.u16_to_u8_endian(Endianness::Big)?),
        d => Err(ImageErrors::EncodeErrors(ImageEncodeErrors(format!(
            "Unsupported depth {:?}",
            d
        )))),
    }
}

/// The smallest rectangle `(x, y, width, height)` holding every pixel that
/// differs between two frames, or the top left pixel if none does (an APNG
/// frame cannot be empty).
fn changed_region(
    previous: &[u8], current: &[u8], width: usize, height: usize, bytes_per_pixel: usize,
) -> (usize, usize, usize, usize) {
    let row_size = width * bytes_per_pixel;
    let rows = || previous.chunks_exact(row_size).zip(current.chunks_exact(row_size));
    let Some(top) = rows().position(|(a, b)| a != b) else {
        return (0, 0, 1, 1);
    };
    let bottom = height - 1 - rows().rev().position(|(a, b)| a != b).unwrap();
    let (mut left, mut right) = (width, 0);
    for (a, b) in rows().skip(top).take(bottom - top + 1) {
        if let Some(first) = a.iter().zip(b).position(|(x, y)| x != y) {
            left = left.min(first / bytes_per_pixel);
            let last = row_size - 1 - a.iter().zip(b).rev().position(|(x, y)| x != y).unwrap();
            right = right.max(last / bytes_per_pixel);
        }
    }
    (left, top, right - left + 1, bottom - top + 1)
}

/// Make the pixels of `region` that equal `before` fully transparent (all
/// zeros), if every other pixel is fully opaque, and return whether it did.
///
/// Drawn with `BlendOp::Over`, the result is the same as the original region:
/// transparent pixels leave the canvas as it was, and opaque ones replace it.
/// `alpha_bytes` is the size of the alpha sample, which comes last in a pixel.
fn clear_unchanged(
    region: &mut [u8], before: &[u8], bytes_per_pixel: usize, alpha_bytes: usize,
) -> bool {
    let opaque = |pixel: &[u8]| pixel[bytes_per_pixel - alpha_bytes..].iter().all(|&b| b == 0xFF);
    let all_changed_opaque = region
        .chunks_exact(bytes_per_pixel)
        .zip(before.chunks_exact(bytes_per_pixel))
        .all(|(new, old)| new == old || opaque(new));
    if !all_changed_opaque {
        return false;
    }
    for (new, old) in region
        .chunks_exact_mut(bytes_per_pixel)
        .zip(before.chunks_exact(bytes_per_pixel))
    {
        if new == old {
            new.fill(0);
        }
    }
    true
}

/// Copy the rectangle `(x, y, width, height)` out of an image `image_width`
/// pixels wide.
fn crop(
    pixels: &[u8], image_width: usize, bytes_per_pixel: usize,
    (x, y, width, height): (usize, usize, usize, usize),
) -> Vec<u8> {
    let row_size = image_width * bytes_per_pixel;
    let mut out = Vec::with_capacity(width * height * bytes_per_pixel);
    for row in pixels.chunks_exact(row_size).skip(y).take(height) {
        out.extend_from_slice(&row[x * bytes_per_pixel..(x + width) * bytes_per_pixel]);
    }
    out
}

/// A frame delay as the two 16 bit numbers APNG stores. A fraction that does
/// not fit is reduced, or failing that rounded to milliseconds.
fn png_delay(numerator: usize, denominator: usize) -> (u16, u16) {
    fn gcd(a: usize, b: usize) -> usize {
        if b == 0 {
            a
        } else {
            gcd(b, a % b)
        }
    }
    if let (Ok(num), Ok(den)) = (u16::try_from(numerator), u16::try_from(denominator)) {
        return (num, den);
    }
    let divisor = gcd(numerator, denominator).max(1);
    let (num, den) = (numerator / divisor, denominator / divisor);
    match (u16::try_from(num), u16::try_from(den)) {
        (Ok(num), Ok(den)) => (num, den),
        _ if den == 0 => (u16::MAX, 0),
        _ => {
            let millis = (num as u128 * 1000 + den as u128 / 2) / den as u128;
            (u16::try_from(millis).unwrap_or(u16::MAX), 1000)
        }
    }
}

impl<T> DecodeInto for PngDecoder<T>
where
    T: ZByteReaderTrait,
{
    type BufferType = u8;

    fn decode_into(&mut self, buffer: &mut [Self::BufferType]) -> Result<(), ImageErrors> {
        self.decode_into(buffer)
            .map_err(<PngDecodeErrors as Into<ImageErrors>>::into)?;

        Ok(())
    }

    fn decode_output_buffer_size(&mut self) -> Result<usize, ImageErrors> {
        self.decode_headers()
            .map_err(<PngDecodeErrors as Into<ImageErrors>>::into)?;

        // unwrap is okay because we successfully decoded image headers
        Ok(self.output_buffer_size().unwrap())
    }
}

/// Decode every frame of an animated PNG, fully composited
fn decode_animated<T: ZByteReaderTrait>(
    decoder: &mut PngDecoder<T>, metadata: ImageMetadata, depth: BitDepth, width: usize,
    height: usize, colorspace: ColorSpace,
) -> Result<Image, ImageErrors> {
    // decode apng frames
    //let mut previous_frame
    let info = decoder.info().unwrap().clone();

    // Allocate both the main canvas and the backup canvas
    let buffer_size = info.width * info.height * colorspace.num_components();
    let mut output_frames = Vec::new();

    match decoder.depth().unwrap().bit_type() {
        BitType::U8 => {
            let mut output = vec![0; buffer_size];
            let mut apng_ctx = ApngContext::<u8>::new(decoder.info().unwrap(), colorspace);

            while decoder.more_frames() {
                decoder.decode_headers()?;

                // We clone the frame info because we need to store it as `prev_frame_info` at the end of the loop
                let frame = decoder.frame_info().unwrap();

                let pix = decoder.decode_raw()?;
                // A default image that is not part of the animation is not a frame
                if !frame.is_part_of_seq {
                    continue;
                }

                // Use the new APNG post-processing function
                apng_ctx.process_frame(&frame, &pix, &mut output)?;

                // Create the frame from the fully composited output
                let im_frame = Frame::from_u8(
                    &output,
                    colorspace,
                    usize::from(frame.delay_num),
                    usize::from(frame.delay_denom),
                );
                output_frames.push(im_frame);
            }
        }
        BitType::U16 => {
            let mut output = vec![0; buffer_size];

            let mut apng_ctx = ApngContext::<u16>::new(decoder.info().unwrap(), colorspace);

            while decoder.more_frames() {
                decoder.decode_headers()?;

                let frame = decoder.frame_info().unwrap();

                if let DecodingResult::U16(pix) = decoder.decode()? {
                    // A default image that is not part of the animation is not a frame
                    if !frame.is_part_of_seq {
                        continue;
                    }
                    apng_ctx.process_frame(&frame, &pix, &mut output)?;
                    // Create the frame from the fully composited output
                    let im_frame = Frame::from_u16(
                        &output,
                        colorspace,
                        usize::from(frame.delay_num),
                        usize::from(frame.delay_denom),
                    );
                    output_frames.push(im_frame);
                } else {
                    unreachable!("Invalid image state, please report");
                }
            }
        }
        _ => unreachable!(),
    }

    let mut image = Image::new_frames(output_frames, depth, width, height, colorspace);
    image.metadata = metadata;

    Ok(image)
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::{ColorCharacteristics, ColorSpace};
    use zune_core::options::DecoderOptions;
    use zune_png::PngDecoder;

    use crate::codecs::png::PngEncoder;
    use crate::codecs::ImageFormat;
    use crate::image::Image;
    use crate::traits::{DecodeInto, DecoderTrait, EncoderTrait};
    use crate::frame::Frame;
    use zune_core::bit_depth::BitDepth;

    fn create_png() -> Vec<u8> {
        let encoder = PngEncoder::new();
        let image = Image::fill(10_u8, ColorSpace::RGB, 100, 100);
        image.write_to_vec(ImageFormat::PNG).unwrap()
    }
    #[test]
    fn test_png_decode_into() {
        let mut output = vec![0; 100 * 100 * 3];
        let img = create_png();
        let mut decoder = PngDecoder::new(ZCursor::new(&img));
        decoder.decode_into(&mut output).unwrap();
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0_u32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
        }
        !crc
    }

    /// Insert a cICP chunk right after IHDR
    fn create_png_with_cicp(transfer_characteristics: u8) -> Vec<u8> {
        let png = create_png();
        let mut chunk = b"cICP".to_vec();
        chunk.extend_from_slice(&[1, transfer_characteristics, 0, 1]);
        let crc = crc32(&chunk);

        // signature (8) + IHDR length, type, data and crc (4 + 4 + 13 + 4)
        let ihdr_end = 33;
        let mut out = png[..ihdr_end].to_vec();
        out.extend_from_slice(&4_u32.to_be_bytes());
        out.extend_from_slice(&chunk);
        out.extend_from_slice(&crc.to_be_bytes());
        out.extend_from_slice(&png[ihdr_end..]);
        out
    }

    #[test]
    fn test_png_cicp_transfer_characteristics() {
        for (code, expected) in [
            (1, ColorCharacteristics::Rec709),
            (4, ColorCharacteristics::Gamma2p2),
            (13, ColorCharacteristics::sRGB),
            (16, ColorCharacteristics::PQ),
            (17, ColorCharacteristics::Smpte428),
            (2, ColorCharacteristics::Unknown(2))
        ] {
            let png = create_png_with_cicp(code);
            let mut decoder = PngDecoder::new(ZCursor::new(&png));
            let metadata = DecoderTrait::read_headers(&mut decoder).unwrap().unwrap();
            assert_eq!(metadata.color_trc(), Some(expected), "cICP transfer {code}");
        }
    }

    #[test]
    fn test_apng_frames() {
        // acTL num_frames 20, the default image is the first frame
        let ball = include_bytes!("../../../zune-png/tests/random/animated_ball.png");
        // acTL num_frames 2, after a separate default image that is not part of the animation
        let separate_default = include_bytes!("../../../zune-png/tests/random/030.png");
        for (data, frames) in [(&ball[..], 20), (&separate_default[..], 2)] {
            let mut decoder = PngDecoder::new(ZCursor::new(data));
            let image = DecoderTrait::decode(&mut decoder).unwrap();
            assert_eq!(image.frames_len(), frames);
        }
    }

    fn decode_png(data: &[u8]) -> Image {
        let mut decoder = PngDecoder::new(ZCursor::new(data));
        DecoderTrait::decode(&mut decoder).unwrap()
    }

    fn encode_png(image: &Image) -> Vec<u8> {
        let mut out = Vec::new();
        super::PngEncoder::new().encode(image, &mut out).unwrap();
        out
    }

    /// Same dimensions, colorspace, depth, frame count, pixels and delays.
    fn assert_same_animation(a: &Image, b: &Image) {
        assert_eq!(a.dimensions(), b.dimensions());
        assert_eq!(a.colorspace(), b.colorspace());
        assert_eq!(a.depth(), b.depth());
        assert_eq!(a.frames_len(), b.frames_len());
        assert_eq!(a.metadata().loop_count(), b.metadata().loop_count());
        for (i, (x, y)) in a.frames_ref().iter().zip(b.frames_ref()).enumerate() {
            match a.depth() {
                BitDepth::Sixteen => assert!(x.flatten::<u16>() == y.flatten::<u16>(), "frame {i}"),
                _ => assert!(x.flatten::<u8>() == y.flatten::<u8>(), "frame {i}"),
            }
            assert_eq!((x.numerator, x.denominator), (y.numerator, y.denominator), "frame {i}");
        }
    }

    #[test]
    fn animated_pngs_round_trip() {
        let files: [&[u8]; 3] = [
            include_bytes!("../../../zune-png/tests/random/animated_ball.png"),
            include_bytes!("../../../zune-png/tests/random/clock.png"),
            include_bytes!("../../../zune-png/tests/random/030.png"),
        ];
        for data in files {
            let image = decode_png(data);
            assert!(image.frames_len() > 1);
            let encoded = encode_png(&image);
            let decoded = decode_png(&encoded);
            assert_same_animation(&image, &decoded);
            // encoding again gives the same file
            assert_eq!(encode_png(&decoded), encoded);
        }
    }

    /// 16 bit RGBA frames with partly transparent pixels, frames that change
    /// only in a corner, and frames that do not change.
    #[test]
    fn sixteen_bit_animation_round_trips() {
        let (w, h) = (23, 17);
        let mut frames = Vec::new();
        let mut pixels: Vec<u16> = (0..w * h * 4).map(|i| (i * 2477) as u16).collect();
        for f in 0..6_usize {
            match f {
                // unchanged frame
                2 => {}
                // one corner pixel
                3 => pixels[(w * h - 1) * 4] ^= 0xFFFF,
                // a block in the middle
                _ => {
                    for y in 5..9 {
                        for x in 3 + f..10 + f {
                            pixels[(y * w + x) * 4 + f % 4] = (f * 9000 + x * 31) as u16;
                        }
                    }
                }
            }
            frames.push(Frame::from_u16(&pixels, ColorSpace::RGBA, 1 + f, 30));
        }
        let mut image = Image::new_frames(frames, BitDepth::Sixteen, w, h, ColorSpace::RGBA);
        image.metadata_mut().set_loop_count(Some(3));
        let decoded = decode_png(&encode_png(&image));
        assert_eq!(decoded.metadata().loop_count(), Some(3));
        assert_same_animation(&image, &decoded);
    }

    /// 16 bit images and animations stripped to 8 bits are 8 bit images, with the high byte
    /// of each sample
    #[test]
    fn sixteen_bit_images_strip_to_eight_bits() {
        let (w, h) = (5, 7);
        let options = DecoderOptions::default().png_set_strip_to_8bit(true);
        for colorspace in [
            ColorSpace::Luma,
            ColorSpace::LumaA,
            ColorSpace::RGB,
            ColorSpace::RGBA,
        ] {
            let samples = w * h * colorspace.num_components();
            for frames in [1, 3] {
                let pixels: Vec<Vec<u16>> = (0..frames)
                    .map(|f| (0..samples).map(|i| ((i + f) * 2477) as u16 | 0xFF).collect())
                    .collect();
                let frames = pixels
                    .iter()
                    .map(|pixels| Frame::from_u16(pixels, colorspace, 1, 10))
                    .collect();
                let image = Image::new_frames(frames, BitDepth::Sixteen, w, h, colorspace);
                let png = encode_png(&image);

                let stripped = Image::read(ZCursor::new(&png), options).unwrap();
                assert_eq!(stripped.depth(), BitDepth::Eight);
                let expected: Vec<Vec<u8>> = pixels
                    .iter()
                    .map(|pixels| pixels.iter().map(|x| (x >> 8) as u8).collect())
                    .collect();
                assert_eq!(stripped.flatten_to_u8(), expected, "{colorspace:?}");
            }
        }
    }

    /// Opaque changes over a partly transparent background: frames are written
    /// with transparent unchanged pixels and Over blending, and still decode
    /// exactly.
    #[test]
    fn opaque_changes_round_trip_with_over_blending() {
        let (w, h) = (40, 30);
        let mut pixels: Vec<u8> = (0..w * h * 4)
            .map(|i| if i % 4 == 3 { (i / 4 % 3 * 100) as u8 } else { (i * 13) as u8 })
            .collect();
        let mut frames = vec![Frame::from_u8(&pixels, ColorSpace::RGBA, 1, 10)];
        for f in 0..5 {
            for y in 4 + f..12 + f {
                for x in 6 + 2 * f..20 + 2 * f {
                    if (x + y) % 3 != 0 {
                        let p = (y * w + x) * 4;
                        pixels[p..p + 4].copy_from_slice(&[f as u8 * 40, 200, x as u8, 255]);
                    }
                }
            }
            frames.push(Frame::from_u8(&pixels, ColorSpace::RGBA, 1, 10));
        }
        let image = Image::new_frames(frames, BitDepth::Eight, w, h, ColorSpace::RGBA);
        let encoded = encode_png(&image);
        // the frames after the first use Over (blend_op 1, the last fcTL byte)
        let fctl_blends: Vec<u8> = encoded
            .windows(4)
            .enumerate()
            .filter(|(_, w)| *w == b"fcTL")
            .map(|(i, _)| encoded[i + 4 + 25])
            .collect();
        assert_eq!(fctl_blends, [0, 1, 1, 1, 1, 1]);
        let mut expected = image.clone();
        expected.metadata_mut().set_loop_count(Some(0));
        assert_same_animation(&expected, &decode_png(&encoded));
    }

    #[test]
    fn grayscale_animation_round_trips() {
        let (w, h) = (31, 9);
        let frames: Vec<Frame> = (0..4_u8)
            .map(|f| {
                let pixels: Vec<u8> = (0..w * h).map(|i| (i as u8).wrapping_mul(f + 1)).collect();
                Frame::from_u8(&pixels, ColorSpace::Luma, 1, 10)
            })
            .collect();
        let image = Image::new_frames(frames, BitDepth::Eight, w, h, ColorSpace::Luma);
        let decoded = decode_png(&encode_png(&image));
        // no loop count given: the animation loops forever
        assert_eq!(decoded.metadata().loop_count(), Some(0));
        let mut expected = image.clone();
        expected.metadata_mut().set_loop_count(Some(0));
        assert_same_animation(&expected, &decoded);
    }

    #[test]
    fn delays_fit_in_sixteen_bits() {
        assert_eq!(super::png_delay(1, 10), (1, 10));
        // reduced
        assert_eq!(super::png_delay(100_000, 1_000_000), (1, 10));
        // in milliseconds when reducing is not enough
        assert_eq!(super::png_delay(1, 100_003), (0, 1000));
        assert_eq!(super::png_delay(70_001, 100_003), (700, 1000));
        // a denominator of 0 means 100 in APNG and is kept
        assert_eq!(super::png_delay(9, 0), (9, 0));
        assert_eq!(super::png_delay(100_000, 0), (1, 0));
    }

    #[test]
    fn changed_regions() {
        let a = vec![0_u8; 4 * 3 * 2];
        assert_eq!(super::changed_region(&a, &a, 4, 3, 2), (0, 0, 1, 1));
        let mut b = a.clone();
        b[(4 + 2) * 2 + 1] = 1;
        b[(2 * 4 + 1) * 2] = 1;
        assert_eq!(super::changed_region(&a, &b, 4, 3, 2), (1, 1, 2, 2));
    }
}

