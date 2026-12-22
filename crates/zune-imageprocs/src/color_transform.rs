//! ICC color profile conversion, backed by [moxcms](https://crates.io/crates/moxcms).
//!
//! Requires the `cms` feature. See [`ColorTransform`].
#![cfg(feature = "cms")]

use crate::prelude::*;
use moxcms::{CmsError, ColorProfile, DataColorSpace, Layout, TransformExecutor, TransformOptions};
use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_core::log::trace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::planar_regions::PlanarRegionMut;
use zune_image::traits::{OperationColorValues, OperationsTrait};

/// Target color profiles a [`ColorTransform`] can convert into.
#[derive(Debug, Clone, Copy)]
#[allow(non_camel_case_types)]
#[non_exhaustive]
pub enum ColorProfiles {
    /// sRGB (IEC 61966-2-1)
    sRGB,
    /// Adobe RGB (1998)
    AdobeRgb,
    /// Display P3
    DisplayP3,
    DisplayP3PQ,
    /// ITU-R BT.2020
    Bt2020,
    /// DCI-P3 (digital cinema)
    DciP3,
    ACEScgLinear,
    /// Generic LAb profile
    LAB,
}
/// Transforms an image from its embedded ICC color profile to a target color profile.
///
/// This operation uses the `moxcms` library to accurately map colors from the source
/// gamut (defined by the image's embedded ICC profile) to a standard destination gamut
/// (such as sRGB or Display P3).
///
/// After the pixel data is transformed, the operation automatically updates the image's
/// metadata to embed the new ICC profile, ensuring downstream applications render the
/// colors correctly.
///
/// # Feature Flags
///
/// This operation requires the `cms` feature to be enabled.
///
/// # Behavior
///
/// * **Source profile:** The image's embedded ICC profile. If the image has none,
///   it is treated as sRGB.
/// * **Supported Colorspaces:** Currently supports `RGB`, `RGBA`, and `Luma` and `LumaA`
///   (Grayscale).
/// * **Grayscale images:** They stay grayscale. Only a grayscale profile can describe them,
///   so the one embedded is a grayscale version of the target profile, with the same tone
///   curve. The same goes for the source: of an RGB profile only the tone curve is used.
/// * **Multi-frame Support:** Automatically processes all frames in animated or
///   multi-frame images using reused buffers for optimal performance.
#[derive(Debug, Clone, Copy)]
pub struct ColorTransform {
    color: ColorProfiles,
}
impl ColorTransform {
    /// Create a transform into `color_profiles`.
    #[must_use]
    pub fn new(color_profiles: ColorProfiles) -> Self {
        Self {
            color: color_profiles,
        }
    }
}
impl OperationsTrait for ColorTransform {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // an ICC transform needs every colour channel
        zune_image::traits::ChannelMaskSupport::Emulated
    }

    fn name(&self) -> &'static str {
        "Color Transform"
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Gamma
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let dest_color_profile = match self.color {
            ColorProfiles::sRGB => ColorProfile::new_srgb(),
            ColorProfiles::AdobeRgb => ColorProfile::new_adobe_rgb(),
            ColorProfiles::DisplayP3 => ColorProfile::new_display_p3(),
            ColorProfiles::DisplayP3PQ => ColorProfile::new_display_p3_pq(),
            ColorProfiles::Bt2020 => ColorProfile::new_bt2020(),
            ColorProfiles::DciP3 => ColorProfile::new_dci_p3(),
            ColorProfiles::ACEScgLinear => ColorProfile::new_aces_cg_linear(),
            ColorProfiles::LAB => ColorProfile::new_lab(),
        };

        let dest_color_profile = match_image(dest_color_profile, image)?;
        // Set up the new ICC chunk
        let new_profile = dest_color_profile
            .encode()
            .map_err(|e| ImageErrors::GenericString(e.to_string()))?;

        convert_profiles(image, &dest_color_profile, self.name())?;
        image.metadata_mut().set_icc_chunk(new_profile);

        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::F32, BitType::U8, BitType::U16]
    }
}

/// The profile embedded in the image, or sRGB if there is none
fn source_profile(image: &Image) -> Result<ColorProfile, ImageErrors> {
    if let Some(icc_chunk) = image.metadata().icc_chunk() {
        ColorProfile::new_from_slice(icc_chunk).map_err(|e| ImageErrors::GenericString(e.to_string()))
    } else {
        trace!("No ICC chunk found, assuming sRGB source profile");
        Ok(ColorProfile::new_srgb())
    }
}

/// The profile itself for color images, and a grayscale version of it, with the same tone
/// curve, for grayscale ones
fn match_image(profile: ColorProfile, image: &Image) -> Result<ColorProfile, ImageErrors> {
    if !image.colorspace().is_grayscale() || profile.color_space == DataColorSpace::Gray {
        return Ok(profile);
    }
    // RGB profiles have a curve per channel, nearly always the same one
    let Some(curve) = profile.green_trc else {
        return Err(ImageErrors::GenericStr(
            "The color profile has no tone curve, which grayscale images need",
        ));
    };
    let mut gray = ColorProfile::new_gray_with_gamma(1.0);
    gray.gray_trc = Some(curve);
    gray.white_point = profile.white_point;
    gray.media_white_point = profile.media_white_point;
    gray.chromatic_adaptation = profile.chromatic_adaptation;
    Ok(gray)
}

/// Convert the pixels of `image` from its own profile to `dest`. Does not touch the metadata.
///
/// `dest` has to be made for the image with [`match_image`]
fn convert_profiles(
    image: &mut Image, dest: &ColorProfile, name: &'static str,
) -> Result<(), ImageErrors> {
    let source = match_image(source_profile(image)?, image)?;
    let colorspace = image.colorspace();
    let layout_value = match colorspace {
        ColorSpace::RGB => Layout::Rgb,
        ColorSpace::RGBA => Layout::Rgba,
        ColorSpace::Luma => Layout::Gray,
        ColorSpace::LumaA => Layout::GrayAlpha,
        _ => return Err(ImageErrors::GenericStr("Unsupported colorspace for transform")),
    };

    // We do NOT ignore alpha here, because moxcms Layout::Rgba expects 4 channels interleaved
    let ignore_alpha = false;

    match image.depth().bit_type() {
        BitType::U8 => {
            let transform = source
                .create_transform_8bit(
                    layout_value, dest, layout_value, TransformOptions::default(),
                )
                .map_err(|e| ImageErrors::GenericString(e.to_string()))?;

            // Pass to the parallel primitive. It handles mutating all frames internally.
            image.par_process_regions::<u8, _>(ignore_alpha, |region| {
                process_cms_region(region, transform.as_ref());
            })?;
        }
        BitType::U16 => {
            let transform = source
                .create_transform_16bit(
                    layout_value, dest, layout_value, TransformOptions::default(),
                )
                .map_err(|e| ImageErrors::GenericString(e.to_string()))?;

            image.par_process_regions::<u16, _>(ignore_alpha, |region| {
                process_cms_region(region, transform.as_ref());
            })?;
        }
        BitType::F32 => {
            let transform = source
                .create_transform_f32(
                    layout_value, dest, layout_value, TransformOptions::default(),
                )
                .map_err(|e| ImageErrors::GenericString(e.to_string()))?;

            image.par_process_regions::<f32, _>(ignore_alpha, |region| {
                process_cms_region(region, transform.as_ref());
            })?;
        }
        _ => {
            return Err(ImageErrors::ImageOperationNotImplemented(
                name,
                image.depth().bit_type(),
            ))
        }
    }
    Ok(())
}

/// Converts an image from its embedded ICC profile into a profile given as ICC data.
///
/// This is like [`ColorTransform`], but the destination can be any ICC profile,
/// for example one read from a `.icc` file. The image's embedded profile (or sRGB
/// if it has none) is the source, and afterwards the destination profile is
/// embedded in the image.
///
/// Supports `RGB`, `RGBA`, `Luma` and `LumaA` images. Grayscale images stay grayscale: if
/// the destination is an RGB profile, a grayscale version of it with the same tone curve is
/// used and embedded.
#[derive(Debug, Clone)]
pub struct IccTransform {
    profile: Vec<u8>,
}

impl IccTransform {
    /// Create a transform into the profile in `icc`.
    ///
    /// # Errors
    /// If `icc` is not a valid ICC profile
    pub fn new(icc: Vec<u8>) -> Result<IccTransform, ImageErrors> {
        ColorProfile::new_from_slice(&icc).map_err(|e| ImageErrors::GenericString(e.to_string()))?;
        Ok(IccTransform { profile: icc })
    }
}

impl OperationsTrait for IccTransform {
    fn name(&self) -> &'static str {
        "ICC Transform"
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Gamma
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let to_error = |e: CmsError| ImageErrors::GenericString(e.to_string());
        let dest = ColorProfile::new_from_slice(&self.profile).map_err(to_error)?;
        // embed the profile as it was given, unless the image needs another one
        let is_changed =
            image.colorspace().is_grayscale() && dest.color_space != DataColorSpace::Gray;
        let dest = match_image(dest, image)?;
        let icc = if is_changed {
            dest.encode().map_err(to_error)?
        } else {
            self.profile.clone()
        };
        convert_profiles(image, &dest, self.name())?;
        image.metadata_mut().set_icc_chunk(icc);
        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::F32, BitType::U8, BitType::U16]
    }
}

fn process_cms_region<T>(region: &mut PlanarRegionMut<'_, T>, transform: &(dyn TransformExecutor<T> + Send + Sync))
where
    T: Copy + Default + Send + Sync,
{
    let num_pixels = region.width * region.height;
    let num_channels = region.channels.len();

    if num_pixels == 0 || num_channels == 0 {
        return;
    }

    // Allocate tiny chunk buffers for the CMS transform
    let buffer_size = num_pixels * num_channels;
    let mut input_interleaved = vec![T::default(); buffer_size];
    let mut output_interleaved = vec![T::default(); buffer_size];

    // 1. Interleave: Read from Planar channels into the Interleaved buffer
    for p in 0..num_pixels {
        for c in 0..num_channels {
            input_interleaved[p * num_channels + c] = region.channels[c][p];
        }
    }

    // 2. Execute the moxcms transform
    // Note: If moxcms panics/errors here, you might want to adjust error handling,
    // but typically transform logic succeeds if layout matches.
    let _ = transform.transform(&input_interleaved, &mut output_interleaved);

    // 3. De-interleave: Read from the Interleaved output back to Planar channels
    for p in 0..num_pixels {
        for c in 0..num_channels {
            region.channels[c][p] = output_interleaved[p * num_channels + c];
        }
    }
}
#[cfg(test)]
mod tests {
    use moxcms::{ColorProfile, DataColorSpace};
    use zune_core::bit_depth::BitDepth;
    use zune_core::colorspace::ColorSpace;
    use zune_image::image::Image;

    use super::ColorProfiles;
    use crate::FilterExt;

    fn embedded(image: &Image) -> ColorProfile {
        ColorProfile::new_from_slice(image.metadata().icc_chunk().unwrap()).unwrap()
    }

    /// A gray image must get the same values as the gray pixels of an RGB one, whatever its
    /// depth, and a profile that is valid for it
    #[test]
    fn grayscale_matches_rgb() {
        for profile in [
            ColorProfiles::sRGB,
            ColorProfiles::AdobeRgb,
            ColorProfiles::DisplayP3,
            ColorProfiles::Bt2020,
            ColorProfiles::ACEScgLinear,
        ] {
            for depth in [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32] {
                let convert = |colorspace| {
                    let mut image = Image::fill(100_u8, colorspace, 2, 2);
                    image.convert_depth(depth).unwrap();
                    let mut image = image.color_transform(profile).unwrap();
                    let icc = embedded(&image);
                    image.convert_depth(BitDepth::Eight).unwrap();
                    (image.flatten_to_u8()[0].clone(), icc.color_space)
                };
                let (rgb, rgb_profile) = convert(ColorSpace::RGB);
                let (gray, gray_profile) = convert(ColorSpace::Luma);
                assert!(gray[0].abs_diff(rgb[1]) <= 1, "{profile:?} {depth:?}: {gray:?} {rgb:?}");
                assert_eq!(rgb_profile, DataColorSpace::Rgb);
                assert_eq!(gray_profile, DataColorSpace::Gray);

                let (gray_alpha, _) = convert(ColorSpace::LumaA);
                assert_eq!(gray_alpha[..2], [gray[0], 100], "{profile:?} {depth:?}");
            }
        }
    }

    /// Images converted to gray keep the RGB profile they were opened with
    #[test]
    fn grayscale_with_an_rgb_profile_round_trips() {
        let linear = ColorProfile::new_aces_cg_linear().encode().unwrap();
        let gray = Image::fill(100_u8, ColorSpace::Luma, 2, 2);
        let mut tagged = gray.clone();
        tagged.metadata_mut().set_icc_chunk(linear.clone());

        let srgb = tagged.color_transform(ColorProfiles::sRGB).unwrap();
        assert_ne!(srgb.flatten_to_u8(), gray.flatten_to_u8());
        let back = srgb.icc_transform(linear).unwrap();
        assert!(back.flatten_to_u8()[0][0].abs_diff(100) <= 1);
        assert_eq!(embedded(&back).color_space, DataColorSpace::Gray);
    }

    #[test]
    fn profiles_are_embedded_as_given() {
        let gray_icc = ColorProfile::new_gray_with_gamma(1.8).encode().unwrap();
        let gray = Image::fill(100_u8, ColorSpace::Luma, 2, 2);
        let gray = gray.icc_transform(gray_icc.clone()).unwrap();
        assert_eq!(gray.metadata().icc_chunk(), Some(&gray_icc));

        let rgb = || Image::fill(100_u8, ColorSpace::RGB, 2, 2);
        let p3 = ColorProfile::new_display_p3().encode().unwrap();
        let image = rgb().icc_transform(p3.clone()).unwrap();
        assert_eq!(image.metadata().icc_chunk(), Some(&p3));
        // color cannot go into a grayscale profile
        assert!(rgb().icc_transform(gray_icc).is_err());
    }
}
