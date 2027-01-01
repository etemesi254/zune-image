/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
#![cfg_attr(feature = "docs", doc(cfg(feature = "jpeg")))]
#![cfg(feature = "jpeg")]
//! Jpeg decoding and encoding support
//!
//! The decoder uses a delegate library [`zune-jpeg`](zune_jpeg)
//! for decoding and [`jpeg-encoder`](jpeg_encoder) for encoding
//!
//! The decoder and encoder both support metadata extraction and saving.
//! With `uhdr` enabled, the image and packed-buffer decode APIs reject
//! reduced-IDCT output for JPEGs identified as Ultra HDR in their headers:
//! reduced decoding does not apply the gain map.
//!
use crate::prelude::*;
use jpeg_encoder::{ColorType, EncodingError, JfifWrite};
use zune_core::log::{info, trace};
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{
    ZByteIoError, ZByteReaderTrait, ZByteWriterTrait, ZCursor, ZSeekFrom, ZWriter,
};
use zune_core::colorspace::ColorSpace;
use zune_core::log::warn;
use zune_core::options::EncoderOptions;
use zune_jpeg::errors::DecodeErrors;
pub use zune_jpeg::{ImageInfo, JpegDecoder};

use crate::codecs::{create_options_for_encoder, ImageFormat};
use crate::errors::{ImageErrors, ImgEncodeErrors};
use crate::image::Image;
use crate::metadata::ImageMetadata;
use crate::traits::{DecodeInto, DecoderTrait, EncoderTrait};

struct TempVt<'a, T: ZByteWriterTrait> {
    inner: &'a mut ZWriter<T>,
}
impl<'a, T: ZByteWriterTrait> JfifWrite for TempVt<'a, T> {
    fn write_all(&mut self, buf: &[u8]) -> Result<(), EncodingError> {
        self.inner.write_all(buf).map_err(|r| match r {
            #[cfg(feature = "std")]
            ZByteIoError::StdIoError(e) => EncodingError::IoError(e),
            r => EncodingError::Write(format!("{:?}", r)),
        })
    }
}

#[cfg(feature = "uhdr")]
fn is_uhdr<T: ZByteReaderTrait>(decoder: &JpegDecoder<T>) -> bool {
    decoder.info().is_some_and(|info| !info.gain_map_info.is_empty())
}

#[cfg(feature = "uhdr")]
fn check_packed_scale<T: ZByteReaderTrait>(decoder: &JpegDecoder<T>) -> Result<(), ImageErrors> {
    if decoder.options().jpeg_get_scale().is_some() && is_uhdr(decoder) {
        return Err(DecodeErrors::FormatStatic(
            "reduced JPEG output is unavailable for Ultra HDR tone mapping"
        )
        .into());
    }
    Ok(())
}

impl<T: ZByteReaderTrait> DecoderTrait for zune_jpeg::JpegDecoder<T> {
    fn decode(&mut self) -> Result<Image, crate::errors::ImageErrors> {
        self.read_headers()?;
        #[cfg(feature = "uhdr")]
        if is_uhdr(self) {
            check_packed_scale(self)?;
            info!("Treating this JPEG as uhdr");
            let reader = self.inner_reader();
            let current_pos = reader.position()?;
            reader.seek(ZSeekFrom::Start(0))?;
            let mut data = vec![];
            reader.read_all(&mut data)?;
            let image = uhdr::decode_uhdr_tone_mapped(ZCursor::new(data), 1.2f32)?;
            reader.set_position(current_pos as usize)?;
            return Ok(image);
        }

        let mut pixels = self
            .decode()
            .map_err(<DecodeErrors as Into<ImageErrors>>::into)?;

        let colorspace = self.output_colorspace().unwrap();
        if colorspace == ColorSpace::CMYK {
            // JPEGs have 0 for full ink, images for no ink
            pixels.iter_mut().for_each(|v| *v = 255 - *v);
        }
        let (width, height) = self.output_dimensions().ok_or(DecodeErrors::FormatStatic(
            "JPEG packed output dimensions are unavailable"
        ))?;
        let mut metadata = self.read_headers()?.unwrap();
        metadata.set_dimensions(width, height);

        let mut image = Image::from_u8(&pixels, width, height, colorspace);
        image.metadata = metadata;
        image.metadata.colorspace = self.output_colorspace().unwrap();
        Ok(image)
    }

    fn dimensions(&self) -> Option<(usize, usize)> {
        self.output_dimensions()
    }

    fn out_colorspace(&self) -> ColorSpace {
        self.output_colorspace().unwrap_or(ColorSpace::Unknown)
    }

    fn name(&self) -> &'static str {
        "JPEG decoder"
    }

    fn read_headers(&mut self) -> Result<Option<ImageMetadata>, crate::errors::ImageErrors> {
        self.decode_headers()
            .map_err(<DecodeErrors as Into<ImageErrors>>::into)?;

        let (width, height) = self.output_dimensions().ok_or(DecodeErrors::FormatStatic(
            "JPEG packed output dimensions are unavailable"
        ))?;

        let mut metadata = ImageMetadata {
            format: Some(ImageFormat::JPEG),
            colorspace: self.input_colorspace().unwrap(),
            depth: BitDepth::Eight,
            width,
            height,
            source_bits: self.info().map(|info| info.pixel_density),
            ..Default::default()
        };
        #[cfg(feature = "metadata")]
        {
            // see if we have an exif chunk
            if let Some(exif) = self.exif() {
                metadata.parse_raw_exif(exif)
            }
        }
        if let Some(icc) = self.icc_profile() {
            metadata.set_icc_chunk(icc);
        }

        Ok(Some(metadata))
    }
}

impl From<zune_jpeg::errors::DecodeErrors> for ImageErrors {
    fn from(from: zune_jpeg::errors::DecodeErrors) -> Self {
        let err = format!("jpg: {from:?}");

        ImageErrors::ImageDecodeErrors(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker_segment(code: u8, body: &[u8]) -> Vec<u8> {
        let mut marker = vec![0xFF, code];
        marker.extend(((body.len() + 2) as u16).to_be_bytes());
        marker.extend_from_slice(body);
        marker
    }

    #[test]
    fn jpeg_wrapper_reports_configured_packed_dimensions() {
        use zune_core::options::{DecoderOptions, JpegScale};

        let data = include_bytes!("../../../../test-images/jpeg/non_interleaved_420_64x64.jpg");
        let options = DecoderOptions::default().jpeg_set_scale(JpegScale::ThreeEighths);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data.as_slice()), options);
        let metadata = DecoderTrait::read_headers(&mut decoder).unwrap().unwrap();
        assert_eq!(decoder.dimensions(), Some((64, 64)));
        assert_eq!(DecoderTrait::dimensions(&decoder), Some((24, 24)));
        assert_eq!(metadata.dimensions(), (24, 24));
        assert_eq!(
            DecodeInto::decode_output_buffer_size(&mut decoder).unwrap(),
            24 * 24 * 3
        );
        let image = DecoderTrait::decode(&mut decoder).unwrap();
        assert_eq!(image.dimensions(), (24, 24));
        assert_eq!(image.metadata.dimensions(), (24, 24));
    }

    #[test]
    fn configured_scale_on_jpeg_with_gain_map_metadata() {
        use zune_core::options::{DecoderOptions, JpegScale};

        let base = include_bytes!("../../../../test-images/jpeg/non_interleaved_420_64x64.jpg");
        let mut data = base[..2].to_vec();
        data.extend(marker_segment(0xE2, b"urn:iso:std:iso:ts:21496:-1\0\0\0\0\0"));
        data.extend_from_slice(&base[2..]);
        let options = DecoderOptions::default().jpeg_set_scale(JpegScale::Half);
        let decoder = || JpegDecoder::new_with_options(ZCursor::new(data.as_slice()), options);
        let mut base_decoder = decoder();
        let pixels = base_decoder.decode().unwrap();
        assert!(!base_decoder.info().unwrap().gain_map_info.is_empty());
        assert_eq!(pixels.len(), 32 * 32 * 3);
        let mut output = vec![0xa5; pixels.len()];

        #[cfg(feature = "uhdr")]
        {
            let message = "reduced JPEG output is unavailable for Ultra HDR tone mapping";
            let error = DecoderTrait::decode(&mut decoder()).err().unwrap();
            assert!(error.to_string().contains(message));
            let error = DecodeInto::decode_output_buffer_size(&mut decoder()).unwrap_err();
            assert!(error.to_string().contains(message));
            let error = DecodeInto::decode_into(&mut decoder(), &mut output).unwrap_err();
            assert!(error.to_string().contains(message));
            assert!(output.iter().all(|&byte| byte == 0xa5));
        }
        #[cfg(not(feature = "uhdr"))]
        {
            let image = DecoderTrait::decode(&mut decoder()).unwrap();
            assert_eq!(image.dimensions(), (32, 32));
            let len = DecodeInto::decode_output_buffer_size(&mut decoder()).unwrap();
            assert_eq!(len, pixels.len());
            DecodeInto::decode_into(&mut decoder(), &mut output).unwrap();
            assert_eq!(output, pixels);
        }
    }

    #[cfg(feature = "uhdr")]
    #[test]
    fn grayscale_gain_map_matches_rgb() {
        let primary = Image::fill(100u8, ColorSpace::RGB, 32, 32);
        let mut base = primary.write_to_vec(ImageFormat::JPEG).unwrap();
        base.splice(2..2, marker_segment(0xE2, b"urn:iso:std:iso:ts:21496:-1\0\0\0\0\0"));
        let xmp = concat!(
            "http://ns.adobe.com/xap/1.0/\0",
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
                <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
                <rdf:Description xmlns:hdrgm="http://ns.adobe.com/hdr-gain-map/1.0/"
                    hdrgm:Version="1.0" hdrgm:GainMapMin="0.0" hdrgm:GainMapMax="2.0"
                    hdrgm:Gamma="1.0" hdrgm:OffsetSDR="0.015625" hdrgm:OffsetHDR="0.015625"
                    hdrgm:HDRCapacityMin="0.0" hdrgm:HDRCapacityMax="0.2"
                    hdrgm:BaseRenditionIsHDR="False"/>
                </rdf:RDF></x:xmpmeta>"#
        );

        // Boost only the bottom half, both with and without gain map scaling.
        for size in [32, 16] {
            let decode = |colorspace| {
                let map = Image::from_fn::<u8, _>(size, size, colorspace, |y, _, pixel| {
                    pixel.fill(if y < size / 2 { 0 } else { 255 });
                });
                let mut jpeg = map.write_to_vec(ImageFormat::JPEG).unwrap();
                jpeg.splice(2..2, marker_segment(0xE1, xmp.as_bytes()));
                let mut data = base.clone();
                data.extend(jpeg);
                let image = Image::read(ZCursor::new(&data), Default::default()).unwrap();
                assert_eq!(image.dimensions(), (32, 32));
                assert_eq!(image.colorspace(), ColorSpace::RGB);
                image.flatten_to_u8().remove(0)
            };
            let rgb = decode(ColorSpace::RGB);
            let gray = decode(ColorSpace::Luma);
            assert!(rgb[31 * 32 * 3] > rgb[0] + 40);
            let max_diff = gray.iter().zip(&rgb).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(max_diff <= 4, "{size}x{size} gain map: max difference {max_diff}");
        }
    }

    #[test]
    fn dnl_decode_refreshes_public_image_metadata_dimensions() {
        let base = include_bytes!("../../../zune-jpeg/tests/images/dnl_read_ahead.jpg");
        let sof = base
            .windows(2)
            .position(|marker| marker == [0xFF, 0xC0])
            .unwrap();
        let height = u16::from_be_bytes([base[sof + 5], base[sof + 6]]);
        let width = u16::from_be_bytes([base[sof + 7], base[sof + 8]]);
        let eoi = base.windows(2).rposition(|marker| marker == [0xFF, 0xD9]).unwrap();
        let mut data = base[..eoi].to_vec();
        data[sof + 5..sof + 7].fill(0);
        data.extend([0xFF, 0xDC, 0x00, 0x04]);
        data.extend(height.to_be_bytes());
        data.extend_from_slice(&base[eoi..]);

        let mut decoder = JpegDecoder::new(ZCursor::new(&data));
        let image = <JpegDecoder<_> as DecoderTrait>::decode(&mut decoder).unwrap();
        let expected = (usize::from(width), usize::from(height));
        assert_eq!(image.dimensions(), expected);
        assert_eq!(image.metadata.dimensions(), expected);

        decoder.set_options(
            decoder.options().jpeg_set_scale(zune_core::options::JpegScale::Half)
        );
        // DNL height was resolved by full-size decoding, but is unknown again
        // at the scan start where a scaled decode would have to replay.
        assert!(DecodeInto::decode_output_buffer_size(&mut decoder).is_err());
        let mut output = [0xa5; 8];
        assert!(DecodeInto::decode_into(&mut decoder, &mut output).is_err());
        assert_eq!(output, [0xa5; 8]);
    }

    #[test]
    fn jpeg_wrapper_refreshes_post_sos_metadata() {
        let base = include_bytes!("../../../../test-images/jpeg/2029.jpg");
        let eoi = base.windows(2).rposition(|marker| marker == [0xFF, 0xD9]).unwrap();
        let icc_payload = b"post-SOS ICC profile";
        let mut icc_body = b"ICC_PROFILE\0".to_vec();
        icc_body.extend([1, 1]);
        icc_body.extend_from_slice(icc_payload);
        let exif_body = b"Exif\0\0II\x2A\0\x08\0\0\0\0\0\0\0\0\0\0\0";

        let mut data = base[..eoi].to_vec();
        data.extend_from_slice(&marker_segment(0xE2, &icc_body));
        data.extend_from_slice(&marker_segment(0xE1, exif_body));
        data.extend_from_slice(&base[eoi..]);

        let mut decoder = JpegDecoder::new(ZCursor::new(&data));
        let image = <JpegDecoder<_> as DecoderTrait>::decode(&mut decoder).unwrap();
        assert_eq!(
            image.metadata.icc_chunk().map(Vec::as_slice),
            Some(icc_payload.as_slice())
        );
        #[cfg(feature = "metadata")]
        assert!(image.metadata.exif().is_some());
    }

    /// EXIF written by the encoder must read back with the same values
    #[test]
    #[cfg(feature = "metadata")]
    fn exif_survives_a_round_trip() {
        use crate::codecs::ImageFormat;
        use crate::image::Image;

        let base = include_bytes!("../../../../test-images/jpeg/2029.jpg");
        let original = Image::read(ZCursor::new(&base[..]), Default::default()).unwrap();
        let encoded = original.write_to_vec(ImageFormat::JPEG).unwrap();
        let decoded = Image::read(ZCursor::new(&encoded), Default::default()).unwrap();

        let values = |image: &Image| -> Vec<(String, String)> {
            image
                .metadata
                .exif()
                .expect("exif")
                .iter()
                .map(|f| (f.tag.to_string(), f.display_value().to_string()))
                .collect()
        };
        let before = values(&original);
        assert!(before.iter().any(|(tag, value)| tag == "Software" && value.contains("GIMP")));
        assert_eq!(values(&decoded), before);
    }
}
// Okay I just need to really appreciate jpeg-encoder crate
// it's well written and covers quite a lot of things really
// well, so thank you Volker Ströbel

/// A simple JPEG encoder
#[derive(Copy, Clone, Default)]
pub struct JpegEncoder {
    options: Option<EncoderOptions>,
}

impl JpegEncoder {
    /// Create a new encoder with default options
    pub fn new() -> JpegEncoder {
        JpegEncoder::default()
    }
    /// Create a new encoder with custom options
    pub fn new_with_options(options: EncoderOptions) -> JpegEncoder {
        JpegEncoder {
            options: Some(options),
        }
    }
}

impl EncoderTrait for JpegEncoder {
    fn name(&self) -> &'static str {
        "jpeg-encoder(vstroebel)"
    }

    fn encode_inner<T: ZByteWriterTrait>(
        &mut self, image: &Image, sink: T,
    ) -> Result<usize, ImageErrors> {
        assert_eq!(
            image.depth(),
            BitDepth::Eight,
            "Unsupported bit depth{:?}",
            image.depth()
        );
        let pixels = &image.flatten_frames::<u8>()[0];

        if let Some(colorspace) = match_colorspace_to_colortype(image.colorspace()) {
            let max_dims = usize::from(u16::MAX);

            let (width, height) = image.dimensions();

            // check dimensions
            if (width > max_dims) || (height > max_dims) {
                let msg = format!(
                    "Too large image dimensions {} x {}, maximum is {} x {}",
                    width, height, max_dims, max_dims
                );
                return Err(ImgEncodeErrors::ImageEncodeErrors(msg).into());
            }
            let mut writer = ZWriter::new(sink);
            let temp_c = TempVt { inner: &mut writer };
            // create space for our encoder

            let options = create_options_for_encoder(self.options, image);

            // create encoder finally
            // vec<u8> supports write so we use that as our encoder
            let mut encoder = jpeg_encoder::Encoder::new(temp_c, options.quality());

            // add options
            encoder.set_progressive(options.jpeg_encode_progressive());
            encoder.set_optimized_huffman_tables(options.jpeg_optimized_huffman_tables());

            if !options.strip_metadata() {
                if let Some(icc) = image.metadata.icc_chunk() {
                    if let Err(e) = encoder.add_icc_profile(icc) {
                        warn!("Could not write the ICC profile: {e:?}");
                    }
                }
            }

            #[cfg(feature = "metadata")]
            {
                use exif::experimental::Writer;

                if options.strip_metadata() {
                    // explicit :)
                } else if let Some(metadata) = &image.metadata.exif {
                    let mut writer = Writer::new();
                    // The writer's offsets count from the start of the stream, so the
                    // TIFF data must start at position 0; the "Exif\0\0" header goes
                    // in front of it afterwards.
                    let mut tiff = std::io::Cursor::new(Vec::new());

                    for metadatum in metadata {
                        writer.push_field(metadatum);
                    }
                    let result = writer.write(&mut tiff, false);
                    if result.is_ok() {
                        // add the exif tag to APP1 segment
                        let mut segment = b"Exif\x00\x00".to_vec();
                        segment.extend_from_slice(tiff.get_ref());
                        encoder.add_app_segment(1, segment)?;
                    } else {
                        warn!("Writing exif failed {:?}", result);
                    }
                }
            }

            encoder.encode(pixels, width as u16, height as u16, colorspace)?;

            Ok(writer.bytes_written())
        } else {
            Err(ImgEncodeErrors::UnsupportedColorspace(
                image.colorspace(),
                self.supported_colorspaces(),
            )
            .into())
        }
    }

    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        // should match with the
        // jpeg-encoder crate
        &[
            ColorSpace::Luma,
            ColorSpace::RGB,
            ColorSpace::RGBA,
            ColorSpace::YCbCr,
            ColorSpace::YCCK,
            ColorSpace::CMYK,
        ]
    }

    fn format(&self) -> ImageFormat {
        ImageFormat::JPEG
    }

    fn supported_bit_depth(&self) -> &'static [BitDepth] {
        &[BitDepth::Eight]
    }

    fn default_depth(&self, _: BitDepth) -> BitDepth {
        BitDepth::Eight
    }

    fn set_options(&mut self, options: EncoderOptions) {
        self.options = Some(options)
    }
}

/// Match the library colorspace to jpeg color type
const fn match_colorspace_to_colortype(colorspace: ColorSpace) -> Option<ColorType> {
    match colorspace {
        ColorSpace::RGBA => Some(ColorType::Rgba),
        ColorSpace::RGB => Some(ColorType::Rgb),
        ColorSpace::YCbCr => Some(ColorType::Ycbcr),
        ColorSpace::Luma => Some(ColorType::Luma),
        ColorSpace::YCCK => Some(ColorType::Ycck),
        ColorSpace::CMYK => Some(ColorType::Cmyk),
        _ => None,
    }
}

impl From<EncodingError> for ImageErrors {
    fn from(value: EncodingError) -> Self {
        ImageErrors::EncodeErrors(ImgEncodeErrors::Generic(value.to_string()))
    }
}

impl<T> DecodeInto for JpegDecoder<T>
where
    T: ZByteReaderTrait,
{
    type BufferType = u8;

    fn decode_into(&mut self, buffer: &mut [u8]) -> Result<(), ImageErrors> {
        #[cfg(feature = "uhdr")]
        if self.options().jpeg_get_scale().is_some() {
            self.decode_headers()?;
            check_packed_scale(self)?;
        }
        self.decode_into(buffer)
            .map_err(<DecodeErrors as Into<ImageErrors>>::into)?;

        Ok(())
    }

    fn decode_output_buffer_size(&mut self) -> Result<usize, ImageErrors> {
        self.decode_headers()
            .map_err(<DecodeErrors as Into<ImageErrors>>::into)?;

        #[cfg(feature = "uhdr")]
        check_packed_scale(self)?;
        self.output_buffer_size()
            .ok_or_else(|| DecodeErrors::FormatStatic("JPEG packed output size is unavailable").into())
    }
}

/// Ultra HDR support (the `uhdr` feature).
///
/// An Ultra HDR JPEG holds a normal image plus a gain map that brightens it on HDR
/// displays. With the feature enabled, decoding such a JPEG applies the gain map
/// and returns the tone mapped result as an 8 bit RGB image.
#[cfg(feature = "uhdr")]
pub mod uhdr {
    use crate::codecs::ImageFormat;
    use crate::errors::ImageErrors;
    use crate::image::Image;
    use crate::metadata::ImageMetadata;
    use gainforge::{apply_gain_map_rgb, make_gainmap_weight, GainImage, GainImageMut, IsoGainMap};
    use moxcms::ColorProfile;
    use zune_core::bit_depth::BitDepth;
    use zune_core::bytestream::{ZByteReaderTrait, ZReader};
    use zune_core::colorspace::ColorSpace;
    use zune_jpeg::JpegDecoder;

    /// Simple zero-dependency Nearest-Neighbor scaling for 3-channel (RGB) images.
    /// Replaces `pic_scale`.
    fn scale_rgb_nearest(
        src: &[u8], src_w: usize, src_h: usize, dst_w: usize, dst_h: usize,
    ) -> Vec<u8> {
        let mut dst = vec![0u8; dst_w * dst_h * 3];
        for y in 0..dst_h {
            for x in 0..dst_w {
                let sx = (x * src_w) / dst_w;
                let sy = (y * src_h) / dst_h;
                let src_idx = (sy * src_w + sx) * 3;
                let dst_idx = (y * dst_w + x) * 3;

                dst[dst_idx] = src[src_idx];
                dst[dst_idx + 1] = src[src_idx + 1];
                dst[dst_idx + 2] = src[src_idx + 2];
            }
        }
        dst
    }

    /// Decodes a JPEG image and applies an Ultra HDR (UHDR) gain map if present.
    pub fn decode_uhdr_tone_mapped<T: ZByteReaderTrait>(
        data: T, display_boost: f32,
    ) -> Result<Image, ImageErrors> {
        //  Decode Primary Image using ZReader
        let mut primary_decoder = JpegDecoder::new(data);

        primary_decoder
            .decode_headers()
            .map_err(|e| ImageErrors::ImageDecodeErrors(format!("Primary headers: {:?}", e)))?;

        let primary_pixels = primary_decoder
            .decode()
            .map_err(|e| ImageErrors::ImageDecodeErrors(format!("Primary decode: {:?}", e)))?;

        let primary_metadata = primary_decoder
            .info()
            .ok_or_else(|| ImageErrors::ImageDecodeErrors("No metadata found".to_string()))?;

        let cv = Vec::new();
        let primary_xmp = primary_decoder.xmp().unwrap_or(&cv);

        let image_icc = primary_decoder
            .icc_profile()
            .and_then(|icc| ColorProfile::new_from_slice(&icc).ok());

        let stream = primary_decoder.into_inner();

        let mut map_decoder = JpegDecoder::new(stream);
        map_decoder
            .decode_headers()
            .map_err(|e| ImageErrors::ImageDecodeErrors(format!("Gain map headers: {:?}", e)))?;

        let xmp_data = map_decoder.xmp().map(|x| x.to_vec()).unwrap_or_default();

        let gainmap_info = if let Some(info) = map_decoder.info() {
            if !info.gain_map_info.is_empty() {
                info.gain_map_info[0].data.to_vec()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let gain_map_meta = IsoGainMap::from_metadata(&gainmap_info)
            .or_else(|_| IsoGainMap::from_xml_data(&xmp_data))
            .map_err(|_| {
                ImageErrors::ImageDecodeErrors(
                    "Failed to extract ISO Gain Map metadata".to_string(),
                )
            })?;

        let gain_map_icc = map_decoder
            .icc_profile()
            .and_then(|icc| ColorProfile::new_from_slice(&icc).ok());

        let mut gain_map_image = map_decoder
            .decode()
            .map_err(|e| ImageErrors::ImageDecodeErrors(format!("Gain map decode: {:?}", e)))?;

        let gain_map_image_info = map_decoder
            .info()
            .ok_or_else(|| ImageErrors::ImageDecodeErrors("No gain map metadata".to_string()))?;

        // Format gain map components (expand 1 channel to 3)
        if gain_map_image_info.components == 1 {
            gain_map_image = gain_map_image.iter().flat_map(|&x| [x, x, x]).collect();
        }

        //  Scale Gain Map if Dimensions Mismatch
        if gain_map_image_info.width != primary_metadata.width
            || gain_map_image_info.height != primary_metadata.height
        {
            gain_map_image = scale_rgb_nearest(
                &gain_map_image,
                gain_map_image_info.width as usize,
                gain_map_image_info.height as usize,
                primary_metadata.width as usize,
                primary_metadata.height as usize,
            );
        }

        // Apply Gain Map for Tone Mapping
        let gainmap_struct = gain_map_meta.to_gain_map();
        let gainmap_weight = make_gainmap_weight(gainmap_struct, display_boost);

        let source_gain_img = GainImage::<u8, 3>::borrow(
            &primary_pixels,
            primary_metadata.width as usize,
            primary_metadata.height as usize,
        );
        let gain_image_layer = GainImage::<u8, 3>::borrow(
            &gain_map_image,
            primary_metadata.width as usize,
            primary_metadata.height as usize,
        );

        let mut final_dst = GainImageMut::<u8, 3>::alloc(
            primary_metadata.width as usize,
            primary_metadata.height as usize,
        );

        let dest_profile = ColorProfile::new_srgb();

        apply_gain_map_rgb(
            &source_gain_img,
            &image_icc,
            &mut final_dst,
            &dest_profile,
            &gain_image_layer,
            &gain_map_icc,
            gainmap_struct,
            gainmap_weight,
        )
        .map_err(|e| ImageErrors::ImageDecodeErrors(format!("Tone map failed: {:?}", e)))?;

        // Wrap in Zune Image Struct
        let final_pixels = final_dst.data.borrow().to_vec();

        let mut final_image = Image::from_u8(
            &final_pixels,
            primary_metadata.width as usize,
            primary_metadata.height as usize,
            ColorSpace::RGB,
        );

        final_image.metadata = ImageMetadata {
            format: Some(ImageFormat::JPEG),
            colorspace: ColorSpace::RGB,
            depth:BitDepth::Eight,
            width: primary_metadata.width as usize,
            height: primary_metadata.height as usize,
            ..Default::default()
        };

        Ok(final_image)
    }
}
