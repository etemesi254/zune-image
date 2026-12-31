/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Entry point for all supported codecs the library understands
//!
//! The codecs here can be enabled and disabled at will depending on the configured interface,
//! it is recommended that you enable encoders and decoders that you only use
//!
//!
//! # Note on Compatibility with images
//!
//! - The library automatically tries to convert the image with the highest compatibility
//!   this means that it will automatically convert the image to a supported bit depth
//!   and supported colorspace in case the image is not in the supported colorspace
//!   E.g. if you open a HDR or EXR image whose format is `f32` `[0.0-1.0]` and convert it to JPEG,
//!   which understands 8 bit images`[0-255]`, the library will internally convert it to 8 bit images
//!
//! - For image depth, we convert it to the most appropriate depth, e.g trying to store F32 images in png
//!   will convert it to 16 bit images, this allows us to preserve as much information as possible
//!   during the conversation.
//!
//! - **Warning**: For this to work, the image will be cloned and the depth or colorspace modified on the
//!   clone. The current image is left as is, unmodified.
//!   **This may cause huge memory usage as cloning is expensive**
//!
//!
#![allow(unused_imports, unused_variables, non_camel_case_types, dead_code)]

use crate::prelude::*;
#[cfg(feature = "std")]
use std::io::{BufRead, Seek};
#[cfg(feature = "std")]
use std::path::Path;

use crate::sync::{self, RwLock};
use zune_core::bytestream::{
    ZByteIoError, ZByteReaderTrait, ZByteWriterTrait, ZCursor, ZReader, ZSeekFrom,
};
use zune_core::log::trace;
use zune_core::options::{DecoderOptions, EncoderOptions};

use crate::codecs;
use crate::errors::ImgEncodeErrors::ImageEncodeErrors;
use crate::errors::{ImageErrors, ImgEncodeErrors};
use crate::image::Image;
use crate::traits::{DecoderTrait, EncoderTrait};

pub mod bmp;
mod exr;
pub mod farbfeld;
pub mod gif;
pub mod hdr;
pub mod jpeg;
pub mod jpeg_2000;
pub mod jpeg_xl;
pub mod png;
pub mod ppm;
pub mod psd;
pub mod qoi;
pub mod tga;
pub mod tiff;

pub mod heic;
pub mod webp;
/// The 'for<'a>' means this function pointer can handle a reader
/// with ANY lifetime and return a decoder tied to THAT same lifetime.
///
/// Dope stuff ngl
type DecoderFactory = for<'a> fn(
    Box<dyn BoxableReader + 'a>,
    DecoderOptions,
) -> Result<Box<dyn DecoderTrait + 'a>, ImageErrors>;

/// A reader that decoders read from, which can be boxed.
///
/// With the `std` feature it is implemented for every type that implements
/// [`ZByteReaderTrait`], `BufRead` and `Seek`, such as [`ZCursor`] and
/// `std::io::Cursor`; without it, for every [`ZByteReaderTrait`]. Decoder
/// factories passed to [`register_decoder`] receive their input as one.
#[cfg(feature = "std")]
pub trait BoxableReader: ZByteReaderTrait + BufRead + Seek {}
#[cfg(feature = "std")]
impl<T: ZByteReaderTrait + BufRead + Seek> BoxableReader for T {}

/// A reader that decoders read from, which can be boxed.
///
/// With the `std` feature it is implemented for every type that implements
/// [`ZByteReaderTrait`], `BufRead` and `Seek`, such as [`ZCursor`] and
/// `std::io::Cursor`; without it, for every [`ZByteReaderTrait`]. Decoder
/// factories passed to [`register_decoder`] receive their input as one.
#[cfg(not(feature = "std"))]
pub trait BoxableReader: ZByteReaderTrait {}
#[cfg(not(feature = "std"))]
impl<T: ZByteReaderTrait> BoxableReader for T {}

// With `std`, zune-core implements `ZByteReaderTrait` for every `BufRead + Seek`
// type, boxed readers included; without it they need their own implementation.
#[cfg(not(feature = "std"))]
impl ZByteReaderTrait for Box<dyn BoxableReader + '_> {
    fn read_byte_no_error(&mut self) -> u8 {
        (**self).read_byte_no_error()
    }
    fn read_exact_bytes(&mut self, buf: &mut [u8]) -> Result<(), ZByteIoError> {
        (**self).read_exact_bytes(buf)
    }
    fn read_bytes(&mut self, buf: &mut [u8]) -> Result<usize, ZByteIoError> {
        (**self).read_bytes(buf)
    }
    fn peek_bytes(&mut self, buf: &mut [u8]) -> Result<usize, ZByteIoError> {
        (**self).peek_bytes(buf)
    }
    fn peek_exact_bytes(&mut self, buf: &mut [u8]) -> Result<(), ZByteIoError> {
        (**self).peek_exact_bytes(buf)
    }
    fn z_seek(&mut self, from: ZSeekFrom) -> Result<u64, ZByteIoError> {
        (**self).z_seek(from)
    }
    fn is_eof(&mut self) -> Result<bool, ZByteIoError> {
        (**self).is_eof()
    }
    fn z_position(&mut self) -> Result<u64, ZByteIoError> {
        (**self).z_position()
    }
    fn read_remaining(&mut self, sink: &mut Vec<u8>) -> Result<usize, ZByteIoError> {
        (**self).read_remaining(sink)
    }
}

/// Decoders registered with [`register_decoder`], used in place of the built-in ones
static REGISTRY: RwLock<Vec<(ImageFormat, DecoderFactory)>> = RwLock::new(Vec::new());
/// A signature registered with [`register_format_detection_hook`]
struct DetectionHook {
    signature: &'static [u8],
    mask:      &'static [u8],
    format:    ImageFormat,
}

impl DetectionHook {
    fn matches(&self, start: &[u8]) -> bool {
        if start.len() < self.signature.len() {
            return false;
        }
        self.signature.iter().enumerate().all(|(i, &expected)| {
            let mask = self.mask.get(i).copied().unwrap_or(0xFF);
            start[i] & mask == expected
        })
    }
}

/// Signatures checked by [`guess_format`] before the built-in ones
static DETECTION_HOOKS: RwLock<Vec<DetectionHook>> = RwLock::new(Vec::new());

/// Register a decoder for a format
///
/// `factory` creates the decoder from a reader and the decoder options. Use
/// [`ImageFormat::Custom`] for a format zune-image does not know; registering a
/// built-in format, such as [`ImageFormat::PNG`], replaces the built-in decoder.
/// Registering a format again replaces its decoder.
///
/// A registered format is decoded by:
/// - [`ImageFormat::decoder`] and [`ImageFormat::decoder_with_options`];
/// - [`Image::open`], for files whose extension is the custom format's name
///   (compared without regard to case), when the contents are not recognised;
/// - [`Image::open`], [`Image::read`] and [`guess_format`], for data that starts
///   with a signature registered with [`register_format_detection_hook`].
///
/// # Example
/// ```
/// use zune_core::bytestream::ZCursor;
/// use zune_core::colorspace::ColorSpace;
/// use zune_core::options::DecoderOptions;
/// use zune_image::codecs::{
///     register_decoder, register_format_detection_hook, BoxableReader, ImageFormat,
/// };
/// use zune_image::errors::ImageErrors;
/// use zune_image::image::Image;
/// use zune_image::traits::DecoderTrait;
///
/// // A made-up format: "TINY", the width and height as one byte each, then RGB pixels
/// struct TinyDecoder<R> {
///     reader: R,
/// }
///
/// impl<R: BoxableReader> DecoderTrait for TinyDecoder<R> {
///     fn decode(&mut self) -> Result<Image, ImageErrors> {
///         let mut data = Vec::new();
///         self.reader.read_remaining(&mut data)?;
///
///         let Some(&[width, height]) = data.get(4..6) else {
///             return Err("truncated TINY image".into());
///         };
///         let (width, height) = (width as usize, height as usize);
///         if data.len() != 6 + width * height * 3 {
///             return Err("truncated TINY image".into());
///         }
///         Ok(Image::from_u8(&data[6..], width, height, ColorSpace::RGB))
///     }
///     fn dimensions(&self) -> Option<(usize, usize)> {
///         None
///     }
///     fn out_colorspace(&self) -> ColorSpace {
///         ColorSpace::RGB
///     }
///     fn name(&self) -> &'static str {
///         "tiny"
///     }
/// }
///
/// const TINY: ImageFormat = ImageFormat::Custom("tiny");
/// register_decoder(TINY, |reader, _options| Ok(Box::new(TinyDecoder { reader })));
/// register_format_detection_hook(TINY, b"TINY", None);
///
/// // a 2x1 image: one red pixel, one blue pixel
/// let file = ZCursor::new(b"TINY\x02\x01\xff\x00\x00\x00\x00\xff");
/// let image = Image::read(file, DecoderOptions::default())?;
///
/// assert_eq!(image.dimensions(), (2, 1));
/// assert_eq!(image.metadata().image_format(), Some(TINY));
/// # Ok::<(), ImageErrors>(())
/// ```
pub fn register_decoder(format: ImageFormat, factory: DecoderFactory) {
    let mut registry = sync::write(&REGISTRY);
    registry.retain(|(registered, _)| *registered != format);
    registry.push((format, factory));
}

/// The decoder factory for `format`: a registered one, else the built-in one
fn decoder_factory(format: ImageFormat) -> Option<DecoderFactory> {
    let registered = sync::read(&REGISTRY)
        .iter()
        .find(|(registered, _)| *registered == format)
        .map(|(_, factory)| *factory);
    registered.or_else(|| builtin_decoder(format))
}

/// Register a signature by which [`guess_format`], and so [`Image::open`] and
/// [`Image::read`], recognise `format`
///
/// `signature` is the bytes the format's files start with. `mask` marks which of
/// them to compare: each byte of the data is ANDed with its mask byte before it
/// is compared with the signature, so `0xFF` compares a byte and `0x00` ignores
/// it. Bytes past the end of the mask are compared; `None` compares them all.
///
/// Registered signatures are checked before the built-in ones, in the order they
/// were registered. A format with several signatures is registered once for each.
/// The format still needs a decoder, from [`register_decoder`] or built in.
///
/// # Example
/// ```
/// use zune_image::codecs::{register_format_detection_hook, ImageFormat};
///
/// // "RIFF", four bytes of length, then "WEBP"
/// register_format_detection_hook(
///     ImageFormat::Custom("riff-webp"),
///     b"RIFF\0\0\0\0WEBP",
///     Some(b"\xFF\xFF\xFF\xFF\0\0\0\0"),
/// );
/// ```
pub fn register_format_detection_hook(
    format: ImageFormat, signature: &'static [u8], mask: Option<&'static [u8]>,
) {
    sync::write(&DETECTION_HOOKS).push(DetectionHook {
        signature,
        mask: mask.unwrap_or(&[]),
        format,
    });
}

/// The registered [`ImageFormat::Custom`] format whose name is the extension of
/// `path`, if there is one
#[cfg(feature = "std")]
fn custom_format_for_path(path: &Path) -> Option<ImageFormat> {
    let extension = path.extension()?.to_str()?;
    sync::read(&REGISTRY)
        .iter()
        .map(|(format, _)| *format)
        .find(|format| {
            matches!(format, ImageFormat::Custom(name) if name.eq_ignore_ascii_case(extension))
        })
}
/// The built-in format a file of a format without a signature is in, by its
/// extension
#[cfg(feature = "std")]
#[allow(unreachable_code)]
fn signatureless_format_for_path(path: &Path) -> Option<ImageFormat> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "tga" | "icb" | "vda" | "vst" => {
            #[cfg(feature = "tga")]
            {
                return Some(ImageFormat::TGA);
            }
            None
        }
        _ => None,
    }
}
pub(crate) fn create_options_for_encoder(
    options: Option<EncoderOptions>, image: &Image,
) -> EncoderOptions {
    // choose if we take options from pre-configured , or we create default options
    let start_options = options.unwrap_or_default();
    let (width, height) = image.dimensions();
    // then set image configuration
    start_options
        .set_width(width)
        .set_height(height)
        .set_depth(image.depth())
        .set_colorspace(image.colorspace())
}
/// All supported image formats
///
/// This enum contains supported image formats, either
/// encoders or decoders for a particular image
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
#[non_exhaustive]
pub enum ImageFormat {
    /// Joint Photographic Experts Group
    JPEG,
    /// Portable Network Graphics
    PNG,
    /// Portable Pixel Map image
    PPM,
    /// Photoshop PSD component
    PSD,
    /// Farbfeld format
    Farbfeld,
    /// Quite Okay Image
    QOI,
    /// JPEG XL, new format
    JPEG_XL,
    /// Radiance HDR decoder
    HDR,
    /// Windows Bitmap Files
    BMP,
    /// Google WEBP file
    WEBP,
    /// Apple HEIC/HEIF file
    HEIC,
    /// JPEG 2000 decoding (supported via hayro-jpeg200(
    JPEG_2000,
    /// Graphics Interchange Format, including animated GIFs
    GIF,
    /// Tag Image File Format, including BigTIFF
    TIFF,
    /// Truevision TGA (Targa)
    TGA,
    /// Custom register hooked decoders,
    ///
    /// To use this see the example on [crate::codecs::register_decoder]
    Custom(&'static str),
    /// Any unknown format
    Unknown,
}

impl ImageFormat {
    /// Whether a decoder for this format is available: compiled in through its
    /// Cargo feature, or registered with [`register_decoder`]
    pub fn has_decoder(self) -> bool {
        #[cfg(feature = "jpeg-xl")]
        {
            // for jpeg-xl we  know we have a decoder when the header can be parsed
            // but here, we aren't passing any data below, and since we are using is_ok()
            // to determine if we have okay, the jxl one will always fail.
            //
            // So we lift the check out of the decoder and do it here
            if self == ImageFormat::JPEG_XL {
                return true;
            }
        }
        #[cfg(feature = "webp")]
        {
            if self == ImageFormat::WEBP {
                return true;
            }
        }
        return self.decoder(ZCursor::new(&[])).is_ok();
    }
    /// A decoder for this format reading from `data`, with default options.
    ///
    /// The data is not checked: use [`guess_format`](Self::guess_format) to find
    /// the format first. [`Image::read`] does both in one call.
    ///
    /// # Errors
    /// [`ImageErrors::ImageDecoderNotIncluded`] if the format's feature is not
    /// enabled, [`ImageErrors::ImageDecoderNotImplemented`] for
    /// [`ImageFormat::Unknown`], or an error from the decoder itself.
    pub fn decoder<'a, T>(&self, data: T) -> Result<Box<dyn DecoderTrait + 'a>, ImageErrors>
    where
        T: BoxableReader + 'a,
    {
        self.decoder_with_options(data, DecoderOptions::default())
    }

    /// Like [`decoder`](Self::decoder), with decoder options such as size limits
    pub fn decoder_with_options<'a, T>(
        &self, data: T, options: DecoderOptions,
    ) -> Result<Box<dyn DecoderTrait + 'a>, ImageErrors>
    where
        T: BoxableReader + 'a,
    {
        if let ImageFormat::Unknown = self {
            return Err(ImageErrors::ImageDecoderNotImplemented(*self));
        }

        if let Some(factory) = decoder_factory(*self) {
            // Erase T into Box<dyn BoxableReader>
            let boxed_data = Box::new(data);

            // Call the factory (this handles the specific new/try_new logic)
            let decoder = factory(boxed_data, options)?;

            return Ok(decoder);
        }

        // 3. If it's not in the map, it's either not included (feature off)
        // or not implemented.
        Err(ImageErrors::ImageDecoderNotIncluded(*self))
    }
    /// Return true if an image format has an encoder that can convert the image
    /// into that format
    pub fn has_encoder(&self) -> bool {
        // if the feature is included, means we have an encoder
        #[allow(clippy::match_like_matches_macro)]
        match self {
            ImageFormat::JPEG => cfg!(feature = "jpeg"),
            ImageFormat::PNG => cfg!(feature = "png"),
            ImageFormat::PPM => cfg!(feature = "ppm"),
            ImageFormat::Farbfeld => cfg!(feature = "farbfeld"),
            ImageFormat::QOI => cfg!(feature = "qoi"),
            ImageFormat::JPEG_XL => cfg!(feature = "jpeg-xl"),
            ImageFormat::HDR => cfg!(feature = "hdr"),
            ImageFormat::WEBP => cfg!(feature = "webp"),
            ImageFormat::GIF => cfg!(feature = "gif"),
            ImageFormat::TIFF => cfg!(feature = "tiff"),
            ImageFormat::TGA => cfg!(feature = "tga"),
            ImageFormat::BMP => cfg!(feature = "bmp"),
            _ => false,
        }
    }
    /// Encode `image` in this format into `sink` (a `Vec<u8>`, a file, ...).
    ///
    /// `encoder_options` sets things like the quality and effort; the image's
    /// dimensions, depth and colorspace are filled in from the image. If the
    /// format cannot store the image's depth or colorspace, a converted copy is
    /// encoded and the image itself is left unchanged.
    ///
    /// # Returns
    /// The number of bytes written.
    ///
    /// # Errors
    /// [`ImgEncodeErrors::NoEncoderForFormat`] if the format has no encoder or
    /// its feature is not enabled, or an error from the encoder.
    ///
    /// # Example
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_core::options::EncoderOptions;
    /// use zune_image::codecs::ImageFormat;
    /// use zune_image::image::Image;
    ///
    /// let image = Image::fill(200_u8, ColorSpace::RGB, 64, 64);
    /// let mut jpeg = Vec::new();
    /// ImageFormat::JPEG
    ///     .encode(&image, EncoderOptions::default().set_quality(90), &mut jpeg)
    ///     .unwrap();
    /// assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    /// ```
    pub fn encode<T: ZByteWriterTrait>(
        &self, image: &Image, encoder_options: EncoderOptions, sink: T,
    ) -> Result<usize, ImageErrors> {
        match self {
            ImageFormat::JPEG => {
                #[cfg(feature = "jpeg")]
                {
                    let mut encoder = codecs::jpeg::JpegEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::PNG => {
                #[cfg(feature = "png")]
                {
                    let mut encoder = codecs::png::PngEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::PPM => {
                #[cfg(feature = "ppm")]
                {
                    let mut encoder = codecs::ppm::PPMEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::Farbfeld => {
                #[cfg(feature = "farbfeld")]
                {
                    let mut encoder =
                        codecs::farbfeld::FarbFeldEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::QOI => {
                #[cfg(feature = "qoi")]
                {
                    let mut encoder = codecs::qoi::QoiEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::JPEG_XL => {
                #[cfg(feature = "jpeg-xl")]
                {
                    let mut encoder =
                        codecs::jpeg_xl::JxlEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::HDR => {
                #[cfg(feature = "hdr")]
                {
                    let mut encoder = codecs::hdr::HdrEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::WEBP => {
                #[cfg(feature = "webp")]
                {
                    let mut encoder =
                        codecs::webp::ZuneWebpImageEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::GIF => {
                #[cfg(feature = "gif")]
                {
                    let mut encoder = codecs::gif::GifEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::TIFF => {
                #[cfg(feature = "tiff")]
                {
                    let mut encoder = codecs::tiff::TiffEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::TGA => {
                #[cfg(feature = "tga")]
                {
                    let mut encoder = codecs::tga::TgaEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            ImageFormat::BMP => {
                #[cfg(feature = "bmp")]
                {
                    let mut encoder = codecs::bmp::BmpEncoder::new_with_options(encoder_options);
                    return encoder.encode(image, sink);
                }
            }
            _ => {}
        }
        Err(ImageErrors::EncodeErrors(
            ImgEncodeErrors::NoEncoderForFormat(*self),
        ))
    }

    /// Detect the format of encoded data from its first bytes.
    ///
    /// The same as the free function [`guess_format`](crate::codecs::guess_format).
    ///
    /// # Returns
    /// The format and the reader, positioned back at the start, or `None` if the
    /// data is not in a known format.
    ///
    /// # Example
    /// ```
    /// use zune_core::bytestream::ZCursor;
    /// use zune_image::codecs::ImageFormat;
    ///
    /// let png_signature = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    /// let (format, _) = ImageFormat::guess_format(ZCursor::new(&png_signature)).unwrap();
    /// assert_eq!(format, ImageFormat::PNG);
    /// ```
    pub fn guess_format<T>(bytes: T) -> Option<(ImageFormat, T)>
    where
        T: ZByteReaderTrait,
    {
        guess_format(bytes)
    }

    /// The format to encode to for a file extension, without the dot (`"png"`,
    /// `"jpg"`, `"jxl"`, ...), as used by [`Image::save`].
    ///
    /// Returns `None` for unknown extensions and for formats whose encoder is
    /// not compiled in. Extensions are matched as given, so pass them in lower
    /// case.
    ///
    /// ```
    /// use zune_image::codecs::ImageFormat;
    ///
    /// assert_eq!(ImageFormat::encoder_for_extension("jpg"), Some(ImageFormat::JPEG));
    /// assert_eq!(ImageFormat::encoder_for_extension("pgm"), Some(ImageFormat::PPM));
    /// assert_eq!(ImageFormat::encoder_for_extension("psd"), None); // decode only
    /// ```
    #[allow(unreachable_code)]
    pub fn encoder_for_extension<P: AsRef<str>>(extension: P) -> Option<ImageFormat> {
        match extension.as_ref() {
            "qoi" => {
                #[cfg(feature = "qoi")]
                {
                    return Some(ImageFormat::QOI);
                }
                None
            }
            "ppm" | "pam" | "pgm" | "pbm" | "pfm" => {
                #[cfg(feature = "ppm")]
                {
                    return Some(ImageFormat::PPM);
                }
                None
            }
            "jpeg" | "jpg" => {
                #[cfg(feature = "jpeg")]
                {
                    return Some(ImageFormat::JPEG);
                }
                None
            }
            "jxl" => {
                #[cfg(feature = "jpeg-xl")]
                {
                    return Some(ImageFormat::JPEG_XL);
                }
                None
            }
            "ff" => {
                #[cfg(feature = "farbfeld")]
                {
                    return Some(ImageFormat::Farbfeld);
                }
                None
            }
            "hdr" => {
                #[cfg(feature = "hdr")]
                {
                    return Some(ImageFormat::HDR);
                }
                None
            }
            "png" => {
                #[cfg(feature = "png")]
                {
                    return Some(ImageFormat::PNG);
                }
                None
            }
            "webp" => {
                #[cfg(feature = "webp")]
                {
                    return Some(ImageFormat::WEBP);
                }
                None
            }
            "gif" => {
                #[cfg(feature = "gif")]
                {
                    return Some(ImageFormat::GIF);
                }
                None
            }
            "tif" | "tiff" => {
                #[cfg(feature = "tiff")]
                {
                    return Some(ImageFormat::TIFF);
                }
                None
            }
            "bmp" => {
                #[cfg(feature = "bmp")]
                {
                    return Some(ImageFormat::BMP);
                }
                None
            }
            "tga" | "icb" | "vda" | "vst" => {
                #[cfg(feature = "tga")]
                {
                    return Some(ImageFormat::TGA);
                }
                None
            }
            _ => None,
        }
    }
}

// save options
impl Image {
    /// Save the image to a file and use the extension to
    /// determine the format
    ///
    /// If the extension cannot be determined from the path, it's an error.
    ///
    /// # Arguments
    ///
    /// * `file`: The file to save the image to
    ///
    /// returns: Result<(), ImageErrors>
    ///
    /// # Examples
    ///
    ///  - Encode image to jpeg format, requires `jpeg` feature
    ///
    /// ```no_run
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// // create a luma image
    /// let image = Image::fill::<u8>(128,ColorSpace::Luma,100,100);
    /// // save to jpeg
    /// image.save("hello.jpg").unwrap();
    /// ```
    #[cfg(feature = "std")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "std")))]
    pub fn save<P: AsRef<Path>>(&self, file: P) -> Result<(), ImageErrors> {
        self.save_with_options(file, EncoderOptions::default())
    }

    /// Save the image to a file with encoder options, using the extension to
    /// determine the format.
    ///
    /// The options set things like the quality, effort or whether to keep
    /// metadata; see [`EncoderOptions`]. The extension is matched without regard
    /// to case, so `photo.JPG` is a JPEG.
    ///
    /// # Errors
    /// If the path has no extension, the extension has no encoder, or encoding or
    /// writing fails.
    ///
    /// # Example
    /// ```no_run
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_core::options::EncoderOptions;
    /// use zune_image::image::Image;
    ///
    /// let image = Image::fill(200_u8, ColorSpace::RGB, 640, 480);
    /// let options = EncoderOptions::default()
    ///     .set_quality(90)
    ///     .set_strip_metadata(true);
    /// image.save_with_options("photo.jpg", options).unwrap();
    /// ```
    #[cfg(feature = "std")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "std")))]
    pub fn save_with_options<P: AsRef<Path>>(
        &self, file: P, options: EncoderOptions,
    ) -> Result<(), ImageErrors> {
        if let Some(ext) = file.as_ref().extension() {
            let ext = ext.to_string_lossy().to_ascii_lowercase();
            if let Some(format) = ImageFormat::encoder_for_extension(&ext) {
                self.save_to_with_options(file, format, options)
            } else {
                let msg = format!("No encoder for extension {ext:?}");

                Err(ImageErrors::EncodeErrors(ImgEncodeErrors::Generic(msg)))
            }
        } else {
            let msg = format!("No extension for file {:?}", file.as_ref());

            Err(ImageErrors::EncodeErrors(ImgEncodeErrors::Generic(msg)))
        }
    }
    /// Save an image using a specified format to a file
    ///
    /// The image may be cloned and the clone modified to fit preferences
    /// for that specific image format, e.g if the image is in f32 and being saved
    /// to jpeg, the clone will be modified to be in u8, and that will be the format
    /// saved to jpeg.
    ///
    /// # Arguments
    ///
    /// * `file`: The file path to which the image will be saved
    /// * `format`: The format to save the image into. It's an error if the
    ///   format doesn't have an encoder(not all formats do)
    ///
    /// returns: Result<(), ImageErrors>
    ///
    ///
    /// # Examples
    ///
    ///  - Save a black grayscale image to JPEG, requires the JPEG feature
    /// ```no_run
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::codecs::ImageFormat;
    /// use zune_image::errors::ImageErrors;
    /// use zune_image::image::Image;
    /// fn main()->Result<(),ImageErrors>{
    ///     // create a simple 200x200 grayscale image consisting of pure black
    ///     let image = Image::fill::<u8>(0,ColorSpace::Luma,200,200);
    ///     // save that to jpeg
    ///     #[cfg(feature = "jpeg")]
    ///     {
    ///         image.save_to("black.jpg",ImageFormat::JPEG)?;
    ///     }
    ///     Ok(())
    /// }
    /// ```
    #[cfg(feature = "std")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "std")))]
    pub fn save_to<P: AsRef<Path>>(&self, file: P, format: ImageFormat) -> Result<(), ImageErrors> {
        self.save_to_with_options(file, format, EncoderOptions::default())
    }

    /// Save the image to a file in the given format, with encoder options.
    ///
    /// See [`save_with_options`](Self::save_with_options) for the options, and
    /// [`save_to`](Self::save_to) for how depth and colorspace are handled.
    ///
    /// # Errors
    /// If the format has no encoder (nothing is written then), or encoding or
    /// writing fails.
    #[cfg(feature = "std")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "std")))]
    pub fn save_to_with_options<P: AsRef<Path>>(
        &self, file: P, format: ImageFormat, options: EncoderOptions,
    ) -> Result<(), ImageErrors> {
        // check first, so an existing file is not truncated for nothing
        if !format.has_encoder() {
            return Err(ImageErrors::EncodeErrors(
                ImgEncodeErrors::NoEncoderForFormat(format),
            ));
        }
        // open a file for which we will write directly to
        let mut file = std::io::BufWriter::new(
            std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(file)?,
        );
        self.encode_with_options(format, options, &mut file)?;
        // surface write errors instead of losing them when the writer is dropped
        std::io::Write::flush(&mut file)?;
        Ok(())
    }

    /// Encode an image returning a vector containing the result
    /// of the encoding
    ///
    /// # Arguments
    ///
    /// * `format`: The format to use for encoding, it's an error if the
    ///   relevant encoder is not present either because it's not supported, or it's not
    ///   included as a feature.
    ///
    /// returns: `Result<Vec<u8, Global>, ImageErrors>`
    ///
    /// # Examples
    ///
    /// - Encode a simple image to QOI format, needs qoi format to be enabled
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::codecs::ImageFormat;
    /// use zune_image::image::Image;
    /// // create an image using from fn, to generate a gradient image
    /// let image = Image::from_fn::<u8,_>(300,300,ColorSpace::RGB,|y,x,px|{
    ///         let r = (0.3 * x as f32) as u8;
    ///         let b = (0.3 * y as f32) as u8;
    ///         px[0] = r;
    ///         px[2] = b;
    /// });
    /// // write to qoi now
    /// let contents = image.write_to_vec(ImageFormat::QOI).unwrap();
    /// ```
    pub fn write_to_vec(&self, format: ImageFormat) -> Result<Vec<u8>, ImageErrors> {
        self.write_to_vec_with_options(format, EncoderOptions::default())
    }

    /// Encode the image in memory with encoder options, returning the encoded
    /// bytes.
    ///
    /// # Example
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_core::options::EncoderOptions;
    /// use zune_image::codecs::ImageFormat;
    /// use zune_image::image::Image;
    ///
    /// let image = Image::fill(200_u8, ColorSpace::RGB, 64, 64);
    /// let small = image
    ///     .write_to_vec_with_options(ImageFormat::JPEG, EncoderOptions::default().set_quality(30))
    ///     .unwrap();
    /// let large = image
    ///     .write_to_vec_with_options(ImageFormat::JPEG, EncoderOptions::default().set_quality(95))
    ///     .unwrap();
    /// assert!(small.len() < large.len());
    /// ```
    pub fn write_to_vec_with_options(
        &self, format: ImageFormat, options: EncoderOptions,
    ) -> Result<Vec<u8>, ImageErrors> {
        if format.has_encoder() {
            let mut sink = vec![];
            self.encode_with_options(format, options, &mut sink)?;
            Ok(sink)
            // encode
        } else {
            Err(ImageErrors::EncodeErrors(
                crate::errors::ImgEncodeErrors::NoEncoderForFormat(format),
            ))
        }
    }

    /// Write data to a sink using a custom encoder returning how many bytes were written if successful
    ///
    /// # Arguments
    ///
    /// * `encoder`: The encoder to use for encoding
    /// * `sink`: Where does output data goes
    ///
    /// returns: `Result<usize, ImageErrors>`
    ///
    /// # Examples
    ///
    /// - Encode a simple image to JPEG format
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// // requires jpeg feature
    /// use zune_image::codecs::jpeg::JpegEncoder;
    /// use zune_image::image::Image;
    ///
    /// let encoder = JpegEncoder::new();
    ///
    /// // create an image using from fn, to generate a gradient image
    /// let image = Image::from_fn::<u8,_>(300,300,ColorSpace::RGB,|y,x,px|{
    ///         let r = (0.3 * x as f32) as u8;
    ///         let b = (0.3 * y as f32) as u8;
    ///         px[0] = r;
    ///         px[2] = b;
    /// });
    ///
    /// let mut output = vec![];
    ///
    /// // write to jpeg now
    /// let contents = image.write_with_encoder(encoder, &mut output).unwrap();
    /// ```
    pub fn write_with_encoder<T: ZByteWriterTrait>(
        &self, mut encoder: impl EncoderTrait, sink: T,
    ) -> Result<usize, ImageErrors> {
        encoder.encode(self, sink)
    }

    /// Open an encoded file for which the library has a configured decoder for it
    ///
    ///
    /// - The decoders supported can be switched on and off depending on how
    ///   you configure your Cargo.toml. It is generally recommended to not enable decoders
    ///   you will not be using as it reduces both the security attack surface and dependency
    ///
    /// # Arguments
    /// - file: The file path from which to read the file from, the file must be a supported format
    ///   otherwise it's an error to try and decode
    ///
    /// The format is detected from the file's contents. If they are not
    /// recognised and the extension is the name of an [`ImageFormat::Custom`]
    /// format registered with [`register_decoder`], that decoder is used.
    ///
    /// See also [read](Self::read) for reading from memory
    #[cfg(feature = "std")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "std")))]
    pub fn open<P: AsRef<Path>>(file: P) -> Result<Image, ImageErrors> {
        Self::open_with_options(file, DecoderOptions::default())
    }

    /// Open an encoded file for which the library has a configured decoder for it
    /// with the specified custom decoder options
    ///
    /// This allows you to modify decoding steps  where possible by specifying how the
    /// decoder should behave
    ///
    /// # Example
    ///  -  Decode a file with strict mode enabled and only expect images with less
    ///     than 100 pixels in width
    ///
    /// ```no_run
    /// use zune_core::options::DecoderOptions;
    /// use zune_image::image::Image;
    /// let options = DecoderOptions::default().set_strict_mode(true).set_max_width(100);
    /// let image = Image::open_with_options("/a/file.jpeg",options).unwrap();
    /// ```
    #[cfg(feature = "std")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "std")))]
    pub fn open_with_options<P: AsRef<Path>>(
        file: P, options: DecoderOptions,
    ) -> Result<Image, ImageErrors> {
        let path = file.as_ref();
        let reader = std::io::BufReader::new(std::fs::File::open(path)?);

        match Self::read(reader, options) {
            // unrecognised contents: try a registered custom format named after the extension
            Err(ImageErrors::ImageDecoderNotImplemented(ImageFormat::Unknown)) => {
                let format = custom_format_for_path(path)
                    .or_else(|| signatureless_format_for_path(path));
                let Some(format) = format else {
                    return Err(ImageErrors::ImageDecoderNotImplemented(
                        ImageFormat::Unknown,
                    ));
                };
                let reader = std::io::BufReader::new(std::fs::File::open(path)?);
                let mut image = format.decoder_with_options(reader, options)?.decode()?;
                image.metadata.format = Some(format);
                Ok(image)
            }
            result => result,
        }
    }
    /// Open a new file from memory with the configured options
    ///  
    /// # Arguments
    ///  - `src`: The encoded buffer loaded into memory
    ///  - `options`: The configured decoded options
    /// # Example
    /// - Open a memory source with the default options
    ///
    ///```no_run
    /// use zune_core::bytestream::ZCursor;
    /// use zune_core::options::DecoderOptions;
    /// use zune_image::image::Image;
    /// // create a simple ppm p5 grayscale format
    /// let image = Image::read(ZCursor::new(b"P5 1 1 255 1"),DecoderOptions::default());
    ///```
    pub fn read<T>(src: T, options: DecoderOptions) -> Result<Image, ImageErrors>
    where
        T: BoxableReader,
    {
        let decoder = ImageFormat::guess_format(src);

        if let Some((format, data)) = decoder {
            let mut image_decoder = format.decoder_with_options(data, options)?;
            // save format
            let mut image = image_decoder.decode()?;
            image.metadata.format = Some(format);
            Ok(image)
        } else {
            Err(ImageErrors::ImageDecoderNotImplemented(
                ImageFormat::Unknown,
            ))
        }
    }

    /// Encode to a generic sink an image of a specific format
    ///
    /// # Arguments
    ///
    ///  - format: The image format to write to sink
    ///  - sink: An encapsulation of where we will be sending data to
    ///
    /// # Returns
    ///  - The size of bytes written to sink or an error if it occurs
    ///
    pub fn encode<T: ZByteWriterTrait>(
        &self, format: ImageFormat, sink: T,
    ) -> Result<usize, ImageErrors> {
        self.encode_with_options(format, EncoderOptions::default(), sink)
    }
    /// Encode the image into any sink (a `Vec<u8>`, a file, a socket, ...) with
    /// encoder options
    ///
    /// # Arguments
    ///
    ///  - format: The image format to write to sink
    ///  - encoder_options: Options such as the quality, see [`EncoderOptions`]
    ///  - sink: Where the encoded data goes
    ///
    /// # Returns
    ///  - The number of bytes written to sink
    pub fn encode_with_options<T: ZByteWriterTrait>(
        &self, format: ImageFormat, encoder_options: EncoderOptions, sink: T,
    ) -> Result<usize, ImageErrors> {
        format.encode(self, encoder_options, sink)
    }

    /// Open a new file from memory with the configured decoder
    ///  
    /// # Arguments
    ///  - `decoder`: The configured decoder
    /// # Example
    /// - Open a memory source with the ppm decoder
    ///
    ///```no_run
    /// // requires ppm feature
    /// use zune_core::bytestream::ZCursor;
    /// use zune_image::codecs::ppm::PPMDecoder;
    /// use zune_image::image::Image;
    ///
    /// // create a simple ppm p5 grayscale format
    /// let decoder = PPMDecoder::new(ZCursor::new(b"P5 1 1 255 1"));
    ///
    /// let image = Image::from_decoder(decoder);
    ///```
    pub fn from_decoder(mut decoder: impl DecoderTrait) -> Result<Image, ImageErrors> {
        decoder.decode()
    }
    /// Opens an image directly from a URL via a synchronous HTTP request.
    ///
    /// # Arguments
    /// - `url`: The HTTP/HTTPS URL pointing to the encoded image file.
    #[cfg(feature = "web")]
    pub fn open_web(url: &str, options: DecoderOptions) -> Result<Image, ImageErrors> {
        crate::web::open_web(url, options)
    }
}
/// Guess the format of an image based on it's magic bytes
///
/// # Arguments
/// - bytes: The data source containing the image pixels
///
/// # Returns
/// - Some(format,T): The image format and the data source.
/// - None: Indicates the format isn't known/understood by the library
pub fn guess_format<T>(bytes: T) -> Option<(ImageFormat, T)>
where
    T: ZByteReaderTrait,
{
    let mut reader = ZReader::new(bytes);

    // registered signatures come first, so they can take over built-in formats
    let found = {
        let hooks = sync::read(&DETECTION_HOOKS);
        hooks
            .iter()
            .find(|hook| {
                reader
                    .peek_at(0, hook.signature.len())
                    .is_ok_and(|start| hook.matches(start))
            })
            .map(|hook| hook.format)
    };
    if let Some(format) = found {
        return Some((format, reader.consume()));
    }
    // stolen from imagers
    let magic_bytes: Vec<(&[u8], ImageFormat)> = vec![
        (&[137, 80, 78, 71, 13, 10, 26, 10], ImageFormat::PNG),
        // Of course with jpg we need to relax our definition of what is a jpeg
        // the best identifier would be 0xFF,0xd8 0xff but nop, some images exist
        // which do not have that
        (&[0xff, 0xd8], ImageFormat::JPEG),
        (b"P1", ImageFormat::PPM),
        (b"P2", ImageFormat::PPM),
        (b"P3", ImageFormat::PPM),
        (b"P4", ImageFormat::PPM),
        (b"P5", ImageFormat::PPM),
        (b"P6", ImageFormat::PPM),
        (b"P7", ImageFormat::PPM),
        (b"Pf", ImageFormat::PPM),
        (b"PF", ImageFormat::PPM),
        (b"8BPS", ImageFormat::PSD),
        (b"farbfeld", ImageFormat::Farbfeld),
        (b"qoif", ImageFormat::QOI),
        (b"GIF87a", ImageFormat::GIF),
        (b"GIF89a", ImageFormat::GIF),
        // TIFF in both byte orders, then BigTIFF
        (b"II*\0", ImageFormat::TIFF),
        (b"MM\0*", ImageFormat::TIFF),
        (b"II+\0", ImageFormat::TIFF),
        (b"MM\0+", ImageFormat::TIFF),
        (b"#?RADIANCE\n", ImageFormat::HDR),
        (b"#?RGBE\n", ImageFormat::HDR),
        (
            &[
                0x00, 0x00, 0x00, 0x0C, 0x4A, 0x58, 0x4C, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
            ],
            ImageFormat::JPEG_XL,
        ),
        (&[0xFF, 0x0A], ImageFormat::JPEG_XL),
    ];

    for (magic, decoder) in magic_bytes {
        if reader.peek_at(0, magic.len()).ok()?.starts_with(magic) {
            return Some((decoder, reader.consume()));
        }
    }
    #[cfg(feature = "bmp")]
    {
        // get a slice reference
        // bmp requires 15 bytes to determine if it is a valid one.
        // so take 16 just to be safe

        let reference = reader.peek_at(0, 16).ok()?;

        if zune_bmp::probe_bmp(reference) {
            return Some((ImageFormat::BMP, reader.consume()));
        }
    }
    #[cfg(feature = "webp")]
    {
        let reference = reader.peek_at(0, 12).ok()?;
        if is_webp(reference) {
            return Some((ImageFormat::WEBP, reader.consume()));
        }
    }

    #[cfg(feature = "heic")]
    {
        let reference = reader.peek_at(0, 16).ok()?;
        if is_heif(reference) {
            return Some((ImageFormat::HEIC, reader.consume()));
        }
    }
    #[cfg(feature = "jpeg_2000")]
    {
        let reference = reader.peek_at(0, 16).ok()?;
        const JP2_MAGIC: &[u8] = b"\x00\x00\x00\x0C\x6A\x50\x20\x20";
        const CODESTREAM_MAGIC: &[u8] = b"\xFF\x4F\xFF\x51";

        if reference.starts_with(JP2_MAGIC) || reference.starts_with(CODESTREAM_MAGIC) {
            return Some((ImageFormat::JPEG_2000, reader.consume()));
        }
    }
    #[cfg(feature = "tga")]
    {
        // TGA has no signature, so its header is checked after everything else
        let reference = reader.peek_at(0, zune_tga::TGA_HEADER_SIZE).ok()?;
        if zune_tga::probe_tga(reference) {
            return Some((ImageFormat::TGA, reader.consume()));
        }
    }

    None
}

/// Whether `data` starts like a WebP file (a `RIFF` container of type `WEBP`)
pub fn is_webp(data: &[u8]) -> bool {
    // WebP files are at least 12 bytes long
    if data.len() < 12 {
        return false;
    }

    &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP"
}

/// Returns true if the provided bytes represent a valid HEIF/HEIC image.
/// This checks the 'ftyp' box at the beginning of the file.
pub fn is_heif(bytes: &[u8]) -> bool {
    // A valid ISOBMFF file must be at least 12 bytes to have a basic ftyp box
    // [4 bytes size][4 bytes 'ftyp'][4 bytes major_brand]
    if bytes.len() < 12 {
        return false;
    }

    // Check if the second 4 bytes are "ftyp"
    if &bytes[4..8] != b"ftyp" {
        return false;
    }

    // List of common HEIF/HEIC brands
    let heif_brands = [
        b"heic", // Apple's standard HEVC
        b"heix", // 10-bit/High Efficiency
        b"mif1", // Multi-image (standard HEIF)
        b"msf1", // Multi-image sequence
        b"hevc", // Generic HEVC
        b"hevx", // Generic HEVC
    ];

    // Check Major Brand (bytes 8..12)
    let major_brand = &bytes[8..12];
    if heif_brands.iter().any(|&b| b == major_brand) {
        return true;
    }

    // If major brand didn't match, check compatible brands (if they exist)
    // These start at byte 16 and go until the end of the ftyp box size.
    let ftyp_size = u32::from_be_bytes(bytes[0..4].try_into().unwrap_or([0; 4])) as usize;

    // Ensure we don't read past the provided slice or the box size
    let limit = core::cmp::min(ftyp_size, bytes.len());
    let mut cursor = 16;
    while cursor + 4 <= limit {
        let brand = &bytes[cursor..cursor + 4];
        if heif_brands.iter().any(|&b| b == brand) {
            return true;
        }
        cursor += 4;
    }

    false
}
/// Register built in decoders
/// The decoder of a built-in format, if its Cargo feature is enabled
#[allow(unreachable_code)]
fn builtin_decoder(format: ImageFormat) -> Option<DecoderFactory> {
    let factory: DecoderFactory = match format {
        #[cfg(feature = "jpeg")]
        ImageFormat::JPEG => |data, opts| {
            Ok(Box::new(zune_jpeg::JpegDecoder::new_with_options(
                data, opts,
            )))
        },
        #[cfg(feature = "png")]
        ImageFormat::PNG => |data, opts| {
            Ok(Box::new(codecs::png::PngDecoder::new_with_options(
                data, opts,
            )))
        },
        #[cfg(feature = "ppm")]
        ImageFormat::PPM => |data, opts| {
            Ok(Box::new(zune_ppm::PPMDecoder::new_with_options(data, opts)))
        },
        #[cfg(feature = "psd")]
        ImageFormat::PSD => |data, opts| {
            Ok(Box::new(zune_psd::PSDDecoder::new_with_options(data, opts)))
        },
        #[cfg(feature = "farbfeld")]
        ImageFormat::Farbfeld => |data, opts| {
            Ok(Box::new(zune_farbfeld::FarbFeldDecoder::new_with_options(
                data, opts,
            )))
        },
        #[cfg(feature = "qoi")]
        ImageFormat::QOI => |data, opts| {
            Ok(Box::new(zune_qoi::QoiDecoder::new_with_options(data, opts)))
        },
        #[cfg(feature = "hdr")]
        ImageFormat::HDR => |data, opts| {
            Ok(Box::new(zune_hdr::HdrDecoder::new_with_options(data, opts)))
        },
        #[cfg(feature = "bmp")]
        ImageFormat::BMP => |data, opts| {
            Ok(Box::new(zune_bmp::BmpDecoder::new_with_options(data, opts)))
        },
        #[cfg(feature = "jpeg-xl")]
        ImageFormat::JPEG_XL => |data, opts| {
            let reader = ZReader::new(data);
            Ok(Box::new(codecs::jpeg_xl::JxlDecoder::try_new(
                reader, opts,
            )?))
        },
        #[cfg(feature = "gif")]
        ImageFormat::GIF => |data, opts| {
            Ok(Box::new(codecs::gif::GifDecoder::new_with_options(
                data, opts,
            )))
        },
        #[cfg(feature = "tga")]
        ImageFormat::TGA => |data, opts| {
            Ok(Box::new(codecs::tga::TgaDecoder::new_with_options(
                data, opts,
            )))
        },
        #[cfg(feature = "tiff")]
        ImageFormat::TIFF => |data, opts| {
            Ok(Box::new(codecs::tiff::TiffDecoder::new_with_options(
                data, opts,
            )))
        },
        #[cfg(feature = "webp")]
        ImageFormat::WEBP => |data, _opts| Ok(Box::new(codecs::webp::ZuneWebpDecoder::new(data)?)),
        #[cfg(feature = "heic")]
        ImageFormat::HEIC => |data, opts| {
            Ok(Box::new(codecs::heic::HeifDecoder::new_with_options(
                data, opts,
            )))
        },
        #[cfg(feature = "jpeg_2000")]
        ImageFormat::JPEG_2000 => |data, opts| {
            Ok(Box::new(
                codecs::jpeg_2000::Jpeg2000Decoder::new_with_options(data, opts),
            ))
        },
        _ => return None,
    };
    Some(factory)
}

#[cfg(all(test, feature = "std"))]
mod before_headers_tests {
    use zune_core::bytestream::ZCursor;

    use super::ImageFormat;

    /// `dimensions` and `out_colorspace` can be called before `read_headers`, as zune-wasm
    /// does to check size limits: they answer `None` and `Unknown` rather than panic
    #[test]
    fn dimensions_and_colorspace_before_headers() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let files = [
            "test-images/jpeg/2029.jpg",
            "test-images/png/chess.indexed1w.png",
            "test-images/gif/anim_pan_200x120_30f.gif",
            "test-images/bmp/david.bmp",
            "test-images/hdr/memorial.hdr",
            "test-images/psd/grayscale_image.psd",
            "test-images/qoi/dice.qoi",
            "test-images/tga/gray.tga",
            "test-images/tiff/bilevel_g3.tif",
            "test-images/webp/anim_5f.webp",
            "crates/zune-heic/fuzz-samples/sample-heif-square-800.heif",
        ];
        for file in files {
            let bytes = std::fs::read(root.join(file)).unwrap();
            let Some((format, _)) = ImageFormat::guess_format(ZCursor::new(&bytes[..])) else {
                panic!("{file}: format not recognised");
            };
            if !format.has_decoder() {
                continue;
            }
            let mut decoder = format.decoder(ZCursor::new(&bytes[..])).unwrap();
            let early = decoder.dimensions();
            let _ = decoder.out_colorspace();
            let image = decoder.decode().unwrap_or_else(|e| panic!("{file}: {e:?}"));
            if let Some(dims) = early {
                assert_eq!(dims, image.dimensions(), "{file}");
            }
        }
    }
}
