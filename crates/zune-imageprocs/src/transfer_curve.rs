//! Transfer functions (sRGB, Rec. 709, PQ, HLG, …) and conversion between
//! gamma-encoded and linear-light pixels.
//!
//! See [`TransferCurve`] and [`TransferFunction`].
use crate::prelude::*;
pub(crate) mod curve;
mod trc;

use curve::Curve;

pub use trc::TransferFunction;
use zune_core::bit_depth::BitType;
use zune_core::log::warn;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;


/// Direction of a [`TransferCurve`] conversion.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ConversionType {
    /// Decode gamma-encoded samples to linear light
    GammaToLinear,
    /// Encode linear-light samples with the transfer function
    LinearToGamma,
}
/// Applies a color space transfer curve (gamma correction/linearization) to an image.
///
/// Images are typically stored in a gamma-compressed color space (like sRGB) to save
/// bandwidth and match human perception. However, mathematical image processing
/// (like blurs, resizing, and convolutions) should ideally happen in a **linear** /// color space to prevent visual artifacts and dark fringing.
///
/// This filter converts an image between linear and gamma-encoded states using
/// standard transfer functions.
///
/// # Metadata Safety
///
/// This operation checks the image's metadata (`is_linear()`) before executing.
/// If you attempt to linearize an image that is already linear (or gamma-compress
/// an image that is already compressed), it will safely log a warning and act as a no-op.
///
/// # Precision
///
/// Each conversion is correctly rounded, but the result is stored at the image's own
/// depth. Linear light needs far more precision in the dark tones than gamma-encoded
/// values, so on integer images a gamma → linear → gamma round trip is lossy. Measured
/// worst cases, in 8-bit levels:
///
/// | Transfer function | 8-bit | 16-bit |
/// |---|---|---|
/// | sRGB | 6 | 0.02 |
/// | HLG | 19 | 0.12 |
/// | PQ | 90 | 14 |
///
/// For work in linear light, convert to `f32` first, which round-trips every u8 and
/// u16 value. On large `f32` images the curve is evaluated through a table (see the
/// `curve` module), within `1e-6` of the exact function:
///
/// ```rust
/// use zune_core::bit_depth::BitDepth;
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::errors::ImageErrors;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::transfer_curve::{ConversionType, TransferCurve, TransferFunction};
///
/// let mut img = Image::fill(20_u8, ColorSpace::RGB, 16, 16);
/// img.convert_depth(BitDepth::Float32)?;
/// TransferCurve::new(TransferFunction::Srgb, ConversionType::GammaToLinear).execute(&mut img)?;
/// // ... linear-light processing ...
/// TransferCurve::new(TransferFunction::Srgb, ConversionType::LinearToGamma).execute(&mut img)?;
/// img.convert_depth(BitDepth::Eight)?;
/// assert_eq!(img.flatten_to_u8()[0][0], 20);
/// # Ok::<(), ImageErrors>(())
/// ```
///
/// # Example
///
/// ```rust
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::transfer_curve::{TransferCurve, ConversionType, TransferFunction};
/// use zune_image::errors::ImageErrors;
///
/// // Create an sRGB (gamma-encoded) image
/// let mut img = Image::fill(128_u8, ColorSpace::RGB, 100, 100);
/// img.metadata_mut().set_linear(false); // Ensure metadata knows it is gamma-encoded
///
/// // Convert it to Linear space before processing
/// let linearize = TransferCurve::new(TransferFunction::Srgb, ConversionType::GammaToLinear);
/// linearize.execute(&mut img)?;
///
/// assert!(img.metadata().is_linear());
/// # Ok::<(), ImageErrors>(())
/// ```
pub struct TransferCurve {
    transfer_function: TransferFunction,
    conversion_type: ConversionType,
}
impl TransferCurve {
    /// Create a conversion using `transfer_function` in the given direction.
    #[must_use]
    pub fn new(transfer_function: TransferFunction, conversion_type: ConversionType) -> Self {
        Self {
            transfer_function,
            conversion_type,
        }
    }
}
impl OperationsTrait for TransferCurve {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // re-encodes the whole image (and its metadata) between gamma and linear light
        zune_image::traits::ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "ImageTransfer"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        match self.conversion_type {
            ConversionType::GammaToLinear => {
                if image.metadata().is_linear() {
                    warn!("Image is already in linear colorspace, no operation will occur");
                    return Ok(());
                }
            }
            ConversionType::LinearToGamma => {
                if !image.metadata().is_linear() {
                    warn!("Image transfer characteristics are in gamma,no operation will occur");
                    return Ok(());
                }
            }
        }
        let depth = image.depth();
        match depth.bit_type() {
            BitType::U8 => {
                let lut_table = match self.conversion_type {
                    ConversionType::GammaToLinear => {
                        build_8_bit_gamma_to_linear_lut_table(self.transfer_function)
                    }
                    ConversionType::LinearToGamma => {
                        build_8_bit_linear_to_gamma_lut_table(self.transfer_function)
                    }
                };
                image.par_process_regions::<u8, _>(true, |region| {
                    for channel in region.channels.iter_mut() {
                        for x in channel.iter_mut() {
                            *x = lut_table[*x as usize];
                        }
                    }
                })?;
            }
            BitType::U16 => {
                let lut_table = match self.conversion_type {
                    ConversionType::GammaToLinear => {
                        build_sixteen_bit_gamma_to_linear_lut_table(self.transfer_function)
                    }
                    ConversionType::LinearToGamma => {
                        build_sixteen_bit_linear_to_gamma_lut_table(self.transfer_function)
                    }
                };
                image.par_process_regions::<u16, _>(true, |region| {
                    for channel in region.channels.iter_mut() {
                        for x in channel.iter_mut() {
                            *x = lut_table[*x as usize];
                        }
                    }
                })?;
            }

            BitType::F32 => {
                // through a table of the curve when there are enough samples to
                // pay for building it, see `curve`
                let (w, h) = image.dimensions();
                let samples = w * h * image.colorspace().num_components() * image.frames_ref().len();
                let curve = Curve::new(self.transfer_function, self.conversion_type, samples);
                image.par_process_regions::<f32, _>(true, |region| {
                    for channel in region.channels.iter_mut() {
                        for x in channel.iter_mut() {
                            *x = curve.eval(*x);
                        }
                    }
                })?;
            }
            d => return Err(ImageErrors::ImageOperationNotImplemented(self.name(), d)),
        }

        match self.conversion_type {
            ConversionType::GammaToLinear => image.metadata_mut().set_linear(true),
            ConversionType::LinearToGamma => image.metadata_mut().set_linear(false),
        }

        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}
/// An 8-bit lookup table that decodes gamma-encoded values to linear light.
#[must_use]
fn build_8_bit_gamma_to_linear_lut_table(transfer_function: TransferFunction) -> [u8; 256] {
    let mut lut_table = [0u8; 256];
    for (i, item) in lut_table.iter_mut().enumerate() {
        *item = (transfer_function.linearize(i as f32 * (1. / 255.0)) * 255.).min(255.).round() as u8;
    }
    lut_table
}

/// An 8-bit lookup table that encodes linear-light values with the transfer function.
#[must_use]
fn build_8_bit_linear_to_gamma_lut_table(transfer_function: TransferFunction) -> [u8; 256] {
    let mut lut_table = [0u8; 256];
    for (i, item) in lut_table.iter_mut().enumerate() {
        *item = (transfer_function.gamma(i as f32 * (1. / 255.0)) * 255.).min(255.).round() as u8;
    }
    lut_table
}

fn build_sixteen_bit_gamma_to_linear_lut_table(transfer_function: TransferFunction) -> Vec<u16> {
    let max_colors = (1 << 16) - 1;
    let mut lut_table = vec![0u16; max_colors + 1];
    for (i, item) in lut_table.iter_mut().enumerate() {
        *item = (transfer_function.linearize(i as f32 * (1. / max_colors as f32))
            * max_colors as f32)
            .min(max_colors as f32).round() as u16;
    }
    lut_table
}
fn build_sixteen_bit_linear_to_gamma_lut_table(transfer_function: TransferFunction) -> Vec<u16> {
    let max_colors = (1 << 16) - 1;
    let mut lut_table = vec![0u16; max_colors + 1];
    for (i, item) in lut_table.iter_mut().enumerate() {
        *item = (transfer_function.gamma(i as f32 * (1. / max_colors as f32)) * max_colors as f32)
            .min(max_colors as f32).round() as u16;
    }
    lut_table
}
