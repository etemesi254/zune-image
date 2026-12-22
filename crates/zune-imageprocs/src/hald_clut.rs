//! Recolor an image with a Hald color lookup table (CLUT).
//!
//! See [`HaldClut`].
use crate::macro_utils::for_depth;
use crate::prelude::*;
use crate::traits::NumOps;
use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_image::channel_mask::ChannelMask;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::planar_regions::PlanarRegionMut;
use zune_image::traits::{OperationColorValues, OperationsTrait};

/// Apply a Hald color lookup table (CLUT) to an image.
///
/// This is a multi-image operation: run it with
/// [`execute_multiple`](OperationsTrait::execute_multiple). The top image of the stack
/// is the Hald CLUT and is consumed; the image below it is recolored in place.
/// The CLUT must be square with a side that is a perfect cube (e.g. `512×512` for a
/// level-8 CLUT); its depth and colorspace may differ from those of the image.
///
/// Images in other colorspaces than RGB are converted to it for the lookup, and back
/// afterwards. The exception is grayscale, which would lose the colors of the CLUT:
/// `Luma` images become `RGB`, and `LumaA` ones `RGBA`. With a channel mask that leaves
/// out some of the color channels they stay gray, as there are no such channels to keep.
pub struct HaldClut;

impl Default for HaldClut {
    fn default() -> Self {
        Self::new()
    }
}

impl HaldClut {
    /// Create a new Hald CLUT operation.
    #[must_use]
    pub fn new() -> Self {
        HaldClut
    }
}

impl OperationsTrait for HaldClut {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // the lookup needs all three colour channels
        zune_image::traits::ChannelMaskSupport::Emulated
    }

    fn name(&self) -> &'static str {
        "Hald-CLUT"
    }

    fn execute_impl(&self, _image: &mut Image) -> Result<(), ImageErrors> {
        Err(ImageErrors::GenericStr(
            "Hald-CLUT requires multiple images; call via execute_multiple",
        ))
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Gamma
    }
    #[allow(clippy::too_many_lines)]
    fn execute_multiple(&self, images: &mut Vec<Image>) -> Result<(), ImageErrors> {
        if images.len() < 2 {
            return Err(ImageErrors::GenericStr(
                "Hald-CLUT requires at least two images",
            ));
        }

        let mut clut_img = images.pop().unwrap();
        let target_img = images.last_mut().unwrap();
        // a gray image cannot hold the colors of the CLUT
        let mask = target_img.channel_mask();
        if mask.contains(ChannelMask::RGB) {
            match target_img.colorspace() {
                ColorSpace::Luma => target_img.convert_color(ColorSpace::RGB)?,
                ColorSpace::LumaA => target_img.convert_color(ColorSpace::RGBA)?,
                _ => {}
            }
        }
        // the lookup reads all three colour channels; only the channels the
        // target's mask selects keep the result
        target_img.apply_with_channel_mask(|target_img| -> Result<(), ImageErrors> {

        // Validate CLUT dimensions
        let (clut_w, clut_h) = clut_img.dimensions();
        if clut_w != clut_h {
            return Err(ImageErrors::GenericStr(
                "Hald-CLUT image must be a perfect square",
            ));
        }
        let level = (clut_w as f32).cbrt().round() as usize;
        if level * level * level != clut_w {
            return Err(ImageErrors::GenericStr(
                "Invalid Hald-CLUT dimensions (e.g., 512x512 for level 8)",
            ));
        }

        // Handle Colorspace Conversions
        let original_cs = target_img.colorspace();
        let is_rgb_variant = matches!(
            original_cs,
            ColorSpace::RGB
                | ColorSpace::RGBA
                | ColorSpace::ARGB
                | ColorSpace::BGR
                | ColorSpace::BGRA
        );

        if !is_rgb_variant {
            target_img.convert_color(ColorSpace::RGBA)?;
        }

        let clut_depth = clut_img.depth();
        let target_depth = target_img.depth();
        let new_depth = clut_depth.bit_type().max(target_depth.bit_type());
        // both images in the deeper of the two depths; the target is converted
        // back below
        if clut_depth.bit_type() == new_depth {
            target_img.convert_depth(clut_depth)?;
        } else {
            clut_img.convert_depth(target_depth)?;
        }
        // whatever the target is, the table is read as plain RGB
        if clut_img.colorspace() != ColorSpace::RGB {
            clut_img.convert_color(ColorSpace::RGB)?;
        }

        let working_cs = target_img.colorspace();

        // Determine channel mapping to handle RGB vs BGR safely
        let is_bgr = working_cs == ColorSpace::BGR || working_cs == ColorSpace::BGRA;
        let (r_idx, g_idx, b_idx) = if is_bgr { (2, 1, 0) } else { (0, 1, 2) };

        // Extract dimensions upfront
        let target_width = target_img.width();
        let target_height = target_img.height();

        let Some(clut_frame) = clut_img.frames_ref().first() else {
            return Err(ImageErrors::GenericStr("No first frame in clut image"));
        };

        for target_frame in target_img.frames_mut().iter_mut() {
            let c_channels = clut_frame.channels_ref(ColorSpace::RGB, false);

            for_depth!(new_depth, self.name(), T => {
                let clut_r = c_channels[0].reinterpret_as::<T>()?;
                let clut_g = c_channels[1].reinterpret_as::<T>()?;
                let clut_b = c_channels[2].reinterpret_as::<T>()?;

                // Call the frame-level primitive directly!
                Image::par_process_frame_regions(
                    target_frame,
                    target_width,
                    target_height,
                    working_cs,
                    true,
                    |region| {
                        apply_hald_clut_region::<T>(
                            region, clut_r, clut_g, clut_b, r_idx, g_idx, b_idx, level, clut_w,
                        );
                    },
                )?;
            });
        }
        // convert back
        if target_img.depth() != target_depth {
            target_img.convert_depth(target_depth)?;
        }
        // Restore the original colorspace if we temporarily upgraded it
        if !is_rgb_variant {
            target_img.convert_color(original_cs)?;
        }

        Ok(())
        })
    }
}
/// Applies a Hald-CLUT mapping to target RGB channels.
///
/// Uses Trilinear Interpolation for smooth, professional-grade color mapping.
/// Applies a Hald-CLUT mapping to target RGB channels.
///
/// Uses Trilinear Interpolation for smooth, professional-grade color mapping.
#[allow(clippy::too_many_arguments)]
pub fn apply_hald_clut_region<T>(
    region: &mut PlanarRegionMut<'_, T>, clut_r: &[T], clut_g: &[T], clut_b: &[T], r_idx: usize,
    g_idx: usize, b_idx: usize, level: usize, clut_w: usize,
) where
    T: Copy + NumOps<T>,
{
    let dim = level * level;
    let max_idx = (dim - 1) as f32;
    let max_val = T::max_val().to_f32();
    let num_pixels = region.width * region.height;

    let get_clut_index = |ri: usize, gi: usize, bi: usize| -> usize {
        let p = bi * (dim * dim) + gi * dim + ri;
        let x = p % clut_w;
        let y = p / clut_w;
        y * clut_w + x
    };

    let lerp = |a: f32, b: f32, t: f32| -> f32 { a + (b - a) * t };

    // Linear pass over every pixel in this thread's specific chunk
    for i in 0..num_pixels {
        // Read the target colors
        let r_in = region.channels[r_idx][i];
        let g_in = region.channels[g_idx][i];
        let b_in = region.channels[b_idx][i];

        // 1. Normalize and scale to CLUT axis
        let rf = (r_in.to_f32() / max_val * max_idx).clamp(0.0, max_idx);
        let gf = (g_in.to_f32() / max_val * max_idx).clamp(0.0, max_idx);
        let bf = (b_in.to_f32() / max_val * max_idx).clamp(0.0, max_idx);

        let r0 = rf as usize;
        let g0 = gf as usize;
        let b0 = bf as usize;

        let r1 = (r0 + 1).min(dim - 1);
        let g1 = (g0 + 1).min(dim - 1);
        let b1 = (b0 + 1).min(dim - 1);

        let dr = rf - r0 as f32;
        let dg = gf - g0 as f32;
        let db = bf - b0 as f32;

        // 2. Sample 8 corners (Thread safely jumps around the CLUT)
        let i000 = get_clut_index(r0, g0, b0);
        let i100 = get_clut_index(r1, g0, b0);
        let i010 = get_clut_index(r0, g1, b0);
        let i110 = get_clut_index(r1, g1, b0);
        let i001 = get_clut_index(r0, g0, b1);
        let i101 = get_clut_index(r1, g0, b1);
        let i011 = get_clut_index(r0, g1, b1);
        let i111 = get_clut_index(r1, g1, b1);

        // 3. Trilinear Interpolation
        for (out_idx, clut_chan) in [(r_idx, clut_r), (g_idx, clut_g), (b_idx, clut_b)] {
            let c00 = lerp(clut_chan[i000].to_f32(), clut_chan[i100].to_f32(), dr);
            let c10 = lerp(clut_chan[i010].to_f32(), clut_chan[i110].to_f32(), dr);
            let c01 = lerp(clut_chan[i001].to_f32(), clut_chan[i101].to_f32(), dr);
            let c11 = lerp(clut_chan[i011].to_f32(), clut_chan[i111].to_f32(), dr);

            let c0 = lerp(c00, c10, dg);
            let c1 = lerp(c01, c11, dg);

            let res = lerp(c0, c1, db);

            // Write back to the target chunk safely
            region.channels[out_idx][i] = T::from_f32(res.clamp(0.0, max_val));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zune_core::bit_depth::BitDepth;
    use zune_core::colorspace::ColorSpace;
    use zune_image::image::Image;
    use zune_image::traits::OperationsTrait;

    /// Test that the operation rejects stacks with fewer than 2 images
    #[test]
    fn test_hald_clut_requires_two_images() {
        let target = Image::from_fn::<u8, _>(10, 10, ColorSpace::RGB, |_, _, px| {
            px[0] = 255;
            px[1] = 0;
            px[2] = 0;
        });

        let mut stack = vec![target];
        let op = HaldClut::new();

        let result = op.execute_multiple(&mut stack);
        assert!(
            result.is_err(),
            "Should error when only 1 image is in the stack"
        );
    }

    /// The CLUT is usually RGB, whatever the image is: alpha, gray, BGR and a
    /// different depth all give the color of a 1x1 CLUT
    #[test]
    fn test_hald_clut_mixed_colorspaces_and_depths() {
        let clut = Image::from_fn::<u8, _>(1, 1, ColorSpace::RGB, |_, _, px| {
            px[..3].copy_from_slice(&[255, 0, 51]);
        });
        for (colorspace, expected) in [
            (ColorSpace::RGB, vec![255, 0, 51]),
            (ColorSpace::RGBA, vec![255, 0, 51, 9]),
            (ColorSpace::BGR, vec![51, 0, 255]),
        ] {
            for depth in [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32] {
                for clut_depth in [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32] {
                    let mut target = Image::fill(9_u8, colorspace, 4, 4);
                    target.convert_depth(depth).unwrap();
                    let mut clut = clut.clone();
                    clut.convert_depth(clut_depth).unwrap();
                    let mut stack = vec![target, clut];
                    HaldClut::new().execute_multiple(&mut stack).unwrap();
                    assert_eq!(stack[0].depth(), depth);
                    stack[0].convert_depth(BitDepth::Eight).unwrap();
                    let pixels = &stack[0].flatten_to_u8()[0];
                    assert_eq!(pixels[..expected.len()], expected, "{colorspace:?} {depth:?}");
                }
            }
        }
    }

    /// Gray images take on the colors of the CLUT
    #[test]
    fn test_hald_clut_colors_gray_images() {
        let clut = || {
            Image::from_fn::<u8, _>(1, 1, ColorSpace::RGB, |_, _, px| {
                px[..3].copy_from_slice(&[255, 0, 51]);
            })
        };
        for (gray, color, expected) in [
            (ColorSpace::Luma, ColorSpace::RGB, vec![255, 0, 51]),
            (ColorSpace::LumaA, ColorSpace::RGBA, vec![255, 0, 51, 9]),
        ] {
            let mut stack = vec![Image::fill(9_u8, gray, 4, 4), clut()];
            HaldClut::new().execute_multiple(&mut stack).unwrap();
            assert_eq!(stack[0].colorspace(), color);
            assert_eq!(stack[0].flatten_to_u8()[0][..expected.len()], expected);
        }

        // only the gray channel is selected, so there is nowhere to put colors
        let mut masked = Image::fill(9_u8, ColorSpace::Luma, 4, 4);
        masked.set_channel_mask(ChannelMask::GRAY);
        let mut stack = vec![masked, clut()];
        HaldClut::new().execute_multiple(&mut stack).unwrap();
        assert_eq!(stack[0].colorspace(), ColorSpace::Luma);
    }

    /// Test that the operation rejects invalid CLUT dimensions
    #[test]
    fn test_hald_clut_invalid_dimensions() {
        let target = Image::from_fn::<u8, _>(10, 10, ColorSpace::RGB, |_, _, px| {
            px.fill(255);
        });

        // 100x100 is not a valid Hald-CLUT cube root (Level 4 is 64x64, Level 5 is 125x125)
        let invalid_clut = Image::from_fn::<u8, _>(100, 100, ColorSpace::RGB, |_, _, px| {
            px.fill(128);
        });

        let mut stack = vec![target, invalid_clut];
        let op = HaldClut::new();

        let result = op.execute_multiple(&mut stack);
        assert!(result.is_err(), "Should error on invalid CLUT dimensions");
    }

    /// Test with a Level 1 CLUT (1x1 pixel).
    /// A 1x1 CLUT will force every single pixel in the target image to become that 1 color.
    #[test]
    fn test_hald_clut_solid_color() {
        let target = Image::from_fn::<u8, _>(10, 10, ColorSpace::RGB, |_, _, px| {
            px[0] = 255; // Solid Red
            px[1] = 0;
            px[2] = 0;
        });

        let clut = Image::from_fn::<u8, _>(1, 1, ColorSpace::RGB, |_, _, px| {
            px[0] = 0;
            px[1] = 0;
            px[2] = 255; // Solid Blue
        });

        let mut stack = vec![target, clut];
        HaldClut::new().execute_multiple(&mut stack).unwrap();

        // The stack should now contain 1 image (the target)
        assert_eq!(stack.len(), 1);

        // Every pixel should now be Blue
        let out_img = &stack[0];
        let r_chan = out_img.channels_ref(false)[0]
            .reinterpret_as::<u8>()
            .unwrap();
        let g_chan = out_img.channels_ref(false)[1]
            .reinterpret_as::<u8>()
            .unwrap();
        let b_chan = out_img.channels_ref(false)[2]
            .reinterpret_as::<u8>()
            .unwrap();

        assert_eq!(r_chan[0], 0);
        assert_eq!(g_chan[0], 0);
        assert_eq!(b_chan[0], 255);
    }
}
