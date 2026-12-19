//! WebP decoding and encoding support, via [image-webp](image_webp)
//!
//! Lossy and lossless WebP images are decoded; the encoder writes lossless WebP.
//!
//! An animated WebP decodes to an image with one frame per animation frame,
//! each fully composited, with its delay in milliseconds. An image with more
//! than one frame is encoded as an animation: every frame after the first
//! covers only the area that changed, with its delay rounded to milliseconds
//! and the loop count from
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
/// container. A frame after the first holds only the area that changed
/// since the frame before it.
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

    let channels = image.colorspace().num_components();
    let has_alpha = image.colorspace().has_alpha();

    let mut flags = 1 << 1; // animation
    if has_alpha {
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

    let canvas = Area {
        x:      0,
        y:      0,
        width:  width as usize,
        height: height as usize
    };
    let mut previous: Option<&[u8]> = None;
    for (frame, data) in image.frames_ref().iter().zip(frames) {
        let area = previous.map_or(canvas, |p| changed_area(p, data, canvas.width, channels));
        let pixels = area.crop(data, canvas.width, channels);
        let mut image_chunk = encode_still(&pixels, area, color_type)?;
        let mut blend = false;

        // where the frame before shows through, transparent pixels may
        // compress better than the pixels themselves
        if let Some(blended) = previous.filter(|_| has_alpha).and_then(|p| {
            transparent_where_unchanged(&pixels, &area.crop(p, canvas.width, channels), channels)
        }) {
            let blended_chunk = encode_still(&blended, area, color_type)?;
            if blended_chunk.len() < image_chunk.len() {
                (image_chunk, blend) = (blended_chunk, true);
            }
        }

        // offsets are stored halved, sizes minus one
        let mut anmf = Vec::with_capacity(16 + image_chunk.len());
        anmf.extend_from_slice(&(area.x as u32 / 2).to_le_bytes()[..3]);
        anmf.extend_from_slice(&(area.y as u32 / 2).to_le_bytes()[..3]);
        anmf.extend_from_slice(&(area.width as u32 - 1).to_le_bytes()[..3]);
        anmf.extend_from_slice(&(area.height as u32 - 1).to_le_bytes()[..3]);
        anmf.extend_from_slice(
            &webp_duration(frame.numerator, frame.denominator).to_le_bytes()[..3]
        );
        // keep the frame in place for the next one; bit 1 set means replace
        // the area instead of blending onto it
        anmf.push(if blend { 0 } else { 1 << 1 });
        anmf.extend_from_slice(&image_chunk);
        write_chunk(&mut body, b"ANMF", &anmf);

        previous = Some(data);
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

/// A rectangle of the canvas, in pixels
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    x:      usize,
    y:      usize,
    width:  usize,
    height: usize
}

impl Area {
    /// The pixels of this area in `data`, an image `stride` pixels wide
    fn crop(self, data: &[u8], stride: usize, channels: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.width * self.height * channels);
        for row in data
            .chunks_exact(stride * channels)
            .skip(self.y)
            .take(self.height)
        {
            out.extend_from_slice(&row[self.x * channels..(self.x + self.width) * channels]);
        }
        out
    }
}

/// The smallest area holding every pixel that differs between `previous`
/// and `current`, both `width` pixels wide, its corner moved to even
/// coordinates since WebP stores frame offsets halved
///
/// When nothing changed this is the top left pixel, as a frame can't be
/// empty.
fn changed_area(previous: &[u8], current: &[u8], width: usize, channels: usize) -> Area {
    let (mut left, mut top, mut right, mut bottom) = (usize::MAX, usize::MAX, 0, 0);
    let rows = previous
        .chunks_exact(width * channels)
        .zip(current.chunks_exact(width * channels));
    for (y, (a, b)) in rows.enumerate() {
        if a == b {
            continue;
        }
        let changed = |(x, (p, c)): &(usize, (&[u8], &[u8]))| (p != c).then_some(*x);
        let mut pixels = a
            .chunks_exact(channels)
            .zip(b.chunks_exact(channels))
            .enumerate();
        let first = pixels.find_map(|p| changed(&p)).unwrap_or(0);
        let last = pixels.rev().find_map(|p| changed(&p)).unwrap_or(first);
        (left, right) = (left.min(first), right.max(last + 1));
        (top, bottom) = (top.min(y), y + 1);
    }
    if top == usize::MAX {
        return Area {
            x:      0,
            y:      0,
            width:  1,
            height: 1
        };
    }
    let (x, y) = (left & !1, top & !1);
    Area {
        x,
        y,
        width: right - x,
        height: bottom - y
    }
}

/// `current` with every pixel equal to the one in `previous` made fully
/// transparent, so that blending it onto `previous` gives `current` again
///
/// `None` when a changed pixel is not fully opaque, as blending would mix it
/// with the pixel below.
fn transparent_where_unchanged(
    current: &[u8], previous: &[u8], channels: usize
) -> Option<Vec<u8>> {
    let mut out = current.to_vec();
    for (pixel, below) in out
        .chunks_exact_mut(channels)
        .zip(previous.chunks_exact(channels))
    {
        if pixel == below {
            pixel.fill(0);
        } else if pixel[channels - 1] != u8::MAX {
            return None;
        }
    }
    Some(out)
}

/// `pixels` of `area` encoded as lossless WebP, as the bare `VP8L` chunk
fn encode_still(pixels: &[u8], area: Area, color_type: ColorType) -> Result<Vec<u8>, ImageErrors> {
    let mut still = Vec::new();
    WebPEncoder::new(&mut still)
        .encode(pixels, area.width as u32, area.height as u32, color_type)
        .map_err(encode_error)?;
    // without metadata the encoder writes RIFF, its size and WEBP, then the
    // VP8L chunk alone
    Ok(still.split_off(12))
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

    use zune_core::bit_depth::BitDepth;
    use zune_core::colorspace::ColorSpace;

    use super::{changed_area, webp_duration, Area, ZuneWebpDecoder, ZuneWebpImageEncoder};
    use crate::frame::Frame;
    use crate::image::Image;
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
    fn opaque_changes_are_blended_onto_the_frame_before() {
        // a gradient, then the same with a diagonal of opaque white pixels
        let first: Vec<u8> = (0..64 * 64)
            .flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 128, 200])
            .collect();
        let mut second = first.clone();
        for i in 0..64 {
            second[(i * 64 + i) * 4..][..4].copy_from_slice(&[255; 4]);
        }
        let frames = [&first, &second].map(|f| Frame::from_u8(f, ColorSpace::RGBA, 100, 1000));
        let mut image =
            Image::new_frames(frames.to_vec(), BitDepth::Eight, 64, 64, ColorSpace::RGBA);
        image.metadata.loop_count = Some(0);

        let mut encoded = Vec::new();
        ZuneWebpImageEncoder::new()
            .encode(&image, &mut encoded)
            .unwrap();
        let decoded = ZuneWebpDecoder::new(Cursor::new(&encoded))
            .unwrap()
            .decode()
            .unwrap();

        let anmf: Vec<usize> = (0..encoded.len() - 4)
            .filter(|&i| &encoded[i..i + 4] == b"ANMF")
            .collect();
        // the flags follow the chunk header and five 24-bit fields
        assert_eq!(encoded[anmf[1] + 8 + 15], 0, "the second frame is blended");
        assert_eq!(decoded.frames_len(), 2);
        assert_eq!(decoded.frames_ref()[0].flatten::<u8>(), first);
        assert_eq!(decoded.frames_ref()[1].flatten::<u8>(), second);
    }

    #[test]
    fn the_changed_area_starts_at_even_coordinates() {
        let previous = vec![0_u8; 8 * 6];
        let mut current = previous.clone();
        current[3 * 8 + 3] = 1;
        current[4 * 8 + 5] = 1;
        let area = |x, y, width, height| Area {
            x,
            y,
            width,
            height
        };
        assert_eq!(changed_area(&previous, &current, 8, 1), area(2, 2, 4, 3));
        assert_eq!(changed_area(&previous, &previous, 8, 1), area(0, 0, 1, 1));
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
