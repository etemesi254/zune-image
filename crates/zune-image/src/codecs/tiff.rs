/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
#![cfg_attr(feature = "docs", doc(cfg(feature = "tiff")))]
#![cfg(feature = "tiff")]

//! TIFF and BigTIFF decoding and encoding, with zune-tiff.
//!
//! Of a file with several pages the first one is decoded that is not marked as
//! a thumbnail or a mask for another page. Use [`zune_tiff`] for the others.
//!
//! The image has the type closest to what is stored: samples of up to 8 bits
//! become 8 bit, up to 16 bits 16 bit, larger ones and floats become `f32`.
//! Signed and 64 bit integers are not images, [`zune_tiff`] can read them.
//!
//! The ICC profile and the EXIF fields are read. The orientation is not
//! applied, like for other formats
//! [`auto_orient`](https://docs.rs/zune-imageprocs) in zune-imageprocs does.
use crate::prelude::*;
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteReaderTrait, ZByteWriterTrait};
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
pub use zune_tiff::{self, TiffDecoder};
use zune_tiff::{Alpha, Photometric, SampleFormat, TiffDecoderErrors, TiffEncoderErrors};

use crate::channel::Channel;
use crate::codecs::{create_options_for_encoder, ImageFormat};
use crate::errors::ImageErrors;
use crate::errors::ImgEncodeErrors::ImageEncodeErrors;
use crate::image::Image;
use crate::metadata::{AlphaState, ImageMetadata};
use crate::traits::{DecodeInto, DecoderTrait, EncoderTrait};

/// Tags of a page that EXIF has too, with the same meaning
#[cfg(feature = "metadata")]
const SHARED_WITH_EXIF: [u16; 11] = {
    use zune_tiff::tags::{
        ARTIST, COPYRIGHT, DATE_TIME, IMAGE_DESCRIPTION, MAKE, MODEL, ORIENTATION, RESOLUTION_UNIT,
        SOFTWARE, X_RESOLUTION, Y_RESOLUTION,
    };
    [
        IMAGE_DESCRIPTION,
        MAKE,
        MODEL,
        ORIENTATION,
        X_RESOLUTION,
        Y_RESOLUTION,
        RESOLUTION_UNIT,
        SOFTWARE,
        DATE_TIME,
        ARTIST,
        COPYRIGHT,
    ]
};

/// Read the headers, and select the first page that is a whole image
fn select_image<T: ZByteReaderTrait>(decoder: &mut TiffDecoder<T>) -> Result<(), ImageErrors> {
    if decoder.num_pages() != 0 {
        // the caller may have chosen one
        return Ok(decoder.decode_headers()?);
    }
    let first = decoder.decode_headers();
    let is_whole = |decoder: &TiffDecoder<T>| {
        decoder
            .info()
            .is_some_and(|info| !info.is_reduced() && !info.is_mask())
    };
    if !is_whole(decoder) {
        for page in 1..decoder.num_pages() {
            if decoder.select_page(page).is_ok() && is_whole(decoder) {
                return Ok(());
            }
        }
        if decoder.num_pages() > 0 {
            decoder.select_page(0)?;
        }
    }
    Ok(first?)
}

impl<T> DecoderTrait for TiffDecoder<T>
where
    T: ZByteReaderTrait,
{
    fn decode(&mut self) -> Result<Image, ImageErrors> {
        let metadata = DecoderTrait::read_headers(self)?.unwrap();
        let (width, height) = metadata.dimensions();
        let (colorspace, depth) = (metadata.colorspace(), metadata.depth());

        let components = colorspace.num_components();
        let size = self.decode_output_buffer_size()? / components;
        let mut channels = Vec::with_capacity(components);
        channels.resize_with(components, || {
            Channel::new_with_bit_type(size, depth.bit_type())
        });
        let mut planes: Vec<&mut [u8]> = channels.iter_mut().map(Channel::as_bytes_mut).collect();
        self.decode_planes_into(&mut planes)?;

        let mut image = Image::new(channels, depth, width, height, colorspace);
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
        "TIFF Decoder"
    }

    fn read_headers(&mut self) -> Result<Option<ImageMetadata>, ImageErrors> {
        select_image(self)?;
        let (width, height) = self
            .dimensions()
            .ok_or(ImageErrors::GenericStr("tiff: no page is selected"))?;
        let info = self.info().unwrap();
        let bits = info.bits_per_sample.iter().copied().max().unwrap_or(0);
        let unsupported = TiffDecoderErrors::UnsupportedSamples(bits, info.sample_format);
        let mut metadata = ImageMetadata {
            format: Some(ImageFormat::TIFF),
            colorspace: self.out_colorspace(),
            depth: self.depth().ok_or(unsupported)?,
            width,
            height,
            alpha: if self.is_premultiplied() {
                AlphaState::PreMultiplied
            } else {
                AlphaState::NonPreMultiplied
            },
            source_bits: match (info.photometric, info.sample_format) {
                // the bits of the colors, not of the indices
                (Photometric::Palette, _) => self.depth().map(|depth| depth.bit_size() as u8),
                (_, SampleFormat::Uint) => Some(bits),
                _ => None,
            },
            ..Default::default()
        };
        if let Ok(Some(icc)) = self.icc_profile() {
            metadata.set_icc_chunk(icc);
        }
        #[cfg(feature = "metadata")]
        {
            metadata.exif = exif_fields(self);
        }
        Ok(Some(metadata))
    }
}

impl<T> DecodeInto for TiffDecoder<T>
where
    T: ZByteReaderTrait,
{
    type BufferType = u8;

    /// Decode into `buffer`, larger samples are in native byte order
    fn decode_into(&mut self, buffer: &mut [u8]) -> Result<(), ImageErrors> {
        select_image(self)?;
        self.decode_into(buffer)?;
        Ok(())
    }

    fn decode_output_buffer_size(&mut self) -> Result<usize, ImageErrors> {
        select_image(self)?;
        self.output_buffer_size()
            .ok_or(ImageErrors::GenericStr("tiff: unsupported samples or size"))
    }
}

impl From<TiffDecoderErrors> for ImageErrors {
    fn from(from: TiffDecoderErrors) -> Self {
        ImageErrors::ImageDecodeErrors(format!("tiff: {from:?}"))
    }
}

impl From<TiffEncoderErrors> for ImageErrors {
    fn from(from: TiffEncoderErrors) -> Self {
        ImageErrors::EncodeErrors(ImageEncodeErrors(format!("tiff: {from:?}")))
    }
}

/// The EXIF fields of the selected page: some are tags of the page itself, the
/// others are in directories of their own
#[cfg(feature = "metadata")]
fn exif_fields<T: ZByteReaderTrait>(decoder: &mut TiffDecoder<T>) -> Option<Vec<exif::Field>> {
    use exif::{Context, Field, In, Tag};
    use zune_tiff::tags::{EXIF_IFD, GPS_IFD};

    let mut fields = Vec::new();
    let mut push = |context, tag, value| {
        if let Some(value) = to_exif(value) {
            fields.push(Field {
                tag: Tag(context, tag),
                ifd_num: In::PRIMARY,
                value,
            });
        }
    };
    for tag in SHARED_WITH_EXIF {
        if let Ok(Some(value)) = decoder.tag(tag) {
            push(Context::Tiff, tag, value);
        }
    }
    for (pointer, context) in [(EXIF_IFD, Context::Exif), (GPS_IFD, Context::Gps)] {
        let offset = decoder.tag(pointer).ok().flatten();
        let Some(&[offset]) = offset.and_then(|v| v.to_u64s()).as_deref() else {
            continue;
        };
        for (tag, value) in decoder.read_directory(offset).unwrap_or_default() {
            push(context, tag, value);
        }
    }
    (!fields.is_empty()).then_some(fields)
}

#[cfg(feature = "metadata")]
fn to_exif(value: zune_tiff::TagValue) -> Option<exif::Value> {
    use exif::{Rational, SRational, Value};
    use zune_tiff::TagValue;

    Some(match value {
        TagValue::Byte(v) => Value::Byte(v),
        TagValue::Ascii(v) => Value::Ascii(v.split('\0').map(|s| s.as_bytes().to_vec()).collect()),
        TagValue::Short(v) => Value::Short(v),
        TagValue::Long(v) => Value::Long(v),
        TagValue::Rational(v) => Value::Rational(
            v.into_iter()
                .map(|(num, denom)| Rational { num, denom })
                .collect(),
        ),
        TagValue::SByte(v) => Value::SByte(v),
        TagValue::Undefined(v) => Value::Undefined(v, 0),
        TagValue::SShort(v) => Value::SShort(v),
        TagValue::SLong(v) => Value::SLong(v),
        TagValue::SRational(v) => Value::SRational(
            v.into_iter()
                .map(|(num, denom)| SRational { num, denom })
                .collect(),
        ),
        TagValue::Float(v) => Value::Float(v),
        TagValue::Double(v) => Value::Double(v),
        _ => return None,
    })
}

#[cfg(feature = "metadata")]
fn from_exif(value: &exif::Value) -> Option<zune_tiff::TagValue> {
    use exif::Value;
    use zune_tiff::TagValue;

    Some(match value {
        Value::Ascii(v) => TagValue::Ascii(String::from_utf8_lossy(&v.join(&0)).into_owned()),
        Value::Short(v) => TagValue::Short(v.clone()),
        Value::Long(v) => TagValue::Long(v.clone()),
        Value::Rational(v) => TagValue::Rational(v.iter().map(|r| (r.num, r.denom)).collect()),
        _ => return None,
    })
}

/// TIFF encoder, used through [`EncoderTrait`] or
/// [`ImageFormat::encode`](crate::codecs::ImageFormat::encode).
///
/// Writes 8 bit, 16 bit and `f32` images without loss, compressed with Deflate
/// at the level given by
/// [`EncoderOptions::effort`](zune_core::options::EncoderOptions::effort).
/// The ICC profile is kept, and of the EXIF fields those that are TIFF tags as
/// well, such as the orientation and the date.
#[derive(Default)]
pub struct TiffEncoder {
    options: Option<EncoderOptions>,
}

impl TiffEncoder {
    /// An encoder with default options
    pub fn new() -> TiffEncoder {
        TiffEncoder::default()
    }
    /// An encoder with the given options; the image's dimensions, depth and
    /// colorspace are filled in when encoding
    pub fn new_with_options(options: EncoderOptions) -> TiffEncoder {
        TiffEncoder {
            options: Some(options),
        }
    }
}

impl EncoderTrait for TiffEncoder {
    fn name(&self) -> &'static str {
        "TIFF encoder"
    }

    fn encode_inner<T: ZByteWriterTrait>(
        &mut self, image: &Image, sink: T,
    ) -> Result<usize, ImageErrors> {
        let options = create_options_for_encoder(self.options, image);
        let frame =
            image
                .frames_ref()
                .first()
                .ok_or(ImageErrors::EncodeErrors(ImageEncodeErrors(
                    "No frame".to_string(),
                )))?;

        let (eight, sixteen, floats);
        let pixels: &[u8] = match image.depth() {
            BitDepth::Sixteen => {
                sixteen = frame.flatten::<u16>();
                bytemuck::cast_slice(&sixteen)
            }
            BitDepth::Float32 => {
                floats = frame.flatten::<f32>();
                bytemuck::cast_slice(&floats)
            }
            _ => {
                eight = frame.flatten::<u8>();
                &eight
            }
        };
        let mut encoder = zune_tiff::TiffEncoder::new(pixels, options);
        if image.metadata.is_premultiplied_alpha() {
            encoder.set_alpha(Alpha::Premultiplied);
        }
        if !options.strip_metadata() {
            if let Some(icc) = image.metadata.icc_chunk() {
                encoder.set_icc_profile(icc);
            }
            #[cfg(feature = "metadata")]
            for field in image.metadata.exif.iter().flatten() {
                let exif::Tag(context, tag) = field.tag;
                if context == exif::Context::Tiff
                    && field.ifd_num == exif::In::PRIMARY
                    && SHARED_WITH_EXIF.contains(&tag)
                {
                    if let Some(value) = from_exif(&field.value) {
                        encoder.set_tag(tag, value)?;
                    }
                }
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
            ColorSpace::CMYK,
        ]
    }

    fn format(&self) -> ImageFormat {
        ImageFormat::TIFF
    }

    fn supported_bit_depth(&self) -> &'static [BitDepth] {
        &[BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32]
    }

    fn default_depth(&self, depth: BitDepth) -> BitDepth {
        depth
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
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use zune_core::bit_depth::BitDepth;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;

    use crate::codecs::ImageFormat;
    use crate::image::Image;

    fn read(name: &str) -> Image {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-images/tiff/");
        let data = std::fs::read(format!("{path}{name}.tif")).unwrap();
        Image::read(ZCursor::new(data), DecoderOptions::default()).unwrap()
    }

    fn round_trip(image: &Image) -> Image {
        let data = image.write_to_vec(ImageFormat::TIFF).unwrap();
        Image::read(ZCursor::new(data), DecoderOptions::default()).unwrap()
    }

    #[test]
    fn images_survive_a_round_trip() {
        for (name, colorspace, depth) in [
            ("rgb_lzw_predictor", ColorSpace::RGB, BitDepth::Eight),
            ("rgba_premultiplied", ColorSpace::RGBA, BitDepth::Eight),
            ("bilevel_g4", ColorSpace::Luma, BitDepth::Eight),
            ("cmyk", ColorSpace::CMYK, BitDepth::Eight),
            ("rgb_12", ColorSpace::RGB, BitDepth::Sixteen),
            (
                "rgb_float32_predictor_tiles",
                ColorSpace::RGB,
                BitDepth::Float32,
            ),
        ] {
            let image = read(name);
            assert_eq!(image.colorspace(), colorspace, "{name}");
            assert_eq!(image.depth(), depth, "{name}");
            assert_eq!(image.metadata().image_format(), Some(ImageFormat::TIFF));
            let again = round_trip(&image);
            assert!(again == image, "{name}");
            assert_eq!(again.colorspace(), colorspace);
            assert_eq!(
                again.metadata().is_premultiplied_alpha(),
                name == "rgba_premultiplied"
            );
        }
    }

    #[test]
    fn tiff_is_known_by_extension_and_contents() {
        for extension in ["tif", "tiff"] {
            assert_eq!(
                ImageFormat::encoder_for_extension(extension),
                Some(ImageFormat::TIFF)
            );
        }
        assert!(ImageFormat::TIFF.has_encoder() && ImageFormat::TIFF.has_decoder());
        for magic in [&b"II*\0"[..], b"MM\0*", b"II+\0", b"MM\0+"] {
            let mut data = magic.to_vec();
            data.resize(32, 0);
            let (format, _) = ImageFormat::guess_format(ZCursor::new(data)).unwrap();
            assert_eq!(format, ImageFormat::TIFF);
        }
    }

    #[cfg(feature = "metadata")]
    #[test]
    fn metadata_is_kept() {
        use exif::{Context, Field, In, Tag, Value};

        let mut image = read("rgb_none");
        image.metadata_mut().set_icc_chunk(vec![1, 2, 3, 4, 5, 6]);
        let orientation = Field {
            tag: Tag(Context::Tiff, 274),
            ifd_num: In::PRIMARY,
            value: Value::Short(vec![6]),
        };
        image.metadata.exif = Some(vec![orientation]);
        let again = round_trip(&image);
        assert_eq!(again.metadata().icc_chunk(), image.metadata().icc_chunk());
        let fields = again.metadata().exif().unwrap();
        let found = fields.iter().find(|f| f.tag == Tag::Orientation).unwrap();
        assert_eq!(found.value.get_uint(0), Some(6));
    }
}
