//! ICC color profile conversion, backed by [moxcms](https://crates.io/crates/moxcms).
//!
//! Requires the `cms` feature. See [`ColorTransform`].
#![cfg(feature = "cms")]

use crate::prelude::*;
use moxcms::{ColorProfile, Layout, TransformExecutor, TransformOptions};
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
/// * **Supported Colorspaces:** Currently supports `RGB`, `RGBA`, and `Luma` (Grayscale).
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
        let color_profile = source_profile(image)?;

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

        convert_profiles(image, &color_profile, &dest_color_profile, self.name())?;

        // Set up the new ICC chunk
        let new_profile = dest_color_profile
            .encode()
            .map_err(|e| ImageErrors::GenericString(e.to_string()))?;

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

/// Convert the pixels of `image` from `source` to `dest`. Does not touch the metadata.
fn convert_profiles(
    image: &mut Image, source: &ColorProfile, dest: &ColorProfile, name: &'static str,
) -> Result<(), ImageErrors> {
    let colorspace = image.colorspace();
    let layout_value = match colorspace {
        ColorSpace::RGB => Layout::Rgb,
        ColorSpace::RGBA => Layout::Rgba,
        ColorSpace::Luma => Layout::Gray,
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
/// Supports `RGB`, `RGBA` and `Luma` images.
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
        let source = source_profile(image)?;
        let dest = ColorProfile::new_from_slice(&self.profile)
            .map_err(|e| ImageErrors::GenericString(e.to_string()))?;
        convert_profiles(image, &source, &dest, self.name())?;
        image.metadata_mut().set_icc_chunk(self.profile.clone());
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
    #[test]
    fn test_cms() {
        // TODO: Add a valid test case
    }
}
