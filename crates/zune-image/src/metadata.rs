/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Image metadata
//!
//! This module provides the ability to store image metadata and transfer it
//! from one image to another

use crate::prelude::*;
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::{ColorCharacteristics, ColorPrimaries, ColorSpace};

use crate::codecs::ImageFormat;

mod exif;

/// Contains information about whether the image
/// is pre multiplied with it's alpha
/// or it's not
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum AlphaState {
    /// The color channels have been multiplied by alpha
    PreMultiplied,
    /// The color channels are independent of alpha (straight alpha), as most
    /// formats store them
    NonPreMultiplied,
}

/// The gain map of an Ultra HDR image.
///
/// Work in progress: nothing fills this in yet, so it is hidden from the docs
/// until gain map support lands.
#[doc(hidden)]
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct GainMapImage {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) pixels: Vec<u8>,
}
/// Image metadata
///
/// Each image type has this information present
/// The decoder usually sets this up while the encoder
/// can get these details from the user/image struct
#[derive(Clone, Debug)]
pub struct ImageMetadata {
    // REMEMBER: If you add a field here add it's serialization
    // to src/serde
    /// The transfer function/gamma curve (from cICP or sRGB chunks)
    pub(crate) color_trc: Option<ColorCharacteristics>,
    pub(crate) default_gamma: Option<f32>,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) colorspace: ColorSpace,
    pub(crate) depth: BitDepth,
    pub(crate) format: Option<ImageFormat>,
    pub(crate) alpha: AlphaState,
    #[cfg(feature = "metadata")]
    pub(crate) exif: Option<Vec<::exif::Field>>,
    pub(crate) icc_chunk: Option<Vec<u8>>,
    /// whether or not the image is in linear colorspace or gamma encoded
    pub(crate) is_linear: bool,
    /// The explicit xy coordinates of the colors (from cHRM)
    #[cfg_attr(not(feature = "jpeg-xl"), allow(dead_code))]
    pub(crate) color_primaries: Option<ColorPrimaries>,
    /// The target color space standard (from cICP color_primaries field, e.g., 9 for Rec2020)
    #[cfg_attr(not(feature = "jpeg-xl"), allow(dead_code))]
    pub(crate) color_standard: Option<u8>,
    /// Maximum Content Light Level in nits (from cLLI chunk). Read by the
    /// upcoming gain map support, not used yet
    #[allow(dead_code)]
    pub(crate) max_cll: Option<u32>,
    /// Gain map image, see [`GainMapImage`]. Not filled in yet
    #[allow(dead_code)]
    pub(crate) gain_map_image: Option<GainMapImage>,
    /// How many times an animation plays, 0 for forever
    pub(crate) loop_count: Option<u32>,
    /// Bits a sample had in the file
    pub(crate) source_bits: Option<u8>,
}

impl Default for ImageMetadata {
    fn default() -> Self {
        ImageMetadata {
            color_trc: None,
            default_gamma: None,
            width: 0,
            height: 0,
            colorspace: ColorSpace::Unknown,
            depth: BitDepth::default(),
            format: None,
            alpha: AlphaState::NonPreMultiplied,
            #[cfg(feature = "metadata")]
            exif: None,
            icc_chunk: None,
            is_linear: false,
            color_primaries: None,
            color_standard: None,
            max_cll: None,
            gain_map_image: None,
            loop_count: None,
            source_bits: None,
        }
    }
}

impl ImageMetadata {
    /// How many times an animation plays, 0 meaning forever, if the image is
    /// animated and its format records it (APNG does).
    ///
    /// Encoders of animated formats write it; when it is `None` they loop
    /// forever.
    pub const fn loop_count(&self) -> Option<u32> {
        self.loop_count
    }

    /// Set how many times an animation plays, 0 meaning forever. See
    /// [`loop_count`](Self::loop_count).
    pub fn set_loop_count(&mut self, loop_count: Option<u32>) {
        self.loop_count = loop_count;
    }

    /// How many bits the samples had in the file the image was read from, such
    /// as 10 or 12. `None` if they were floats or the decoder doesn't know.
    ///
    /// Samples always use the full range of [`depth`](Self::depth), whatever
    /// this is, and operations don't change it. It is a hint for choosing the
    /// precision to save an image with.
    pub const fn source_bits(&self) -> Option<u8> {
        self.source_bits
    }

    /// Set how many bits the samples had. See
    /// [`source_bits`](Self::source_bits).
    pub fn set_source_bits(&mut self, source_bits: Option<u8>) {
        self.source_bits = source_bits;
    }

    /// Return the exif metadata of an image or none if it
    /// doesn't exist
    ///
    ///
    #[cfg(feature = "metadata")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "metadata")))]
    pub const fn exif(&self) -> Option<&Vec<::exif::Field>> {
        self.exif.as_ref()
    }

    /// Return a mutable reference to the exif metadata of an image or none if it
    /// doesn't exist
    ///
    #[cfg(feature = "metadata")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "metadata")))]
    pub fn exif_mut(&mut self) -> Option<&mut Vec<::exif::Field>> {
        self.exif.as_mut()
    }

    /// The EXIF fields as text: tag name and value, with its unit, such as
    /// `("ExposureTime", "1/200 s")`. Fields of the embedded thumbnail are left out.
    ///
    /// Empty if there is no EXIF data.
    #[cfg(feature = "metadata")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "metadata")))]
    pub fn exif_strings(&self) -> Vec<(String, String)> {
        self.exif
            .iter()
            .flatten()
            .filter(|field| field.ifd_num == ::exif::In::PRIMARY)
            .map(|field| {
                let mut value = field.display_value().with_unit(field).to_string();
                // a lone string is displayed in quotes
                if let ::exif::Value::Ascii(strings) = &field.value {
                    if strings.len() == 1 && value.starts_with('"') {
                        value = String::from_utf8_lossy(&strings[0]).into_owned();
                    }
                }
                (field.tag.to_string(), value)
            })
            .collect()
    }

    /// The EXIF orientation, 1 to 8, if there is one. 1 is upright; `AutoOrient` in
    /// zune-imageprocs applies the others.
    #[cfg(feature = "metadata")]
    #[cfg_attr(feature = "docs", doc(cfg(feature = "metadata")))]
    pub fn orientation(&self) -> Option<u8> {
        self.exif
            .as_ref()?
            .iter()
            .find(|field| {
                field.tag == ::exif::Tag::Orientation && field.ifd_num == ::exif::In::PRIMARY
            })
            .and_then(|field| field.value.get_uint(0))
            .and_then(|value| u8::try_from(value).ok())
            .filter(|value| (1..=8).contains(value))
    }
    /// Get image dimensions as a tuple of width and height
    ///  
    /// # Example
    ///
    /// ```rust
    ///use zune_image::metadata::ImageMetadata;
    /// let meta = ImageMetadata::default();
    /// // default dimensions are usually zero
    /// assert_eq!(meta.dimensions(),(0,0));
    /// ```
    pub const fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }
    /// Set image dimensions
    ///
    /// # Example
    /// ```
    /// use zune_image::metadata::ImageMetadata;
    /// let mut meta = ImageMetadata::default();
    /// // set image dimensions
    /// meta.set_dimensions(23,24);
    /// // get image dimensions
    /// assert_eq!(meta.dimensions(),(23,24));
    /// ```
    pub fn set_dimensions(&mut self, width: usize, height: usize) {
        self.width = width;
        self.height = height;
    }
    /// Get an image's colorspace
    ///
    /// The default colorspace is usually [`ColorSpace::Unknown`]
    /// which represents an uninitialized image
    pub const fn colorspace(&self) -> ColorSpace {
        self.colorspace
    }
    /// Set the image's colorspace
    pub fn set_colorspace(&mut self, colorspace: ColorSpace) {
        self.colorspace = colorspace;
    }
    /// Get color transfer characteristics
    ///
    /// Color transfer characteristics tell us more about how
    /// the colorspace values are represented
    /// whether they are linear or gamma encoded
    pub const fn color_trc(&self) -> Option<ColorCharacteristics> {
        self.color_trc
    }
    /// Set color transfer characteristics for this image
    pub fn set_color_trc(&mut self, trc: ColorCharacteristics) {
        self.color_trc = Some(trc);
    }
    /// Get the image bit depth
    ///
    /// Default value is [`BitDepth::Unknown`]
    /// which indicates that the bit-depth is currently unknown for a
    /// particular image
    pub const fn depth(&self) -> BitDepth {
        self.depth
    }
    /// Set the image bit depth
    pub (crate) fn set_depth(&mut self, depth: BitDepth) {
        self.depth = depth;
    }
    /// Set the default gamma for this image
    ///
    /// This is gamma that will be used to convert this image
    /// from gamma colorspace to linear colorspace and back.
    ///
    /// Do not set this in between operations, and do not set
    /// this if you do not know what you are doing.
    ///
    /// The library will set this automatically for supported decoders
    /// (those which specify gamma during transfer)
    ///
    /// # Arguments
    /// - gamma : The new gamma value
    pub fn set_default_gamma(&mut self, gamma: f32) {
        self.default_gamma = Some(gamma);
    }

    /// Get the image for which this metadata was fetched from
    ///
    /// May be None if the caller didn't set a format
    pub const fn image_format(&self) -> Option<ImageFormat> {
        self.format
    }

    /// Whether the color channels are premultiplied by alpha
    pub const fn alpha(&self) -> AlphaState {
        self.alpha
    }
    /// Whether [`alpha`](Self::alpha) is [`AlphaState::PreMultiplied`]
    pub fn is_premultiplied_alpha(&self) -> bool {
        self.alpha.eq(&AlphaState::PreMultiplied)
    }

    /// Record whether the color channels are premultiplied by alpha. This only
    /// changes the metadata; to convert the pixels, use the `PremultiplyAlpha`
    /// operation in zune-imageprocs
    pub fn set_alpha(&mut self, alpha_state: AlphaState) {
        self.alpha = alpha_state;
    }

    /// Set the ICC profile, as raw bytes. Encoders that support ICC profiles write
    /// it; the pixels are not converted
    pub fn set_icc_chunk(&mut self, icc_chunk: Vec<u8>) {
        self.icc_chunk = Some(icc_chunk);
    }
    /// Return the icc chunk of the image
    pub fn icc_chunk(&self) -> Option<&Vec<u8>> {
        self.icc_chunk.as_ref()
    }
    /// Remove the icc chunk from the image, returning it if there was one
    pub fn remove_icc_chunk(&mut self) -> Option<Vec<u8>> {
        self.icc_chunk.take()
    }

    /// Return whether the image is in linear colorspace or not
    ///
    /// if `true` -> Image in linear colorspace
    /// if `false` -> Image in gamma colorspace
    pub fn is_linear(&self) -> bool {
        self.is_linear
    }

    /// Set whether the image is in linear colorspace or not
    ///
    /// if `true` -> Image in linear colorspace
    /// if `false` -> Image in gamma colorspace
    pub fn set_linear(&mut self, linear: bool) {
        self.is_linear = linear;
    }
}
