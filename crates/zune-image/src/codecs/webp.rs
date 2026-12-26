//! WebP decoding and encoding support, via [image-webp](image_webp)
//!
//! Lossy and lossless WebP images are decoded; the encoder writes lossless WebP.
//!
//! An animated WebP decodes to an image with one frame per animation frame,
//! each fully composited, with its delay in milliseconds. The encoder writes
//! the first frame only.
//!
//! EXIF fields and the ICC profile are read and written.
#![cfg(feature = "webp")]

use crate::prelude::*;
use std::io::{BufRead, Seek, Write};

use image_webp::{ColorType, DecodingError, LoopCount, WebPEncoder};
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteReaderTrait, ZByteWriterTrait};
use zune_core::colorspace::ColorSpace;
use zune_core::log::{trace, warn};
use zune_core::options::EncoderOptions;

use crate::codecs::{create_options_for_encoder, ImageFormat};
use crate::errors::{ImageErrors, ImgEncodeErrors};
use crate::frame::Frame;
use crate::image::Image;
use crate::metadata::{AlphaState, ImageMetadata};
use crate::traits::{DecodeInto, DecoderTrait, EncoderTrait};

/// The largest ICC profile or EXIF chunk that is read, 16 MiB. The profile in a
/// JPEG can't be larger than that either.
const MAX_METADATA_SIZE: usize = 1 << 24;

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

    /// Read the ICC profile and the EXIF fields into `metadata`. The image is
    /// usable without them, so those that can't be read or are larger than
    /// [`MAX_METADATA_SIZE`] are left out.
    fn read_profiles(&mut self, metadata: &mut ImageMetadata) {
        // don't allocate what a corrupt chunk size asks for
        self.inner.set_memory_limit(MAX_METADATA_SIZE);
        match self.inner.icc_profile() {
            Ok(Some(icc)) => metadata.set_icc_chunk(icc),
            Ok(None) => {}
            Err(e) => warn!("Could not read the ICC profile: {}", e)
        }
        #[cfg(feature = "metadata")]
        match self.inner.exif_metadata() {
            Ok(Some(exif)) => {
                // some writers keep the header that EXIF data has in a JPEG
                let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(&exif);
                metadata.parse_raw_exif(exif);
            }
            Ok(None) => {}
            Err(e) => warn!("Could not read the EXIF data: {}", e)
        }
        self.inner.set_memory_limit(usize::MAX);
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
        let mut metadata = ImageMetadata {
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
        };
        self.read_profiles(&mut metadata);
        Ok(Some(metadata))
    }
}

/// Lossless WebP encoder, used through [`EncoderTrait`] or
/// [`ImageFormat::encode`](crate::codecs::ImageFormat::encode)
///
/// Writes the EXIF fields and the ICC profile, unless
/// [`EncoderOptions::strip_metadata`] is set.
#[derive(Default)]
pub struct ZuneWebpImageEncoder {
    options: Option<EncoderOptions>
}

impl ZuneWebpImageEncoder {
    /// An encoder with default options
    pub fn new() -> Self {
        Self::default()
    }

    /// An encoder with the given options; the image's dimensions, depth and
    /// colorspace are filled in when encoding
    pub fn new_with_options(options: EncoderOptions) -> Self {
        Self {
            options: Some(options)
        }
    }
}

/// Whether `icc` describes RGB colors, which is what WebP stores. The profile
/// of an image that was grayscale or CMYK does not fit its pixels anymore.
fn is_rgb_profile(icc: &[u8]) -> bool {
    // the data color space field of the profile header
    icc.get(16..20) == Some(b"RGB ".as_slice())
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
        let options = create_options_for_encoder(self.options, image);
        let data = &image.to_u8()[0];
        let mut output = Vec::with_capacity(data.len());

        let mut encoder = WebPEncoder::new(&mut output);

        if !options.strip_metadata() {
            match image.metadata.icc_chunk() {
                Some(icc) if is_rgb_profile(icc) => encoder.set_icc_profile(icc.clone()),
                Some(_) => warn!("Leaving out an ICC profile that is not for RGB images"),
                None => {}
            }
        }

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

    fn set_options(&mut self, opts: EncoderOptions) {
        self.options = Some(opts)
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
    use std::io::{BufReader, Cursor, ErrorKind, Read, Seek, SeekFrom};

    use zune_core::colorspace::ColorSpace;
    use zune_core::options::EncoderOptions;

    use super::ZuneWebpDecoder;
    use crate::codecs::ImageFormat;
    use crate::image::Image;
    use crate::traits::DecoderTrait;

    /// Written by Pillow, with an sRGB profile and an EXIF orientation of 6
    const EXIF_ICC: &[u8] = include_bytes!("../../../../test-images/webp/exif_icc.webp");

    fn decode(data: &[u8]) -> Image {
        ZuneWebpDecoder::new(Cursor::new(data)).unwrap().decode().unwrap()
    }

    /// The position of the chunk `name`
    fn chunk(data: &[u8], name: &[u8; 4]) -> usize {
        data.windows(4).position(|w| w == name).unwrap()
    }

    #[test]
    fn metadata_survives_a_round_trip() {
        let image = decode(EXIF_ICC);
        let icc = image.metadata().icc_chunk().unwrap();
        assert_eq!((icc.len(), &icc[36..40]), (588, b"acsp".as_slice()));

        let again = decode(&image.write_to_vec(ImageFormat::WEBP).unwrap());
        assert!(again == image);
        assert_eq!(again.metadata().icc_chunk(), Some(icc));

        #[cfg(feature = "metadata")]
        for image in [&image, &again] {
            assert_eq!(image.metadata().orientation(), Some(6));
            assert!(image.metadata().exif_strings().contains(&("Make".into(), "Cam".into())));
        }
    }

    #[test]
    fn metadata_can_be_stripped() {
        for strip in [false, true] {
            let mut data = Vec::new();
            let options = EncoderOptions::default().set_strip_metadata(strip);
            ImageFormat::WEBP.encode(&decode(EXIF_ICC), options, &mut data).unwrap();
            let has = |name: &[u8; 4]| data.windows(4).any(|w| w == name);
            assert_eq!(has(b"ICCP"), !strip);
            assert_eq!(has(b"EXIF"), !strip && cfg!(feature = "metadata"));
        }
    }

    #[test]
    fn only_rgb_profiles_are_written() {
        for (space, written) in [(b"RGB ", true), (b"GRAY", false), (b"CMYK", false)] {
            let mut image = Image::from_u8(&[0, 128], 2, 1, ColorSpace::Luma);
            let mut icc = vec![0; 128];
            icc[16..20].copy_from_slice(space);
            image.metadata_mut().set_icc_chunk(icc);
            let again = decode(&image.write_to_vec(ImageFormat::WEBP).unwrap());
            assert_eq!(again.metadata().icc_chunk().is_some(), written);
        }
    }

    /// `EXIF_ICC` with `prefix` before the EXIF data and `padding` zeros after it
    #[cfg(feature = "metadata")]
    fn with_exif(prefix: &[u8], padding: usize) -> Vec<u8> {
        let at = chunk(EXIF_ICC, b"EXIF");
        let mut data = EXIF_ICC[..at + 8].to_vec();
        data.extend(prefix);
        data.extend(&EXIF_ICC[at + 8..]);
        data.resize(data.len() + padding, 0);
        let (riff_size, size) = (data.len() as u32 - 8, (data.len() - at - 8) as u32);
        data[4..8].copy_from_slice(&riff_size.to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&size.to_le_bytes());
        data
    }

    #[test]
    #[cfg(feature = "metadata")]
    fn exif_with_the_header_of_a_jpeg_is_read() {
        let image = decode(&with_exif(b"Exif\0\0", 0));
        assert_eq!(image.metadata().orientation(), Some(6));
    }

    #[test]
    #[cfg(feature = "metadata")]
    fn metadata_over_the_size_limit_is_left_out() {
        let size = EXIF_ICC.len() - chunk(EXIF_ICC, b"EXIF") - 8;
        let padding = super::MAX_METADATA_SIZE - size;
        for (padding, orientation) in [(padding, Some(6)), (padding + 1, None)] {
            let image = decode(&with_exif(&[], padding));
            assert_eq!(image.metadata().orientation(), orientation);
            assert!(image.metadata().icc_chunk().is_some());
        }
    }

    /// A reader that doesn't know where its data ends
    struct Endless(Cursor<&'static [u8]>);

    impl Read for Endless {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Seek for Endless {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            match to {
                SeekFrom::End(_) => Err(ErrorKind::Unsupported.into()),
                _ => self.0.seek(to)
            }
        }
    }

    #[test]
    fn a_reader_that_cannot_seek_to_the_end_is_enough() {
        let reader = BufReader::new(Endless(Cursor::new(EXIF_ICC)));
        let image = ZuneWebpDecoder::new(reader).unwrap().decode().unwrap();
        assert!(image == decode(EXIF_ICC));
        assert_eq!(image.metadata().icc_chunk(), decode(EXIF_ICC).metadata().icc_chunk());
    }

    #[test]
    fn damaged_metadata_does_not_lose_the_image() {
        let mut data = EXIF_ICC.to_vec();
        let at = chunk(&data, b"EXIF");
        data[at + 4..at + 8].copy_from_slice(&0xFFFF_FFF0_u32.to_le_bytes());
        let image = decode(&data);
        assert!(image == decode(EXIF_ICC));
        assert!(image.metadata().icc_chunk().is_some());
        #[cfg(feature = "metadata")]
        assert!(image.metadata().exif().is_none());
    }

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
